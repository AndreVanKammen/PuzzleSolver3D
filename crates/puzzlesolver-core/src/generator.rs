use std::collections::HashSet;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::analysis::{AnalysisResult, AnalyzedPiece, RotationOffsets};
use crate::solver::{Disassembler, StepStatus};
use crate::types::{
    disassembly_level, disassembly_level_of_shifts, do_rot, offset_for_max, xyz_from_offset, Int3D,
    PiecePlacement, Puzzle, PuzzleSolution, PuzzleStats, ShiftEntry, VoxelGrid, MAX_PIECES,
    OUT_OF_PUZ_POS,
};
use crate::uniqueness::{
    effective_edge_grid, refine_to_unique, verify_solution_uniqueness_cancellable, RefineOptions,
    DEFAULT_UNIQUENESS_MAX_STEPS,
};

#[derive(Clone, Copy, Default)]
struct GenFxBuildHasher;

impl BuildHasher for GenFxBuildHasher {
    type Hasher = GenFxHasher;
    #[inline]
    fn build_hasher(&self) -> GenFxHasher {
        GenFxHasher(0)
    }
}

struct GenFxHasher(u64);

const FX_K: u64 = 0x517c_c1b7_2722_0a95;

impl Hasher for GenFxHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        while bytes.len() >= 8 {
            let word = u64::from_ne_bytes(bytes[..8].try_into().unwrap());
            self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(FX_K);
            bytes = &bytes[8..];
        }
        if bytes.len() >= 4 {
            let word = u32::from_ne_bytes(bytes[..4].try_into().unwrap()) as u64;
            self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(FX_K);
            bytes = &bytes[4..];
        }
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ b as u64).wrapping_mul(FX_K);
        }
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(FX_K);
    }
}

/// Default maximum number of raw saw-cut notchable slice combinations enumerated per placement slot.
pub const DEFAULT_MAX_NOTCHABLE_COMBINATIONS: usize = 262_144;
/// Default maximum removable overlap voxels per placement slot when `notchable_only` is disabled.
/// Slots above `EXHAUSTIVE_NON_NOTCHABLE_MAX_REM` (16) automatically run in low-RAM constructive mode.
pub const DEFAULT_MAX_NON_NOTCHABLE_VOXELS: usize = 256;

/// Exhaustive precomputation thresholds. Slots within the user's configured limits that exceed
/// these thresholds automatically switch to low-RAM constructive search so large puzzles (e.g.
/// 30-overlap-voxel 12-piece cages) can be generated without exhausting memory.
const EXHAUSTIVE_NON_NOTCHABLE_MAX_REM: usize = 16;
const EXHAUSTIVE_NOTCHABLE_MAX_COMBOS: usize = 65_536;
/// Default attempt budget for constructive large-puzzle sampling before finishing cleanly.
pub const DEFAULT_MAX_SAMPLE_ATTEMPTS: u64 = 100_000;

/// Maximum number of precomputed/cached `RotationOffsets` kept in memory across slots so very
/// large notchable pattern sets do not exhaust RAM during generator startup or search.
const MAX_CACHED_PATTERN_ROS: usize = 16_384;

/// Search strategy for `IncrementalGenerator`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GeneratorSearchMode {
    /// Automatically uses Exhaustive when per-slot combinations fit in RAM, or Sampled on huge slots.
    #[default]
    Auto,
    /// Enumerate every valid combination exhaustively (exact counts).
    Exhaustive,
    /// Stochastic uniform random sampling up to `max_sample_attempts`.
    Sampled,
    /// Guided evolutionary hill-climbing: mutates high-level discoveries by 1-2 pieces/voxels to
    /// reach difficult disassemblies (e.g. L10-L15+ like Love's Dozen) in seconds.
    HillClimb,
}

impl GeneratorSearchMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Exhaustive => "exhaustive",
            Self::Sampled => "sampled",
            Self::HillClimb => "hill_climb",
        }
    }

    pub fn from_str_lossy(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "exhaustive" => Some(Self::Exhaustive),
            "sampled" => Some(Self::Sampled),
            "hill_climb" | "hillclimb" | "hill-climb" => Some(Self::HillClimb),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Exhaustive => "Exhaustive",
            Self::Sampled => "Sampled (random)",
            Self::HillClimb => "Hill-climb (high levels fast)",
        }
    }
}

/// Primary ranking / sorting criterion for retained generated puzzles and Hill-climb elites.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GeneratorSortBy {
    /// Rank by highest first-separation level first, then highest total moves (default).
    #[default]
    HighestLevel,
    /// Rank by highest total moves first, then highest first-separation level.
    HighestTotalMoves,
}

impl GeneratorSortBy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::HighestLevel => "level",
            Self::HighestTotalMoves => "total_moves",
        }
    }

    pub fn from_str_lossy(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "level" | "highest_level" => Some(Self::HighestLevel),
            "moves" | "total_moves" | "highest_total_moves" => Some(Self::HighestTotalMoves),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::HighestLevel => "Highest level",
            Self::HighestTotalMoves => "Highest total moves",
        }
    }
}

/// Options controlling burr puzzle generation from `Puzzle.placement_volumes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratorOptions {
    /// Search strategy (`Auto`, `Exhaustive`, `Sampled`, or `HillClimb`).
    pub search_mode: GeneratorSearchMode,
    /// Seed Hill-climb from an existing solution and mutate it to discover higher-level or
    /// cleaner (fewer exposed faces / holes / notches) variants.
    pub start_from_solution: bool,
    /// Require every generated piece to form a single 6-connected 3D component.
    pub require_connected: bool,
    /// Reject assemblies that cannot be disassembled via BFS shift moves.
    pub disassemble_only: bool,
    /// Restrict carved-out notches to straight full-width transverse saw cuts (Bill Cutler's
    /// notchable burr definition).
    pub notchable_only: bool,
    /// Restrict generated pieces to 3D-printable shapes with no overhangs (at least one of the 6
    /// axis-aligned orientations has every voxel supported from below down to the build plate).
    pub no_overhang_only: bool,
    /// Maximum number of notchable slice combinations allowed per placement slot when
    /// `notchable_only` is enabled.
    pub max_notchable_combinations: usize,
    /// Maximum removable overlap voxels allowed per placement slot when `notchable_only` is off.
    /// Values above 16 automatically use low-RAM constructive generation instead of 2^N enumeration.
    pub max_non_notchable_voxels: usize,
    /// Allow empty (holey) voxels inside overlapping/non-required placement regions.
    pub allow_empty: bool,
    /// Maximum number of empty voxels allowed inside the placement union when `allow_empty` is on.
    pub max_empty_voxels: usize,
    /// Minimum number of voxels required in each generated piece.
    pub min_piece_voxels: usize,
    /// Minimum first-piece shift level required to retain a generated puzzle.
    pub min_move_level: usize,
    /// Maximum number of generated puzzles kept (ranked highest level, then most total moves).
    pub max_saved: usize,
    /// Number of random attempts tested when large placements switch to constructive sampling.
    pub max_sample_attempts: u64,
    /// Run the unrestricted assembly solver on high-level candidates (`level >= verify_unique_min_level`)
    /// to check whether the assembly is unique or has easier alternative solutions.
    pub verify_unique: bool,
    /// Minimum first-piece level at which uniqueness verification runs when `verify_unique` is enabled.
    pub verify_unique_min_level: usize,
    /// When `verify_unique` is enabled, skip retaining candidates that have an easier assembly
    /// (`min_level < target_level`). When false, keep them tagged with their uniqueness report.
    pub reject_easier_solutions: bool,
    /// When `verify_unique` is enabled and a high-level candidate has easier assemblies,
    /// automatically run critical-path-guided small-voxel refinement (1–2 edits) to make it unique.
    pub auto_refine_unique: bool,
    /// Deduplicate generated puzzles that have the same piece shapes up to rotation/relabeling.
    pub deduplicate: bool,
    /// Keep at most one retained puzzle per canonical disassembly move sequence (invariant under
    /// 3D rotations/reflections and piece relabeling), filtering out 1-voxel cousins with identical moves.
    pub diverse_moves_only: bool,
    /// Primary sort / retention ranking criterion (`HighestLevel` or `HighestTotalMoves`).
    pub sort_by: GeneratorSortBy,
    /// Shuffle per-slot pattern order for diverse early discoveries.
    pub randomized: bool,
    /// Deterministic PRNG seed used when `randomized` is `true`.
    pub seed: u64,
}

impl Default for GeneratorOptions {
    fn default() -> Self {
        Self {
            search_mode: GeneratorSearchMode::Auto,
            start_from_solution: false,
            require_connected: true,
            disassemble_only: true,
            notchable_only: true,
            no_overhang_only: false,
            max_notchable_combinations: DEFAULT_MAX_NOTCHABLE_COMBINATIONS,
            max_non_notchable_voxels: DEFAULT_MAX_NON_NOTCHABLE_VOXELS,
            allow_empty: false,
            max_empty_voxels: 0,
            min_piece_voxels: 1,
            min_move_level: 1,
            max_saved: 100,
            max_sample_attempts: DEFAULT_MAX_SAMPLE_ATTEMPTS,
            verify_unique: false,
            verify_unique_min_level: 4,
            reject_easier_solutions: true,
            auto_refine_unique: false,
            deduplicate: true,
            diverse_moves_only: false,
            sort_by: GeneratorSortBy::HighestLevel,
            randomized: false,
            seed: 0x2026_1221_b001,
        }
    }
}

/// Live progress and discovery statistics reported by `IncrementalGenerator`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratorStats {
    pub checked: u64,
    pub pruned: u64,
    pub valid_connected: u64,
    pub valid_disassemblable: u64,
    pub unique_disassemblable: u64,
    pub duplicates_skipped: u64,
    /// Number of high-level candidates verified with the full assembly solver.
    pub uniqueness_checked: u64,
    /// Number of verified candidates rejected because an easier assembly existed.
    pub uniqueness_rejected: u64,
    /// Number of verified candidates confirmed to have no easier assembly.
    pub unique_verified: u64,
    /// Number of non-unique candidates successfully refined to unique/no-easier via critical-path edits.
    pub uniqueness_refined: u64,
    pub best_level: usize,
    /// Number of pieces separating on the first separation move of the best puzzle (`1` = single piece, `>1` = split).
    pub best_split_pieces: usize,
    pub best_moves: usize,
    /// Unique disassemblable count indexed by `level.min(15)`.
    pub level_counts: [u64; 16],
    /// Unique disassemblable count indexed by `empty_overlap_voxels.min(32)`.
    pub hole_counts: [u64; 33],
    /// Progress scaled `0..=100_000`.
    pub progress: i32,
    pub elapsed_ms: u64,
    /// True when the generator used stochastic sampling instead of exhaustive search.
    pub is_sampled: bool,
    /// True when the generator used guided hill-climbing search.
    pub is_hill_climb: bool,
}

impl Default for GeneratorStats {
    fn default() -> Self {
        Self {
            checked: 0,
            pruned: 0,
            valid_connected: 0,
            valid_disassemblable: 0,
            unique_disassemblable: 0,
            duplicates_skipped: 0,
            uniqueness_checked: 0,
            uniqueness_rejected: 0,
            unique_verified: 0,
            uniqueness_refined: 0,
            best_level: 0,
            best_split_pieces: 0,
            best_moves: 0,
            level_counts: [0; 16],
            hole_counts: [0; 33],
            progress: 0,
            elapsed_ms: 0,
            is_sampled: false,
            is_hill_climb: false,
        }
    }
}

/// Pre-flight warning produced by `check_generator_workload` when the placements and options
/// create an infeasibly large or very slow search space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratorWorkloadWarning {
    pub title: String,
    pub explanation: String,
    /// When true, the UI can offer a one-click "Use Hill-climb" button alongside "Continue anyway".
    pub suggest_hill_climb: bool,
    /// When true, Exhaustive enumeration cannot fit in RAM, so "Continue anyway" switches
    /// `search_mode` from `Exhaustive` to `Sampled`.
    pub force_sampled_if_exhaustive: bool,
}

/// Fast pre-flight check (sub-millisecond) inspecting placement overlap sizes before starting
/// generation. Returns `Some(warning)` when non-notchable overlaps are large enough that
/// exhaustive enumeration is infeasible or will take an extremely long time.
const MAX_GENERATOR_SLOTS: usize = 32;

/// Compute the number of optional (non-`Must contain`) overlap voxels inside the active placement
/// volumes that can legally be left empty when generating puzzles.
pub fn max_variable_empty_voxels(puzzle: &Puzzle) -> usize {
    let active: Vec<&VoxelGrid> = puzzle
        .placement_volumes
        .iter()
        .filter(|pv| pv.count_nonzero() > 0)
        .collect();
    if active.is_empty() {
        return 0;
    }
    let max = if puzzle.result.max.x > 0 && puzzle.result.max.y > 0 && puzzle.result.max.z > 0 {
        puzzle.result.max
    } else {
        active[0].max
    };
    if active.iter().any(|pv| pv.max != max) {
        return 0;
    }
    let total = VoxelGrid::calc_size(max);
    let aligned_cage = puzzle.aligned_cage(max);
    let mut owner_count = vec![0u8; total];
    let mut union = VoxelGrid::new(max);
    for pv in &active {
        for (off, &v) in pv.data.iter().enumerate() {
            if v != 0 && aligned_cage.as_ref().is_none_or(|cg| cg.data[off] == 0) {
                owner_count[off] = owner_count[off].saturating_add(1);
                union.data[off] = 1;
            }
        }
    }
    let edge_grid = if puzzle.edge_edited {
        if puzzle.edge.max == max {
            puzzle.edge.clone()
        } else {
            puzzle.edge.resized(max)
        }
    } else {
        union.default_edge_grid(false)
    };
    owner_count
        .iter()
        .enumerate()
        .filter(|&(off, &cnt)| {
            cnt >= 2
                && aligned_cage.as_ref().is_none_or(|cg| cg.data[off] == 0)
                && edge_grid.data[off] == 0
        })
        .count()
}

pub fn check_generator_workload(
    puzzle: &Puzzle,
    options: &GeneratorOptions,
) -> Option<GeneratorWorkloadWarning> {
    if options.search_mode != GeneratorSearchMode::Exhaustive
        || options.notchable_only
        || options.start_from_solution
    {
        return None;
    }
    let active: Vec<&VoxelGrid> = puzzle
        .placement_volumes
        .iter()
        .filter(|pv| pv.count_nonzero() > 0)
        .collect();
    if active.is_empty() || active.len() > MAX_GENERATOR_SLOTS {
        return None;
    }
    let max = if puzzle.result.max.x > 0 && puzzle.result.max.y > 0 && puzzle.result.max.z > 0 {
        puzzle.result.max
    } else {
        active[0].max
    };
    if active.iter().any(|pv| pv.max != max) {
        return None;
    }

    let total = VoxelGrid::calc_size(max);
    let aligned_cage = puzzle.aligned_cage(max);
    let mut owner_count = vec![0u8; total];
    for pv in &active {
        for (off, &v) in pv.data.iter().enumerate() {
            if v != 0 && aligned_cage.as_ref().is_none_or(|cg| cg.data[off] == 0) {
                owner_count[off] = owner_count[off].saturating_add(1);
            }
        }
    }

    let mut max_rem = 0usize;
    let mut max_rem_slot = 1usize;
    for (si, pv) in active.iter().enumerate() {
        let mut rem = 0usize;
        for (off, &v) in pv.data.iter().enumerate() {
            if v != 0
                && aligned_cage.as_ref().is_none_or(|cg| cg.data[off] == 0)
                && owner_count[off] >= 2
            {
                rem += 1;
            }
        }
        if rem > max_rem {
            max_rem = rem;
            max_rem_slot = si + 1;
        }
    }

    let slot_count = active.len();
    if max_rem > EXHAUSTIVE_NON_NOTCHABLE_MAX_REM {
        let mode_note = format!(
            "Exhaustive enumeration cannot fit in memory, so generation started in low-RAM Sampled mode (up to {} attempts).",
            options.max_sample_attempts
        );
        return Some(GeneratorWorkloadWarning {
            title: format!("Large non-notchable overlap (P{max_rem_slot}: {max_rem} voxels)"),
            explanation: format!(
                "Placement P{max_rem_slot} has {max_rem} removable overlap voxels with 'Notchable only' off — up to 2^{max_rem} possible shapes for that single piece. {mode_note} You can stop anytime, or switch to Hill-climb for faster high-level results."
            ),
            suggest_hill_climb: true,
            force_sampled_if_exhaustive: true,
        });
    }

    if options.allow_empty && max_rem >= 11 && slot_count >= 4 {
        return Some(GeneratorWorkloadWarning {
            title: "Very large non-notchable holey search space".to_string(),
            explanation: format!(
                "{slot_count} placement slots with up to {max_rem} non-notchable overlap voxels (up to 2^{max_rem} shapes per slot) and empty voxels allowed creates billions of valid combinations. Exhaustive search started and can take hours before reaching high-level puzzles — stop anytime or switch to Hill-climb."
            ),
            suggest_hill_climb: true,
            force_sampled_if_exhaustive: false,
        });
    }

    None
}

/// Orient a trimmed piece canonically using a proper 3D rotation (`rot ∈ 0..24`, never mirrored):
/// 1. Largest dimension along `X`, second largest along `Y`, shortest along `Z` (`mx >= my >= mz`).
/// 2. Most empty voxels on the front face (`z = 0`, facing the 3D camera and Layer Z = 0 in the 2D editor),
///    breaking ties by depth-weighted front emptiness, then top face (`y = 0`) emptiness, then grid bytes.
pub fn orient_piece_canonical(piece: &VoxelGrid) -> VoxelGrid {
    let mut trimmed = piece.clone();
    if !trimmed.trim() {
        return trimmed;
    }

    let mut best_grid: Option<VoxelGrid> = None;
    let mut best_score: (usize, usize, usize, usize) = (0, 0, 0, 0);

    for rot in 0..24u8 {
        let cand = trimmed.rotated(rot);
        let mx = cand.max.x;
        let my = cand.max.y;
        let mz = cand.max.z;
        if mx < my || my < mz {
            continue;
        }
        let mut front_empty = 0usize;
        let mut weighted_front = 0usize;
        let mut top_empty = 0usize;
        let mut weighted_top = 0usize;
        for z in 0..mz {
            let wz = (mz - 1 - z) as usize;
            for y in 0..my {
                let wy = (my - 1 - y) as usize;
                for x in 0..mx {
                    if cand.get(x, y, z) == 0 {
                        if z == 0 {
                            front_empty += 1;
                        }
                        weighted_front += wz;
                        if y == 0 {
                            top_empty += 1;
                        }
                        weighted_top += wy;
                    }
                }
            }
        }
        let score = (front_empty, weighted_front, top_empty, weighted_top);
        let better = match &best_grid {
            None => true,
            Some(bg) => score > best_score || (score == best_score && cand.data < bg.data),
        };
        if better {
            best_score = score;
            best_grid = Some(cand);
        }
    }

    best_grid.unwrap_or(trimmed)
}

/// Extract trimmed individual piece grids (`1..=max_pid`) from any solved/generated `PuzzleSolution`,
/// oriented canonically (`max.x >= max.y >= max.z` with the most empty voxels facing front `z = 0`).
pub fn extract_pieces_from_solution(sol: &PuzzleSolution) -> Vec<VoxelGrid> {
    let max = sol.grid.max;
    let mut max_pid = 0u8;
    for &v in &sol.grid.data {
        if v > max_pid && (v as usize) <= MAX_PIECES {
            max_pid = v;
        }
    }
    let mut pieces = Vec::new();
    for pid in 1..=max_pid {
        let mut g = VoxelGrid::new(max);
        let mut any = false;
        let out_color = (pieces.len() + 1) as u8;
        for (i, &v) in sol.grid.data.iter().enumerate() {
            if v == pid {
                g.data[i] = out_color;
                any = true;
            }
        }
        if any {
            pieces.push(orient_piece_canonical(&g));
        }
    }
    pieces
}

/// Total exposed voxel surface face count across all pieces in a solved grid.
/// Lower face counts indicate cleaner piece geometry with fewer jagged steps and unwanted holes.
pub fn solution_piece_faces(grid: &VoxelGrid) -> usize {
    let mx = grid.max.x as usize;
    let my = grid.max.y as usize;
    let mz = grid.max.z as usize;
    if mx == 0 || my == 0 || mz == 0 {
        return 0;
    }
    let sy = mx;
    let sz = mx * my;
    let data = &grid.data;
    let mut faces = 0usize;
    for z in 0..mz {
        let z_off = z * sz;
        for y in 0..my {
            let yz_off = z_off + y * sy;
            for x in 0..mx {
                let off = yz_off + x;
                let pid = data[off];
                if pid == 0 {
                    continue;
                }
                if x == 0 || data[off - 1] != pid {
                    faces += 1;
                }
                if x + 1 >= mx || data[off + 1] != pid {
                    faces += 1;
                }
                if y == 0 || data[off - sy] != pid {
                    faces += 1;
                }
                if y + 1 >= my || data[off + sy] != pid {
                    faces += 1;
                }
                if z == 0 || data[off - sz] != pid {
                    faces += 1;
                }
                if z + 1 >= mz || data[off + sz] != pid {
                    faces += 1;
                }
            }
        }
    }
    faces
}

/// Compact 64-bit total-order rank for generated puzzles using the chosen `GeneratorSortBy`
/// criterion (higher is better):
/// - `HighestLevel`: `level` (16b) -> `shift_len` (16b) -> fewest `faces` (18b) -> most `filled` (14b)
/// - `HighestTotalMoves`: `shift_len` (16b) -> `level` (16b) -> fewest `faces` (18b) -> most `filled` (14b)
#[inline]
pub fn pack_solution_rank_by(
    sort_by: GeneratorSortBy,
    level: usize,
    shift_len: usize,
    faces: usize,
    filled: usize,
) -> u64 {
    let l = level.min(0xFFFF) as u64;
    let m = shift_len.min(0xFFFF) as u64;
    let inv_f = 0x3_FFFFu64.saturating_sub((faces as u64).min(0x3_FFFF));
    let fill = filled.min(0x3FFF) as u64;
    match sort_by {
        GeneratorSortBy::HighestLevel => (l << 48) | (m << 32) | (inv_f << 14) | fill,
        GeneratorSortBy::HighestTotalMoves => (m << 48) | (l << 32) | (inv_f << 14) | fill,
    }
}

/// Compact 64-bit total-order rank for generated puzzles (higher is better, sorted by highest level).
#[inline]
pub fn pack_solution_rank(level: usize, shift_len: usize, faces: usize, filled: usize) -> u64 {
    pack_solution_rank_by(GeneratorSortBy::HighestLevel, level, shift_len, faces, filled)
}

/// Compute the compact 64-bit rank for a retained `PuzzleSolution` under `sort_by`.
#[inline]
pub fn solution_rank_u64_by(sol: &PuzzleSolution, sort_by: GeneratorSortBy) -> u64 {
    pack_solution_rank_by(
        sort_by,
        first_piece_shift_level(sol),
        sol.shifts.len(),
        solution_piece_faces(&sol.grid),
        sol.grid.count_nonzero(),
    )
}

/// Compute the compact 64-bit rank for a retained `PuzzleSolution` (sorted by highest level).
#[inline]
pub fn solution_rank_u64(sol: &PuzzleSolution) -> u64 {
    solution_rank_u64_by(sol, GeneratorSortBy::HighestLevel)
}

#[inline]
fn elite_score_key(
    sort_by: GeneratorSortBy,
    level: usize,
    moves: usize,
    faces: usize,
) -> (usize, usize, std::cmp::Reverse<usize>) {
    match sort_by {
        GeneratorSortBy::HighestLevel => (level, moves, std::cmp::Reverse(faces)),
        GeneratorSortBy::HighestTotalMoves => (moves, level, std::cmp::Reverse(faces)),
    }
}

#[inline]
fn primary_sort_metric(sort_by: GeneratorSortBy, level: usize, total_moves: usize) -> usize {
    match sort_by {
        GeneratorSortBy::HighestLevel => level,
        GeneratorSortBy::HighestTotalMoves => total_moves,
    }
}

/// Return the official first-separation level (number of moves until the puzzle first comes apart)
/// for a solution.
pub fn first_piece_shift_level(sol: &PuzzleSolution) -> usize {
    disassembly_level(sol).first_separation
}

#[derive(Clone, Debug)]
struct SlotPattern {
    /// Bitset over `0..ov_count` of overlap voxels claimed by this piece pattern.
    bits: Vec<u64>,
    /// Single-word mirror of `bits[0]` for zero-indirection fast path when `ov_count <= 64`.
    bit0: u64,
    /// Precomputed popcount of `bits`.
    bit_count: usize,
    /// Precomputed exposed voxel face count for this piece shape (O(1) cleanliness ranking).
    face_count: u32,
    /// Precomputed `RotationOffsets` for zero-allocation disassembly checks (swapped in/out).
    ro: Option<RotationOffsets>,
}

/// Total progress weight scale for exhaustive work-stealing & checkpointing (`1_000_000_000` = 100%).
pub const CHECKPOINT_TOTAL_WEIGHT: u64 = 1_000_000_000;

/// Self-contained exact-cover subtree work unit used for dynamic work-stealing and lossless
/// pause/resume checkpointing in `.puz` files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExactCoverWorkItem {
    /// Already-placed `(slot_idx, pat_idx)` pairs from `depth 0..prefix.len()`.
    pub prefix: Vec<(u8, usize)>,
    /// Target slot chosen at `depth == prefix.len()`.
    pub slot_idx: u8,
    /// Inclusive start index within `slot_idx`'s forward-checked candidate list.
    pub start_idx: usize,
    /// Exclusive end index within `slot_idx`'s forward-checked candidate list.
    pub end_idx: usize,
    /// Progress weight out of `CHECKPOINT_TOTAL_WEIGHT`.
    pub weight: u64,
}

/// Self-contained solid first-move closure slice used for dynamic work-stealing and lossless
/// pause/resume checkpointing in `.puz` files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstMoveWorkItem {
    pub task_idx: usize,
    pub s_start: usize,
    pub s_end: usize,
    pub n_start: usize,
    /// Exclusive end index in `ns_combos`, or `0` meaning full `ns_combos.len()`.
    pub n_end: usize,
    pub weight: u64,
}

/// Mode-specific resumable generator state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GeneratorCheckpointKind {
    ExactCover {
        items: Vec<ExactCoverWorkItem>,
    },
    FirstMove {
        items: Vec<FirstMoveWorkItem>,
    },
    Sampled {
        attempts_done: u64,
        max_attempts: u64,
        next_seed: u64,
        /// Saved pattern-index elites `(level, moves, faces, chosen)` for Hill-climb resume.
        elites: Vec<(usize, usize, usize, Vec<usize>)>,
    },
}

/// Persistent checkpoint allowing a paused/stopped generator run to continue later
/// (both in-memory and after saving/reloading the `.puz` file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratorCheckpoint {
    /// Deterministic hash of placements + structural generator options verifying compatibility.
    pub fingerprint: u64,
    pub total_weight: u64,
    pub completed_weight: u64,
    pub kind: GeneratorCheckpointKind,
}

/// Compute a deterministic 64-bit FNV-1a fingerprint of the placement volumes, target edge grid,
/// and structural generator options that define the search tree and pattern ordering.
pub fn checkpoint_fingerprint(puzzle: &Puzzle, options: &GeneratorOptions) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    let max = if puzzle.result.max.x > 0 && puzzle.result.max.y > 0 && puzzle.result.max.z > 0 {
        puzzle.result.max
    } else {
        puzzle
            .placement_volumes
            .iter()
            .find(|pv| pv.count_nonzero() > 0)
            .map_or(Int3D::ZERO, |pv| pv.max)
    };
    mix(&max.x.to_le_bytes());
    mix(&max.y.to_le_bytes());
    mix(&max.z.to_le_bytes());
    let active: Vec<&VoxelGrid> = puzzle
        .placement_volumes
        .iter()
        .filter(|pv| pv.count_nonzero() > 0)
        .collect();
    mix(&(active.len() as u64).to_le_bytes());
    for pv in &active {
        mix(&pv.max.x.to_le_bytes());
        mix(&pv.max.y.to_le_bytes());
        mix(&pv.max.z.to_le_bytes());
        for &v in &pv.data {
            mix(&[u8::from(v != 0)]);
        }
    }
    if let Some(cage) = puzzle.aligned_cage(max) {
        mix(&[1u8]);
        for &v in &cage.data {
            mix(&[u8::from(v != 0)]);
        }
    } else {
        mix(&[0u8]);
    }
    let res_shape = if puzzle.result.max == max && puzzle.result.count_nonzero() > 0 {
        puzzle.result.clone()
    } else {
        let mut u = VoxelGrid::new(max);
        for pv in &active {
            for (i, &v) in pv.data.iter().enumerate() {
                if v != 0 {
                    u.data[i] = 1;
                }
            }
        }
        u
    };
    let edge = effective_edge_grid(puzzle, &res_shape);
    for &v in &edge.data {
        mix(&[u8::from(v != 0)]);
    }
    mix(&[match options.search_mode {
        GeneratorSearchMode::Auto => 0,
        GeneratorSearchMode::Exhaustive => 1,
        GeneratorSearchMode::Sampled => 2,
        GeneratorSearchMode::HillClimb => 3,
    }]);
    mix(&[
        u8::from(options.start_from_solution),
        u8::from(options.require_connected),
        u8::from(options.disassemble_only),
        u8::from(options.notchable_only),
        u8::from(options.no_overhang_only),
        u8::from(options.allow_empty),
        u8::from(options.deduplicate),
        u8::from(options.randomized),
    ]);
    mix(&(options.max_notchable_combinations as u64).to_le_bytes());
    mix(&(options.max_non_notchable_voxels as u64).to_le_bytes());
    mix(&(options.max_empty_voxels as u64).to_le_bytes());
    mix(&(options.min_piece_voxels as u64).to_le_bytes());
    mix(&options.seed.to_le_bytes());
    h
}

/// Merge adjacent exact-cover work items with identical `(prefix, slot_idx)` to keep saved
/// `.puz` checkpoints compact.
pub fn coalesce_exact_cover_items(mut items: Vec<ExactCoverWorkItem>) -> Vec<ExactCoverWorkItem> {
    items.retain(|it| it.start_idx < it.end_idx);
    items.sort_by(|a, b| {
        a.prefix
            .cmp(&b.prefix)
            .then_with(|| a.slot_idx.cmp(&b.slot_idx))
            .then_with(|| a.start_idx.cmp(&b.start_idx))
    });
    let mut out: Vec<ExactCoverWorkItem> = Vec::with_capacity(items.len());
    for it in items {
        if let Some(last) = out.last_mut() {
            if last.prefix == it.prefix
                && last.slot_idx == it.slot_idx
                && last.end_idx == it.start_idx
            {
                last.end_idx = it.end_idx;
                last.weight = last.weight.saturating_add(it.weight);
                continue;
            }
        }
        out.push(it);
    }
    out
}

/// Merge adjacent first-move work items when possible to keep saved `.puz` checkpoints compact.
pub fn coalesce_first_move_items(mut items: Vec<FirstMoveWorkItem>) -> Vec<FirstMoveWorkItem> {
    items.retain(|it| it.s_start < it.s_end);
    items.sort_by_key(|it| (it.task_idx, it.s_start, it.n_start));
    let mut out: Vec<FirstMoveWorkItem> = Vec::with_capacity(items.len());
    for it in items {
        if let Some(last) = out.last_mut() {
            if last.task_idx == it.task_idx
                && last.n_end == 0
                && it.n_start == 0
                && it.n_end == 0
                && last.s_end == it.s_start
            {
                last.s_end = it.s_end;
                last.weight = last.weight.saturating_add(it.weight);
                continue;
            }
        }
        out.push(it);
    }
    out
}

struct ExactCoverFrame {
    depth: usize,
    slot_idx: usize,
    next_idx: usize,
    end_idx: usize,
    /// Filtered compatible pattern indices per slot (indexed by `slot_idx`).
    slot_cands: Vec<Vec<usize>>,
    /// Bitmask of slots already assigned before this frame (plus `slot_idx`).
    assigned_slots_mask: u64,
    /// Pattern index placed at this depth (to undo on backtrack).
    placed: Option<usize>,
}

/// Simple fast xorshift64* PRNG (zero extra dependencies, works identically on native and wasm32).
#[derive(Clone)]
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 {
            0x9e37_79b9_7f4a_7c15
        } else {
            seed
        })
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn shuffle<T>(&mut self, slice: &mut [T]) {
        for i in (1..slice.len()).rev() {
            let j = (self.next_u64() as usize) % (i + 1);
            slice.swap(i, j);
        }
    }
}

/// Precomputed proper-rotation symmetry subgroup table for fast O(1) bitmask deduplication
/// and exact first-move orbit reduction when `ov_count <= 64`.
#[derive(Clone)]
struct FastRotTable {
    /// Proper rotations `rot ∈ 0..24` that map every placement volume onto a placement volume.
    rots: Vec<u8>,
    /// `dir_perm[r][dir]` = mapped axis direction `0..6` (`+X,-X,+Y,-Y,+Z,-Z`) under `rots[r]`.
    dir_perm: Vec<[u8; 6]>,
    /// `slot_perm[r][slot_idx]` = target slot index after rotation `rots[r]`.
    slot_perm: Vec<[usize; MAX_PIECES]>,
    /// `bit_perm[r][bit_idx]` = target overlap bit index after rotation `rots[r]`.
    bit_perm: Vec<Vec<u8>>,
    /// True if every slot's fixed (1-owner) voxels span the full bounding box of that slot,
    /// guaranteeing no proper rotation outside `rots` can map two valid assemblies onto each other.
    complete_for_dedup: bool,
}

/// One independent subproblem produced by solid first-move closure decomposition:
/// moving `s_slots` by `dir` as the first move forces `s_slots` to exactly cover `s_target`
/// and `ns_slots` to exactly cover `ns_target`.
#[derive(Clone)]
struct FirstMoveTask {
    s_slots: Vec<usize>,
    ns_slots: Vec<usize>,
    s_target: u64,
    ns_target: u64,
    /// Cached exact-cover pattern index combos for `s_slots` and `ns_slots`.
    s_combos: Vec<Vec<usize>>,
    ns_combos: Vec<Vec<usize>>,
    initialized: bool,
}

#[derive(Clone)]
struct ConstructiveElite {
    occ: Vec<u8>,
    level: usize,
    moves: usize,
    faces: usize,
}

#[derive(Clone)]
struct PatternElite {
    chosen: Vec<usize>,
    used0: u64,
    used_ov_count: usize,
    level: usize,
    moves: usize,
    faces: usize,
}

/// Guided evolutionary / hill-climbing state operating directly over precomputed `slot_patterns`
/// (`ov_count <= 64`). Mutates high-level elites by 1-2 slots per step to rapidly discover
/// L10-L15+ burrs (such as Love's Dozen) in seconds instead of hours.
struct PatternHillClimbState {
    rng: Rng,
    attempts: u64,
    max_attempts: u64,
    elite: Vec<PatternElite>,
    /// Optional fixed seed elite when `options.start_from_solution` is enabled.
    seed_elite: Option<PatternElite>,
    seed_evaluated: bool,
    stagnation: u32,
    slot_order: Vec<usize>,
}

/// Low-RAM constructive stochastic search state used automatically when a large puzzle exceeds
/// exhaustive per-slot pattern precomputation thresholds (`rem.len() > 16` non-notchable or
/// `prod_est > 65,536` notchable) while staying within the user's configured limits, or when
/// `search_mode` explicitly selects `Sampled` / constructive `HillClimb`.
struct ConstructiveState {
    /// Bitmask of slot indices (`0..slot_count`) covering each linear voxel offset.
    slot_membership: Vec<u32>,
    slot_voxels: Vec<Vec<usize>>,
    /// Precomputed 6-connected components of each slot's fixed voxels.
    fixed_comps: Vec<Vec<Vec<usize>>>,
    /// Per-overlap-voxel requirement flag (`true` = must be filled by some piece).
    ov_required: Vec<bool>,
    /// Per-slot saw-cut slice options when `options.notchable_only` is enabled.
    notchable_slices: Option<Vec<Vec<Vec<Vec<usize>>>>>,
    /// For each slot and overlap voxel offset, which slice index owns it (`u16::MAX` if none).
    notchable_slice_of: Option<Vec<Vec<u16>>>,
    rng: Rng,
    attempts: u64,
    max_attempts: u64,
    hill_climb: bool,
    elite: Vec<ConstructiveElite>,
    /// Optional fixed seed elite when `options.start_from_solution` is enabled.
    seed_elite: Option<ConstructiveElite>,
    seed_evaluated: bool,
    stagnation: u32,
    /// Counts consecutive locked evaluations in constructive mode; once >= 32, restarts switch to
    /// disassembly-preserving greedy hole-filling so tight hole budgets (e.g. 2x4x8 burrs with
    /// 90+ overlap voxels and max_empty <= 32) find valid disassemblable seeds in milliseconds.
    consecutive_locked: u32,
    // Reusable scratch buffers
    occ: Vec<u8>,
    parent: Vec<u32>,
    bfs_queue: Vec<usize>,
    in_cur: Vec<u32>,
    in_tgt: Vec<u32>,
    mark_stamp: u32,
    piece_voxels: Vec<Vec<usize>>,
    order: Vec<usize>,
    occ_buf: Vec<u32>,
    conn_queue: Vec<usize>,
    conn_stamp: u32,
}

const DIRS_6: [(i16, i16, i16); 6] = [
    (1, 0, 0),
    (-1, 0, 0),
    (0, 1, 0),
    (0, -1, 0),
    (0, 0, 1),
    (0, 0, -1),
];

/// Ultra-fast exact-cover bitmask burr generator operating on `Puzzle.placement_volumes`.
///
/// Precomputes every valid (connected, optionally saw-cut notchable) piece pattern per slot as
/// packed `u64` bitmasks with precomputed `RotationOffsets`, then runs either:
/// - **Solid First-Move Closure Decomposition** (when `disassemble_only && !allow_empty`):
///   collapses the classic 6-piece burr search space from ~110 billion partitions down to
///   ~190k exact-cover leaves (zero approximations, 100% sound & complete!).
/// - **MRV forward-checked exact-cover backtracking** (general fallback for holey or
///   non-disassembly-only generation).
pub struct IncrementalGenerator {
    options: GeneratorOptions,
    max: Int3D,
    slot_count: usize,
    ov_offsets: Vec<usize>,
    ov_words: usize,
    single_word: bool,
    required_mask: Vec<u64>,
    required_bit0: u64,
    slot_fixed: Vec<Vec<usize>>,
    slot_patterns: Vec<Vec<SlotPattern>>,
    /// Per-slot bitmask of all overlap voxels touched by that slot.
    slot_ov_mask0: Vec<u64>,
    /// Fixed root slot (first slot chosen; used to partition fallback work across threads).
    root_slot: usize,
    root_range: (usize, usize),
    /// Already-placed ancestor prefix `(slot_idx, pat_idx)` when this worker was seeded from a
    /// stolen/checkpointed `ExactCoverWorkItem` at `depth > 0`.
    base_prefix: Vec<(u8, usize)>,
    /// Optional first-move closure task list (shared read-only across parallel workers once initialized).
    first_move_tasks: Option<std::sync::Arc<Vec<FirstMoveTask>>>,
    fm_task_idx: usize,
    fm_task_end: usize,
    fm_s_idx: usize,
    fm_s_end: Option<usize>,
    fm_n_idx: usize,
    fm_n_end: Option<usize>,
    used: Vec<u64>,
    used0: u64,
    chosen: Vec<usize>,
    used_ov_count: usize,
    max_empty_ov: usize,
    stack: Vec<ExactCoverFrame>,
    disasm: Disassembler,
    seen_fast: HashSet<[u64; 8], GenFxBuildHasher>,
    seen_keys: HashSet<Vec<u8>, GenFxBuildHasher>,
    fast_rot: Option<FastRotTable>,
    use_fast_dedup: bool,
    /// When true, `step_budget_u64` uses zero-RAM exact canonical-min pruning instead of `seen_fast`
    /// (valid whenever the full search tree is invariant under all rotations in `fast_rot`).
    canonical_tree_pruning: bool,
    /// Rotations `r` in `fast_rot` paired with the source slot `si` that maps to `root_slot`.
    rot_to_root: Vec<Vec<usize>>,
    /// Cached packed `u64` rank cutoff (`pack_solution_rank`): once retained solutions reach
    /// `max_saved` (or a coordinator supplies a global cutoff), candidates with `rank <= min_retain_rank`
    /// are fast-rejected before allocating a `VoxelGrid` or computing fallback dedup keys.
    min_retain_rank: u64,
    /// Reusable `AnalysisResult` shell for zero-allocation disassembly checks.
    direct_analysis: AnalysisResult,
    direct_placements: Vec<PiecePlacement>,
    /// Target `result`, `edge`, and placement grids used when `options.verify_unique` / `auto_refine_unique` is enabled.
    verify_result_grid: Option<VoxelGrid>,
    verify_edge_grid: Option<VoxelGrid>,
    verify_placements: Option<Arc<Vec<VoxelGrid>>>,
    /// Optional cooperative cancellation token checked during inline critical-path refinement.
    cancel: Option<Arc<AtomicBool>>,
    cached_ro_count: usize,
    constructive: Option<ConstructiveState>,
    hill_climb: Option<PatternHillClimbState>,
    pub stats: GeneratorStats,
    /// Generated puzzles stored as playable `PuzzleSolution`s, ranked by highest `(shift_level, shifts.len())`.
    pub solutions: Vec<PuzzleSolution>,
    /// Cached `(piece_set_key, move_sig_key)` parallel to `solutions` so `retain_solution`
    /// always enforces 48-symmetry piece-set dedup AND optional diverse-move dedup without recomputing keys.
    retained_keys: Vec<(Vec<u8>, Vec<u8>)>,
    finished: bool,
}

impl IncrementalGenerator {
    pub fn new(puzzle: &Puzzle, options: GeneratorOptions) -> Result<Self, String> {
        let seed_grid = if options.start_from_solution {
            puzzle.solutions.first().map(|s| &s.grid)
        } else {
            None
        };
        Self::new_with_seed(puzzle, options, seed_grid)
    }

    /// Construct a generator with an optional explicit starting solution grid (used when
    /// `options.start_from_solution` is `true` to evolve/clean a specific solved or generated puzzle).
    pub fn new_with_seed(
        puzzle: &Puzzle,
        options: GeneratorOptions,
        seed_grid: Option<&VoxelGrid>,
    ) -> Result<Self, String> {
        let active: Vec<&VoxelGrid> = puzzle
            .placement_volumes
            .iter()
            .filter(|pv| pv.count_nonzero() > 0)
            .collect();

        if active.is_empty() {
            return Err(
                "No non-empty placement volumes defined. Create or generate placements first."
                    .to_string(),
            );
        }
        if active.len() > MAX_GENERATOR_SLOTS {
            return Err(format!(
                "Too many placement volumes ({}; max {MAX_GENERATOR_SLOTS}).",
                active.len()
            ));
        }

        let max = if puzzle.result.max.x > 0 && puzzle.result.max.y > 0 && puzzle.result.max.z > 0 {
            puzzle.result.max
        } else {
            active[0].max
        };
        if active.iter().any(|pv| pv.max != max) {
            return Err("All placement volumes must match Result dimensions.".to_string());
        }

        let aligned_cage = puzzle.aligned_cage(max);
        let has_cage = aligned_cage.is_some();
        let cage_ro = aligned_cage
            .as_ref()
            .map(|cg| RotationOffsets::new(cg, max, 0, 0));

        let mut edge_grid = if puzzle.edge_edited {
            if puzzle.edge.max == max {
                puzzle.edge.clone()
            } else {
                puzzle.edge.resized(max)
            }
        } else {
            let mut union = VoxelGrid::new(max);
            for pv in &active {
                for (dst, &src) in union.data.iter_mut().zip(pv.data.iter()) {
                    if src != 0 {
                        *dst = 1;
                    }
                }
            }
            if let Some(ref cg) = aligned_cage {
                for (dst, &c) in union.data.iter_mut().zip(cg.data.iter()) {
                    if c != 0 {
                        *dst = 0;
                    }
                }
            }
            union.default_edge_grid(false)
        };
        if let Some(ref cg) = aligned_cage {
            for (dst, &c) in edge_grid.data.iter_mut().zip(cg.data.iter()) {
                if c != 0 {
                    *dst = 0;
                }
            }
        }

        let total = VoxelGrid::calc_size(max);
        let slot_count = active.len();
        let mut owner_count = vec![0u8; total];
        let mut slot_voxels: Vec<Vec<usize>> = Vec::with_capacity(slot_count);
        for (si, pv) in active.iter().enumerate() {
            let mut vs = Vec::new();
            for (off, &v) in pv.data.iter().enumerate() {
                if v != 0 && aligned_cage.as_ref().is_none_or(|cg| cg.data[off] == 0) {
                    owner_count[off] += 1;
                    vs.push(off);
                }
            }
            if vs.is_empty() {
                return Err(format!(
                    "Placement P{} is completely blocked by the cage.",
                    si + 1
                ));
            }
            slot_voxels.push(vs);
        }

        // When starting from an existing solution, map its piece IDs onto placement slots and
        // promote any single-owner carved voxels (notches/holes in the seed) into editable voxels
        // so the starting solution is represented with 100% fidelity and its outer holes can be polished.
        let seed_occ_mapped: Option<Vec<u8>> = if options.start_from_solution {
            let sg = seed_grid
                .or_else(|| puzzle.solutions.first().map(|s| &s.grid))
                .ok_or_else(|| {
                    "Start from solution is enabled, but no solution is available to seed from."
                        .to_string()
                })?;
            let mapped = match_solution_to_slots(sg, &slot_voxels, max, aligned_cage.as_ref())?;
            Some(mapped)
        } else {
            None
        };

        let mut ov_index = vec![u32::MAX; total];
        let mut ov_offsets = Vec::new();
        for (off, &cnt) in owner_count.iter().enumerate() {
            let seed_empty_single =
                cnt == 1 && seed_occ_mapped.as_ref().is_some_and(|occ| occ[off] == 0);
            if cnt >= 2 || seed_empty_single {
                ov_index[off] = ov_offsets.len() as u32;
                ov_offsets.push(off);
            }
        }

        let seed_empty_ov = seed_occ_mapped.as_ref().map_or(0, |occ| {
            ov_offsets.iter().filter(|&&off| occ[off] == 0).count()
        });
        if seed_occ_mapped.is_some() && seed_empty_ov > 0 && !options.allow_empty {
            return Err(format!(
                "Starting solution has {seed_empty_ov} empty voxels inside the placement frame. Enable 'Allow empty voxels' to evolve from this solution."
            ));
        }

        let ov_count = ov_offsets.len();
        let ov_words = (ov_count + 63) / 64;
        let single_word = ov_count <= 64;
        let mut required_mask = vec![0u64; ov_words.max(1)];
        for (bit, &off) in ov_offsets.iter().enumerate() {
            let seed_is_empty = seed_occ_mapped.as_ref().is_some_and(|occ| occ[off] == 0);
            let req = !options.allow_empty || (edge_grid.data[off] != 0 && !seed_is_empty);
            if req {
                required_mask[bit / 64] |= 1u64 << (bit % 64);
            }
        }
        let required_bit0 = required_mask[0];

        let mut slot_fixed: Vec<Vec<usize>> = Vec::with_capacity(slot_count);
        let mut slot_rems: Vec<Vec<usize>> = Vec::with_capacity(slot_count);
        let mut slot_ov_mask0 = vec![0u64; slot_count];
        for si in 0..slot_count {
            let mut fixed = Vec::new();
            let mut rem = Vec::new();
            for &off in &slot_voxels[si] {
                if ov_index[off] == u32::MAX {
                    fixed.push(off);
                } else {
                    rem.push(off);
                    if single_word {
                        slot_ov_mask0[si] |= 1u64 << (ov_index[off] as u32);
                    }
                }
            }
            slot_fixed.push(fixed);
            slot_rems.push(rem);
        }

        // Precompute target Result, Edge & placement grids for optional inline uniqueness verification / refinement.
        let (verify_result_grid, verify_edge_grid, verify_placements) = if options.verify_unique {
            let mut union_grid = VoxelGrid::new(max);
            for pv in &active {
                for (dst, &src) in union_grid.data.iter_mut().zip(pv.data.iter()) {
                    if src != 0 {
                        *dst = 1;
                    }
                }
            }
            if let Some(ref cg) = aligned_cage {
                for (dst, &c) in union_grid.data.iter_mut().zip(cg.data.iter()) {
                    if c != 0 {
                        *dst = 0;
                    }
                }
            }
            let mut res_grid = if puzzle.result.max == max
                && puzzle.result.count_nonzero() > 0
                && union_grid
                    .data
                    .iter()
                    .zip(puzzle.result.data.iter())
                    .all(|(&u, &r)| u == 0 || r != 0)
            {
                puzzle.result.clone()
            } else {
                union_grid
            };
            if let Some(ref cg) = aligned_cage {
                for (dst, &c) in res_grid.data.iter_mut().zip(cg.data.iter()) {
                    if c != 0 {
                        *dst = 0;
                    }
                }
            }
            let edge_grid = effective_edge_grid(puzzle, &res_grid);
            let pvs = if options.auto_refine_unique {
                Some(Arc::new(active.iter().map(|pv| (*pv).clone()).collect()))
            } else {
                None
            };
            (Some(res_grid), Some(edge_grid), pvs)
        } else {
            (None, None, None)
        };

        // Validate configured limits and check whether any slot exceeds exhaustive precomputation.
        let mut use_constructive = false;
        let mut precomputed_slices: Vec<Vec<Vec<Vec<usize>>>> = Vec::new();
        if options.notchable_only {
            let max_notchable = options.max_notchable_combinations.max(1);
            let strict_exhaustive = options.search_mode == GeneratorSearchMode::Exhaustive
                && !options.start_from_solution;
            precomputed_slices.reserve(slot_count);
            for si in 0..slot_count {
                let (slice_choices, prod_est) = build_notchable_slice_choices(
                    max,
                    &slot_voxels[si],
                    &slot_fixed[si],
                    &slot_rems[si],
                    &options,
                )?;
                if prod_est > max_notchable {
                    if strict_exhaustive {
                        return Err(format!(
                            "Placement P{} has {prod_est} notchable combinations (limit {max_notchable}). Switch Search mode to 'Auto', 'Sampled', or 'Hill-climb', or increase 'Max notchable pieces'.",
                            si + 1
                        ));
                    }
                    use_constructive = true;
                }
                if prod_est > EXHAUSTIVE_NOTCHABLE_MAX_COMBOS {
                    use_constructive = true;
                }
                precomputed_slices.push(slice_choices);
            }
        } else {
            let max_non_notch = options.max_non_notchable_voxels.max(1);
            for si in 0..slot_count {
                let rem_len = slot_rems[si].len();
                if rem_len > max_non_notch {
                    return Err(format!(
                        "Placement P{} has {rem_len} removable overlap voxels (limit {max_non_notch} with Notchable off). Increase 'Max non-notchable voxels', turn on 'Notchable only', or shrink the overlap.",
                        si + 1
                    ));
                }
                if rem_len > EXHAUSTIVE_NON_NOTCHABLE_MAX_REM {
                    use_constructive = true;
                }
            }
        }

        // Pre-build reusable AnalysisResult shell (rotation slots swapped in place per leaf).
        let mut result_offsets = Vec::new();
        for (off, &cnt) in owner_count.iter().enumerate() {
            if cnt > 0 {
                result_offsets.push(off as u16);
            }
        }
        let mut pieces_shell = Vec::with_capacity(slot_count);
        let mut direct_placements = Vec::with_capacity(slot_count);
        for si in 0..slot_count {
            let pl = PiecePlacement {
                offset: 0,
                rotation: 0,
            };
            direct_placements.push(pl);
            pieces_shell.push(AnalyzedPiece {
                color: (si + 1) as u8,
                canonical_index: si + 1,
                group_count: 1,
                disasm_group: 0,
                weight: 1,
                block_count: 0,
                rotations: std::array::from_fn(|_| None),
                placements: vec![pl],
            });
        }
        let direct_analysis = AnalysisResult {
            result_max: max,
            result_offsets,
            edge_offsets: Vec::new(),
            empty_room: 0,
            cage_ro,
            result_colors: None,
            pieces: pieces_shell,
            sorted_indices: (0..slot_count).collect(),
            result_symmetry: [false; 24],
        };

        let max_empty_ov = if options.allow_empty {
            options.max_empty_voxels.max(seed_empty_ov)
        } else {
            0
        };

        // Respect explicit SearchMode overrides (`Sampled`, `Exhaustive`, `HillClimb`).
        // Starting from an existing solution always uses Hill-climb to evolve/clean from the seed.
        let want_hill_climb =
            options.start_from_solution || options.search_mode == GeneratorSearchMode::HillClimb;
        if options.start_from_solution {
            if !single_word {
                use_constructive = true;
            }
        } else {
            match options.search_mode {
                GeneratorSearchMode::Sampled => {
                    use_constructive = true;
                }
                GeneratorSearchMode::Exhaustive => {
                    if use_constructive {
                        return Err(
                            "One or more placement slots exceed exhaustive precomputation limits (>16 non-notchable overlap voxels or >65,536 notchable combinations). Switch Search mode to 'Auto', 'Sampled', or 'Hill-climb'."
                                .to_string(),
                        );
                    }
                }
                GeneratorSearchMode::Auto | GeneratorSearchMode::HillClimb => {
                    if want_hill_climb && !single_word {
                        use_constructive = true;
                    }
                }
            }
        }

        if use_constructive {
            let mut slot_membership = vec![0u32; total];
            for (si, vs) in slot_voxels.iter().enumerate() {
                let bit = 1u32 << si;
                for &off in vs {
                    slot_membership[off] |= bit;
                }
            }
            let fixed_comps: Vec<Vec<Vec<usize>>> = slot_fixed
                .iter()
                .map(|fvs| split_connected_components(max, fvs, total))
                .collect();
            let ov_required: Vec<bool> = ov_offsets
                .iter()
                .map(|&off| {
                    let seed_is_empty = seed_occ_mapped.as_ref().is_some_and(|occ| occ[off] == 0);
                    !options.allow_empty || (edge_grid.data[off] != 0 && !seed_is_empty)
                })
                .collect();

            let (notchable_slices, notchable_slice_of) = if options.notchable_only {
                let mut slice_of_all = Vec::with_capacity(slot_count);
                for slices in &precomputed_slices {
                    let mut map = vec![u16::MAX; total];
                    for (si_idx, opts) in slices.iter().enumerate() {
                        for opt in opts {
                            for &off in opt {
                                map[off] = si_idx as u16;
                            }
                        }
                    }
                    slice_of_all.push(map);
                }
                (Some(precomputed_slices), Some(slice_of_all))
            } else {
                (None, None)
            };

            let mut disasm = Disassembler::new();
            let mut direct_analysis = direct_analysis;
            let (init_elite, seed_elite) = if let Some(ref occ) = seed_occ_mapped {
                if options.no_overhang_only {
                    let mut tmp_occ = vec![0u32; total];
                    let mut tmp_stamp = 0u32;
                    for si in 0..slot_count {
                        let id = (si + 1) as u8;
                        let voxels: Vec<usize> = occ
                            .iter()
                            .enumerate()
                            .filter_map(|(off, &v)| (v == id).then_some(off))
                            .collect();
                        if !has_no_overhang_offsets(max, &voxels, &[], &mut tmp_occ, &mut tmp_stamp)
                        {
                            return Err(format!(
                                "Starting solution piece for placement P{} has overhangs. Turn off 'No overhang' if the starting solution has pieces with overhangs.",
                                si + 1
                            ));
                        }
                    }
                }
                let (lvl, moves, faces) = evaluate_seed_occ_baseline(
                    occ,
                    max,
                    slot_count,
                    options.disassemble_only,
                    &mut direct_analysis,
                    &direct_placements,
                    &mut disasm,
                );
                let se = ConstructiveElite {
                    occ: occ.clone(),
                    level: lvl,
                    moves,
                    faces,
                };
                (vec![se.clone()], Some(se))
            } else {
                (Vec::new(), None)
            };
            let seed_evaluated = seed_elite.is_none();

            let state = ConstructiveState {
                slot_membership,
                slot_voxels,
                fixed_comps,
                ov_required,
                notchable_slices,
                notchable_slice_of,
                rng: Rng::new(options.seed),
                attempts: 0,
                max_attempts: options.max_sample_attempts.max(1),
                hill_climb: want_hill_climb,
                elite: init_elite,
                seed_elite,
                seed_evaluated,
                stagnation: 0,
                consecutive_locked: 0,
                occ: vec![0u8; total],
                parent: vec![u32::MAX; total],
                bfs_queue: Vec::with_capacity(total.min(256)),
                in_cur: vec![0u32; total],
                in_tgt: vec![0u32; total],
                mark_stamp: 0,
                piece_voxels: vec![Vec::new(); slot_count],
                order: (0..slot_count).collect(),
                occ_buf: vec![0u32; total],
                conn_queue: Vec::with_capacity(total.min(256)),
                conn_stamp: 0,
            };

            return Ok(Self {
                options,
                max,
                slot_count,
                ov_offsets,
                ov_words: ov_words.max(1),
                single_word,
                required_mask,
                required_bit0,
                slot_fixed,
                slot_patterns: Vec::new(),
                slot_ov_mask0,
                root_slot: 0,
                root_range: (0, 0),
                base_prefix: Vec::new(),
                first_move_tasks: None,
                fm_task_idx: 0,
                fm_task_end: 0,
                fm_s_idx: 0,
                fm_s_end: None,
                fm_n_idx: 0,
                fm_n_end: None,
                used: vec![0u64; ov_words.max(1)],
                used0: 0,
                chosen: vec![0usize; slot_count],
                used_ov_count: 0,
                max_empty_ov,
                stack: Vec::new(),
                disasm,
                seen_fast: HashSet::with_hasher(GenFxBuildHasher),
                seen_keys: HashSet::with_hasher(GenFxBuildHasher),
                fast_rot: None,
                use_fast_dedup: false,
                canonical_tree_pruning: false,
                rot_to_root: Vec::new(),
                min_retain_rank: 0,
                direct_analysis,
                direct_placements,
                verify_result_grid,
                verify_edge_grid,
                verify_placements,
                cancel: None,
                cached_ro_count: 0,
                constructive: Some(state),
                hill_climb: None,
                stats: GeneratorStats {
                    is_sampled: true,
                    is_hill_climb: want_hill_climb,
                    ..Default::default()
                },
                solutions: Vec::new(),
                retained_keys: Vec::new(),
                finished: false,
            });
        }

        let mut slot_patterns: Vec<Vec<SlotPattern>> = Vec::with_capacity(slot_count);
        let mut rng = Rng::new(options.seed);
        for si in 0..slot_count {
            let mut pats = if options.notchable_only {
                build_notchable_slot_patterns(
                    max,
                    &slot_voxels[si],
                    &slot_fixed[si],
                    &precomputed_slices[si],
                    &ov_index,
                    ov_words,
                    &options,
                )
            } else {
                build_general_slot_patterns(
                    max,
                    &slot_voxels[si],
                    &slot_fixed[si],
                    &slot_rems[si],
                    &ov_index,
                    ov_words,
                    &options,
                )
            };

            if pats.is_empty() {
                return Err(format!(
                    "Placement P{} has no valid piece patterns with the selected constraints.",
                    si + 1
                ));
            }
            if options.randomized {
                rng.shuffle(&mut pats);
            }
            slot_patterns.push(pats);
        }

        if single_word {
            if let Some(err) = find_incompatible_slot_pairs_u64(
                &slot_patterns,
                &slot_ov_mask0,
                options.require_connected,
            ) {
                return Err(err);
            }
        }

        let root_slot = (0..slot_count)
            .min_by_key(|&si| slot_patterns[si].len())
            .unwrap_or(0);

        let fast_rot = if single_word && ov_count > 0 {
            try_build_fast_rot_table(
                &active,
                &slot_fixed,
                &ov_offsets,
                &ov_index,
                max,
                aligned_cage.as_ref(),
            )
        } else {
            None
        };
        let use_fast_dedup = !want_hill_climb
            && single_word
            && slot_count <= 8
            && fast_rot.as_ref().is_some_and(|rt| rt.complete_for_dedup);

        let all_cands: Vec<Vec<usize>> = (0..slot_count)
            .map(|si| (0..slot_patterns[si].len()).collect())
            .collect();

        let first_move_tasks = if !want_hill_climb
            && !has_cage
            && options.disassemble_only
            && !options.allow_empty
            && single_word
            && ov_count > 0
            && (2..=12).contains(&slot_count)
        {
            build_first_move_tasks(
                max,
                slot_count,
                &slot_fixed,
                &slot_ov_mask0,
                &ov_offsets,
                &ov_index,
                fast_rot.as_ref(),
            )
        } else {
            None
        };
        let fm_len = first_move_tasks.as_ref().map_or(0, Vec::len);

        // Enable zero-RAM exact canonical-min tree pruning whenever we run the full `step_budget_u64`
        // tree and every rotation in `fast_rot` preserves `required_bit0` and `slot_patterns`.
        let canonical_tree_pruning = first_move_tasks.is_none()
            && options.deduplicate
            && use_fast_dedup
            && fast_rot.as_ref().is_some_and(|rt| {
                let sets: Vec<HashSet<u64, GenFxBuildHasher>> = slot_patterns
                    .iter()
                    .map(|pats| {
                        let mut s = HashSet::with_hasher(GenFxBuildHasher);
                        for p in pats {
                            s.insert(p.bit0);
                        }
                        s
                    })
                    .collect();
                let ov_len = ov_offsets.len();
                for r in 0..rt.rots.len() {
                    let bp = &rt.bit_perm[r];
                    let sp = &rt.slot_perm[r];
                    if rotate_bits_u64(required_bit0, bp, ov_len) != required_bit0 {
                        return false;
                    }
                    for si in 0..slot_count {
                        let target_set = &sets[sp[si]];
                        for p in &slot_patterns[si] {
                            let rb = rotate_bits_u64(p.bit0, bp, ov_len);
                            if !target_set.contains(&rb) {
                                return false;
                            }
                        }
                    }
                }
                true
            });

        let root_slot = if canonical_tree_pruning {
            0
        } else {
            root_slot
        };
        let root_len = slot_patterns[root_slot].len();

        let rot_to_root: Vec<Vec<usize>> = if canonical_tree_pruning {
            let rt = fast_rot.as_ref().unwrap();
            (0..slot_count)
                .map(|si| {
                    (0..rt.rots.len())
                        .filter(|&r| rt.slot_perm[r][si] == root_slot)
                        .collect()
                })
                .collect()
        } else {
            Vec::new()
        };

        let cached_ro_count: usize = slot_patterns
            .iter()
            .flat_map(|pats| pats.iter())
            .filter(|p| p.ro.is_some())
            .count();

        let mut disasm = Disassembler::new();
        let mut direct_analysis = direct_analysis;
        let hill_climb = if want_hill_climb && single_word && ov_count > 0 {
            let (init_elite, seed_elite) = if let Some(ref occ) = seed_occ_mapped {
                let mut seed_chosen = Vec::with_capacity(slot_count);
                let mut used0 = 0u64;
                let mut used_cnt = 0usize;
                for si in 0..slot_count {
                    let id = (si + 1) as u8;
                    let mut target_bit0 = 0u64;
                    for (bi, &off) in ov_offsets.iter().enumerate() {
                        if occ[off] == id {
                            target_bit0 |= 1u64 << bi;
                        }
                    }
                    let Some(pi) = slot_patterns[si].iter().position(|p| p.bit0 == target_bit0)
                    else {
                        let hint = match (options.notchable_only, options.no_overhang_only) {
                            (true, true) => " Turn off 'Notchable only' or 'No overhang' if the starting solution has non-notchable cuts or overhangs.",
                            (true, false) => " Turn off 'Notchable only' if the starting solution has non-notchable cuts.",
                            (false, true) => " Turn off 'No overhang' if the starting solution has pieces with overhangs.",
                            (false, false) => "",
                        };
                        return Err(format!(
                            "Starting solution piece for placement P{} does not match the current generator constraints.{hint}",
                            si + 1
                        ));
                    };
                    used0 |= target_bit0;
                    used_cnt += slot_patterns[si][pi].bit_count;
                    seed_chosen.push(pi);
                }
                let (lvl, moves, faces) = evaluate_seed_occ_baseline(
                    occ,
                    max,
                    slot_count,
                    options.disassemble_only,
                    &mut direct_analysis,
                    &direct_placements,
                    &mut disasm,
                );
                let se = PatternElite {
                    chosen: seed_chosen,
                    used0,
                    used_ov_count: used_cnt,
                    level: lvl,
                    moves,
                    faces,
                };
                (vec![se.clone()], Some(se))
            } else {
                (Vec::with_capacity(32), None)
            };
            let seed_evaluated = seed_elite.is_none();
            Some(PatternHillClimbState {
                rng: Rng::new(options.seed),
                attempts: 0,
                max_attempts: options.max_sample_attempts.max(1),
                elite: init_elite,
                seed_elite,
                seed_evaluated,
                stagnation: 0,
                slot_order: (0..slot_count).collect(),
            })
        } else {
            None
        };
        let is_hc = hill_climb.is_some();
        // Canonical-min tree pruning is ONLY sound for exhaustive search where each canonical
        // assembly is visited once. In Hill-climb mode, mutations revisit states and land in
        // arbitrary rotations, so tree-pruning must be disabled (bounded `seen_fast` + retained
        // solution dedup handle deduplication without dropping 11/12 of mutations or leaking dupes).
        let canonical_tree_pruning = canonical_tree_pruning && !is_hc;

        let mut gen = Self {
            options,
            max,
            slot_count,
            ov_offsets,
            ov_words: ov_words.max(1),
            single_word,
            required_mask,
            required_bit0,
            slot_fixed,
            slot_patterns,
            slot_ov_mask0,
            root_slot,
            root_range: (0, root_len),
            base_prefix: Vec::new(),
            first_move_tasks: first_move_tasks.map(std::sync::Arc::new),
            fm_task_idx: 0,
            fm_task_end: fm_len,
            fm_s_idx: 0,
            fm_s_end: None,
            fm_n_idx: 0,
            fm_n_end: None,
            used: vec![0u64; ov_words.max(1)],
            used0: 0,
            chosen: vec![0usize; slot_count],
            used_ov_count: 0,
            max_empty_ov,
            stack: Vec::with_capacity(slot_count + 1),
            disasm,
            seen_fast: HashSet::with_hasher(GenFxBuildHasher),
            seen_keys: HashSet::with_hasher(GenFxBuildHasher),
            fast_rot,
            use_fast_dedup,
            canonical_tree_pruning,
            rot_to_root,
            min_retain_rank: 0,
            direct_analysis,
            direct_placements,
            verify_result_grid,
            verify_edge_grid,
            verify_placements,
            cancel: None,
            cached_ro_count,
            constructive: None,
            hill_climb,
            stats: GeneratorStats {
                is_sampled: is_hc,
                is_hill_climb: is_hc,
                ..Default::default()
            },
            solutions: Vec::new(),
            retained_keys: Vec::new(),
            finished: false,
        };

        if ov_count == 0 {
            let _ = gen.evaluate_leaf();
            gen.finished = true;
        } else if gen.hill_climb.is_some() {
            // Pattern hill-climbing drives its own sampling/mutation loop.
        } else if gen.first_move_tasks.is_some() {
            if fm_len == 0 {
                gen.stats.progress = 100_000;
                gen.finished = true;
            }
        } else {
            gen.stack.push(ExactCoverFrame {
                depth: 0,
                slot_idx: root_slot,
                next_idx: 0,
                end_idx: root_len,
                slot_cands: all_cands,
                assigned_slots_mask: 1u64 << root_slot,
                placed: None,
            });
        }

        Ok(gen)
    }

    /// Number of top-level work units (first-move tasks or root-slot patterns) for sharding.
    pub fn root_pattern_count(&self) -> usize {
        if let Some(ref tasks) = self.first_move_tasks {
            tasks.len()
        } else {
            self.slot_patterns[self.root_slot].len()
        }
    }

    /// Restrict this generator to explore only top-level units in `start..end`.
    pub fn with_root_range(mut self, start: usize, end: usize) -> Self {
        if let Some(ref tasks) = self.first_move_tasks {
            let len = tasks.len();
            let s = start.min(len);
            let e = end.min(len).max(s);
            self.fm_task_idx = s;
            self.fm_task_end = e;
            self.fm_s_idx = 0;
            self.fm_s_end = None;
            self.fm_n_idx = 0;
            self.fm_n_end = None;
            if s >= e {
                self.stats.progress = 100_000;
                self.finished = true;
            }
        } else {
            let len = self.slot_patterns[self.root_slot].len();
            let s = start.min(len);
            let e = end.min(len).max(s);
            self.root_range = (s, e);
            if let Some(root_frame) = self.stack.first_mut() {
                root_frame.next_idx = s;
                root_frame.end_idx = e;
            }
        }
        self
    }

    /// Return the number of `depth == 1` child candidates under `root_idx` (0 if root is pruned).
    pub fn root_child_count(&self, root_idx: usize) -> usize {
        if !self.single_word || self.first_move_tasks.is_some() || root_idx >= self.root_pattern_count() {
            return 0;
        }
        let mut probe = Self {
            options: self.options.clone(),
            max: self.max,
            slot_count: self.slot_count,
            ov_offsets: self.ov_offsets.clone(),
            ov_words: self.ov_words,
            single_word: self.single_word,
            required_mask: self.required_mask.clone(),
            required_bit0: self.required_bit0,
            slot_fixed: self.slot_fixed.clone(),
            slot_patterns: self.slot_patterns.clone(),
            slot_ov_mask0: self.slot_ov_mask0.clone(),
            root_slot: self.root_slot,
            root_range: (root_idx, root_idx + 1),
            base_prefix: Vec::new(),
            first_move_tasks: None,
            fm_task_idx: 0,
            fm_task_end: 0,
            fm_s_idx: 0,
            fm_s_end: None,
            fm_n_idx: 0,
            fm_n_end: None,
            used: vec![0u64; self.ov_words],
            used0: 0,
            chosen: vec![0usize; self.slot_count],
            used_ov_count: 0,
            max_empty_ov: self.max_empty_ov,
            stack: Vec::with_capacity(self.slot_count + 1),
            disasm: Disassembler::new(),
            seen_fast: HashSet::with_hasher(GenFxBuildHasher),
            seen_keys: HashSet::with_hasher(GenFxBuildHasher),
            fast_rot: self.fast_rot.clone(),
            use_fast_dedup: self.use_fast_dedup,
            canonical_tree_pruning: self.canonical_tree_pruning,
            rot_to_root: self.rot_to_root.clone(),
            min_retain_rank: 0,
            direct_analysis: self.direct_analysis.clone(),
            direct_placements: self.direct_placements.clone(),
            verify_result_grid: self.verify_result_grid.clone(),
            verify_edge_grid: self.verify_edge_grid.clone(),
            verify_placements: self.verify_placements.clone(),
            cancel: self.cancel.clone(),
            cached_ro_count: self.cached_ro_count,
            constructive: None,
            hill_climb: None,
            stats: GeneratorStats::default(),
            solutions: Vec::new(),
            retained_keys: Vec::new(),
            finished: false,
        };
        let all_cands: Vec<Vec<usize>> = (0..self.slot_count)
            .map(|si| (0..self.slot_patterns[si].len()).collect())
            .collect();
        probe.stack.push(ExactCoverFrame {
            depth: 0,
            slot_idx: self.root_slot,
            next_idx: root_idx,
            end_idx: root_idx + 1,
            slot_cands: all_cands,
            assigned_slots_mask: 1u64 << self.root_slot,
            placed: None,
        });
        let _ = probe.step_budget_u64(1);
        probe
            .stack
            .get(1)
            .map_or(0, |f1| f1.slot_cands[f1.slot_idx].len())
    }

    /// Restrict `self` to a single `(root_idx, child_idx)` branch at `depth == 1`.
    /// Returns `false` if the branch was pruned immediately (caller should skip running).
    pub fn restrict_to_root_child(&mut self, root_idx: usize, child_idx: usize) -> bool {
        if !self.single_word || self.first_move_tasks.is_some() {
            return false;
        }
        self.root_range = (root_idx, root_idx + 1);
        if let Some(root_frame) = self.stack.first_mut() {
            root_frame.next_idx = root_idx;
            root_frame.end_idx = root_idx + 1;
        } else {
            return false;
        }
        let _ = self.step_budget_u64(1);
        let Some(f1) = self.stack.get_mut(1) else {
            return false;
        };
        let s1 = f1.slot_idx;
        if child_idx >= f1.slot_cands[s1].len() {
            return false;
        }
        f1.next_idx = child_idx;
        f1.end_idx = child_idx + 1;
        true
    }

    pub fn is_constructive(&self) -> bool {
        self.constructive.is_some()
    }

    pub fn is_hill_climb(&self) -> bool {
        self.hill_climb.is_some()
            || self.constructive.as_ref().is_some_and(|c| c.hill_climb)
    }

    pub fn is_pattern_hill_climb(&self) -> bool {
        self.hill_climb.is_some()
    }

    pub fn uses_first_move_tasks(&self) -> bool {
        self.first_move_tasks.is_some()
    }

    pub fn uses_fast_dedup(&self) -> bool {
        self.use_fast_dedup
    }

    pub fn uses_exact_canonical_dedup(&self) -> bool {
        self.canonical_tree_pruning
            && !self.is_hill_climb()
            && !self.is_constructive()
            && !self.options.auto_refine_unique
            && !self.options.diverse_moves_only
    }

    /// Pre-initialize all solid first-move tasks once on `self` and return fine-grained
    /// `(task_idx, s_start, s_end)` work slices plus the total leaf count.
    /// Once prepared, `clone_fresh_worker()` shares `first_move_tasks` via `Arc` with zero cloning!
    pub fn prepare_first_move_slices(&mut self) -> (Vec<(usize, usize, usize)>, u64) {
        let Some(ref mut tasks_arc) = self.first_move_tasks else {
            return (Vec::new(), 0);
        };
        let tasks = std::sync::Arc::make_mut(tasks_arc);
        let mut slices = Vec::new();
        let mut total_leaves = 0u64;
        for (ti, t) in tasks.iter_mut().enumerate() {
            if !t.initialized {
                let s_combos = enumerate_exact_cover_u64(&self.slot_patterns, &t.s_slots, t.s_target);
                let ns_combos = if s_combos.is_empty() {
                    Vec::new()
                } else {
                    enumerate_exact_cover_u64(&self.slot_patterns, &t.ns_slots, t.ns_target)
                };
                t.s_combos = s_combos;
                t.ns_combos = ns_combos;
                t.initialized = true;
            }
            if t.s_combos.len() < t.ns_combos.len() {
                std::mem::swap(&mut t.s_slots, &mut t.ns_slots);
                std::mem::swap(&mut t.s_combos, &mut t.ns_combos);
                std::mem::swap(&mut t.s_target, &mut t.ns_target);
            }
            let s_len = t.s_combos.len();
            let n_len = t.ns_combos.len();
            if s_len == 0 || n_len == 0 {
                continue;
            }
            total_leaves = total_leaves.saturating_add((s_len as u64).saturating_mul(n_len as u64));
            let chunk_s = (8_192 / n_len.max(1)).clamp(1, s_len);
            let mut s0 = 0usize;
            while s0 < s_len {
                let s1 = (s0 + chunk_s).min(s_len);
                slices.push((ti, s0, s1));
                s0 = s1;
            }
        }
        (slices, total_leaves)
    }

    /// Reset this worker to execute a single pre-initialized first-move slice `(ti, s_start..s_end)`.
    pub fn reset_to_first_move_slice(&mut self, task_idx: usize, s_start: usize, s_end: usize) {
        self.fm_task_idx = task_idx;
        self.fm_task_end = task_idx + 1;
        self.fm_s_idx = s_start;
        self.fm_s_end = Some(s_end);
        self.fm_n_idx = 0;
        self.fm_n_end = None;
        self.stats = GeneratorStats::default();
        self.solutions.clear();
        self.retained_keys.clear();
        self.finished = s_start >= s_end;
    }

    /// Build weighted initial `FirstMoveWorkItem`s summing to `CHECKPOINT_TOTAL_WEIGHT`.
    pub fn initial_first_move_work_items(&mut self) -> (Vec<FirstMoveWorkItem>, u64) {
        let (slices, total_leaves) = self.prepare_first_move_slices();
        let Some(ref tasks) = self.first_move_tasks else {
            return (Vec::new(), 0);
        };
        let mut items = Vec::with_capacity(slices.len());
        let mut assigned_w = 0u64;
        for (idx, &(ti, s0, s1)) in slices.iter().enumerate() {
            let n_len = tasks[ti].ns_combos.len() as u64;
            let leaves = ((s1 - s0) as u64).saturating_mul(n_len);
            let w = if idx + 1 == slices.len() {
                CHECKPOINT_TOTAL_WEIGHT.saturating_sub(assigned_w)
            } else if total_leaves > 0 {
                ((leaves as u128 * CHECKPOINT_TOTAL_WEIGHT as u128) / total_leaves as u128) as u64
            } else {
                0
            };
            assigned_w = assigned_w.saturating_add(w);
            items.push(FirstMoveWorkItem {
                task_idx: ti,
                s_start: s0,
                s_end: s1,
                n_start: 0,
                n_end: 0,
                weight: w,
            });
        }
        (items, total_leaves)
    }

    /// Reset this worker to execute a single `FirstMoveWorkItem`.
    pub fn reset_to_first_move_item(&mut self, item: &FirstMoveWorkItem) -> bool {
        let Some(ref tasks) = self.first_move_tasks else {
            self.finished = true;
            return false;
        };
        if item.task_idx >= tasks.len() || item.s_start >= item.s_end {
            self.finished = true;
            return false;
        }
        self.fm_task_idx = item.task_idx;
        self.fm_task_end = item.task_idx + 1;
        self.fm_s_idx = item.s_start;
        self.fm_s_end = Some(item.s_end);
        self.fm_n_idx = item.n_start;
        self.fm_n_end = (item.n_end > 0).then_some(item.n_end);
        self.stats = GeneratorStats::default();
        self.solutions.clear();
        self.retained_keys.clear();
        self.finished = false;
        true
    }

    /// Dynamically split remaining work from an active `first_move_tasks` slice when sibling
    /// threads go idle near the end of a run.
    pub fn try_split_first_move_work(
        &mut self,
        cur_weight: u64,
    ) -> Option<(FirstMoveWorkItem, u64)> {
        if self.finished || self.fm_task_idx >= self.fm_task_end {
            return None;
        }
        let tasks = self.first_move_tasks.as_ref()?;
        let t = tasks.get(self.fm_task_idx)?;
        if !t.initialized || t.s_combos.is_empty() || t.ns_combos.is_empty() {
            return None;
        }
        let s_limit = self.fm_s_end.map_or(t.s_combos.len(), |e| e.min(t.s_combos.len()));
        if self.fm_s_idx >= s_limit {
            return None;
        }
        let s_rem = s_limit - self.fm_s_idx;
        if s_rem >= 2 {
            let mid = self.fm_s_idx + s_rem / 2;
            let stolen_w = if cur_weight > 1 {
                (cur_weight / 2).clamp(1, cur_weight - 1)
            } else {
                0
            };
            self.fm_s_end = Some(mid);
            return Some((
                FirstMoveWorkItem {
                    task_idx: self.fm_task_idx,
                    s_start: mid,
                    s_end: s_limit,
                    n_start: 0,
                    n_end: 0,
                    weight: stolen_w,
                },
                cur_weight - stolen_w,
            ));
        }
        // Single `s_idx` left: split its `ns_combos` range if large enough.
        let n_limit = self.fm_n_end.map_or(t.ns_combos.len(), |e| e.min(t.ns_combos.len()));
        if n_limit.saturating_sub(self.fm_n_idx) >= 256 {
            let n_mid = self.fm_n_idx + (n_limit - self.fm_n_idx) / 2;
            let stolen_w = if cur_weight > 1 {
                (cur_weight / 2).clamp(1, cur_weight - 1)
            } else {
                0
            };
            self.fm_n_end = Some(n_mid);
            return Some((
                FirstMoveWorkItem {
                    task_idx: self.fm_task_idx,
                    s_start: self.fm_s_idx,
                    s_end: s_limit,
                    n_start: n_mid,
                    n_end: n_limit,
                    weight: stolen_w,
                },
                cur_weight - stolen_w,
            ));
        }
        None
    }

    /// Export all unvisited work remaining in this `first_move_tasks` worker for pause/save.
    pub fn export_remaining_first_move_work(&self, cur_weight: u64) -> Vec<FirstMoveWorkItem> {
        if self.finished || self.fm_task_idx >= self.fm_task_end {
            return Vec::new();
        }
        let Some(ref tasks) = self.first_move_tasks else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for ti in self.fm_task_idx..self.fm_task_end.min(tasks.len()) {
            let t = &tasks[ti];
            let s_total = if t.initialized { t.s_combos.len() } else { 0 };
            if ti == self.fm_task_idx {
                let s_end = self.fm_s_end.unwrap_or(s_total);
                if self.fm_s_idx < s_end {
                    out.push(FirstMoveWorkItem {
                        task_idx: ti,
                        s_start: self.fm_s_idx,
                        s_end,
                        n_start: self.fm_n_idx,
                        n_end: self.fm_n_end.unwrap_or(0),
                        weight: 0,
                    });
                }
            } else if s_total > 0 {
                out.push(FirstMoveWorkItem {
                    task_idx: ti,
                    s_start: 0,
                    s_end: s_total,
                    n_start: 0,
                    n_end: 0,
                    weight: 0,
                });
            }
        }
        if !out.is_empty() {
            let n = out.len() as u64;
            let base = cur_weight / n;
            let rem = cur_weight % n;
            for (i, it) in out.iter_mut().enumerate() {
                it.weight = base + u64::from((i as u64) < rem);
            }
        }
        out
    }

    /// Build weighted initial `ExactCoverWorkItem`s summing to `CHECKPOINT_TOTAL_WEIGHT`.
    pub fn initial_exact_cover_work_items(&self) -> Vec<ExactCoverWorkItem> {
        if self.slot_patterns.is_empty() || self.first_move_tasks.is_some() {
            return Vec::new();
        }
        let root_count = self.root_pattern_count();
        if root_count == 0 {
            return Vec::new();
        }
        let mut items = Vec::new();
        if self.supports_depth1_sharding() && root_count <= 256 {
            let mut probe = self.clone_fresh_worker();
            for r in 0..root_count {
                probe.reset_to_root_range(r, r + 1);
                let _ = probe.step_budget_u64(1);
                if let Some(f1) = probe.stack.get(1) {
                    let s1 = f1.slot_idx as u8;
                    let cc = f1.slot_cands[f1.slot_idx].len();
                    for c in 0..cc {
                        items.push(ExactCoverWorkItem {
                            prefix: vec![(self.root_slot as u8, r)],
                            slot_idx: s1,
                            start_idx: c,
                            end_idx: c + 1,
                            weight: 0,
                        });
                    }
                }
            }
        } else {
            for r in 0..root_count {
                items.push(ExactCoverWorkItem {
                    prefix: Vec::new(),
                    slot_idx: self.root_slot as u8,
                    start_idx: r,
                    end_idx: r + 1,
                    weight: 0,
                });
            }
        }
        if !items.is_empty() {
            let n = items.len() as u64;
            let base = CHECKPOINT_TOTAL_WEIGHT / n;
            let rem = CHECKPOINT_TOTAL_WEIGHT % n;
            for (i, it) in items.iter_mut().enumerate() {
                it.weight = base + u64::from((i as u64) < rem);
            }
        }
        items
    }

    /// Reset this exact-cover worker (`u64` or `multi`) to execute a single `ExactCoverWorkItem`
    /// (from initial sharding, dynamic work-stealing, or a resumed `.puz` checkpoint).
    pub fn reset_to_exact_cover_item(&mut self, item: &ExactCoverWorkItem) -> bool {
        if self.slot_patterns.is_empty() || self.first_move_tasks.is_some() {
            self.finished = true;
            return false;
        }
        self.used.fill(0);
        self.used0 = 0;
        self.used_ov_count = 0;
        self.stack.clear();
        self.base_prefix.clear();
        self.stats = GeneratorStats::default();
        self.solutions.clear();
        self.retained_keys.clear();

        let slot_idx = item.slot_idx as usize;
        if slot_idx >= self.slot_count || item.start_idx >= item.end_idx {
            self.finished = true;
            return false;
        }

        let mut assigned_mask = 0u64;
        for &(s_u8, pat_idx) in &item.prefix {
            let s = s_u8 as usize;
            if s >= self.slot_count || pat_idx >= self.slot_patterns[s].len() {
                self.finished = true;
                return false;
            }
            if (assigned_mask & (1u64 << s)) != 0 {
                self.finished = true;
                return false;
            }
            let pat = &self.slot_patterns[s][pat_idx];
            if self.single_word {
                if (pat.bit0 & self.used0) != 0 {
                    self.finished = true;
                    return false;
                }
                self.used0 |= pat.bit0;
                self.used[0] = self.used0;
            } else {
                for w in 0..self.ov_words {
                    if (pat.bits[w] & self.used[w]) != 0 {
                        self.finished = true;
                        return false;
                    }
                }
                for w in 0..self.ov_words {
                    self.used[w] |= pat.bits[w];
                }
            }
            self.used_ov_count += pat.bit_count;
            self.chosen[s] = pat_idx;
            assigned_mask |= 1u64 << s;
        }
        if (assigned_mask & (1u64 << slot_idx)) != 0 {
            self.finished = true;
            return false;
        }

        // Reconstruct exact forward-checked candidate lists for every unassigned slot (always
        // identical to incremental parent filtering because compatibility is purely `bits & used == 0`).
        let mut slot_cands: Vec<Vec<usize>> = vec![Vec::new(); self.slot_count];
        for s2 in 0..self.slot_count {
            if (assigned_mask & (1u64 << s2)) != 0 {
                continue;
            }
            let pats = &self.slot_patterns[s2];
            let dst = &mut slot_cands[s2];
            if self.single_word {
                let u = self.used0;
                for (pi, p) in pats.iter().enumerate() {
                    if (p.bit0 & u) == 0 {
                        dst.push(pi);
                    }
                }
            } else {
                for (pi, p) in pats.iter().enumerate() {
                    let mut clash = false;
                    for w in 0..self.ov_words {
                        if (p.bits[w] & self.used[w]) != 0 {
                            clash = true;
                            break;
                        }
                    }
                    if !clash {
                        dst.push(pi);
                    }
                }
            }
        }

        let cand_len = slot_cands[slot_idx].len();
        let start = item.start_idx.min(cand_len);
        let end = item.end_idx.min(cand_len);
        if start >= end {
            self.finished = true;
            return false;
        }

        self.base_prefix = item.prefix.clone();
        self.root_range = if item.prefix.is_empty() {
            (start, end)
        } else {
            let r = item.prefix[0].1;
            (r, r + 1)
        };
        self.stack.push(ExactCoverFrame {
            depth: item.prefix.len(),
            slot_idx,
            next_idx: start,
            end_idx: end,
            slot_cands,
            assigned_slots_mask: assigned_mask | (1u64 << slot_idx),
            placed: None,
        });
        self.finished = false;
        true
    }

    /// Dynamically split off an unvisited subtree from the shallowest splittable DFS frame when
    /// sibling threads are idle near the end of an exhaustive run.
    pub fn try_split_exact_cover_work(
        &mut self,
        cur_weight: u64,
    ) -> Option<(ExactCoverWorkItem, u64)> {
        if self.finished || self.stack.is_empty() || self.first_move_tasks.is_some() {
            return None;
        }
        for d in 0..self.stack.len() {
            let (slot_idx, depth, next_idx, end_idx, has_placed) = {
                let f = &self.stack[d];
                let lim = f.end_idx.min(f.slot_cands[f.slot_idx].len());
                (f.slot_idx, f.depth, f.next_idx, lim, f.placed.is_some())
            };
            let rem = end_idx.saturating_sub(next_idx);
            let split_start = if rem >= 2 {
                next_idx + rem / 2
            } else if rem == 1 && has_placed && depth + 1 < self.slot_count {
                // Worker is busy deep inside `placed`; hand off the 1 remaining sibling subtree!
                next_idx
            } else {
                continue;
            };

            // Verify all frames strictly above `d` have an active `placed` pattern.
            let mut prefix = Vec::with_capacity(self.base_prefix.len() + d);
            prefix.extend_from_slice(&self.base_prefix);
            let mut ok = true;
            for sf in &self.stack[..d] {
                if let Some(p) = sf.placed {
                    prefix.push((sf.slot_idx as u8, p));
                } else {
                    ok = false;
                    break;
                }
            }
            if !ok {
                continue;
            }

            let stolen_w = if cur_weight > 1 {
                (cur_weight / 2).clamp(1, cur_weight - 1)
            } else {
                0
            };
            self.stack[d].end_idx = split_start;
            return Some((
                ExactCoverWorkItem {
                    prefix,
                    slot_idx: slot_idx as u8,
                    start_idx: split_start,
                    end_idx,
                    weight: stolen_w,
                },
                cur_weight - stolen_w,
            ));
        }
        None
    }

    /// Export all remaining unvisited subtrees on this exact-cover worker's DFS stack for
    /// lossless pause/save checkpointing.
    pub fn export_remaining_exact_cover_work(&self, cur_weight: u64) -> Vec<ExactCoverWorkItem> {
        if self.finished || self.stack.is_empty() || self.first_move_tasks.is_some() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for d in 0..self.stack.len() {
            let f = &self.stack[d];
            let lim = f.end_idx.min(f.slot_cands[f.slot_idx].len());
            if f.next_idx >= lim {
                continue;
            }
            let mut prefix = Vec::with_capacity(self.base_prefix.len() + d);
            prefix.extend_from_slice(&self.base_prefix);
            let mut ok = true;
            for sf in &self.stack[..d] {
                if let Some(p) = sf.placed {
                    prefix.push((sf.slot_idx as u8, p));
                } else {
                    ok = false;
                    break;
                }
            }
            if !ok {
                continue;
            }
            out.push(ExactCoverWorkItem {
                prefix,
                slot_idx: f.slot_idx as u8,
                start_idx: f.next_idx,
                end_idx: lim,
                weight: 0,
            });
        }
        if !out.is_empty() {
            let n = out.len() as u64;
            let base = cur_weight / n;
            let rem = cur_weight % n;
            for (i, it) in out.iter_mut().enumerate() {
                it.weight = base + u64::from((i as u64) < rem);
            }
        }
        out
    }

    /// Seed pattern hill-climb elites when resuming from a saved checkpoint.
    pub fn seed_hill_climb_elites(&mut self, elites: &[(usize, usize, usize, Vec<usize>)]) {
        let Some(ref mut hc) = self.hill_climb else {
            return;
        };
        hc.elite.clear();
        for &(level, moves, faces, ref chosen) in elites {
            if chosen.len() != self.slot_count {
                continue;
            }
            let mut used0 = 0u64;
            let mut used_cnt = 0usize;
            let mut ok = true;
            for (si, &pi) in chosen.iter().enumerate() {
                let Some(pat) = self.slot_patterns[si].get(pi) else {
                    ok = false;
                    break;
                };
                if (pat.bit0 & used0) != 0 {
                    ok = false;
                    break;
                }
                used0 |= pat.bit0;
                used_cnt += pat.bit_count;
            }
            if ok {
                hc.elite.push(PatternElite {
                    chosen: chosen.clone(),
                    used0,
                    used_ov_count: used_cnt,
                    level,
                    moves,
                    faces,
                });
            }
        }
    }

    /// Export pattern hill-climb elites `(level, moves, faces, chosen)` for checkpoint saving.
    pub fn export_hill_climb_elites(&self) -> Vec<(usize, usize, usize, Vec<usize>)> {
        let Some(ref hc) = self.hill_climb else {
            return Vec::new();
        };
        hc.elite
            .iter()
            .map(|e| (e.level, e.moves, e.faces, e.chosen.clone()))
            .collect()
    }

    pub fn supports_depth1_sharding(&self) -> bool {
        self.constructive.is_none()
            && self.single_word
            && self.first_move_tasks.is_none()
            && !self.slot_patterns.is_empty()
            && !self.slot_patterns[self.root_slot].is_empty()
    }

    pub fn constructive_max_attempts(&self) -> u64 {
        if let Some(ref c) = self.constructive {
            c.max_attempts
        } else if let Some(ref hc) = self.hill_climb {
            hc.max_attempts
        } else {
            0
        }
    }

    pub fn constructive_attempts(&self) -> u64 {
        if let Some(ref c) = self.constructive {
            c.attempts
        } else if let Some(ref hc) = self.hill_climb {
            hc.attempts
        } else {
            0
        }
    }

    /// Override PRNG seed and attempt budget for a parallel pattern hill-climb island.
    pub fn with_hill_climb_budget(mut self, seed: u64, max_attempts: u64) -> Self {
        if let Some(ref mut hc) = self.hill_climb {
            hc.rng = Rng::new(seed);
            hc.max_attempts = max_attempts.max(1);
            hc.attempts = 0;
            hc.elite.clear();
            if let Some(ref se) = hc.seed_elite {
                hc.elite.push(se.clone());
            }
            hc.stagnation = 0;
        }
        self.finished = false;
        self
    }

    /// Mark the starting solution seed as already evaluated (used on secondary parallel workers so
    /// only worker 0 evaluates and retains the baseline seed once).
    pub fn mark_seed_evaluated(&mut self) {
        if let Some(ref mut hc) = self.hill_climb {
            hc.seed_evaluated = true;
        }
        if let Some(ref mut c) = self.constructive {
            c.seed_evaluated = true;
        }
    }

    /// Attach a cooperative cancellation flag checked during inline critical-path refinement.
    pub fn with_cancel(mut self, cancel: Arc<AtomicBool>) -> Self {
        self.cancel = Some(cancel);
        self
    }

    /// Override PRNG seed and attempt budget for a parallel constructive worker.
    pub fn with_constructive_budget(mut self, seed: u64, max_attempts: u64) -> Self {
        if let Some(ref mut c) = self.constructive {
            c.rng = Rng::new(seed);
            c.max_attempts = max_attempts.max(1);
            c.attempts = 0;
        }
        self.finished = false;
        self
    }

    /// Extend a sampled or hill-climb worker's cumulative attempt budget (for dynamic chunking).
    pub fn extend_sample_budget(&mut self, new_max_attempts: u64) {
        if let Some(ref mut hc) = self.hill_climb {
            hc.max_attempts = new_max_attempts;
            self.finished = hc.attempts >= hc.max_attempts;
        } else if let Some(ref mut c) = self.constructive {
            c.max_attempts = new_max_attempts;
            self.finished = c.attempts >= c.max_attempts;
        }
    }

    /// Clone precomputed exhaustive search tables into a fresh worker instance (reuses precomputed
    /// `slot_patterns` and `fast_rot` without re-analyzing the puzzle).
    pub fn clone_fresh_worker(&self) -> Self {
        let root_len = self
            .slot_patterns
            .get(self.root_slot)
            .map_or(0, Vec::len);
        let mut worker = Self {
            options: self.options.clone(),
            max: self.max,
            slot_count: self.slot_count,
            ov_offsets: self.ov_offsets.clone(),
            ov_words: self.ov_words,
            single_word: self.single_word,
            required_mask: self.required_mask.clone(),
            required_bit0: self.required_bit0,
            slot_fixed: self.slot_fixed.clone(),
            slot_patterns: self.slot_patterns.clone(),
            slot_ov_mask0: self.slot_ov_mask0.clone(),
            root_slot: self.root_slot,
            root_range: (0, root_len),
            base_prefix: Vec::new(),
            first_move_tasks: self.first_move_tasks.clone(),
            fm_task_idx: 0,
            fm_task_end: self.first_move_tasks.as_ref().map_or(0, |t| t.len()),
            fm_s_idx: 0,
            fm_s_end: None,
            fm_n_idx: 0,
            fm_n_end: None,
            used: vec![0u64; self.ov_words],
            used0: 0,
            chosen: vec![0usize; self.slot_count],
            used_ov_count: 0,
            max_empty_ov: self.max_empty_ov,
            stack: Vec::with_capacity(self.slot_count + 1),
            disasm: Disassembler::new(),
            seen_fast: HashSet::with_hasher(GenFxBuildHasher),
            seen_keys: HashSet::with_hasher(GenFxBuildHasher),
            fast_rot: self.fast_rot.clone(),
            use_fast_dedup: self.use_fast_dedup,
            canonical_tree_pruning: self.canonical_tree_pruning,
            rot_to_root: self.rot_to_root.clone(),
            min_retain_rank: 0,
            direct_analysis: self.direct_analysis.clone(),
            direct_placements: self.direct_placements.clone(),
            verify_result_grid: self.verify_result_grid.clone(),
            verify_edge_grid: self.verify_edge_grid.clone(),
            verify_placements: self.verify_placements.clone(),
            cancel: self.cancel.clone(),
            cached_ro_count: self.cached_ro_count,
            constructive: None,
            hill_climb: self.hill_climb.as_ref().map(|hc| PatternHillClimbState {
                rng: Rng::new(self.options.seed),
                attempts: 0,
                max_attempts: hc.max_attempts,
                elite: hc.seed_elite.iter().cloned().collect(),
                seed_elite: hc.seed_elite.clone(),
                seed_evaluated: hc.seed_evaluated,
                stagnation: 0,
                slot_order: (0..self.slot_count).collect(),
            }),
            stats: GeneratorStats {
                is_sampled: self.hill_climb.is_some(),
                is_hill_climb: self.hill_climb.is_some(),
                ..Default::default()
            },
            solutions: Vec::new(),
            retained_keys: Vec::new(),
            finished: false,
        };
        if !self.slot_patterns.is_empty() && worker.hill_climb.is_none() {
            worker.reset_to_root_range(0, root_len);
        }
        worker
    }

    /// Reset this exhaustive worker to explore `start..end` at `depth == 0` while keeping
    /// precomputed `slot_patterns` and reusable `Disassembler` buffers intact.
    pub fn reset_to_root_range(&mut self, start: usize, end: usize) {
        if self.slot_patterns.is_empty() || self.first_move_tasks.is_some() {
            self.finished = true;
            return;
        }
        let len = self.slot_patterns[self.root_slot].len();
        let s = start.min(len);
        let e = end.min(len).max(s);
        self.root_range = (s, e);
        self.base_prefix.clear();
        self.used.fill(0);
        self.used0 = 0;
        self.used_ov_count = 0;
        self.stack.clear();
        self.stats = GeneratorStats::default();
        self.solutions.clear();
        self.retained_keys.clear();
        self.finished = s >= e;
        if !self.finished {
            let all_cands: Vec<Vec<usize>> = (0..self.slot_count)
                .map(|si| (0..self.slot_patterns[si].len()).collect())
                .collect();
            self.stack.push(ExactCoverFrame {
                depth: 0,
                slot_idx: self.root_slot,
                next_idx: s,
                end_idx: e,
                slot_cands: all_cands,
                assigned_slots_mask: 1u64 << self.root_slot,
                placed: None,
            });
        }
    }

    /// Reset this single-word exhaustive worker to explore a single `(root_idx, child_idx)` branch
    /// at `depth == 1`. Returns `false` if the branch is pruned immediately.
    pub fn reset_to_root_child(&mut self, root_idx: usize, child_idx: usize) -> bool {
        if !self.supports_depth1_sharding() {
            return false;
        }
        self.reset_to_root_range(root_idx, root_idx + 1);
        self.restrict_to_root_child(root_idx, child_idx)
    }

    /// Expand all unpruned `(root_idx, child_idx)` depth-1 branches using a single reusable probe
    /// worker (fast fine-grained work-stealing list for parallel execution).
    pub fn depth1_tasks(&self) -> Vec<(usize, usize)> {
        if !self.supports_depth1_sharding() {
            return Vec::new();
        }
        let root_count = self.root_pattern_count();
        let mut probe = self.clone_fresh_worker();
        let mut tasks = Vec::new();
        for r in 0..root_count {
            probe.reset_to_root_range(r, r + 1);
            let _ = probe.step_budget_u64(1);
            if let Some(f1) = probe.stack.get(1) {
                let cc = f1.slot_cands[f1.slot_idx].len();
                for c in 0..cc {
                    tasks.push((r, c));
                }
            }
        }
        tasks
    }

    /// Raise the packed `u64` fast-reject rank cutoff from a coordinator's global top-N worst
    /// solution so parallel workers skip building and sending weaker/messier candidates.
    pub fn raise_min_retain_rank(&mut self, rank: u64) {
        if rank > self.min_retain_rank {
            self.min_retain_rank = rank;
        }
    }

    /// Drain incremental stats and newly retained solutions since the previous drain (preserving
    /// `min_retain_rank` so workers continue fast-rejecting worse candidates).
    pub fn take_delta_update(&mut self) -> (GeneratorStats, Vec<PuzzleSolution>) {
        let is_sampled = self.constructive.is_some() || self.hill_climb.is_some();
        let is_hill_climb = self.is_hill_climb();
        let stats = std::mem::replace(
            &mut self.stats,
            GeneratorStats {
                is_sampled,
                is_hill_climb,
                ..Default::default()
            },
        );
        let sols = std::mem::take(&mut self.solutions);
        self.retained_keys.clear();
        (stats, sols)
    }

    /// Merge another shard generator's stats and solutions into `self` (for parallel runs).
    pub fn merge_from(&mut self, other: IncrementalGenerator) {
        self.stats.checked += other.stats.checked;
        self.stats.pruned += other.stats.pruned;
        self.stats.valid_connected += other.stats.valid_connected;
        self.stats.valid_disassemblable += other.stats.valid_disassemblable;
        self.stats.unique_disassemblable += other.stats.unique_disassemblable;
        self.stats.duplicates_skipped += other.stats.duplicates_skipped;
        self.stats.uniqueness_checked += other.stats.uniqueness_checked;
        self.stats.uniqueness_rejected += other.stats.uniqueness_rejected;
        self.stats.unique_verified += other.stats.unique_verified;
        self.stats.uniqueness_refined += other.stats.uniqueness_refined;
        if other.stats.best_level > self.stats.best_level
            || (other.stats.best_level == self.stats.best_level
                && other.stats.best_moves > self.stats.best_moves)
        {
            self.stats.best_level = other.stats.best_level;
            self.stats.best_split_pieces = other.stats.best_split_pieces;
            self.stats.best_moves = other.stats.best_moves;
        } else if other.stats.best_moves > self.stats.best_moves {
            self.stats.best_moves = other.stats.best_moves;
        }
        for i in 0..16 {
            self.stats.level_counts[i] += other.stats.level_counts[i];
        }
        for i in 0..33 {
            self.stats.hole_counts[i] += other.stats.hole_counts[i];
        }
        let cap = self.options.max_saved.max(1);
        for s in other.solutions {
            self.retain_solution(s, cap);
        }
    }

    /// Compute the 48-symmetry canonical piece-set key for a `PuzzleSolution` (always used for
    /// piece-set deduplication so rotated or mirror-twin puzzles are never duplicated).
    pub fn piece_set_dedup_key(&self, sol: &PuzzleSolution) -> Vec<u8> {
        canonical_piece_set_key(&sol.grid, self.slot_count)
    }

    /// Compute the canonical dedup key for a `PuzzleSolution` (piece-set key; kept for callers
    /// that only need piece-set identity).
    pub fn solution_dedup_key(&self, sol: &PuzzleSolution) -> Vec<u8> {
        self.piece_set_dedup_key(sol)
    }

    /// Insert `sol` into `self.solutions`, ALWAYS enforcing 48-symmetry piece-set deduplication
    /// (when `deduplicate` is enabled) and additionally enforcing `canonical_move_signature`
    /// uniqueness when `diverse_moves_only` is enabled, before adding to the retained top-`cap` list.
    fn retain_solution(&mut self, sol: PuzzleSolution, cap: usize) {
        let final_dl = disassembly_level(&sol);
        let final_level = final_dl.first_separation;
        let sort_by = self.options.sort_by;
        let final_rank = solution_rank_u64_by(&sol, sort_by);
        if final_level > self.stats.best_level
            || (final_level == self.stats.best_level && final_dl.total_moves > self.stats.best_moves)
        {
            self.stats.best_level = final_level;
            self.stats.best_split_pieces = final_dl.first_split_pieces;
            self.stats.best_moves = final_dl.total_moves;
        } else if final_dl.total_moves > self.stats.best_moves {
            self.stats.best_moves = final_dl.total_moves;
        }

        let piece_key = if self.options.deduplicate {
            let pk = self.piece_set_dedup_key(&sol);
            if let Some(dup_idx) = self.retained_keys.iter().position(|(epk, _)| epk == &pk) {
                if solution_quality_key_by(&sol, sort_by)
                    > solution_quality_key_by(&self.solutions[dup_idx], sort_by)
                {
                    self.solutions.remove(dup_idx);
                    self.retained_keys.remove(dup_idx);
                } else {
                    self.stats.duplicates_skipped += 1;
                    return;
                }
            }
            pk
        } else {
            Vec::new()
        };

        let move_key = if self.options.diverse_moves_only && !sol.shifts.is_empty() {
            let mk = canonical_move_signature(&sol.shifts);
            if !mk.is_empty() {
                if let Some(dup_idx) = self.retained_keys.iter().position(|(_, emk)| emk == &mk) {
                    if solution_quality_key_by(&sol, sort_by)
                        > solution_quality_key_by(&self.solutions[dup_idx], sort_by)
                    {
                        self.solutions.remove(dup_idx);
                        self.retained_keys.remove(dup_idx);
                    } else {
                        self.stats.duplicates_skipped += 1;
                        return;
                    }
                }
            }
            mk
        } else {
            Vec::new()
        };

        let insert_at = self.solutions.partition_point(|existing| {
            let erank = solution_rank_u64_by(existing, sort_by);
            erank > final_rank || (erank == final_rank && existing.grid.data < sol.grid.data)
        });
        self.solutions.insert(insert_at, sol);
        self.retained_keys.insert(insert_at, (piece_key, move_key));
        if self.solutions.len() > cap {
            self.solutions.truncate(cap);
            self.retained_keys.truncate(cap);
        }
        if self.solutions.len() >= cap {
            if let Some(last) = self.solutions.last() {
                self.min_retain_rank = solution_rank_u64_by(last, sort_by);
            }
        }
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// Execute up to `max_steps` exact-cover (or constructive) search iterations.
    pub fn step_budget(&mut self, max_steps: usize) -> StepStatus {
        if self.finished {
            return StepStatus::Finished;
        }
        if self.constructive.is_some() {
            self.step_budget_constructive(max_steps)
        } else if self.hill_climb.is_some() {
            self.step_budget_hill_climb(max_steps)
        } else if self.first_move_tasks.is_some() {
            self.step_budget_first_move(max_steps)
        } else if self.single_word {
            self.step_budget_u64(max_steps)
        } else {
            self.step_budget_multi(max_steps)
        }
    }

    fn step_budget_hill_climb(&mut self, max_steps: usize) -> StepStatus {
        let batch = max_steps.max(1);
        let ov_count = self.ov_offsets.len();
        let req_mask = self.required_bit0;
        let max_empty = self.max_empty_ov;
        let slot_count = self.slot_count;

        for _ in 0..batch {
            if self
                .cancel
                .as_deref()
                .is_some_and(|c| c.load(Ordering::Relaxed))
            {
                return StepStatus::Running;
            }
            let mut hc = self.hill_climb.take().unwrap();
            if hc.attempts >= hc.max_attempts {
                self.hill_climb = Some(hc);
                self.stats.progress = 100_000;
                self.finished = true;
                return StepStatus::Finished;
            }
            hc.attempts += 1;

            let mut parent_metric = 0usize;
            let mut built = false;

            if !hc.seed_evaluated {
                hc.seed_evaluated = true;
                if let Some(ref se) = hc.seed_elite {
                    self.chosen.copy_from_slice(&se.chosen);
                    self.used0 = se.used0;
                    self.used[0] = se.used0;
                    self.used_ov_count = se.used_ov_count;
                    parent_metric = primary_sort_metric(self.options.sort_by, se.level, se.moves);
                    built = true;
                }
            }

            let has_seed = hc.seed_elite.is_some();
            if !built {
                let true_stagnation = if has_seed {
                    hc.stagnation >= 1_500
                } else {
                    hc.stagnation >= 3_000
                };
                if true_stagnation {
                    if let Some(ref se) = hc.seed_elite {
                        // Keep the seed + top 3 discovered elites instead of wiping back to random.
                        let sort_by = self.options.sort_by;
                        hc.elite.sort_by_key(|e| {
                            std::cmp::Reverse(elite_score_key(sort_by, e.level, e.moves, e.faces))
                        });
                        hc.elite.truncate(3);
                        if !hc.elite.iter().any(|e| e.chosen == se.chosen) {
                            hc.elite.push(se.clone());
                        }
                    } else {
                        hc.elite.clear();
                    }
                    hc.stagnation = 0;
                }
                let do_restart =
                    hc.elite.is_empty() || (!has_seed && hc.rng.next_u64() % 25 == 0);

                if do_restart {
                // Sample a random valid non-overlapping pattern combination across all slots.
                'restart: for _ in 0..16 {
                    hc.rng.shuffle(&mut hc.slot_order);
                    let mut used0 = 0u64;
                    let mut used_cnt = 0usize;
                    let mut ok = true;
                    for (step_i, &si) in hc.slot_order.iter().enumerate() {
                        let pats = &self.slot_patterns[si];
                        let is_last = step_i + 1 == slot_count;
                        let mut picked: Option<usize> = None;
                        let mut seen = 0u64;
                        for (pi, pat) in pats.iter().enumerate() {
                            if (pat.bit0 & used0) != 0 {
                                continue;
                            }
                            if is_last {
                                let nu = used0 | pat.bit0;
                                if (nu & req_mask) != req_mask {
                                    continue;
                                }
                                if ov_count.saturating_sub(used_cnt + pat.bit_count) > max_empty {
                                    continue;
                                }
                            }
                            seen += 1;
                            if seen == 1 || hc.rng.next_u64() % seen == 0 {
                                picked = Some(pi);
                            }
                        }
                        if let Some(pi) = picked {
                            self.chosen[si] = pi;
                            used0 |= pats[pi].bit0;
                            used_cnt += pats[pi].bit_count;
                        } else {
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        self.used0 = used0;
                        self.used[0] = used0;
                        self.used_ov_count = used_cnt;
                        built = true;
                        break 'restart;
                    }
                }
            } else {
                // Tournament selection (pick best of 3 random elites) so higher levels get mutated more.
                let elen = hc.elite.len();
                let mut best_ei = (hc.rng.next_u64() as usize) % elen;
                for _ in 0..2 {
                    let cand_ei = (hc.rng.next_u64() as usize) % elen;
                    let cand_key = elite_score_key(
                        self.options.sort_by,
                        hc.elite[cand_ei].level,
                        hc.elite[cand_ei].moves,
                        hc.elite[cand_ei].faces,
                    );
                    let best_key = elite_score_key(
                        self.options.sort_by,
                        hc.elite[best_ei].level,
                        hc.elite[best_ei].moves,
                        hc.elite[best_ei].faces,
                    );
                    if cand_key > best_key {
                        best_ei = cand_ei;
                    }
                }
                let parent_used0 = hc.elite[best_ei].used0;
                let parent_used_cnt = hc.elite[best_ei].used_ov_count;
                parent_metric = primary_sort_metric(
                    self.options.sort_by,
                    hc.elite[best_ei].level,
                    hc.elite[best_ei].moves,
                );
                self.chosen.copy_from_slice(&hc.elite[best_ei].chosen);

                // Mutation mix:
                // - 35% exact Hamming-distance-1 single-slot voxel tweak
                // - 25% Hamming-distance 1..=2 single-slot tweak
                // - 25% Hamming-distance 1..=2 two-slot crossing transfer
                // - 15% global 1- or 2-slot jump (escapes local optima)
                let roll = hc.rng.next_u64() % 100;
                let two_slot = slot_count >= 2 && ((60..85).contains(&roll) || roll >= 92);
                let max_hamming: u32 = if roll < 35 {
                    1
                } else if roll < 85 {
                    2
                } else {
                    64
                };

                if !two_slot {
                    // 1-slot mutation: prefer small Hamming-distance notch tweaks, and ~35% of the
                    // time prefer cleaner patterns (fewer exposed faces/notches) to actively polish!
                    let s = (hc.rng.next_u64() as usize) % slot_count;
                    let old_pi = self.chosen[s];
                    let old_pat = &self.slot_patterns[s][old_pi];
                    let old_bit0 = old_pat.bit0;
                    let old_faces = old_pat.face_count;
                    let prefer_cleaner = hc.rng.next_u64() % 100 < if has_seed { 40 } else { 20 };
                    let other_used = parent_used0 ^ old_bit0;
                    let other_cnt = parent_used_cnt.saturating_sub(old_pat.bit_count);
                    let pats = &self.slot_patterns[s];
                    let mut picked_clean: Option<usize> = None;
                    let mut seen_clean = 0u64;
                    let mut picked_local: Option<usize> = None;
                    let mut seen_local = 0u64;
                    let mut picked_any: Option<usize> = None;
                    let mut seen_any = 0u64;
                    for (pi, pat) in pats.iter().enumerate() {
                        if pi == old_pi || (pat.bit0 & other_used) != 0 {
                            continue;
                        }
                        let nu = other_used | pat.bit0;
                        if (nu & req_mask) != req_mask {
                            continue;
                        }
                        if ov_count.saturating_sub(other_cnt + pat.bit_count) > max_empty {
                            continue;
                        }
                        if prefer_cleaner && pat.face_count < old_faces {
                            seen_clean += 1;
                            if seen_clean == 1 || hc.rng.next_u64() % seen_clean == 0 {
                                picked_clean = Some(pi);
                            }
                        }
                        if (pat.bit0 ^ old_bit0).count_ones() <= max_hamming {
                            seen_local += 1;
                            if seen_local == 1 || hc.rng.next_u64() % seen_local == 0 {
                                picked_local = Some(pi);
                            }
                        }
                        seen_any += 1;
                        if seen_any == 1 || hc.rng.next_u64() % seen_any == 0 {
                            picked_any = Some(pi);
                        }
                    }
                    if let Some(pi) = picked_clean.or(picked_local).or(picked_any) {
                        let pat = &pats[pi];
                        self.chosen[s] = pi;
                        self.used0 = other_used | pat.bit0;
                        self.used[0] = self.used0;
                        self.used_ov_count = other_cnt + pat.bit_count;
                        built = true;
                    }
                } else {
                    // 2-slot mutation: simultaneously tweak/transfer notches across 2 slots.
                    let s1 = (hc.rng.next_u64() as usize) % slot_count;
                    let mut s2 = (hc.rng.next_u64() as usize) % (slot_count - 1);
                    if s2 >= s1 {
                        s2 += 1;
                    }
                    let old1 = self.chosen[s1];
                    let old2 = self.chosen[s2];
                    let p1_old = &self.slot_patterns[s1][old1];
                    let p2_old = &self.slot_patterns[s2][old2];
                    let old1_b = p1_old.bit0;
                    let old2_b = p2_old.bit0;
                    let other_used = parent_used0 ^ old1_b ^ old2_b;
                    let other_cnt = parent_used_cnt
                        .saturating_sub(p1_old.bit_count)
                        .saturating_sub(p2_old.bit_count);

                    let pats1 = &self.slot_patterns[s1];
                    let mut pick1_local: Option<usize> = None;
                    let mut seen1_local = 0u64;
                    let mut pick1_any: Option<usize> = None;
                    let mut seen1_any = 0u64;
                    for (pi, pat) in pats1.iter().enumerate() {
                        if (pat.bit0 & other_used) != 0 {
                            continue;
                        }
                        if (pat.bit0 ^ old1_b).count_ones() <= max_hamming {
                            seen1_local += 1;
                            if seen1_local == 1 || hc.rng.next_u64() % seen1_local == 0 {
                                pick1_local = Some(pi);
                            }
                        }
                        seen1_any += 1;
                        if seen1_any == 1 || hc.rng.next_u64() % seen1_any == 0 {
                            pick1_any = Some(pi);
                        }
                    }
                    if let Some(pi1) = pick1_local.or(pick1_any) {
                        let u1 = other_used | pats1[pi1].bit0;
                        let c1 = other_cnt + pats1[pi1].bit_count;
                        let pats2 = &self.slot_patterns[s2];
                        let mut pick2_local: Option<usize> = None;
                        let mut seen2_local = 0u64;
                        let mut pick2_any: Option<usize> = None;
                        let mut seen2_any = 0u64;
                        for (pi, pat) in pats2.iter().enumerate() {
                            if (pi1 == old1 && pi == old2) || (pat.bit0 & u1) != 0 {
                                continue;
                            }
                            let nu = u1 | pat.bit0;
                            if (nu & req_mask) != req_mask {
                                continue;
                            }
                            if ov_count.saturating_sub(c1 + pat.bit_count) > max_empty {
                                continue;
                            }
                            if (pat.bit0 ^ old2_b).count_ones() <= max_hamming {
                                seen2_local += 1;
                                if seen2_local == 1 || hc.rng.next_u64() % seen2_local == 0 {
                                    pick2_local = Some(pi);
                                }
                            }
                            seen2_any += 1;
                            if seen2_any == 1 || hc.rng.next_u64() % seen2_any == 0 {
                                pick2_any = Some(pi);
                            }
                        }
                        if let Some(pi2) = pick2_local.or(pick2_any) {
                            self.chosen[s1] = pi1;
                            self.chosen[s2] = pi2;
                            self.used0 = u1 | pats2[pi2].bit0;
                            self.used[0] = self.used0;
                            self.used_ov_count = c1 + pats2[pi2].bit_count;
                            built = true;
                        }
                    }
                }
            }
            }

            if built {
                let score = self.evaluate_leaf();
                if let Some((lvl, moves, faces)) = score {
                    let sort_by = self.options.sort_by;
                    let new_key = elite_score_key(sort_by, lvl, moves, faces);
                    let best_before = hc
                        .elite
                        .iter()
                        .map(|e| elite_score_key(sort_by, e.level, e.moves, e.faces))
                        .max()
                        .unwrap_or((0, 0, std::cmp::Reverse(usize::MAX)));
                    if new_key > best_before {
                        hc.stagnation = 0;
                    } else {
                        hc.stagnation = hc.stagnation.saturating_add(1);
                    }
                    let already = hc.elite.iter().any(|e| e.chosen == self.chosen);
                    if !already {
                        const ELITE_CAP: usize = 24;
                        let new_e = PatternElite {
                            chosen: self.chosen.clone(),
                            used0: self.used0,
                            used_ov_count: self.used_ov_count,
                            level: lvl,
                            moves,
                            faces,
                        };
                        if hc.elite.len() < ELITE_CAP {
                            hc.elite.push(new_e);
                        } else if let Some((wi, worst)) = hc
                            .elite
                            .iter()
                            .enumerate()
                            .min_by_key(|(_, e)| elite_score_key(sort_by, e.level, e.moves, e.faces))
                        {
                            let worst_key =
                                elite_score_key(sort_by, worst.level, worst.moves, worst.faces);
                            if new_key >= worst_key {
                                hc.elite[wi] = new_e;
                            } else if primary_sort_metric(sort_by, lvl, moves) + 1 >= parent_metric
                                && hc.rng.next_u64() % 10 == 0
                            {
                                // Occasional sideways/mild downhill move to escape local plateaus.
                                hc.elite[wi] = new_e;
                            }
                        }
                    }
                } else {
                    hc.stagnation = hc.stagnation.saturating_add(1);
                }
            } else {
                self.stats.pruned += 1;
            }

            let finished_now = hc.attempts >= hc.max_attempts;
            let prog = (hc.attempts as f64 / hc.max_attempts.max(1) as f64) * 100_000.0;
            self.hill_climb = Some(hc);
            if finished_now {
                self.stats.progress = 100_000;
                self.finished = true;
                return StepStatus::Finished;
            }
            self.stats.progress = prog.clamp(0.0, 99_999.0) as i32;
        }
        StepStatus::Running
    }

    fn step_budget_constructive(&mut self, max_steps: usize) -> StepStatus {
        let batch = max_steps.min(64).max(1);
        for _ in 0..batch {
            if self
                .cancel
                .as_deref()
                .is_some_and(|c| c.load(Ordering::Relaxed))
            {
                return StepStatus::Running;
            }
            let (done, use_guided_fill, built, parent_metric) = {
                let state = self.constructive.as_mut().unwrap();
                if state.attempts >= state.max_attempts {
                    (true, false, false, 0)
                } else {
                    state.attempts += 1;
                    if !state.seed_evaluated {
                        state.seed_evaluated = true;
                        if let Some(ref se) = state.seed_elite {
                            state.occ.copy_from_slice(&se.occ);
                            for si in 0..self.slot_count {
                                state.piece_voxels[si].clear();
                                state.piece_voxels[si].extend_from_slice(&self.slot_fixed[si]);
                            }
                            for &off in &self.ov_offsets {
                                let c = state.occ[off];
                                if c >= 1 && (c as usize) <= self.slot_count {
                                    state.piece_voxels[(c - 1) as usize].push(off);
                                }
                            }
                            (
                                false,
                                false,
                                true,
                                primary_sort_metric(self.options.sort_by, se.level, se.moves),
                            )
                        } else {
                            (false, false, false, 0)
                        }
                    } else {
                        let has_seed = state.seed_elite.is_some();
                        if has_seed && state.stagnation >= 256 {
                            if let Some(ref se) = state.seed_elite {
                                let sort_by = self.options.sort_by;
                                state.elite.sort_by_key(|e| {
                                    std::cmp::Reverse(elite_score_key(
                                        sort_by, e.level, e.moves, e.faces,
                                    ))
                                });
                                state.elite.truncate(4);
                                if !state.elite.iter().any(|e| e.occ == se.occ) {
                                    state.elite.push(se.clone());
                                }
                            }
                            state.stagnation = 0;
                        }
                        let use_mut = state.hill_climb
                            && !state.elite.is_empty()
                            && (has_seed
                                || (state.stagnation < 128 && state.rng.next_u64() % 10 != 0));
                        if use_mut {
                            let (ok, plvl) = try_mutate_constructive(
                                state,
                                self.max,
                                self.slot_count,
                                &self.slot_fixed,
                                &self.ov_offsets,
                                self.max_empty_ov,
                                &self.options,
                            );
                            (false, false, ok, plvl)
                        } else {
                            if state.stagnation >= 128 {
                                state.stagnation = 0;
                            }
                            if !self.options.notchable_only
                                && self.options.disassemble_only
                                && state.consecutive_locked >= 32
                            {
                                (false, true, false, 0)
                            } else {
                                let ok = if self.options.notchable_only {
                                    try_construct_notchable(
                                        state,
                                        self.max,
                                        self.slot_count,
                                        &self.slot_fixed,
                                        &self.ov_offsets,
                                        self.max_empty_ov,
                                        &self.options,
                                    )
                                } else {
                                    try_construct_general(
                                        state,
                                        self.max,
                                        self.slot_count,
                                        &self.slot_fixed,
                                        &self.ov_offsets,
                                        self.max_empty_ov,
                                        &self.options,
                                    )
                                };
                                (false, false, ok, 0)
                            }
                        }
                    }
                }
            };
            if done {
                self.stats.progress = 100_000;
                self.finished = true;
                return StepStatus::Finished;
            }
            let built = if use_guided_fill {
                self.try_construct_disassembly_preserving_fill()
            } else {
                built
            };
            if built {
                let score = self.evaluate_constructed();
                if let Some(ref mut state) = self.constructive {
                    if score.is_some() {
                        state.consecutive_locked = 0;
                    } else {
                        state.consecutive_locked = state.consecutive_locked.saturating_add(1);
                    }
                    if state.hill_climb {
                        if let Some((lvl, moves, faces)) = score {
                            let sort_by = self.options.sort_by;
                            let new_key = elite_score_key(sort_by, lvl, moves, faces);
                            let best_before = state
                                .elite
                                .iter()
                                .map(|e| elite_score_key(sort_by, e.level, e.moves, e.faces))
                                .max()
                                .unwrap_or((0, 0, std::cmp::Reverse(usize::MAX)));
                            if new_key > best_before {
                                state.stagnation = 0;
                            } else {
                                state.stagnation = state.stagnation.saturating_add(1);
                            }
                            const ELITE_CAP: usize = 16;
                            let already = state.elite.iter().any(|e| e.occ == state.occ);
                            if !already {
                                let new_e = ConstructiveElite {
                                    occ: state.occ.clone(),
                                    level: lvl,
                                    moves,
                                    faces,
                                };
                                if state.elite.len() < ELITE_CAP {
                                    state.elite.push(new_e);
                                } else if let Some((wi, worst)) = state
                                    .elite
                                    .iter()
                                    .enumerate()
                                    .min_by_key(|(_, e)| {
                                        elite_score_key(sort_by, e.level, e.moves, e.faces)
                                    })
                                {
                                    let worst_key = elite_score_key(
                                        sort_by,
                                        worst.level,
                                        worst.moves,
                                        worst.faces,
                                    );
                                    if new_key >= worst_key
                                        || (primary_sort_metric(sort_by, lvl, moves) + 1
                                            >= parent_metric
                                            && state.rng.next_u64() % 10 == 0)
                                    {
                                        state.elite[wi] = new_e;
                                    }
                                }
                            }
                        } else {
                            state.stagnation = state.stagnation.saturating_add(1);
                        }
                    }
                }
            } else {
                self.stats.pruned += 1;
            }
        }
        if let Some(ref state) = self.constructive {
            let prog = (state.attempts as f64 / state.max_attempts.max(1) as f64) * 100_000.0;
            self.stats.progress = prog.clamp(0.0, 99_999.0) as i32;
            if state.attempts >= state.max_attempts {
                self.stats.progress = 100_000;
                self.finished = true;
                return StepStatus::Finished;
            }
        }
        StepStatus::Running
    }

    /// Check whether the currently constructed `state.piece_voxels` can be disassembled.
    fn is_current_constructed_disassemblable(&mut self) -> bool {
        let piece_voxels = &self.constructive.as_ref().unwrap().piece_voxels;
        for si in 0..self.slot_count {
            let mut g = VoxelGrid::new(self.max);
            for &off in &piece_voxels[si] {
                g.data[off] = 1;
            }
            let ro = RotationOffsets::new(&g, self.max, 0, 0);
            self.direct_analysis.pieces[si].block_count = ro.offsets.len();
            self.direct_analysis.pieces[si].rotations[0] = Some(ro);
        }
        let mut dummy_stats = PuzzleStats::default();
        let ok = self
            .disasm
            .disassemble_cancellable(
                &self.direct_analysis,
                &self.direct_placements,
                self.slot_count,
                &mut dummy_stats,
                self.cancel.as_deref(),
            )
            .is_some();
        for si in 0..self.slot_count {
            self.direct_analysis.pieces[si].rotations[0] = None;
        }
        ok
    }

    /// Adaptive seeder for tight non-notchable constructive puzzles: constructs a thin connected
    /// skeleton (only spanning trees + required outer voxels), checks that the skeleton can be
    /// disassembled, and then greedily fills optional overlap voxels down to `max_empty_ov` while
    /// preserving disassemblability at every step.
    fn try_construct_disassembly_preserving_fill(&mut self) -> bool {
        let unassigned = {
            let state = self.constructive.as_mut().unwrap();
            let Some(u) = try_construct_general_skeleton(
                state,
                self.max,
                self.slot_count,
                &self.slot_fixed,
                &self.ov_offsets,
                &self.options,
            ) else {
                return false;
            };
            if self.options.no_overhang_only {
                for si in 0..self.slot_count {
                    if !has_no_overhang_offsets(
                        self.max,
                        &[],
                        &state.piece_voxels[si],
                        &mut state.occ_buf,
                        &mut state.conn_stamp,
                    ) {
                        return false;
                    }
                }
            }
            u
        };
        if unassigned.len() <= self.max_empty_ov {
            return true;
        }
        if !self.is_current_constructed_disassemblable() {
            return false;
        }

        let mut pool = unassigned;
        let max_empty = self.max_empty_ov;
        let mut progress = true;
        while pool.len() > max_empty && progress {
            if self
                .cancel
                .as_deref()
                .is_some_and(|c| c.load(Ordering::Relaxed))
            {
                return false;
            }
            progress = false;
            {
                let state = self.constructive.as_mut().unwrap();
                state.rng.shuffle(&mut pool);
            }
            let mut idx = 0usize;
            while idx < pool.len() && pool.len() > max_empty {
                if self
                    .cancel
                    .as_deref()
                    .is_some_and(|c| c.load(Ordering::Relaxed))
                {
                    return false;
                }
                let off = pool[idx];
                let candidates: Vec<usize> = {
                    let state = self.constructive.as_mut().unwrap();
                    let mask = state.slot_membership[off];
                    let mut cands = Vec::new();
                    for si in 0..self.slot_count {
                        if (mask & (1u32 << si)) == 0 {
                            continue;
                        }
                        let id = (si + 1) as u8;
                        if !self.options.require_connected
                            || has_adjacent_with_owner(self.max, off, &state.occ, id)
                        {
                            cands.push(si);
                        }
                    }
                    state.rng.shuffle(&mut cands);
                    cands
                };
                let mut placed = false;
                for si in candidates {
                    let overhang_ok = {
                        let state = self.constructive.as_mut().unwrap();
                        state.occ[off] = (si + 1) as u8;
                        state.piece_voxels[si].push(off);
                        !self.options.no_overhang_only
                            || has_no_overhang_offsets(
                                self.max,
                                &[],
                                &state.piece_voxels[si],
                                &mut state.occ_buf,
                                &mut state.conn_stamp,
                            )
                    };
                    if overhang_ok && self.is_current_constructed_disassemblable() {
                        pool.swap_remove(idx);
                        placed = true;
                        progress = true;
                        break;
                    } else {
                        let state = self.constructive.as_mut().unwrap();
                        state.occ[off] = 0;
                        state.piece_voxels[si].pop();
                    }
                }
                if !placed {
                    idx += 1;
                }
            }
        }
        pool.len() <= max_empty
    }

    fn evaluate_constructed(&mut self) -> Option<(usize, usize, usize)> {
        self.stats.checked += 1;
        self.stats.valid_connected += 1;

        let piece_voxels = &self.constructive.as_ref().unwrap().piece_voxels;

        let (shifts, dlevel) = if self.options.disassemble_only {
            for si in 0..self.slot_count {
                let mut g = VoxelGrid::new(self.max);
                for &off in &piece_voxels[si] {
                    g.data[off] = 1;
                }
                let ro = RotationOffsets::new(&g, self.max, 0, 0);
                self.direct_analysis.pieces[si].block_count = ro.offsets.len();
                self.direct_analysis.pieces[si].rotations[0] = Some(ro);
            }
            let mut dummy_stats = PuzzleStats::default();
            let maybe_sh = self.disasm.disassemble_cancellable(
                &self.direct_analysis,
                &self.direct_placements,
                self.slot_count,
                &mut dummy_stats,
                self.cancel.as_deref(),
            );
            for si in 0..self.slot_count {
                self.direct_analysis.pieces[si].rotations[0] = None;
            }
            let Some(sh) = maybe_sh else {
                return None;
            };
            self.stats.valid_disassemblable += 1;
            let dl = disassembly_level_of_shifts(&sh, self.max);
            (sh, dl)
        } else {
            (
                vec![ShiftEntry {
                    delta: Int3D::ZERO,
                    pieces: Vec::new(),
                    camera: None,
                }],
                crate::types::DisassemblyLevel::default(),
            )
        };
        let level = dlevel.first_separation;
        let move_count = dlevel.total_moves;

        self.stats.unique_disassemblable += 1;
        if self.options.disassemble_only {
            self.stats.level_counts[level.min(15)] += 1;
            let state = self.constructive.as_ref().unwrap();
            let holes = self
                .ov_offsets
                .iter()
                .filter(|&&off| state.occ[off] == 0)
                .count();
            self.stats.hole_counts[holes.min(32)] += 1;
        }
        if level > self.stats.best_level
            || (level == self.stats.best_level && move_count > self.stats.best_moves)
        {
            self.stats.best_level = level;
            self.stats.best_split_pieces = dlevel.first_split_pieces;
            self.stats.best_moves = move_count;
        } else if move_count > self.stats.best_moves {
            self.stats.best_moves = move_count;
        }
        let occ_faces = {
            let state = self.constructive.as_ref().unwrap();
            count_grid_slice_faces(self.max, &state.occ)
        };
        if self.options.disassemble_only {
            if level < self.options.min_move_level {
                return Some((level, move_count, occ_faces));
            }
            if self.options.verify_unique
                && primary_sort_metric(self.options.sort_by, level, move_count)
                    < self.options.verify_unique_min_level
            {
                return Some((level, move_count, occ_faces));
            }
        }
        let cap = self.options.max_saved.max(1);
        let filled: usize = self
            .constructive
            .as_ref()
            .unwrap()
            .piece_voxels
            .iter()
            .map(Vec::len)
            .sum();
        let rank = pack_solution_rank_by(
            self.options.sort_by,
            level,
            shifts.len(),
            occ_faces,
            filled,
        );
        if rank <= self.min_retain_rank {
            return Some((level, move_count, occ_faces));
        }

        let piece_voxels = &self.constructive.as_ref().unwrap().piece_voxels;
        let mut sol_grid = VoxelGrid::new(self.max);
        for si in 0..self.slot_count {
            let color = (si + 1) as u8;
            for &off in &piece_voxels[si] {
                sol_grid.data[off] = color;
            }
        }

        if self.options.deduplicate {
            let key = canonical_piece_set_key(&sol_grid, self.slot_count);
            if !self.seen_keys.insert(key) {
                self.stats.duplicates_skipped += 1;
                return Some((level, move_count, occ_faces));
            }
            if self.seen_keys.len() > cap.saturating_mul(8).max(4_096) {
                self.seen_keys.clear();
                for s in &self.solutions {
                    self.seen_keys
                        .insert(canonical_piece_set_key(&s.grid, self.slot_count));
                }
                self.seen_keys
                    .insert(canonical_piece_set_key(&sol_grid, self.slot_count));
            }
        }

        let mut sol = PuzzleSolution::new(sol_grid, Vec::new(), shifts);
        if !self.maybe_verify_uniqueness(&mut sol, level, move_count) {
            return Some((level, move_count, occ_faces));
        }
        let final_dl = disassembly_level(&sol);
        let final_level = final_dl.first_separation;
        let final_moves = final_dl.total_moves;
        let final_faces = solution_piece_faces(&sol.grid);
        self.retain_solution(sol, cap);
        Some((final_level, final_moves, final_faces))
    }

    /// Optional full-solver uniqueness check on top-N high-level/high-move candidates.
    /// Returns `true` if `sol` should be retained, or `false` if rejected for having an easier assembly.
    fn maybe_verify_uniqueness(
        &mut self,
        sol: &mut PuzzleSolution,
        level: usize,
        total_moves: usize,
    ) -> bool {
        if !self.options.verify_unique || !self.options.disassemble_only {
            return true;
        }
        if primary_sort_metric(self.options.sort_by, level, total_moves)
            < self.options.verify_unique_min_level
        {
            return false;
        }
        let Some(ref res_grid) = self.verify_result_grid else {
            return true;
        };
        if self
            .cancel
            .as_deref()
            .is_some_and(|c| c.load(Ordering::Relaxed))
        {
            return false;
        }
        self.stats.uniqueness_checked += 1;
        let cage_grid = self.direct_analysis.cage_ro.as_ref().map(|ro| &ro.rot_grid);
        let report = verify_solution_uniqueness_cancellable(
            sol,
            res_grid,
            self.verify_edge_grid.as_ref(),
            cage_grid,
            self.options.reject_easier_solutions,
            DEFAULT_UNIQUENESS_MAX_STEPS,
            self.cancel.as_deref(),
        );
        if self
            .cancel
            .as_deref()
            .is_some_and(|c| c.load(Ordering::Relaxed))
        {
            return false;
        }
        sol.uniqueness = Some(report);
        if report.has_no_easier_solution {
            self.stats.unique_verified += 1;
            return true;
        }

        // Optional inline critical-path refinement: try small 1-2 voxel edits on non-critical
        // voxels to block the easier assemblies while preserving `level`.
        if self.options.auto_refine_unique {
            let dummy_cancel = AtomicBool::new(false);
            let cancel_ref = self.cancel.as_deref().unwrap_or(&dummy_cancel);
            let pvs: &[VoxelGrid] = self
                .verify_placements
                .as_deref()
                .map_or(&[], Vec::as_slice);
            let ropts = RefineOptions {
                require_connected: self.options.require_connected,
                notchable_only: self.options.notchable_only,
                no_overhang_only: self.options.no_overhang_only,
                allow_empty: self.options.allow_empty,
                max_empty_voxels: self.options.max_empty_voxels,
                max_edits: 2,
                require_strictly_unique: true,
                max_solver_steps: 100_000,
                max_candidates_per_depth: 24,
            };
            let res = refine_to_unique(
                sol,
                res_grid,
                self.verify_edge_grid.as_ref(),
                cage_grid,
                pvs,
                &ropts,
                cancel_ref,
                |_| {},
            );
            if let Some(mut refined) = res.refined_solution {
                if res.final_report.has_no_easier_solution {
                    refined.uniqueness = Some(res.final_report);
                    *sol = refined;
                    self.stats.unique_verified += 1;
                    self.stats.uniqueness_refined += 1;
                    return true;
                }
                if !self.options.reject_easier_solutions && res.improved {
                    refined.uniqueness = Some(res.final_report);
                    *sol = refined;
                    return true;
                }
            }
        }

        if self.options.reject_easier_solutions {
            self.stats.uniqueness_rejected += 1;
            false
        } else {
            true
        }
    }

    fn step_budget_first_move(&mut self, max_steps: usize) -> StepStatus {
        let mut steps = 0usize;
        let total_tasks = self.fm_task_end.max(1);
        while steps < max_steps {
            if (steps & 15) == 0
                && self
                    .cancel
                    .as_deref()
                    .is_some_and(|c| c.load(Ordering::Relaxed))
            {
                break;
            }
            if self.fm_task_idx >= self.fm_task_end {
                self.stats.progress = 100_000;
                self.finished = true;
                return StepStatus::Finished;
            }

            let ti = self.fm_task_idx;
            let init_needed = self
                .first_move_tasks
                .as_ref()
                .is_some_and(|t| !t[ti].initialized);
            if init_needed {
                let (s_slots, ns_slots, s_target, ns_target) = {
                    let t = &self.first_move_tasks.as_ref().unwrap()[ti];
                    (
                        t.s_slots.clone(),
                        t.ns_slots.clone(),
                        t.s_target,
                        t.ns_target,
                    )
                };
                let s_combos = enumerate_exact_cover_u64(&self.slot_patterns, &s_slots, s_target);
                let ns_combos = if s_combos.is_empty() {
                    Vec::new()
                } else {
                    enumerate_exact_cover_u64(&self.slot_patterns, &ns_slots, ns_target)
                };
                if let Some(ref mut tasks_arc) = self.first_move_tasks {
                    let t = &mut std::sync::Arc::make_mut(tasks_arc)[ti];
                    t.s_combos = s_combos;
                    t.ns_combos = ns_combos;
                    t.initialized = true;
                }
                self.fm_s_idx = 0;
                self.fm_n_idx = 0;
                self.fm_n_end = None;
                steps += 1;
            }

            let next_pair = {
                let t = &self.first_move_tasks.as_ref().unwrap()[ti];
                let s_limit = self.fm_s_end.map_or(t.s_combos.len(), |e| e.min(t.s_combos.len()));
                let n_limit = self
                    .fm_n_end
                    .map_or(t.ns_combos.len(), |e| e.min(t.ns_combos.len()));
                if t.s_combos.is_empty()
                    || t.ns_combos.is_empty()
                    || self.fm_s_idx >= s_limit
                    || self.fm_n_idx >= n_limit
                {
                    None
                } else {
                    let si = self.fm_s_idx;
                    let ni = self.fm_n_idx;
                    self.fm_n_idx += 1;
                    if self.fm_n_idx >= n_limit {
                        self.fm_n_idx = 0;
                        self.fm_n_end = None;
                        self.fm_s_idx += 1;
                    }
                    Some((si, ni))
                }
            };

            let Some((si, ni)) = next_pair else {
                self.fm_task_idx += 1;
                self.fm_s_idx = 0;
                self.fm_s_end = None;
                self.fm_n_idx = 0;
                self.fm_n_end = None;
                continue;
            };

            {
                let t = &self.first_move_tasks.as_ref().unwrap()[ti];
                let sc = &t.s_combos[si];
                for (k, &slot) in t.s_slots.iter().enumerate() {
                    self.chosen[slot] = sc[k];
                }
                let nc = &t.ns_combos[ni];
                for (k, &slot) in t.ns_slots.iter().enumerate() {
                    self.chosen[slot] = nc[k];
                }
            }
            self.evaluate_leaf();
            steps += 1;
        }

        let frac = if let Some(tasks) = self.first_move_tasks.as_ref() {
            if let Some(t) = tasks.get(self.fm_task_idx) {
                if !t.s_combos.is_empty() {
                    self.fm_s_idx as f64 / t.s_combos.len() as f64
                } else {
                    0.0
                }
            } else {
                1.0
            }
        } else {
            0.0
        };
        let prog = (self.fm_task_idx as f64 + frac) / total_tasks as f64;
        self.stats.progress = (prog * 100_000.0).clamp(0.0, 99_999.0) as i32;
        StepStatus::Running
    }

    fn step_budget_u64(&mut self, max_steps: usize) -> StepStatus {
        let mut steps = 0usize;
        let ov_count = self.ov_offsets.len();
        let req_mask = self.required_bit0;
        let max_empty = self.max_empty_ov;
        let slot_count = self.slot_count;
        let root_end = self.root_range.1;

        while steps < max_steps {
            if (steps & 15) == 0
                && self
                    .cancel
                    .as_deref()
                    .is_some_and(|c| c.load(Ordering::Relaxed))
            {
                break;
            }
            steps += 1;

            let Some(frame) = self.stack.last_mut() else {
                self.stats.progress = 100_000;
                self.finished = true;
                return StepStatus::Finished;
            };

            let depth = frame.depth;
            let slot_idx = frame.slot_idx;

            if let Some(prev_pat) = frame.placed.take() {
                let pat = &self.slot_patterns[slot_idx][prev_pat];
                self.used0 &= !pat.bit0;
                self.used_ov_count -= pat.bit_count;
            }

            let limit = frame.end_idx.min(frame.slot_cands[slot_idx].len());
            if frame.next_idx >= limit {
                self.stack.pop();
                continue;
            }

            let pat_idx = frame.slot_cands[slot_idx][frame.next_idx];
            frame.next_idx += 1;
            let pat_bit0 = self.slot_patterns[slot_idx][pat_idx].bit0;
            if (pat_bit0 & self.used0) != 0 {
                self.stats.pruned += 1;
                continue;
            }

            // Exact canonical-min prefix pruning: if any symmetry rotation sends `slot_idx` to
            // `root_slot` and maps `pat_bit0` to a strictly smaller bitmask than `chosen[root_slot]`,
            // no completion of this subtree can ever be the canonical representative!
            if self.canonical_tree_pruning {
                let rt = self.fast_rot.as_ref().unwrap();
                let root_bit = if depth == 0 {
                    pat_bit0
                } else {
                    self.slot_patterns[self.root_slot][self.chosen[self.root_slot]].bit0
                };
                let mut sym_pruned = false;
                for &r in &self.rot_to_root[slot_idx] {
                    if rotate_bits_u64(pat_bit0, &rt.bit_perm[r], ov_count) < root_bit {
                        sym_pruned = true;
                        break;
                    }
                }
                if sym_pruned {
                    self.stats.duplicates_skipped += 1;
                    continue;
                }
            }

            let added = self.slot_patterns[slot_idx][pat_idx].bit_count;
            let new_used = self.used0 | pat_bit0;
            self.used0 = new_used;
            self.used[0] = new_used;
            self.used_ov_count += added;
            self.chosen[slot_idx] = pat_idx;
            frame.placed = Some(pat_idx);

            if depth + 1 == slot_count {
                let empty_ov = ov_count.saturating_sub(self.used_ov_count);
                if (new_used & req_mask) == req_mask && empty_ov <= max_empty {
                    self.evaluate_leaf();
                } else {
                    self.stats.pruned += 1;
                }
                continue;
            }

            // Forward-check ONLY the parent's already-filtered candidate lists, and pick the
            // remaining slot with the fewest compatible candidates (MRV!).
            let assigned_mask = frame.assigned_slots_mask;
            let mut next_cands: Vec<Vec<usize>> = vec![Vec::new(); slot_count];
            let mut rem_union = 0u64;
            let mut best_next_slot = 0usize;
            let mut best_next_len = usize::MAX;
            let mut possible = true;

            for s2 in 0..slot_count {
                if (assigned_mask & (1u64 << s2)) != 0 {
                    continue;
                }
                let src = &frame.slot_cands[s2];
                // Fast skip: if slot `s2` does not intersect the slot we just placed, reuse its
                // exact candidate list without re-scanning!
                if (self.slot_ov_mask0[s2] & pat_bit0) == 0 {
                    if src.is_empty() {
                        possible = false;
                        break;
                    }
                    let pats = &self.slot_patterns[s2];
                    for &pi in src {
                        rem_union |= pats[pi].bit0;
                    }
                    let len = src.len();
                    if len < best_next_len {
                        best_next_len = len;
                        best_next_slot = s2;
                    }
                    next_cands[s2] = src.clone();
                } else {
                    let pats = &self.slot_patterns[s2];
                    let dst = &mut next_cands[s2];
                    dst.reserve(src.len().min(64));
                    for &pi in src {
                        let b = pats[pi].bit0;
                        if (b & new_used) == 0 {
                            dst.push(pi);
                            rem_union |= b;
                        }
                    }
                    let len = dst.len();
                    if len == 0 {
                        possible = false;
                        break;
                    }
                    if len < best_next_len {
                        best_next_len = len;
                        best_next_slot = s2;
                    }
                }
            }

            if possible {
                let req_ok = ((new_used | rem_union) & req_mask) == req_mask;
                let max_possible =
                    self.used_ov_count + (rem_union & !new_used).count_ones() as usize;
                let min_empty = ov_count.saturating_sub(max_possible);
                if req_ok && min_empty <= max_empty {
                    let child_end = next_cands[best_next_slot].len();
                    self.stack.push(ExactCoverFrame {
                        depth: depth + 1,
                        slot_idx: best_next_slot,
                        next_idx: 0,
                        end_idx: child_end,
                        slot_cands: next_cands,
                        assigned_slots_mask: assigned_mask | (1u64 << best_next_slot),
                        placed: None,
                    });
                } else {
                    self.stats.pruned += 1;
                }
            } else {
                self.stats.pruned += 1;
            }
        }

        if let Some(root) = self.stack.first() {
            let span = (root_end - self.root_range.0).max(1) as f64;
            let done = root.next_idx.saturating_sub(self.root_range.0 + 1) as f64;
            let mut prog = done / span;
            if let Some(f1) = self.stack.get(1) {
                let l1 = f1.slot_cands[f1.slot_idx].len().max(1) as f64;
                prog += (f1.next_idx.saturating_sub(1) as f64) / (span * l1);
            }
            self.stats.progress = (prog * 100_000.0).clamp(0.0, 99_999.0) as i32;
        }
        StepStatus::Running
    }

    fn step_budget_multi(&mut self, max_steps: usize) -> StepStatus {
        let mut steps = 0usize;
        let ov_count = self.ov_offsets.len();
        let max_empty = self.max_empty_ov;
        let slot_count = self.slot_count;
        let root_end = self.root_range.1;
        let mut rem_union = vec![0u64; self.ov_words];

        while steps < max_steps {
            if (steps & 15) == 0
                && self
                    .cancel
                    .as_deref()
                    .is_some_and(|c| c.load(Ordering::Relaxed))
            {
                break;
            }
            steps += 1;

            let Some(frame) = self.stack.last_mut() else {
                self.stats.progress = 100_000;
                self.finished = true;
                return StepStatus::Finished;
            };

            let depth = frame.depth;
            let slot_idx = frame.slot_idx;

            if let Some(prev_pat) = frame.placed.take() {
                let pat = &self.slot_patterns[slot_idx][prev_pat];
                for w in 0..self.ov_words {
                    self.used[w] &= !pat.bits[w];
                }
                self.used_ov_count -= pat.bit_count;
            }

            let limit = frame.end_idx.min(frame.slot_cands[slot_idx].len());
            if frame.next_idx >= limit {
                self.stack.pop();
                continue;
            }

            let pat_idx = frame.slot_cands[slot_idx][frame.next_idx];
            frame.next_idx += 1;
            let pat_bits = &self.slot_patterns[slot_idx][pat_idx].bits;
            let mut clash = false;
            for w in 0..self.ov_words {
                if (pat_bits[w] & self.used[w]) != 0 {
                    clash = true;
                    break;
                }
            }
            if clash {
                self.stats.pruned += 1;
                continue;
            }

            for w in 0..self.ov_words {
                self.used[w] |= pat_bits[w];
            }
            self.used_ov_count += self.slot_patterns[slot_idx][pat_idx].bit_count;
            self.chosen[slot_idx] = pat_idx;
            frame.placed = Some(pat_idx);

            if depth + 1 == slot_count {
                let req_ok = (0..self.ov_words)
                    .all(|w| (self.used[w] & self.required_mask[w]) == self.required_mask[w]);
                let empty_ov = ov_count.saturating_sub(self.used_ov_count);
                if req_ok && empty_ov <= max_empty {
                    self.evaluate_leaf();
                } else {
                    self.stats.pruned += 1;
                }
                continue;
            }

            let assigned_mask = frame.assigned_slots_mask;
            let mut next_cands: Vec<Vec<usize>> = vec![Vec::new(); slot_count];
            rem_union.fill(0);
            let mut best_next_slot = 0usize;
            let mut best_next_len = usize::MAX;
            let mut possible = true;

            for s2 in 0..slot_count {
                if (assigned_mask & (1u64 << s2)) != 0 {
                    continue;
                }
                let src = &frame.slot_cands[s2];
                let pats = &self.slot_patterns[s2];
                let dst = &mut next_cands[s2];
                for &pi in src {
                    let pb = &pats[pi].bits;
                    let mut c = false;
                    for w in 0..self.ov_words {
                        if (pb[w] & self.used[w]) != 0 {
                            c = true;
                            break;
                        }
                    }
                    if !c {
                        dst.push(pi);
                        for w in 0..self.ov_words {
                            rem_union[w] |= pb[w];
                        }
                    }
                }
                let len = dst.len();
                if len == 0 {
                    possible = false;
                    break;
                }
                if len < best_next_len {
                    best_next_len = len;
                    best_next_slot = s2;
                }
            }

            if possible {
                let req_ok = (0..self.ov_words).all(|w| {
                    ((self.used[w] | rem_union[w]) & self.required_mask[w]) == self.required_mask[w]
                });
                let max_possible = self.used_ov_count
                    + (0..self.ov_words)
                        .map(|w| (rem_union[w] & !self.used[w]).count_ones() as usize)
                        .sum::<usize>();
                let min_empty = ov_count.saturating_sub(max_possible);
                if req_ok && min_empty <= max_empty {
                    let child_end = next_cands[best_next_slot].len();
                    self.stack.push(ExactCoverFrame {
                        depth: depth + 1,
                        slot_idx: best_next_slot,
                        next_idx: 0,
                        end_idx: child_end,
                        slot_cands: next_cands,
                        assigned_slots_mask: assigned_mask | (1u64 << best_next_slot),
                        placed: None,
                    });
                } else {
                    self.stats.pruned += 1;
                }
            } else {
                self.stats.pruned += 1;
            }
        }

        if let Some(root) = self.stack.first() {
            let span = (root_end - self.root_range.0).max(1) as f64;
            let done = root.next_idx.saturating_sub(self.root_range.0 + 1) as f64;
            self.stats.progress = ((done / span) * 100_000.0).clamp(0.0, 99_999.0) as i32;
        }
        StepStatus::Running
    }

    fn evaluate_leaf(&mut self) -> Option<(usize, usize, usize)> {
        self.stats.checked += 1;
        self.stats.valid_connected += 1;

        // Ultra-fast zero-allocation deduplication BEFORE disassembly when fast_rot is complete!
        if self.options.deduplicate && self.use_fast_dedup {
            let rt = self.fast_rot.as_ref().unwrap();
            let mut cur = [0u64; 8];
            let n = self.slot_count;
            for si in 0..n {
                cur[si] = self.slot_patterns[si][self.chosen[si]].bit0;
            }
            let ov_len = self.ov_offsets.len();
            if self.canonical_tree_pruning {
                // Zero-RAM exact check: accept iff `cur` is lexicographically smallest in its G-orbit!
                for r in 0..rt.rots.len() {
                    let sperm = &rt.slot_perm[r];
                    let bperm = &rt.bit_perm[r];
                    let mut tmp = [0u64; 8];
                    for si in 0..n {
                        tmp[sperm[si]] = rotate_bits_u64(cur[si], bperm, ov_len);
                    }
                    if tmp[..n] < cur[..n] {
                        self.stats.duplicates_skipped += 1;
                        return None;
                    }
                }
            } else {
                let mut best = [u64::MAX; 8];
                for v in &mut best[n..] {
                    *v = 0;
                }
                for r in 0..rt.rots.len() {
                    let sperm = &rt.slot_perm[r];
                    let bperm = &rt.bit_perm[r];
                    let mut tmp = [0u64; 8];
                    for si in 0..n {
                        tmp[sperm[si]] = rotate_bits_u64(cur[si], bperm, ov_len);
                    }
                    if tmp[..n] < best[..n] {
                        best[..n].copy_from_slice(&tmp[..n]);
                    }
                }
                if !self.seen_fast.insert(best) {
                    self.stats.duplicates_skipped += 1;
                    return None;
                }
                // Keep `seen_fast` memory bounded during long Hill-climb runs (final top-N
                // deduplication is also guaranteed by `retain_solution` and `merge_worker_solutions`).
                if self.hill_climb.is_some() && self.seen_fast.len() > 250_000 {
                    self.seen_fast.clear();
                    self.seen_fast.insert(best);
                }
            }
        }

        // Disassemble using cached or on-demand `RotationOffsets` (zero heap allocation via swap
        // when cached; bounded lazy cache when pattern sets are very large).
        let (shifts, dlevel) = if self.options.disassemble_only {
            let mut was_cached = [false; MAX_PIECES];
            for si in 0..self.slot_count {
                let pi = self.chosen[si];
                let ro = if let Some(cached) = self.slot_patterns[si][pi].ro.take() {
                    was_cached[si] = true;
                    cached
                } else {
                    build_pattern_ro(
                        self.max,
                        &self.slot_fixed[si],
                        &self.slot_patterns[si][pi].bits,
                        &self.ov_offsets,
                    )
                };
                self.direct_analysis.pieces[si].block_count = ro.offsets.len();
                self.direct_analysis.pieces[si].rotations[0] = Some(ro);
            }
            let mut dummy_stats = PuzzleStats::default();
            // In exact exhaustive runs (`hill_climb.is_none()`), let the current single leaf finish
            // disassembly so pause/resume checkpoints never drop an already-counted leaf; cancel
            // is checked cleanly between leaves at the top of `step_budget_*`.
            let disasm_cancel = self.hill_climb.is_some().then(|| self.cancel.as_deref()).flatten();
            let maybe_sh = self.disasm.disassemble_cancellable(
                &self.direct_analysis,
                &self.direct_placements,
                self.slot_count,
                &mut dummy_stats,
                disasm_cancel,
            );
            for si in 0..self.slot_count {
                let pi = self.chosen[si];
                let ro = self.direct_analysis.pieces[si].rotations[0].take();
                if was_cached[si] {
                    self.slot_patterns[si][pi].ro = ro;
                } else if self.cached_ro_count < MAX_CACHED_PATTERN_ROS {
                    self.slot_patterns[si][pi].ro = ro;
                    self.cached_ro_count += 1;
                }
            }
            let Some(sh) = maybe_sh else {
                return None;
            };
            self.stats.valid_disassemblable += 1;
            let dl = disassembly_level_of_shifts(&sh, self.max);
            (sh, dl)
        } else {
            (
                vec![ShiftEntry {
                    delta: Int3D::ZERO,
                    pieces: Vec::new(),
                    camera: None,
                }],
                crate::types::DisassemblyLevel::default(),
            )
        };
        let level = dlevel.first_separation;
        let move_count = dlevel.total_moves;

        if self.options.deduplicate && self.use_fast_dedup {
            self.stats.unique_disassemblable += 1;
            if self.options.disassemble_only {
                self.stats.level_counts[level.min(15)] += 1;
                let holes = if self.first_move_tasks.is_some() {
                    0
                } else {
                    self.ov_offsets.len().saturating_sub(self.used_ov_count)
                };
                self.stats.hole_counts[holes.min(32)] += 1;
            }
        }

        if level > self.stats.best_level
            || (level == self.stats.best_level && move_count > self.stats.best_moves)
        {
            self.stats.best_level = level;
            self.stats.best_split_pieces = dlevel.first_split_pieces;
            self.stats.best_moves = move_count;
        } else if move_count > self.stats.best_moves {
            self.stats.best_moves = move_count;
        }
        // Fast-reject candidates that cannot enter the top-N retained list BEFORE allocating a
        // full `VoxelGrid` or computing fallback dedup keys (keeps memory strictly bounded!).
        let need_fallback_dedup = self.options.deduplicate && !self.use_fast_dedup;
        let cap = self.options.max_saved.max(1);
        let mut total_faces = 0usize;
        let mut total_filled = 0usize;
        for si in 0..self.slot_count {
            let pat = &self.slot_patterns[si][self.chosen[si]];
            total_faces += pat.face_count as usize;
            total_filled += self.slot_fixed[si].len() + pat.bit_count;
        }
        if self.options.disassemble_only {
            if level < self.options.min_move_level {
                return Some((level, move_count, total_faces));
            }
            if self.options.verify_unique
                && primary_sort_metric(self.options.sort_by, level, move_count)
                    < self.options.verify_unique_min_level
            {
                return Some((level, move_count, total_faces));
            }
        }
        let rank = pack_solution_rank_by(
            self.options.sort_by,
            level,
            shifts.len(),
            total_faces,
            total_filled,
        );
        if rank <= self.min_retain_rank {
            return Some((level, move_count, total_faces));
        }

        let mut sol_grid = VoxelGrid::new(self.max);
        for si in 0..self.slot_count {
            let color = (si + 1) as u8;
            for &off in &self.slot_fixed[si] {
                sol_grid.data[off] = color;
            }
            let pat = &self.slot_patterns[si][self.chosen[si]];
            for (bit, &off) in self.ov_offsets.iter().enumerate() {
                if (pat.bits[bit / 64] & (1u64 << (bit % 64))) != 0 {
                    sol_grid.data[off] = color;
                }
            }
        }

        // Fallback dedup when fast_rot wasn't complete/applicable (bounded to retained top-N).
        if need_fallback_dedup {
            let key = canonical_piece_set_key(&sol_grid, self.slot_count);
            if !self.seen_keys.insert(key) {
                self.stats.duplicates_skipped += 1;
                return Some((level, move_count, total_faces));
            }
            if self.seen_keys.len() > cap.saturating_mul(8).max(4_096) {
                self.seen_keys.clear();
                for s in &self.solutions {
                    self.seen_keys
                        .insert(canonical_piece_set_key(&s.grid, self.slot_count));
                }
                self.seen_keys
                    .insert(canonical_piece_set_key(&sol_grid, self.slot_count));
            }
            if self.options.disassemble_only {
                self.stats.unique_disassemblable += 1;
            }
        }

        let placements: Vec<PiecePlacement> = (0..self.slot_count)
            .map(|_| PiecePlacement {
                offset: 0,
                rotation: 0,
            })
            .collect();
        let mut sol = PuzzleSolution::new(sol_grid, placements, shifts);
        if !self.maybe_verify_uniqueness(&mut sol, level, move_count) {
            return Some((level, move_count, total_faces));
        }
        let final_dl = disassembly_level(&sol);
        let final_level = final_dl.first_separation;
        let final_moves = final_dl.total_moves;
        let final_faces = solution_piece_faces(&sol.grid);
        self.retain_solution(sol, cap);
        Some((final_level, final_moves, final_faces))
    }
}

#[inline]
fn rotate_bits_u64(mut mask: u64, bperm: &[u8], ov_len: usize) -> u64 {
    let mut rm = 0u64;
    while mask != 0 {
        let b = mask.trailing_zeros() as usize;
        if b < ov_len {
            rm |= 1u64 << bperm[b];
        }
        mask &= mask - 1;
    }
    rm
}

/// Build the exact subgroup of proper rotations (`rot ∈ 0..24`) preserving the placement frame.
/// Classic 6-piece burr frames have 12 proper symmetries (tetrahedral group T), while octahedral
/// frames have all 24.
fn try_build_fast_rot_table(
    active: &[&VoxelGrid],
    slot_fixed: &[Vec<usize>],
    ov_offsets: &[usize],
    ov_index: &[u32],
    max: Int3D,
    cage: Option<&VoxelGrid>,
) -> Option<FastRotTable> {
    let n = active.len();
    if n > MAX_PIECES || ov_offsets.len() > 64 {
        return None;
    }
    let rot_max = max;
    let mut rots = Vec::new();
    let mut dir_perm = Vec::new();
    let mut slot_perm = Vec::new();
    let mut bit_perm = Vec::new();

    for rot in 0..24u8 {
        if let Some(cg) = cage {
            if !crate::analysis::grid_invariant_under_rot(cg, max, rot) {
                continue;
            }
        }
        let mut bp = vec![0u8; ov_offsets.len()];
        let mut ok = true;
        for (bi, &off) in ov_offsets.iter().enumerate() {
            let p = xyz_from_offset(max, off);
            let (np, _) = do_rot(rot, p, rot_max);
            if np.x < 0 || np.x >= max.x || np.y < 0 || np.y >= max.y || np.z < 0 || np.z >= max.z {
                ok = false;
                break;
            }
            let noff = offset_for_max(max, np);
            let nbi = ov_index[noff];
            if nbi == u32::MAX {
                ok = false;
                break;
            }
            bp[bi] = nbi as u8;
        }
        if !ok {
            continue;
        }

        let mut sp = [0usize; MAX_PIECES];
        for si in 0..n {
            let pv = active[si];
            let pv_cnt = pv.count_nonzero();
            let mut found = None;
            'cand: for sj in 0..n {
                let target = active[sj];
                if target.count_nonzero() != pv_cnt {
                    continue;
                }
                for z in 0..max.z {
                    for y in 0..max.y {
                        for x in 0..max.x {
                            if pv.get(x, y, z) != 0 {
                                let (np, _) = do_rot(rot, Int3D::new(x, y, z), rot_max);
                                if np.x < 0
                                    || np.x >= max.x
                                    || np.y < 0
                                    || np.y >= max.y
                                    || np.z < 0
                                    || np.z >= max.z
                                    || target.get(np.x, np.y, np.z) == 0
                                {
                                    continue 'cand;
                                }
                            }
                        }
                    }
                }
                found = Some(sj);
                break;
            }
            let Some(sj) = found else {
                ok = false;
                break;
            };
            sp[si] = sj;
        }
        if !ok {
            continue;
        }

        // Compute mapped direction permutation for the 6 axis directions.
        let (p0, _) = do_rot(rot, Int3D::new(0, 0, 0), rot_max);
        let mut dp = [0u8; 6];
        for (di, &(dx, dy, dz)) in DIRS_6.iter().enumerate() {
            let (p1, _) = do_rot(rot, Int3D::new(dx, dy, dz), rot_max);
            let dd = (p1.x - p0.x, p1.y - p0.y, p1.z - p0.z);
            let Some(mapped) = DIRS_6.iter().position(|&v| v == dd) else {
                ok = false;
                break;
            };
            dp[di] = mapped as u8;
        }
        if !ok {
            continue;
        }

        rots.push(rot);
        dir_perm.push(dp);
        slot_perm.push(sp);
        bit_perm.push(bp);
    }

    if rots.is_empty() {
        return None;
    }

    // Check if every slot's fixed (1-owner) voxels span its entire bounding box.
    // When true, any rigid proper rotation sending one valid piece set onto another in this
    // frame MUST preserve the frame's bounding boxes (hence belongs to `rots`).
    let complete_for_dedup = (0..n).all(|si| {
        let bbox_of = |pts: &mut dyn Iterator<Item = Int3D>| -> Option<(Int3D, Int3D)> {
            let mut lo = Int3D::new(i16::MAX, i16::MAX, i16::MAX);
            let mut hi = Int3D::new(i16::MIN, i16::MIN, i16::MIN);
            let mut any = false;
            for p in pts {
                lo.x = lo.x.min(p.x);
                lo.y = lo.y.min(p.y);
                lo.z = lo.z.min(p.z);
                hi.x = hi.x.max(p.x);
                hi.y = hi.y.max(p.y);
                hi.z = hi.z.max(p.z);
                any = true;
            }
            any.then_some((lo, hi))
        };
        let pv = active[si];
        let full = bbox_of(&mut (0..max.z).flat_map(move |z| {
            (0..max.y).flat_map(move |y| {
                (0..max.x)
                    .filter(move |&x| pv.get(x, y, z) != 0)
                    .map(move |x| Int3D::new(x, y, z))
            })
        }));
        let fix = bbox_of(&mut slot_fixed[si].iter().map(|&off| xyz_from_offset(max, off)));
        full.is_some() && full == fix
    });

    Some(FastRotTable {
        rots,
        dir_perm,
        slot_perm,
        bit_perm,
        complete_for_dedup,
    })
}

/// Enumerate all exact-cover pattern index combinations for `slots` covering `target` bit-for-bit.
fn enumerate_exact_cover_u64(
    slot_patterns: &[Vec<SlotPattern>],
    slots: &[usize],
    target: u64,
) -> Vec<Vec<usize>> {
    let n = slots.len();
    if n == 0 {
        return if target == 0 {
            vec![Vec::new()]
        } else {
            Vec::new()
        };
    }
    let init_cands: Vec<Vec<usize>> = slots
        .iter()
        .map(|&si| {
            slot_patterns[si]
                .iter()
                .enumerate()
                .filter(|(_, p)| (p.bit0 & !target) == 0)
                .map(|(pi, _)| pi)
                .collect()
        })
        .collect();
    if init_cands.iter().any(Vec::is_empty) {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut chosen = vec![0usize; n];

    fn rec(
        slot_patterns: &[Vec<SlotPattern>],
        slots: &[usize],
        target: u64,
        rem_mask: u32,
        used: u64,
        cands: &[Vec<usize>],
        chosen: &mut [usize],
        out: &mut Vec<Vec<usize>>,
    ) {
        let n = slots.len();
        let mut union = used;
        let mut rem_count = 0usize;
        let mut best_local = 0usize;
        let mut best_len = usize::MAX;
        for i in 0..n {
            if (rem_mask & (1u32 << i)) == 0 {
                continue;
            }
            rem_count += 1;
            let len = cands[i].len();
            if len == 0 {
                return;
            }
            if len < best_len {
                best_len = len;
                best_local = i;
            }
            let pats = &slot_patterns[slots[i]];
            for &pi in &cands[i] {
                union |= pats[pi].bit0;
            }
        }
        if union != target {
            return;
        }
        if rem_count == 1 {
            let pats = &slot_patterns[slots[best_local]];
            for &pi in &cands[best_local] {
                if (used | pats[pi].bit0) == target {
                    chosen[best_local] = pi;
                    out.push(chosen.to_vec());
                }
            }
            return;
        }

        let nmask = rem_mask & !(1u32 << best_local);
        let pats = &slot_patterns[slots[best_local]];
        for &pi in &cands[best_local] {
            let b = pats[pi].bit0;
            let nu = used | b;
            chosen[best_local] = pi;
            let mut next_cands: Vec<Vec<usize>> = vec![Vec::new(); n];
            let mut ok = true;
            for i in 0..n {
                if (nmask & (1u32 << i)) == 0 {
                    continue;
                }
                let sp = &slot_patterns[slots[i]];
                let dst = &mut next_cands[i];
                for &qj in &cands[i] {
                    if (sp[qj].bit0 & nu) == 0 {
                        dst.push(qj);
                    }
                }
                if dst.is_empty() {
                    ok = false;
                    break;
                }
            }
            if ok {
                rec(slot_patterns, slots, target, nmask, nu, &next_cands, chosen, out);
            }
        }
    }

    rec(
        slot_patterns,
        slots,
        target,
        (1u32 << n) - 1,
        0,
        &init_cands,
        &mut chosen,
        &mut out,
    );
    out
}

/// Decompose a solid disassemblable puzzle into independent `(dir, S, s_target, ns_target)`
/// exact-cover tasks by requiring a valid first 1-unit rigid shift move `S` along some axis.
/// Uses the frame's exact proper-rotation symmetry subgroup to collapse equivalent `(dir, S)` orbits.
fn build_first_move_tasks(
    max: Int3D,
    slot_count: usize,
    slot_fixed: &[Vec<usize>],
    slot_ov_mask0: &[u64],
    ov_offsets: &[usize],
    ov_index: &[u32],
    fast_rot: Option<&FastRotTable>,
) -> Option<Vec<FirstMoveTask>> {
    let ov_count = ov_offsets.len();
    if ov_count == 0 || ov_count > 64 || slot_count > 12 {
        return None;
    }
    let all_ov = if ov_count == 64 {
        u64::MAX
    } else {
        (1u64 << ov_count) - 1
    };
    let all_slots = (1u64 << slot_count) - 1;

    // Precompute which slot owns each fixed voxel (`u8::MAX` if overlap/empty).
    let total = VoxelGrid::calc_size(max);
    let mut fixed_owner = vec![u8::MAX; total];
    for (si, fvs) in slot_fixed.iter().enumerate() {
        for &off in fvs {
            fixed_owner[off] = si as u8;
        }
    }

    let step_off = |off: usize, dx: i16, dy: i16, dz: i16| -> Option<usize> {
        let p = xyz_from_offset(max, off);
        let nx = p.x + dx;
        let ny = p.y + dy;
        let nz = p.z + dz;
        if nx < 0 || nx >= max.x || ny < 0 || ny >= max.y || nz < 0 || nz >= max.z {
            None
        } else {
            Some(offset_for_max(max, Int3D::new(nx, ny, nz)))
        }
    };

    // Precompute canonical `(dir, S)` orbit representatives using `fast_rot` (or identity).
    let mut seen_orbits: HashSet<(u8, u64)> = HashSet::new();
    let mut tasks = Vec::new();

    for (di, &(dx, dy, dz)) in DIRS_6.iter().enumerate() {
        // Fixed->fixed blocking edges `(i, j)` meaning `i ∈ S => j ∈ S`.
        let mut block_mask = vec![0u64; slot_count];
        for (si, fvs) in slot_fixed.iter().enumerate() {
            for &off in fvs {
                if let Some(noff) = step_off(off, dx, dy, dz) {
                    let owner = fixed_owner[noff];
                    if owner != u8::MAX && owner as usize != si {
                        block_mask[si] |= 1u64 << owner;
                    }
                }
            }
        }

        // Precompute overlap neighbor indices `+d` and `-d`.
        let mut ov_pos = vec![u8::MAX; ov_count];
        let mut ov_neg = vec![u8::MAX; ov_count];
        for (bi, &off) in ov_offsets.iter().enumerate() {
            if let Some(noff) = step_off(off, dx, dy, dz) {
                let nb = ov_index[noff];
                if nb != u32::MAX {
                    ov_pos[bi] = nb as u8;
                }
            }
            if let Some(noff) = step_off(off, -dx, -dy, -dz) {
                let nb = ov_index[noff];
                if nb != u32::MAX {
                    ov_neg[bi] = nb as u8;
                }
            }
        }

        for smask in 1..all_slots {
            let sz = smask.count_ones() as usize;
            if sz * 2 > slot_count {
                continue;
            }
            // Check fixed->fixed closure.
            let mut closed = true;
            for si in 0..slot_count {
                if (smask & (1u64 << si)) != 0 && (block_mask[si] & !smask) != 0 {
                    closed = false;
                    break;
                }
            }
            if !closed {
                continue;
            }

            // Canonicalize `(di, smask)` and its complement `(opp_di, all_slots ^ smask)` over G.
            let opp_di = di ^ 1;
            let comp = all_slots ^ smask;
            let mut canon = (di as u8, smask);
            if let Some(rt) = fast_rot {
                for r in 0..rt.rots.len() {
                    let dp = &rt.dir_perm[r];
                    let sp = &rt.slot_perm[r];
                    let mut m1 = 0u64;
                    let mut m2 = 0u64;
                    for si in 0..slot_count {
                        if (smask & (1u64 << si)) != 0 {
                            m1 |= 1u64 << sp[si];
                        } else {
                            m2 |= 1u64 << sp[si];
                        }
                    }
                    let c1 = (dp[di], m1);
                    if c1 < canon {
                        canon = c1;
                    }
                    let c2 = (dp[opp_di], m2);
                    if c2 < canon {
                        canon = c2;
                    }
                }
            } else {
                let c2 = (opp_di as u8, comp);
                if c2 < canon {
                    canon = c2;
                }
            }
            if !seen_orbits.insert(canon) {
                continue;
            }

            // Derive `must_S` and `must_not_S` overlap masks.
            let mut must_s = 0u64;
            let mut must_ns = 0u64;
            let mut own_s = 0u64;
            let mut own_ns = 0u64;
            for si in 0..slot_count {
                if (smask & (1u64 << si)) != 0 {
                    own_s |= slot_ov_mask0[si];
                    for &off in &slot_fixed[si] {
                        if let Some(noff) = step_off(off, dx, dy, dz) {
                            let bi = ov_index[noff];
                            if bi != u32::MAX {
                                must_s |= 1u64 << bi;
                            }
                        }
                    }
                } else {
                    own_ns |= slot_ov_mask0[si];
                    for &off in &slot_fixed[si] {
                        if let Some(noff) = step_off(off, -dx, -dy, -dz) {
                            let bi = ov_index[noff];
                            if bi != u32::MAX {
                                must_ns |= 1u64 << bi;
                            }
                        }
                    }
                }
            }
            must_ns |= all_ov & !own_s;
            must_s |= all_ov & !own_ns;

            // Transitive closure along +d (for S) and -d (for U\S).
            let mut changed = true;
            while changed {
                changed = false;
                for bi in 0..ov_count {
                    if (must_s & (1u64 << bi)) != 0 {
                        let qi = ov_pos[bi];
                        if qi != u8::MAX && (must_s & (1u64 << qi)) == 0 {
                            must_s |= 1u64 << qi;
                            changed = true;
                        }
                    }
                    if (must_ns & (1u64 << bi)) != 0 {
                        let qi = ov_neg[bi];
                        if qi != u8::MAX && (must_ns & (1u64 << qi)) == 0 {
                            must_ns |= 1u64 << qi;
                            changed = true;
                        }
                    }
                }
            }
            if (must_s & must_ns) != 0 {
                continue;
            }

            let free_mask = all_ov & !(must_s | must_ns);
            let mut free_bits = Vec::new();
            let mut fm = free_mask;
            while fm != 0 {
                free_bits.push(fm.trailing_zeros() as usize);
                fm &= fm - 1;
            }
            if free_bits.len() > 16 {
                return None;
            }

            let mut imp = Vec::new();
            for &bi in &free_bits {
                let qi = ov_pos[bi];
                if qi != u8::MAX && (free_mask & (1u64 << qi)) != 0 {
                    imp.push((bi, qi as usize));
                }
            }

            let s_slots: Vec<usize> = (0..slot_count)
                .filter(|&si| (smask & (1u64 << si)) != 0)
                .collect();
            let ns_slots: Vec<usize> = (0..slot_count)
                .filter(|&si| (smask & (1u64 << si)) == 0)
                .collect();

            let total_splits = 1usize << free_bits.len();
            for split_m in 0..total_splits {
                let mut sb = must_s;
                let mut nsb = must_ns;
                for (k, &bi) in free_bits.iter().enumerate() {
                    if (split_m & (1usize << k)) != 0 {
                        sb |= 1u64 << bi;
                    } else {
                        nsb |= 1u64 << bi;
                    }
                }
                if imp
                    .iter()
                    .any(|&(a, b)| (sb & (1u64 << a)) != 0 && (nsb & (1u64 << b)) != 0)
                {
                    continue;
                }
                tasks.push(FirstMoveTask {
                    s_slots: s_slots.clone(),
                    ns_slots: ns_slots.clone(),
                    s_target: sb,
                    ns_target: nsb,
                    s_combos: Vec::new(),
                    ns_combos: Vec::new(),
                    initialized: false,
                });
            }
        }
    }

    Some(tasks)
}

fn build_pattern_ro(
    max: Int3D,
    fixed: &[usize],
    bits: &[u64],
    ov_offsets: &[usize],
) -> RotationOffsets {
    let mut g = VoxelGrid::new(max);
    for &off in fixed {
        g.data[off] = 1;
    }
    for (bit, &off) in ov_offsets.iter().enumerate() {
        if (bits[bit / 64] & (1u64 << (bit % 64))) != 0 {
            g.data[off] = 1;
        }
    }
    RotationOffsets::new(&g, max, 0, 0)
}

fn count_grid_slice_faces(max: Int3D, data: &[u8]) -> usize {
    let mx = max.x as usize;
    let my = max.y as usize;
    let mz = max.z as usize;
    if mx == 0 || my == 0 || mz == 0 {
        return 0;
    }
    let sy = mx;
    let sz = mx * my;
    let mut faces = 0usize;
    for z in 0..mz {
        let z_off = z * sz;
        for y in 0..my {
            let yz_off = z_off + y * sy;
            for x in 0..mx {
                let off = yz_off + x;
                let pid = data[off];
                if pid == 0 {
                    continue;
                }
                if x == 0 || data[off - 1] != pid {
                    faces += 1;
                }
                if x + 1 >= mx || data[off + 1] != pid {
                    faces += 1;
                }
                if y == 0 || data[off - sy] != pid {
                    faces += 1;
                }
                if y + 1 >= my || data[off + sy] != pid {
                    faces += 1;
                }
                if z == 0 || data[off - sz] != pid {
                    faces += 1;
                }
                if z + 1 >= mz || data[off + sz] != pid {
                    faces += 1;
                }
            }
        }
    }
    faces
}

fn count_exposed_faces_stamped(
    max: Int3D,
    fixed: &[usize],
    kept_ov: &[usize],
    occ: &mut [u32],
    stamp: &mut u32,
) -> u32 {
    *stamp = stamp.wrapping_add(1);
    if *stamp == 0 {
        occ.fill(0);
        *stamp = 1;
    }
    let s = *stamp;
    for &off in fixed {
        occ[off] = s;
    }
    for &off in kept_ov {
        occ[off] = s;
    }
    let sy = max.x as usize;
    let sz = (max.x as usize) * (max.y as usize);
    let mx = max.x;
    let my = max.y;
    let mz = max.z;
    let mut faces = 0u32;
    for &off in fixed.iter().chain(kept_ov.iter()) {
        let p = xyz_from_offset(max, off);
        if p.x == 0 || occ[off - 1] != s {
            faces += 1;
        }
        if p.x + 1 >= mx || occ[off + 1] != s {
            faces += 1;
        }
        if p.y == 0 || occ[off - sy] != s {
            faces += 1;
        }
        if p.y + 1 >= my || occ[off + sy] != s {
            faces += 1;
        }
        if p.z == 0 || occ[off - sz] != s {
            faces += 1;
        }
        if p.z + 1 >= mz || occ[off + sz] != s {
            faces += 1;
        }
    }
    faces
}

#[allow(clippy::too_many_arguments)]
fn make_slot_pattern(
    max: Int3D,
    fixed: &[usize],
    kept_ov: &[usize],
    ov_index: &[u32],
    words: usize,
    precompute_ro: bool,
    occ_buf: &mut [u32],
    stamp: &mut u32,
) -> SlotPattern {
    let mut bits = vec![0u64; words];
    for &off in kept_ov {
        let bi = ov_index[off] as usize;
        bits[bi / 64] |= 1u64 << (bi % 64);
    }
    let bit0 = bits[0];
    let bit_count = kept_ov.len();
    let face_count = count_exposed_faces_stamped(max, fixed, kept_ov, occ_buf, stamp);
    let ro = if precompute_ro {
        let mut g = VoxelGrid::new(max);
        for &off in fixed {
            g.data[off] = 1;
        }
        for &off in kept_ov {
            g.data[off] = 1;
        }
        Some(RotationOffsets::new(&g, max, 0, 0))
    } else {
        None
    };
    SlotPattern {
        bits,
        bit0,
        bit_count,
        face_count,
        ro,
    }
}

/// Check every pair of overlapping slots `(i, j)` to verify at least one disjoint pair of valid
/// piece patterns exists. Returns an actionable error naming the exact conflicting pairs if none
/// can coexist without overlapping.
fn find_incompatible_slot_pairs_u64(
    slot_patterns: &[Vec<SlotPattern>],
    slot_ov_mask0: &[u64],
    require_connected: bool,
) -> Option<String> {
    let n = slot_patterns.len();
    let mut conflicts: Vec<(usize, usize)> = Vec::new();
    let mut proj_a_set: HashSet<u64, GenFxBuildHasher> = HashSet::with_hasher(GenFxBuildHasher);
    let mut proj_a: Vec<u64> = Vec::new();
    let mut proj_b_set: HashSet<u64, GenFxBuildHasher> = HashSet::with_hasher(GenFxBuildHasher);

    for i in 0..n {
        for j in (i + 1)..n {
            let shared = slot_ov_mask0[i] & slot_ov_mask0[j];
            if shared == 0 {
                continue;
            }
            // Fast path: check first pattern pair before building projected sets.
            if (slot_patterns[i][0].bit0 & slot_patterns[j][0].bit0 & shared) == 0 {
                continue;
            }

            proj_a_set.clear();
            proj_a.clear();
            let mut has_zero_a = false;
            for p in &slot_patterns[i] {
                let a = p.bit0 & shared;
                if a == 0 {
                    has_zero_a = true;
                    break;
                }
                if proj_a_set.insert(a) {
                    proj_a.push(a);
                }
            }
            if has_zero_a {
                continue;
            }

            proj_b_set.clear();
            let mut compatible = false;
            'check_b: for p in &slot_patterns[j] {
                let b = p.bit0 & shared;
                if b == 0 {
                    compatible = true;
                    break;
                }
                if proj_b_set.insert(b) {
                    for &a in &proj_a {
                        if (a & b) == 0 {
                            compatible = true;
                            break 'check_b;
                        }
                    }
                }
            }
            if !compatible {
                conflicts.push((i + 1, j + 1));
            }
        }
    }

    if conflicts.is_empty() {
        return None;
    }

    let shown: Vec<String> = conflicts
        .iter()
        .take(6)
        .map(|(a, b)| format!("P{a} & P{b}"))
        .collect();
    let more = if conflicts.len() > 6 {
        format!(" (+{} more)", conflicts.len() - 6)
    } else {
        String::new()
    };
    let hint = if require_connected {
        "Two connected pieces cannot cross inside a 1-voxel-thick plane. Give at least one placement in each crossing pair an inner/adjacent layer so they can pass over/under each other."
    } else {
        "Adjust the overlapping placements or relax constraints."
    };
    Some(format!(
        "Incompatible placements: {}{more} have no non-overlapping valid piece shapes under the current constraints. {hint}",
        shown.join(", ")
    ))
}

/// Compute all valid per-slice saw-cut options for a single placement slot, returning
/// `(slice_choices, product_estimate)`.
fn build_notchable_slice_choices(
    max: Int3D,
    slot_voxels: &[usize],
    fixed: &[usize],
    rem: &[usize],
    options: &GeneratorOptions,
) -> Result<(Vec<Vec<Vec<usize>>>, usize), String> {
    let total = VoxelGrid::calc_size(max);
    let mut bmin = Int3D::new(i16::MAX, i16::MAX, i16::MAX);
    let mut bmax = Int3D::new(i16::MIN, i16::MIN, i16::MIN);
    for &off in slot_voxels {
        let p = xyz_from_offset(max, off);
        bmin.x = bmin.x.min(p.x);
        bmin.y = bmin.y.min(p.y);
        bmin.z = bmin.z.min(p.z);
        bmax.x = bmax.x.max(p.x);
        bmax.y = bmax.y.max(p.y);
        bmax.z = bmax.z.max(p.z);
    }
    let dx = bmax.x - bmin.x;
    let dy = bmax.y - bmin.y;
    let dz = bmax.z - bmin.z;
    let long_ax = if dx >= dy && dx >= dz {
        0usize
    } else if dy >= dz {
        1usize
    } else {
        2usize
    };
    let (t0, t1) = match long_ax {
        0 => (1usize, 2usize),
        1 => (0usize, 2usize),
        _ => (0usize, 1usize),
    };
    let coord = |p: Int3D, ax: usize| -> i16 {
        match ax {
            0 => p.x,
            1 => p.y,
            _ => p.z,
        }
    };

    let mut is_rem = vec![false; total];
    for &off in rem {
        is_rem[off] = true;
    }

    let s_lo = match long_ax {
        0 => bmin.x,
        1 => bmin.y,
        _ => bmin.z,
    };
    let s_hi = match long_ax {
        0 => bmax.x,
        1 => bmax.y,
        _ => bmax.z,
    };

    let (fixed_s_min, fixed_s_max) = if fixed.is_empty() {
        (i16::MAX, i16::MIN)
    } else {
        let mut fmin = i16::MAX;
        let mut fmax = i16::MIN;
        for &off in fixed {
            let s = coord(xyz_from_offset(max, off), long_ax);
            fmin = fmin.min(s);
            fmax = fmax.max(s);
        }
        (fmin, fmax)
    };

    let mut slice_choices: Vec<Vec<Vec<usize>>> = Vec::new();
    for s in s_lo..=s_hi {
        let mut s_vox = Vec::new();
        let mut s_rem = Vec::new();
        for &off in slot_voxels {
            let p = xyz_from_offset(max, off);
            if coord(p, long_ax) == s {
                s_vox.push((off, p));
                if is_rem[off] {
                    s_rem.push(off);
                }
            }
        }
        if s_rem.is_empty() {
            continue;
        }
        if s_rem.len() > 128 {
            return Err(format!(
                "A placement slice has {} removable overlap voxels (max 128 per slice).",
                s_rem.len()
            ));
        }
        let mut t0_vals: Vec<i16> = s_vox.iter().map(|&(_, p)| coord(p, t0)).collect();
        t0_vals.sort_unstable();
        t0_vals.dedup();
        let mut t1_vals: Vec<i16> = s_vox.iter().map(|&(_, p)| coord(p, t1)).collect();
        t1_vals.sort_unstable();
        t1_vals.dedup();

        let mut cuts: Vec<u128> = Vec::new();
        let rem_bit = |off: usize| -> Option<usize> { s_rem.iter().position(|&r| r == off) };

        for &face_v1 in &[t1_vals[0], t1_vals[t1_vals.len() - 1]] {
            let mut mask = 0u128;
            let iter: Vec<i16> = if face_v1 == t1_vals[0] {
                t1_vals.clone()
            } else {
                t1_vals.iter().copied().rev().collect()
            };
            for v1 in iter {
                let row: Vec<usize> = s_vox
                    .iter()
                    .filter(|&&(_, p)| coord(p, t1) == v1)
                    .map(|&(off, _)| off)
                    .collect();
                if row.iter().all(|&o| is_rem[o]) {
                    for o in row {
                        if let Some(bi) = rem_bit(o) {
                            mask |= 1u128 << bi;
                        }
                    }
                    if mask != 0 && !cuts.contains(&mask) {
                        cuts.push(mask);
                    }
                } else {
                    break;
                }
            }
        }
        for &face_v0 in &[t0_vals[0], t0_vals[t0_vals.len() - 1]] {
            let mut mask = 0u128;
            let iter: Vec<i16> = if face_v0 == t0_vals[0] {
                t0_vals.clone()
            } else {
                t0_vals.iter().copied().rev().collect()
            };
            for v0 in iter {
                let col: Vec<usize> = s_vox
                    .iter()
                    .filter(|&&(_, p)| coord(p, t0) == v0)
                    .map(|&(off, _)| off)
                    .collect();
                if col.iter().all(|&o| is_rem[o]) {
                    for o in col {
                        if let Some(bi) = rem_bit(o) {
                            mask |= 1u128 << bi;
                        }
                    }
                    if mask != 0 && !cuts.contains(&mask) {
                        cuts.push(mask);
                    }
                } else {
                    break;
                }
            }
        }

        let mut valid_miss = vec![0u128];
        for &c in &cuts {
            let len = valid_miss.len();
            for i in 0..len {
                let m = valid_miss[i] | c;
                if !valid_miss.contains(&m) {
                    valid_miss.push(m);
                }
            }
        }

        let slice_has_fixed = s_vox.len() > s_rem.len();
        let forbid_empty_slice =
            options.require_connected && !slice_has_fixed && s > fixed_s_min && s < fixed_s_max;

        let mut kept_opts = Vec::with_capacity(valid_miss.len());
        for miss_mask in valid_miss {
            let mut kept = Vec::new();
            for (bi, &off) in s_rem.iter().enumerate() {
                if (miss_mask & (1u128 << bi)) == 0 {
                    kept.push(off);
                }
            }
            if forbid_empty_slice && kept.is_empty() {
                continue;
            }
            kept_opts.push(kept);
        }
        slice_choices.push(kept_opts);
    }

    let mut prod_est = 1usize;
    for sc in &slice_choices {
        prod_est = prod_est.saturating_mul(sc.len());
    }
    Ok((slice_choices, prod_est))
}

/// Enumerate all valid notchable piece patterns for a slot from its precomputed `slice_choices`.
fn build_notchable_slot_patterns(
    max: Int3D,
    slot_voxels: &[usize],
    fixed: &[usize],
    slice_choices: &[Vec<Vec<usize>>],
    ov_index: &[u32],
    ov_words: usize,
    options: &GeneratorOptions,
) -> Vec<SlotPattern> {
    let words = ov_words.max(1);
    let total = VoxelGrid::calc_size(max);
    let mut prod_est = 1usize;
    for sc in slice_choices {
        prod_est = prod_est.saturating_mul(sc.len());
    }
    let precompute_ro = prod_est <= 4_096;
    let mut out = Vec::new();
    let mut combo_idx = vec![0usize; slice_choices.len()];
    let mut occ_buf = vec![0u32; total];
    let mut queue = Vec::with_capacity(slot_voxels.len());
    let mut stamp = 0u32;

    loop {
        let mut kept_ov = Vec::new();
        for (si, &ci) in combo_idx.iter().enumerate() {
            kept_ov.extend_from_slice(&slice_choices[si][ci]);
        }
        let voxel_count = fixed.len() + kept_ov.len();
        if voxel_count >= options.min_piece_voxels
            && (!options.require_connected
                || is_connected_offsets(
                    max,
                    fixed,
                    &kept_ov,
                    &mut occ_buf,
                    &mut queue,
                    &mut stamp,
                ))
            && (!options.no_overhang_only
                || has_no_overhang_offsets(max, fixed, &kept_ov, &mut occ_buf, &mut stamp))
        {
            out.push(make_slot_pattern(
                max,
                fixed,
                &kept_ov,
                ov_index,
                words,
                precompute_ro,
                &mut occ_buf,
                &mut stamp,
            ));
        }

        let mut carried = true;
        for si in (0..slice_choices.len()).rev() {
            combo_idx[si] += 1;
            if combo_idx[si] < slice_choices[si].len() {
                carried = false;
                break;
            }
            combo_idx[si] = 0;
        }
        if carried {
            break;
        }
    }
    out
}

/// Enumerate all valid general (non-notchable) piece patterns for a slot (`rem.len() <= 16`).
fn build_general_slot_patterns(
    max: Int3D,
    slot_voxels: &[usize],
    fixed: &[usize],
    rem: &[usize],
    ov_index: &[u32],
    ov_words: usize,
    options: &GeneratorOptions,
) -> Vec<SlotPattern> {
    let words = ov_words.max(1);
    let total = VoxelGrid::calc_size(max);
    let mut out = Vec::new();
    let mut occ_buf = vec![0u32; total];
    let mut queue = Vec::with_capacity(slot_voxels.len());
    let mut stamp = 0u32;
    let total_masks = 1usize << rem.len();
    let precompute_ro = total_masks <= 4_096;
    for mask in 0..total_masks {
        let kept_cnt = mask.count_ones() as usize;
        let voxel_count = fixed.len() + kept_cnt;
        if voxel_count < options.min_piece_voxels {
            continue;
        }
        let mut kept_ov = Vec::with_capacity(kept_cnt);
        for (i, &off) in rem.iter().enumerate() {
            if (mask & (1usize << i)) != 0 {
                kept_ov.push(off);
            }
        }
        if options.require_connected
            && !is_connected_offsets(max, fixed, &kept_ov, &mut occ_buf, &mut queue, &mut stamp)
        {
            continue;
        }
        if options.no_overhang_only
            && !has_no_overhang_offsets(max, fixed, &kept_ov, &mut occ_buf, &mut stamp)
        {
            continue;
        }
        out.push(make_slot_pattern(
            max,
            fixed,
            &kept_ov,
            ov_index,
            words,
            precompute_ro,
            &mut occ_buf,
            &mut stamp,
        ));
    }
    out
}

fn split_connected_components(max: Int3D, voxels: &[usize], total: usize) -> Vec<Vec<usize>> {
    if voxels.is_empty() {
        return Vec::new();
    }
    let mut present = vec![false; total];
    for &off in voxels {
        present[off] = true;
    }
    let mut visited = vec![false; total];
    let mut comps = Vec::new();
    let mut q = Vec::new();
    for &start in voxels {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        q.clear();
        q.push(start);
        let mut head = 0;
        while head < q.len() {
            let cur = q[head];
            head += 1;
            let p = xyz_from_offset(max, cur);
            for &(dx, dy, dz) in &DIRS_6 {
                let (nx, ny, nz) = (p.x + dx, p.y + dy, p.z + dz);
                if nx >= 0 && nx < max.x && ny >= 0 && ny < max.y && nz >= 0 && nz < max.z {
                    let noff = offset_for_max(max, Int3D::new(nx, ny, nz));
                    if present[noff] && !visited[noff] {
                        visited[noff] = true;
                        q.push(noff);
                    }
                }
            }
        }
        comps.push(q.clone());
    }
    comps
}

#[inline]
fn has_adjacent_with_owner(max: Int3D, off: usize, occ: &[u8], owner: u8) -> bool {
    let p = xyz_from_offset(max, off);
    for &(dx, dy, dz) in &DIRS_6 {
        let (nx, ny, nz) = (p.x + dx, p.y + dy, p.z + dz);
        if nx >= 0 && nx < max.x && ny >= 0 && ny < max.y && nz >= 0 && nz < max.z {
            let noff = offset_for_max(max, Int3D::new(nx, ny, nz));
            if occ[noff] == owner {
                return true;
            }
        }
    }
    false
}

/// Construct a thin connected skeleton covering all fixed voxels and required outer-limit
/// overlap voxels, returning the remaining optional unassigned overlap voxels without filling them.
fn try_construct_general_skeleton(
    state: &mut ConstructiveState,
    max: Int3D,
    slot_count: usize,
    slot_fixed: &[Vec<usize>],
    ov_offsets: &[usize],
    options: &GeneratorOptions,
) -> Option<Vec<usize>> {
    state.occ.fill(0);
    for si in 0..slot_count {
        let id = (si + 1) as u8;
        state.piece_voxels[si].clear();
        for &off in &slot_fixed[si] {
            state.occ[off] = id;
            state.piece_voxels[si].push(off);
        }
    }

    state.rng.shuffle(&mut state.order);
    let mut dir_order = [0usize, 1, 2, 3, 4, 5];

    for ord_i in 0..slot_count {
        let si = state.order[ord_i];
        let id = (si + 1) as u8;
        let bit = 1u32 << si;

        if options.require_connected {
            let comps_len = state.fixed_comps[si].len();
            if comps_len == 0 {
                let mut chosen = None;
                let mut seen = 0usize;
                for &off in &state.slot_voxels[si] {
                    if state.occ[off] == 0 {
                        seen += 1;
                        if (state.rng.next_u64() as usize) % seen == 0 {
                            chosen = Some(off);
                        }
                    }
                }
                let seed_off = chosen?;
                state.occ[seed_off] = id;
                state.piece_voxels[si].push(seed_off);
            } else if comps_len > 1 {
                state.mark_stamp = state.mark_stamp.wrapping_add(1);
                if state.mark_stamp == 0 {
                    state.in_cur.fill(0);
                    state.in_tgt.fill(0);
                    state.mark_stamp = 1;
                }
                let cur_stamp = state.mark_stamp;
                let mut cur_nodes: Vec<usize> = state.fixed_comps[si][0].clone();
                for &v in &cur_nodes {
                    state.in_cur[v] = cur_stamp;
                }

                for ci in 1..comps_len {
                    state.mark_stamp = state.mark_stamp.wrapping_add(1);
                    if state.mark_stamp == 0 {
                        state.in_cur.fill(0);
                        state.in_tgt.fill(0);
                        state.mark_stamp = 1;
                        for &v in &cur_nodes {
                            state.in_cur[v] = 1;
                        }
                        state.mark_stamp = 2;
                    }
                    let tgt_stamp = state.mark_stamp;
                    for &v in &state.fixed_comps[si][ci] {
                        state.in_tgt[v] = tgt_stamp;
                    }

                    state.parent.fill(u32::MAX);
                    state.bfs_queue.clear();
                    state.rng.shuffle(&mut cur_nodes);
                    for &v in &cur_nodes {
                        state.parent[v] = v as u32;
                        state.bfs_queue.push(v);
                    }

                    let mut found: Option<usize> = None;
                    let mut head = 0usize;
                    while head < state.bfs_queue.len() && found.is_none() {
                        let u = state.bfs_queue[head];
                        head += 1;
                        let p = xyz_from_offset(max, u);
                        state.rng.shuffle(&mut dir_order);
                        for &di in &dir_order {
                            let (dx, dy, dz) = DIRS_6[di];
                            let (nx, ny, nz) = (p.x + dx, p.y + dy, p.z + dz);
                            if nx < 0
                                || nx >= max.x
                                || ny < 0
                                || ny >= max.y
                                || nz < 0
                                || nz >= max.z
                            {
                                continue;
                            }
                            let nv = offset_for_max(max, Int3D::new(nx, ny, nz));
                            if (state.slot_membership[nv] & bit) == 0 {
                                continue;
                            }
                            if state.occ[nv] != 0 && state.occ[nv] != id {
                                continue;
                            }
                            if state.parent[nv] != u32::MAX {
                                continue;
                            }
                            state.parent[nv] = u as u32;
                            if state.in_tgt[nv] == tgt_stamp {
                                found = Some(nv);
                                break;
                            }
                            state.bfs_queue.push(nv);
                        }
                    }

                    let mut v = found?;
                    loop {
                        if state.occ[v] == 0 {
                            state.occ[v] = id;
                            state.piece_voxels[si].push(v);
                        }
                        if state.in_cur[v] != cur_stamp {
                            state.in_cur[v] = cur_stamp;
                            cur_nodes.push(v);
                        }
                        let pv = state.parent[v] as usize;
                        if pv == v {
                            break;
                        }
                        v = pv;
                    }
                    for &tv in &state.fixed_comps[si][ci] {
                        if state.in_cur[tv] != cur_stamp {
                            state.in_cur[tv] = cur_stamp;
                            cur_nodes.push(tv);
                        }
                    }
                }
            }

            while state.piece_voxels[si].len() < options.min_piece_voxels {
                let mut pick = None;
                let mut seen = 0usize;
                for &off in &state.slot_voxels[si] {
                    if state.occ[off] == 0 && has_adjacent_with_owner(max, off, &state.occ, id) {
                        seen += 1;
                        if (state.rng.next_u64() as usize) % seen == 0 {
                            pick = Some(off);
                        }
                    }
                }
                let off = pick?;
                state.occ[off] = id;
                state.piece_voxels[si].push(off);
            }
        } else {
            while state.piece_voxels[si].len() < options.min_piece_voxels {
                let mut pick = None;
                for &off in &state.slot_voxels[si] {
                    if state.occ[off] == 0 {
                        pick = Some(off);
                        break;
                    }
                }
                let off = pick?;
                state.occ[off] = id;
                state.piece_voxels[si].push(off);
            }
        }
    }

    let mut unassigned: Vec<usize> = Vec::new();
    let mut req_unassigned: Vec<usize> = Vec::new();
    for (bi, &off) in ov_offsets.iter().enumerate() {
        if state.occ[off] == 0 {
            if state.ov_required[bi] {
                req_unassigned.push(off);
            } else {
                unassigned.push(off);
            }
        }
    }

    if !req_unassigned.is_empty() {
        let mut changed = true;
        while !req_unassigned.is_empty() && changed {
            changed = false;
            state.rng.shuffle(&mut req_unassigned);
            let mut idx = 0;
            while idx < req_unassigned.len() {
                let off = req_unassigned[idx];
                let mask = state.slot_membership[off];
                let mut pick = None;
                let mut seen = 0usize;
                for si in 0..slot_count {
                    if (mask & (1u32 << si)) == 0 {
                        continue;
                    }
                    let id = (si + 1) as u8;
                    if !options.require_connected
                        || has_adjacent_with_owner(max, off, &state.occ, id)
                    {
                        if options.no_overhang_only {
                            state.piece_voxels[si].push(off);
                            let ok = has_no_overhang_offsets(
                                max,
                                &[],
                                &state.piece_voxels[si],
                                &mut state.occ_buf,
                                &mut state.conn_stamp,
                            );
                            state.piece_voxels[si].pop();
                            if !ok {
                                continue;
                            }
                        }
                        seen += 1;
                        if (state.rng.next_u64() as usize) % seen == 0 {
                            pick = Some(si);
                        }
                    }
                }
                if let Some(si) = pick {
                    state.occ[off] = (si + 1) as u8;
                    state.piece_voxels[si].push(off);
                    req_unassigned.swap_remove(idx);
                    changed = true;
                } else {
                    idx += 1;
                }
            }
        }
        if !req_unassigned.is_empty() {
            return None;
        }
    }
    Some(unassigned)
}

fn try_construct_general(
    state: &mut ConstructiveState,
    max: Int3D,
    slot_count: usize,
    slot_fixed: &[Vec<usize>],
    ov_offsets: &[usize],
    max_empty_ov: usize,
    options: &GeneratorOptions,
) -> bool {
    state.occ.fill(0);
    for si in 0..slot_count {
        let id = (si + 1) as u8;
        state.piece_voxels[si].clear();
        for &off in &slot_fixed[si] {
            state.occ[off] = id;
            state.piece_voxels[si].push(off);
        }
    }

    state.rng.shuffle(&mut state.order);
    let mut dir_order = [0usize, 1, 2, 3, 4, 5];

    for ord_i in 0..slot_count {
        let si = state.order[ord_i];
        let id = (si + 1) as u8;
        let bit = 1u32 << si;

        if options.require_connected {
            let comps_len = state.fixed_comps[si].len();
            if comps_len == 0 {
                // Pick one random unassigned voxel in this slot to seed the piece.
                let mut chosen = None;
                let mut seen = 0usize;
                for &off in &state.slot_voxels[si] {
                    if state.occ[off] == 0 {
                        seen += 1;
                        if (state.rng.next_u64() as usize) % seen == 0 {
                            chosen = Some(off);
                        }
                    }
                }
                let Some(seed_off) = chosen else {
                    return false;
                };
                state.occ[seed_off] = id;
                state.piece_voxels[si].push(seed_off);
            } else if comps_len > 1 {
                state.mark_stamp = state.mark_stamp.wrapping_add(1);
                if state.mark_stamp == 0 {
                    state.in_cur.fill(0);
                    state.in_tgt.fill(0);
                    state.mark_stamp = 1;
                }
                let cur_stamp = state.mark_stamp;
                let mut cur_nodes: Vec<usize> = state.fixed_comps[si][0].clone();
                for &v in &cur_nodes {
                    state.in_cur[v] = cur_stamp;
                }

                for ci in 1..comps_len {
                    state.mark_stamp = state.mark_stamp.wrapping_add(1);
                    if state.mark_stamp == 0 {
                        state.in_cur.fill(0);
                        state.in_tgt.fill(0);
                        state.mark_stamp = 1;
                        for &v in &cur_nodes {
                            state.in_cur[v] = 1;
                        }
                        state.mark_stamp = 2;
                    }
                    let tgt_stamp = state.mark_stamp;
                    for &v in &state.fixed_comps[si][ci] {
                        state.in_tgt[v] = tgt_stamp;
                    }

                    state.parent.fill(u32::MAX);
                    state.bfs_queue.clear();
                    state.rng.shuffle(&mut cur_nodes);
                    for &v in &cur_nodes {
                        state.parent[v] = v as u32;
                        state.bfs_queue.push(v);
                    }

                    let mut found: Option<usize> = None;
                    let mut head = 0usize;
                    while head < state.bfs_queue.len() && found.is_none() {
                        let u = state.bfs_queue[head];
                        head += 1;
                        let p = xyz_from_offset(max, u);
                        state.rng.shuffle(&mut dir_order);
                        for &di in &dir_order {
                            let (dx, dy, dz) = DIRS_6[di];
                            let (nx, ny, nz) = (p.x + dx, p.y + dy, p.z + dz);
                            if nx < 0
                                || nx >= max.x
                                || ny < 0
                                || ny >= max.y
                                || nz < 0
                                || nz >= max.z
                            {
                                continue;
                            }
                            let nv = offset_for_max(max, Int3D::new(nx, ny, nz));
                            if (state.slot_membership[nv] & bit) == 0 {
                                continue;
                            }
                            if state.occ[nv] != 0 && state.occ[nv] != id {
                                continue;
                            }
                            if state.parent[nv] != u32::MAX {
                                continue;
                            }
                            state.parent[nv] = u as u32;
                            if state.in_tgt[nv] == tgt_stamp {
                                found = Some(nv);
                                break;
                            }
                            state.bfs_queue.push(nv);
                        }
                    }

                    let Some(mut v) = found else {
                        return false;
                    };
                    loop {
                        if state.occ[v] == 0 {
                            state.occ[v] = id;
                            state.piece_voxels[si].push(v);
                        }
                        if state.in_cur[v] != cur_stamp {
                            state.in_cur[v] = cur_stamp;
                            cur_nodes.push(v);
                        }
                        let pv = state.parent[v] as usize;
                        if pv == v {
                            break;
                        }
                        v = pv;
                    }
                    for &tv in &state.fixed_comps[si][ci] {
                        if state.in_cur[tv] != cur_stamp {
                            state.in_cur[tv] = cur_stamp;
                            cur_nodes.push(tv);
                        }
                    }
                }
            }

            // Grow up to a few optional teeth/voxels for shape variety, and ensure min_piece_voxels.
            let extra_target = if (state.rng.next_u64() & 1) == 0 {
                (state.rng.next_u64() % 4) as usize
            } else {
                0
            };
            let target_len =
                (state.piece_voxels[si].len() + extra_target).max(options.min_piece_voxels);
            while state.piece_voxels[si].len() < target_len {
                let mut pick = None;
                let mut seen = 0usize;
                for &off in &state.slot_voxels[si] {
                    if state.occ[off] == 0 && has_adjacent_with_owner(max, off, &state.occ, id) {
                        seen += 1;
                        if (state.rng.next_u64() as usize) % seen == 0 {
                            pick = Some(off);
                        }
                    }
                }
                if let Some(off) = pick {
                    state.occ[off] = id;
                    state.piece_voxels[si].push(off);
                } else {
                    break;
                }
            }
            if state.piece_voxels[si].len() < options.min_piece_voxels {
                return false;
            }
        } else {
            for &off in &state.slot_voxels[si] {
                if state.occ[off] == 0 && (state.rng.next_u64() % 100) < 35 {
                    state.occ[off] = id;
                    state.piece_voxels[si].push(off);
                }
            }
            while state.piece_voxels[si].len() < options.min_piece_voxels {
                let mut pick = None;
                for &off in &state.slot_voxels[si] {
                    if state.occ[off] == 0 {
                        pick = Some(off);
                        break;
                    }
                }
                let Some(off) = pick else {
                    return false;
                };
                state.occ[off] = id;
                state.piece_voxels[si].push(off);
            }
        }
    }

    // Fill any required overlap voxels, then reduce remaining empty voxels to <= max_empty_ov.
    let mut unassigned: Vec<usize> = Vec::new();
    let mut req_unassigned: Vec<usize> = Vec::new();
    for (bi, &off) in ov_offsets.iter().enumerate() {
        if state.occ[off] == 0 {
            if state.ov_required[bi] {
                req_unassigned.push(off);
            } else {
                unassigned.push(off);
            }
        }
    }

    let assign_pool = |pool: &mut Vec<usize>,
                       target_rem: usize,
                       state: &mut ConstructiveState|
     -> bool {
        let mut changed = true;
        while pool.len() > target_rem && changed {
            changed = false;
            state.rng.shuffle(pool);
            let mut idx = 0;
            while idx < pool.len() && pool.len() > target_rem {
                let off = pool[idx];
                let mask = state.slot_membership[off];
                let mut pick = None;
                let mut seen = 0usize;
                for si in 0..slot_count {
                    if (mask & (1u32 << si)) == 0 {
                        continue;
                    }
                    let id = (si + 1) as u8;
                    if !options.require_connected
                        || has_adjacent_with_owner(max, off, &state.occ, id)
                    {
                        if options.no_overhang_only {
                            state.piece_voxels[si].push(off);
                            let ok = has_no_overhang_offsets(
                                max,
                                &[],
                                &state.piece_voxels[si],
                                &mut state.occ_buf,
                                &mut state.conn_stamp,
                            );
                            state.piece_voxels[si].pop();
                            if !ok {
                                continue;
                            }
                        }
                        seen += 1;
                        if (state.rng.next_u64() as usize) % seen == 0 {
                            pick = Some(si);
                        }
                    }
                }
                if let Some(si) = pick {
                    state.occ[off] = (si + 1) as u8;
                    state.piece_voxels[si].push(off);
                    pool.swap_remove(idx);
                    changed = true;
                } else {
                    idx += 1;
                }
            }
        }
        pool.len() <= target_rem
    };

    if !req_unassigned.is_empty() && !assign_pool(&mut req_unassigned, 0, state) {
        return false;
    }
    if unassigned.len() > max_empty_ov && !assign_pool(&mut unassigned, max_empty_ov, state) {
        return false;
    }
    if options.no_overhang_only {
        for si in 0..slot_count {
            if !has_no_overhang_offsets(
                max,
                &[],
                &state.piece_voxels[si],
                &mut state.occ_buf,
                &mut state.conn_stamp,
            ) {
                return false;
            }
        }
    }
    true
}

#[inline]
fn slices_touch(max: Int3D, a: &[usize], b: &[usize]) -> bool {
    for &u in a {
        let pu = xyz_from_offset(max, u);
        for &v in b {
            let pv = xyz_from_offset(max, v);
            let dist = (pu.x - pv.x).abs() + (pu.y - pv.y).abs() + (pu.z - pv.z).abs();
            if dist == 1 {
                return true;
            }
        }
    }
    false
}

fn try_construct_notchable(
    state: &mut ConstructiveState,
    max: Int3D,
    slot_count: usize,
    slot_fixed: &[Vec<usize>],
    ov_offsets: &[usize],
    max_empty_ov: usize,
    options: &GeneratorOptions,
) -> bool {
    state.occ.fill(0);
    for si in 0..slot_count {
        let id = (si + 1) as u8;
        state.piece_voxels[si].clear();
        for &off in &slot_fixed[si] {
            state.occ[off] = id;
            state.piece_voxels[si].push(off);
        }
    }

    state.rng.shuffle(&mut state.order);
    let mut chosen_opts: Vec<Vec<usize>> = vec![Vec::new(); slot_count];
    let mut kept_ov = Vec::new();

    for ord_i in 0..slot_count {
        let si = state.order[ord_i];
        let id = (si + 1) as u8;
        let slices = &state.notchable_slices.as_ref().unwrap()[si];
        let num_slices = slices.len();
        if num_slices == 0 {
            continue;
        }

        // 1. Collect all non-colliding slice options per slice.
        let mut fitting: Vec<Vec<usize>> = Vec::with_capacity(num_slices);
        for slice_opts in slices {
            let mut f = Vec::new();
            for (oi, opt) in slice_opts.iter().enumerate() {
                if opt.iter().all(|&off| state.occ[off] == 0) {
                    f.push(oi);
                }
            }
            if f.is_empty() {
                return false;
            }
            fitting.push(f);
        }

        let mut best_picks = vec![0usize; num_slices];
        let prefer_min = (state.rng.next_u64() % 10) < 8;

        if options.require_connected && num_slices > 1 {
            // 2. Exact backward reachability DP over consecutive slices so we never walk into a
            // disconnected dead-end while building thin saw-cut spines.
            let mut reachable: Vec<Vec<bool>> = fitting
                .iter()
                .map(|f| vec![false; f.len()])
                .collect();

            // Last slice options are reachable if they touch a fixed voxel (when fixed voxels exist).
            let has_fixed = !slot_fixed[si].is_empty();
            let mut any_last = false;
            for (fi, &oi) in fitting[num_slices - 1].iter().enumerate() {
                let ok = !has_fixed
                    || slices[num_slices - 1][oi]
                        .iter()
                        .any(|&off| has_adjacent_with_owner(max, off, &state.occ, id));
                reachable[num_slices - 1][fi] = ok;
                if ok {
                    any_last = true;
                }
            }
            if !any_last {
                // Fallback when fixed voxels don't directly touch the last slice.
                for r in &mut reachable[num_slices - 1] {
                    *r = true;
                }
            }

            for s in (0..num_slices - 1).rev() {
                for (fi, &oi) in fitting[s].iter().enumerate() {
                    let opt_a = &slices[s][oi];
                    let mut ok = false;
                    for (fj, &oj) in fitting[s + 1].iter().enumerate() {
                        if reachable[s + 1][fj] && slices_touch(max, opt_a, &slices[s + 1][oj]) {
                            ok = true;
                            break;
                        }
                    }
                    reachable[s][fi] = ok;
                }
            }

            // 3. Walk forward picking a connected path (strongly favoring thin slices so later
            // slots have room to cross without colliding).
            let mut valid_cur: Vec<usize> = Vec::new();
            kept_ov.clear();
            for s in 0..num_slices {
                valid_cur.clear();
                for (fi, &oi) in fitting[s].iter().enumerate() {
                    if !reachable[s][fi] {
                        continue;
                    }
                    let opt = &slices[s][oi];
                    let connects = if s == 0 {
                        !has_fixed
                            || opt
                                .iter()
                                .any(|&off| has_adjacent_with_owner(max, off, &state.occ, id))
                    } else {
                        slices_touch(max, &slices[s - 1][best_picks[s - 1]], opt)
                    };
                    if connects {
                        valid_cur.push(oi);
                    }
                }
                if valid_cur.is_empty() {
                    // Fallback to any reachable option in this slice if fixed-start assumption differed.
                    for (fi, &oi) in fitting[s].iter().enumerate() {
                        if reachable[s][fi] {
                            valid_cur.push(oi);
                        }
                    }
                }
                if valid_cur.is_empty() {
                    return false;
                }

                let pick_oi = if prefer_min {
                    let min_sz = valid_cur
                        .iter()
                        .map(|&oi| slices[s][oi].len())
                        .min()
                        .unwrap_or(0);
                    // Usually keep a minimal 1-voxel-thick saw-cut slice (leaving room to cross
                    // and slide); occasionally allow a +1 tooth for interlocking variety.
                    let max_sz = if (state.rng.next_u64() % 100) < 15 {
                        min_sz + 1
                    } else {
                        min_sz
                    };
                    let mut pick = valid_cur[0];
                    let mut seen = 0usize;
                    for &oi in &valid_cur {
                        if slices[s][oi].len() <= max_sz {
                            seen += 1;
                            if (state.rng.next_u64() as usize) % seen == 0 {
                                pick = oi;
                            }
                        }
                    }
                    pick
                } else {
                    valid_cur[(state.rng.next_u64() as usize) % valid_cur.len()]
                };
                best_picks[s] = pick_oi;
                kept_ov.extend_from_slice(&slices[s][pick_oi]);
            }

            if slot_fixed[si].len() + kept_ov.len() < options.min_piece_voxels
                || !is_connected_offsets(
                    max,
                    &slot_fixed[si],
                    &kept_ov,
                    &mut state.occ_buf,
                    &mut state.conn_queue,
                    &mut state.conn_stamp,
                )
                || (options.no_overhang_only
                    && !has_no_overhang_offsets(
                        max,
                        &slot_fixed[si],
                        &kept_ov,
                        &mut state.occ_buf,
                        &mut state.conn_stamp,
                    ))
            {
                return false;
            }
        } else {
            kept_ov.clear();
            for s in 0..num_slices {
                let oi = fitting[s][(state.rng.next_u64() as usize) % fitting[s].len()];
                best_picks[s] = oi;
                kept_ov.extend_from_slice(&slices[s][oi]);
            }
            if slot_fixed[si].len() + kept_ov.len() < options.min_piece_voxels {
                return false;
            }
            if options.require_connected
                && !is_connected_offsets(
                    max,
                    &slot_fixed[si],
                    &kept_ov,
                    &mut state.occ_buf,
                    &mut state.conn_queue,
                    &mut state.conn_stamp,
                )
            {
                return false;
            }
            if options.no_overhang_only
                && !has_no_overhang_offsets(
                    max,
                    &slot_fixed[si],
                    &kept_ov,
                    &mut state.occ_buf,
                    &mut state.conn_stamp,
                )
            {
                return false;
            }
        }

        chosen_opts[si] = best_picks;
        for &off in &kept_ov {
            state.occ[off] = id;
            state.piece_voxels[si].push(off);
        }
    }

    // Upgrade slice choices if required voxels are empty or total empty exceeds `max_empty_ov`.
    let mut unassigned: Vec<usize> = Vec::new();
    let mut req_unassigned: Vec<usize> = Vec::new();
    for (bi, &off) in ov_offsets.iter().enumerate() {
        if state.occ[off] == 0 {
            if state.ov_required[bi] {
                req_unassigned.push(off);
            } else {
                unassigned.push(off);
            }
        }
    }

    let try_upgrade_for = |target_off: usize,
                           chosen_opts: &mut [Vec<usize>],
                           state: &mut ConstructiveState|
     -> bool {
        let mask = state.slot_membership[target_off];
        let mut cands: Vec<(usize, usize, usize)> = Vec::new();
        for si in 0..slot_count {
            if (mask & (1u32 << si)) == 0 {
                continue;
            }
            let s_idx = state.notchable_slice_of.as_ref().unwrap()[si][target_off];
            if s_idx == u16::MAX {
                continue;
            }
            let s = s_idx as usize;
            let cur_oi = chosen_opts[si][s];
            let slice_opts = &state.notchable_slices.as_ref().unwrap()[si][s];
            let cur_opt = &slice_opts[cur_oi];
            let id = (si + 1) as u8;
            for (oi, opt) in slice_opts.iter().enumerate() {
                if oi == cur_oi || opt.len() <= cur_opt.len() || !opt.contains(&target_off) {
                    continue;
                }
                if !cur_opt.iter().all(|v| opt.contains(v)) {
                    continue;
                }
                if opt
                    .iter()
                    .all(|&v| state.occ[v] == 0 || state.occ[v] == id)
                {
                    cands.push((si, s, oi));
                }
            }
        }
        if cands.is_empty() {
            return false;
        }
        state.rng.shuffle(&mut cands);
        for (si, s, new_oi) in cands {
            let id = (si + 1) as u8;
            let new_opt = state.notchable_slices.as_ref().unwrap()[si][s][new_oi].clone();
            let mut added = Vec::new();
            for &v in &new_opt {
                if state.occ[v] == 0 {
                    added.push(v);
                }
            }
            if added.is_empty() {
                continue;
            }
            for &v in &added {
                state.occ[v] = id;
                state.piece_voxels[si].push(v);
            }
            if (!options.require_connected
                || is_connected_offsets(
                    max,
                    &state.piece_voxels[si],
                    &[],
                    &mut state.occ_buf,
                    &mut state.conn_queue,
                    &mut state.conn_stamp,
                ))
                && (!options.no_overhang_only
                    || has_no_overhang_offsets(
                        max,
                        &state.piece_voxels[si],
                        &[],
                        &mut state.occ_buf,
                        &mut state.conn_stamp,
                    ))
            {
                chosen_opts[si][s] = new_oi;
                return true;
            }
            for &v in &added {
                state.occ[v] = 0;
            }
            let new_len = state.piece_voxels[si].len() - added.len();
            state.piece_voxels[si].truncate(new_len);
        }
        false
    };

    for &off in &req_unassigned {
        if state.occ[off] == 0 && !try_upgrade_for(off, &mut chosen_opts, state) {
            return false;
        }
    }
    let mut cur_empty = unassigned.iter().filter(|&&o| state.occ[o] == 0).count();
    if cur_empty > max_empty_ov {
        state.rng.shuffle(&mut unassigned);
        let mut changed = true;
        while cur_empty > max_empty_ov && changed {
            changed = false;
            for &off in &unassigned {
                if cur_empty <= max_empty_ov {
                    break;
                }
                if state.occ[off] == 0 && try_upgrade_for(off, &mut chosen_opts, state) {
                    cur_empty = unassigned.iter().filter(|&&o| state.occ[o] == 0).count();
                    changed = true;
                }
            }
        }
        if cur_empty > max_empty_ov {
            return false;
        }
    }
    true
}

/// Check whether the piece formed by `fixed ∪ kept_ov` can be 3D printed flat on a build plate
/// without overhangs (at least one of the 6 axis-aligned directions `-X/+X/-Y/+Y/-Z/+Z` facing
/// the build plate has every voxel either on the piece's base plane or supported by an adjacent
/// voxel of the same piece directly below it).
fn has_no_overhang_offsets(
    max: Int3D,
    fixed: &[usize],
    kept_ov: &[usize],
    occ: &mut [u32],
    stamp: &mut u32,
) -> bool {
    let total_voxels = fixed.len() + kept_ov.len();
    if total_voxels <= 1 {
        return true;
    }
    *stamp = stamp.wrapping_add(1);
    if *stamp == 0 {
        occ.fill(0);
        *stamp = 1;
    }
    let mark = *stamp << 1;

    let (mut min_x, mut min_y, mut min_z) = (i16::MAX, i16::MAX, i16::MAX);
    let (mut max_x, mut max_y, mut max_z) = (i16::MIN, i16::MIN, i16::MIN);
    for &off in fixed.iter().chain(kept_ov.iter()) {
        occ[off] = mark;
        let p = xyz_from_offset(max, off);
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
        min_z = min_z.min(p.z);
        max_z = max_z.max(p.z);
    }

    let stride_y = max.x as usize;
    let stride_z = (max.x as usize) * (max.y as usize);
    // bit 0: -X, bit 1: +X, bit 2: -Y, bit 3: +Y, bit 4: -Z, bit 5: +Z
    let mut ok_mask: u8 = 0b11_1111;
    for &off in fixed.iter().chain(kept_ov.iter()) {
        let p = xyz_from_offset(max, off);
        if (ok_mask & 1) != 0 && p.x > min_x && occ[off - 1] != mark {
            ok_mask &= !1;
        }
        if (ok_mask & 2) != 0 && p.x < max_x && occ[off + 1] != mark {
            ok_mask &= !2;
        }
        if (ok_mask & 4) != 0 && p.y > min_y && occ[off - stride_y] != mark {
            ok_mask &= !4;
        }
        if (ok_mask & 8) != 0 && p.y < max_y && occ[off + stride_y] != mark {
            ok_mask &= !8;
        }
        if (ok_mask & 16) != 0 && p.z > min_z && occ[off - stride_z] != mark {
            ok_mask &= !16;
        }
        if (ok_mask & 32) != 0 && p.z < max_z && occ[off + stride_z] != mark {
            ok_mask &= !32;
        }
        if ok_mask == 0 {
            return false;
        }
    }
    ok_mask != 0
}

fn is_connected_offsets(
    max: Int3D,
    fixed: &[usize],
    kept_ov: &[usize],
    occ: &mut [u32],
    queue: &mut Vec<usize>,
    stamp: &mut u32,
) -> bool {
    let total_voxels = fixed.len() + kept_ov.len();
    if total_voxels <= 1 {
        return true;
    }
    *stamp = stamp.wrapping_add(1);
    if *stamp == 0 {
        occ.fill(0);
        *stamp = 1;
    }
    let st = *stamp;
    let mark = st << 1;
    let seen = mark | 1;

    for &off in fixed {
        occ[off] = mark;
    }
    for &off in kept_ov {
        occ[off] = mark;
    }

    let start = fixed.first().copied().unwrap_or_else(|| kept_ov[0]);
    queue.clear();
    queue.push(start);
    occ[start] = seen;
    let mut visited = 1usize;

    let mx = max.x;
    let my = max.y;
    let mz = max.z;
    let mut head = 0usize;
    while head < queue.len() {
        let cur = queue[head];
        head += 1;
        let p = xyz_from_offset(max, cur);
        for (dx, dy, dz) in [
            (1i16, 0i16, 0i16),
            (-1, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (0, 0, 1),
            (0, 0, -1),
        ] {
            let nx = p.x + dx;
            let ny = p.y + dy;
            let nz = p.z + dz;
            if nx < 0 || nx >= mx || ny < 0 || ny >= my || nz < 0 || nz >= mz {
                continue;
            }
            let noff = offset_for_max(max, Int3D::new(nx, ny, nz));
            if occ[noff] == mark {
                occ[noff] = seen;
                visited += 1;
                if visited == total_voxels {
                    return true;
                }
                queue.push(noff);
            }
        }
    }
    false
}

/// Mutate a tournament-selected high-level constructive elite by editing 1-3 overlap voxels
/// (for non-notchable) or re-slicing 1 slot (for notchable) while preserving connectivity,
/// required `edge` voxels (`required_mask`), and `max_empty_ov`. Returns `(succeeded, parent_level)`.
fn try_mutate_constructive(
    state: &mut ConstructiveState,
    max: Int3D,
    slot_count: usize,
    slot_fixed: &[Vec<usize>],
    ov_offsets: &[usize],
    max_empty_ov: usize,
    options: &GeneratorOptions,
) -> (bool, usize) {
    let elen = state.elite.len();
    if elen == 0 || ov_offsets.is_empty() {
        return (false, 0);
    }
    let mut best_ei = (state.rng.next_u64() as usize) % elen;
    for _ in 0..2 {
        let cand = (state.rng.next_u64() as usize) % elen;
        let cand_key = elite_score_key(
            options.sort_by,
            state.elite[cand].level,
            state.elite[cand].moves,
            state.elite[cand].faces,
        );
        let best_key = elite_score_key(
            options.sort_by,
            state.elite[best_ei].level,
            state.elite[best_ei].moves,
            state.elite[best_ei].faces,
        );
        if cand_key > best_key {
            best_ei = cand;
        }
    }
    let parent_lvl = primary_sort_metric(
        options.sort_by,
        state.elite[best_ei].level,
        state.elite[best_ei].moves,
    );
    state.occ.copy_from_slice(&state.elite[best_ei].occ);

    if options.notchable_only {
        // Re-choose saw-cut slices for 1 random slot against the other slots' fixed occupancy.
        let Some(ref all_slices) = state.notchable_slices else {
            return (false, parent_lvl);
        };
        let si = (state.rng.next_u64() as usize) % slot_count;
        let color = (si + 1) as u8;
        for &off in ov_offsets {
            if state.occ[off] == color {
                state.occ[off] = 0;
            }
        }
        let slices = &all_slices[si];
        for slice_opts in slices {
            let mut picked: Option<usize> = None;
            let mut seen = 0u64;
            for (oi, opt) in slice_opts.iter().enumerate() {
                if opt.iter().all(|&off| state.occ[off] == 0) {
                    seen += 1;
                    if seen == 1 || state.rng.next_u64() % seen == 0 {
                        picked = Some(oi);
                    }
                }
            }
            let Some(oi) = picked else {
                return (false, parent_lvl);
            };
            for &off in &slice_opts[oi] {
                state.occ[off] = color;
            }
        }
    } else {
        let clean_chance = if state.seed_elite.is_some() { 40 } else { 20 };
        let do_cleanup = state.rng.next_u64() % 100 < clean_chance;
        let ov_len = ov_offsets.len();
        if do_cleanup {
            // Face-reducing cleanup mutation: fill a hole/dent next to >=2 same-piece neighbors,
            // transfer a protruding voxel to an adjacent piece with more neighbors, or trim a
            // 1-neighbor bump to reduce exposed faces and smooth notches.
            let mut applied = false;
            for _ in 0..8 {
                let bi = (state.rng.next_u64() as usize) % ov_len;
                let off = ov_offsets[bi];
                let mask = state.slot_membership[off];
                if mask == 0 {
                    continue;
                }
                let cur = state.occ[off];
                let cur_n = if cur != 0 {
                    count_adjacent_with_owner(max, off, &state.occ, cur)
                } else {
                    0
                };
                let mut best_c = cur;
                let mut best_gain: i32 = 0;
                // Option A: assign `off` to an eligible piece `c != cur` with strictly more
                // neighbors (filling a hole/dent or smoothing a step).
                let mut m = mask;
                while m != 0 {
                    let si = m.trailing_zeros() as usize;
                    m &= m - 1;
                    let c = (si + 1) as u8;
                    if c == cur {
                        continue;
                    }
                    let cn = count_adjacent_with_owner(max, off, &state.occ, c);
                    // Adding a voxel with `cn` neighbors changes faces by `6 - 2*cn`;
                    // removing `cur` with `cur_n` neighbors changes faces by `2*cur_n - 6`.
                    let gain = if cur == 0 {
                        (cn as i32) * 2 - 4 // >= 2 neighbors fills a dent cleanly
                    } else {
                        ((cn as i32) - (cur_n as i32)) * 2
                    };
                    if cn > 0 && gain > best_gain {
                        best_gain = gain;
                        best_c = c;
                    }
                }
                // Option B: if `cur` is a thin 1-neighbor dangling protrusion, carving it saves 4 faces.
                let allow_zero = options.allow_empty && !state.ov_required[bi];
                if allow_zero && cur != 0 && cur_n <= 1 {
                    let carve_gain = 6 - (cur_n as i32) * 2;
                    if carve_gain > best_gain {
                        best_gain = carve_gain;
                        best_c = 0;
                    }
                }
                if best_c != cur && best_gain > 0 {
                    state.occ[off] = best_c;
                    applied = true;
                    break;
                }
            }
            if !applied {
                // Fallback to a single exploratory edit if no immediate face-reducing move hit.
                let bi = (state.rng.next_u64() as usize) % ov_len;
                let off = ov_offsets[bi];
                let mask = state.slot_membership[off];
                if mask != 0 {
                    let cur = state.occ[off];
                    let allow_zero = options.allow_empty && !state.ov_required[bi];
                    let mut candidates = [0u8; MAX_PIECES + 1];
                    let mut clen = 0usize;
                    if allow_zero && cur != 0 {
                        candidates[clen] = 0;
                        clen += 1;
                    }
                    let mut m = mask;
                    while m != 0 {
                        let si = m.trailing_zeros() as usize;
                        m &= m - 1;
                        let c = (si + 1) as u8;
                        if c != cur {
                            candidates[clen] = c;
                            clen += 1;
                        }
                    }
                    if clen > 0 {
                        state.occ[off] = candidates[(state.rng.next_u64() as usize) % clen];
                    }
                }
            }
        } else {
            // Apply 1-3 random overlap voxel edits (fill / transfer / carve) to explore higher levels.
            let edits = 1 + ((state.rng.next_u64() as usize) % 3);
            for _ in 0..edits {
                let bi = (state.rng.next_u64() as usize) % ov_len;
                let off = ov_offsets[bi];
                let mask = state.slot_membership[off];
                if mask == 0 {
                    continue;
                }
                let cur = state.occ[off];
                let allow_zero = options.allow_empty && !state.ov_required[bi];
                let mut candidates = [0u8; MAX_PIECES + 1];
                let mut clen = 0usize;
                if allow_zero && cur != 0 {
                    candidates[clen] = 0;
                    clen += 1;
                }
                let mut m = mask;
                while m != 0 {
                    let si = m.trailing_zeros() as usize;
                    m &= m - 1;
                    let c = (si + 1) as u8;
                    if c != cur {
                        candidates[clen] = c;
                        clen += 1;
                    }
                }
                if clen > 0 {
                    let pick = candidates[(state.rng.next_u64() as usize) % clen];
                    state.occ[off] = pick;
                }
            }
        }
    }

    // Verify required overlap voxels and empty voxel cap.
    let mut empty = 0usize;
    for (bi, &off) in ov_offsets.iter().enumerate() {
        if state.occ[off] == 0 {
            if state.ov_required[bi] {
                return (false, parent_lvl);
            }
            empty += 1;
            if empty > max_empty_ov {
                return (false, parent_lvl);
            }
        }
    }

    // Rebuild `piece_voxels` and verify connectivity + min_piece_voxels.
    for si in 0..slot_count {
        state.piece_voxels[si].clear();
        state.piece_voxels[si].extend_from_slice(&slot_fixed[si]);
    }
    for &off in ov_offsets {
        let c = state.occ[off];
        if c >= 1 && (c as usize) <= slot_count {
            state.piece_voxels[(c - 1) as usize].push(off);
        }
    }
    for si in 0..slot_count {
        if state.piece_voxels[si].len() < options.min_piece_voxels {
            return (false, parent_lvl);
        }
        if options.require_connected
            && !is_connected_offsets(
                max,
                &[],
                &state.piece_voxels[si],
                &mut state.occ_buf,
                &mut state.conn_queue,
                &mut state.conn_stamp,
            )
        {
            return (false, parent_lvl);
        }
        if options.no_overhang_only
            && !has_no_overhang_offsets(
                max,
                &[],
                &state.piece_voxels[si],
                &mut state.occ_buf,
                &mut state.conn_stamp,
            )
        {
            return (false, parent_lvl);
        }
    }
    (true, parent_lvl)
}

/// Count how many of the 6 orthogonal neighbors of `off` belong to `owner` inside `occ`.
#[inline]
fn count_adjacent_with_owner(max: Int3D, off: usize, occ: &[u8], owner: u8) -> usize {
    let p = xyz_from_offset(max, off);
    let mut cnt = 0usize;
    for &(dx, dy, dz) in &DIRS_6 {
        let (nx, ny, nz) = (p.x + dx, p.y + dy, p.z + dz);
        if nx >= 0 && ny >= 0 && nz >= 0 && nx < max.x && ny < max.y && nz < max.z {
            if occ[offset_for_max(max, Int3D::new(nx, ny, nz))] == owner {
                cnt += 1;
            }
        }
    }
    cnt
}

/// Match piece IDs present in `sol_grid` one-to-one onto `slot_voxels` (bipartite perfect matching,
/// trying identity order first) and return a slot-indexed occupancy buffer `occ[off] = slot_idx + 1`.
fn match_solution_to_slots(
    sol_grid: &VoxelGrid,
    slot_voxels: &[Vec<usize>],
    max: Int3D,
    cage: Option<&VoxelGrid>,
) -> Result<Vec<u8>, String> {
    if sol_grid.max != max {
        return Err(format!(
            "Starting solution dimensions ({}×{}×{}) do not match placement frame ({}×{}×{}).",
            sol_grid.max.x, sol_grid.max.y, sol_grid.max.z, max.x, max.y, max.z
        ));
    }
    let total = VoxelGrid::calc_size(max);
    let slot_count = slot_voxels.len();

    // Collect distinct piece IDs present in `sol_grid`.
    let mut pid_voxels: Vec<(u8, Vec<usize>)> = Vec::new();
    let mut pid_to_idx = [usize::MAX; MAX_PIECES + 1];
    for (off, &v) in sol_grid.data.iter().enumerate() {
        if v == 0 || (v as usize) > MAX_PIECES {
            continue;
        }
        if cage.is_some_and(|cg| cg.data[off] != 0) {
            return Err(format!(
                "Starting solution piece #{v} overlaps the immovable cage."
            ));
        }
        let idx = if pid_to_idx[v as usize] == usize::MAX {
            let i = pid_voxels.len();
            pid_to_idx[v as usize] = i;
            pid_voxels.push((v, Vec::new()));
            i
        } else {
            pid_to_idx[v as usize]
        };
        pid_voxels[idx].1.push(off);
    }

    if pid_voxels.len() != slot_count {
        return Err(format!(
            "Starting solution has {} piece(s), but there are {} placement volume(s).",
            pid_voxels.len(),
            slot_count
        ));
    }

    // Build slot membership lookup.
    let mut slot_mask = vec![0u32; total];
    for (si, vs) in slot_voxels.iter().enumerate() {
        let bit = 1u32 << si;
        for &off in vs {
            slot_mask[off] |= bit;
        }
    }

    // Compatible slots mask for each piece in `pid_voxels`.
    let mut compat: Vec<u32> = Vec::with_capacity(slot_count);
    for (pid, vs) in &pid_voxels {
        let mut allowed = if slot_count == 32 {
            u32::MAX
        } else {
            (1u32 << slot_count) - 1
        };
        for &off in vs {
            allowed &= slot_mask[off];
        }
        if allowed == 0 {
            return Err(format!(
                "Starting solution piece #{pid} does not fit inside any placement volume. Generate placements from this solution or enlarge the placement volumes."
            ));
        }
        compat.push(allowed);
    }

    // Fast identity check: if `pid == si + 1` fits for every piece, use it directly.
    let mut piece_to_slot = vec![usize::MAX; slot_count];
    let identity_ok = pid_voxels.iter().enumerate().all(|(pi, &(pid, _))| {
        let si = (pid as usize).saturating_sub(1);
        si < slot_count && (compat[pi] & (1u32 << si)) != 0
    });
    if identity_ok {
        for (pi, &(pid, _)) in pid_voxels.iter().enumerate() {
            piece_to_slot[pi] = (pid as usize) - 1;
        }
    } else {
        // Augmenting-path bipartite matching (`slot_count <= 32`).
        let mut slot_owner = vec![usize::MAX; slot_count];
        fn augment(
            u: usize,
            compat: &[u32],
            slot_owner: &mut [usize],
            visited: &mut [bool],
        ) -> bool {
            let mut m = compat[u];
            while m != 0 {
                let s = m.trailing_zeros() as usize;
                m &= m - 1;
                if visited[s] {
                    continue;
                }
                visited[s] = true;
                if slot_owner[s] == usize::MAX
                    || augment(slot_owner[s], compat, slot_owner, visited)
                {
                    slot_owner[s] = u;
                    return true;
                }
            }
            false
        }
        for u in 0..slot_count {
            let mut visited = vec![false; slot_count];
            if !augment(u, &compat, &mut slot_owner, &mut visited) {
                return Err(
                    "Starting solution pieces cannot be matched one-to-one to the placement volumes."
                        .to_string(),
                );
            }
        }
        for (s, &u) in slot_owner.iter().enumerate() {
            piece_to_slot[u] = s;
        }
    }

    let mut occ = vec![0u8; total];
    for (pi, &(_, ref vs)) in pid_voxels.iter().enumerate() {
        let color = (piece_to_slot[pi] + 1) as u8;
        for &off in vs {
            occ[off] = color;
        }
    }
    Ok(occ)
}

/// Evaluate baseline `(level, moves, faces)` for a slot-mapped starting solution occupancy grid.
fn evaluate_seed_occ_baseline(
    occ: &[u8],
    max: Int3D,
    slot_count: usize,
    disassemble_only: bool,
    direct_analysis: &mut AnalysisResult,
    direct_placements: &[PiecePlacement],
    disasm: &mut Disassembler,
) -> (usize, usize, usize) {
    let faces = count_grid_slice_faces(max, occ);
    if !disassemble_only {
        return (0, 0, faces);
    }
    for si in 0..slot_count {
        let id = (si + 1) as u8;
        let mut g = VoxelGrid::new(max);
        for (off, &v) in occ.iter().enumerate() {
            if v == id {
                g.data[off] = 1;
            }
        }
        let ro = RotationOffsets::new(&g, max, 0, 0);
        direct_analysis.pieces[si].block_count = ro.offsets.len();
        direct_analysis.pieces[si].rotations[0] = Some(ro);
    }
    let mut dummy_stats = PuzzleStats::default();
    let maybe_sh = disasm.disassemble(direct_analysis, direct_placements, slot_count, &mut dummy_stats);
    for si in 0..slot_count {
        direct_analysis.pieces[si].rotations[0] = None;
    }
    if let Some(sh) = maybe_sh {
        let dl = disassembly_level_of_shifts(&sh, max);
        (dl.first_separation, dl.total_moves, faces)
    } else {
        (0, 0, faces)
    }
}

/// Fast canonical key for deduplicating generated assemblies regardless of piece numbering
/// (checks all 48 octahedral symmetries — 24 proper rotations + 24 mirror reflections — and sorts
/// normalized piece shapes so rotated and chiral mirror-twin puzzles collapse to one entry).
fn canonical_piece_set_key(grid: &VoxelGrid, piece_count: usize) -> Vec<u8> {
    let max = grid.max;
    let rot_max = max;
    let mut piece_pts: Vec<Vec<Int3D>> = vec![Vec::new(); piece_count];
    for z in 0..max.z {
        for y in 0..max.y {
            for x in 0..max.x {
                let v = grid.get(x, y, z);
                if v >= 1 && (v as usize) <= piece_count {
                    piece_pts[(v - 1) as usize].push(Int3D::new(x, y, z));
                }
            }
        }
    }

    let mut best: Option<Vec<u8>> = None;
    let mut shape_keys: Vec<Vec<(i16, i16, i16)>> = Vec::with_capacity(piece_count);
    for mirror in [false, true] {
        for rot in 0..24u8 {
            shape_keys.clear();
            for pts in &piece_pts {
                if pts.is_empty() {
                    continue;
                }
                let mut min_x = i16::MAX;
                let mut min_y = i16::MAX;
                let mut min_z = i16::MAX;
                let mut rpts = Vec::with_capacity(pts.len());
                for &p in pts {
                    let (np, _) = do_rot(rot, p, rot_max);
                    let nx = if mirror { -np.x } else { np.x };
                    min_x = min_x.min(nx);
                    min_y = min_y.min(np.y);
                    min_z = min_z.min(np.z);
                    rpts.push((nx, np.y, np.z));
                }
                for t in &mut rpts {
                    t.0 -= min_x;
                    t.1 -= min_y;
                    t.2 -= min_z;
                }
                rpts.sort_unstable();
                shape_keys.push(rpts);
            }
            shape_keys.sort();
            let mut encoded = Vec::with_capacity(128);
            for sk in &shape_keys {
                encoded.push(sk.len() as u8);
                for &(x, y, z) in sk {
                    encoded.push(x as u8);
                    encoded.push(y as u8);
                    encoded.push(z as u8);
                }
            }
            if best.as_ref().is_none_or(|b| encoded < *b) {
                best = Some(encoded);
            }
        }
    }
    best.unwrap_or_default()
}

/// Quality tie-breaker when replacing a representative in the same piece-set or canonical move family:
/// orders by `sort_by` (`HighestLevel` or `HighestTotalMoves`), then uniqueness status
/// (`Unique > No easier > unverified`), then fewer exposed piece faces (cleanest geometry), then more filled voxels.
pub fn solution_quality_key_by(
    sol: &PuzzleSolution,
    sort_by: GeneratorSortBy,
) -> (usize, usize, u8, std::cmp::Reverse<usize>, usize) {
    let uniq_tier = match sol.uniqueness {
        Some(u) if u.is_unique_assembly => 2,
        Some(u) if u.has_no_easier_solution => 1,
        _ => 0,
    };
    let lvl = first_piece_shift_level(sol);
    let moves = sol.shifts.len();
    let (primary, secondary) = match sort_by {
        GeneratorSortBy::HighestLevel => (lvl, moves),
        GeneratorSortBy::HighestTotalMoves => (moves, lvl),
    };
    (
        primary,
        secondary,
        uniq_tier,
        std::cmp::Reverse(solution_piece_faces(&sol.grid)),
        sol.grid.count_nonzero(),
    )
}

/// Quality tie-breaker (default `HighestLevel` ordering).
pub fn solution_quality_key(
    sol: &PuzzleSolution,
) -> (usize, usize, u8, std::cmp::Reverse<usize>, usize) {
    solution_quality_key_by(sol, GeneratorSortBy::HighestLevel)
}

/// Canonical signature of a disassembly move sequence, invariant under all 48 3D
/// rotations/reflections of `(X, Y, Z)`, arbitrary piece renumbering, and arbitrary free-exit
/// directions/ordering at the end of disassembly.
///
/// Used when `diverse_moves_only` is enabled to collapse puzzles that share the exact same
/// disassembly mechanics (such as 1-voxel decorative cousins around the same hill-climb peak).
pub fn canonical_move_signature(shifts: &[ShiftEntry]) -> Vec<u8> {
    let mut raw_moves: Vec<(usize, i16, &[u8])> = Vec::with_capacity(shifts.len());
    for sh in shifts {
        let d = [sh.delta.x, sh.delta.y, sh.delta.z];
        let Some((a, val)) = d.into_iter().enumerate().find(|&(_, v)| v != 0) else {
            continue;
        };
        raw_moves.push((a, val, sh.pieces.as_slice()));
    }

    if raw_moves.is_empty() {
        return Vec::new();
    }

    // Trailing single-piece free exits (`|d| >= 25`, `pieces.len() == 1`) after the final
    // mechanical stage have arbitrary piece-ID ordering and axis/sign chosen by `Disassembler`.
    // Keep all moves up through the last internal shift (+ its immediately following separation
    // exit) or last multi-piece split, and encode `total_moves` separately.
    let total_moves = raw_moves.len();
    let keep_len = match raw_moves
        .iter()
        .rposition(|&(_, val, pcs)| val.abs() < 25 || pcs.len() > 1)
    {
        Some(lm) => {
            if raw_moves[lm].1.abs() < 25 && lm + 1 < total_moves {
                lm + 2
            } else {
                lm + 1
            }
        }
        None => 1,
    };

    let mut axis_map = [u8::MAX; 3];
    let mut axis_sign = [0i16; 3];
    let mut next_axis = 0u8;
    let mut active_moves: Vec<(u8, i16, &[u8])> = Vec::with_capacity(keep_len);
    let mut seen_pieces: Vec<u8> = Vec::new();

    for &(a, val, pcs) in &raw_moves[..keep_len] {
        if axis_map[a] == u8::MAX {
            axis_map[a] = next_axis;
            axis_sign[a] = if val > 0 { 1 } else { -1 };
            next_axis += 1;
        }
        let ca = axis_map[a];
        // Any shift magnitude >= 25 (above MAX_DIM = 24) is an exit shift; normalize to
        // unsigned OUT_OF_PUZ_POS so arbitrary free-exit signs (+/-41 vs +/-42) match identically.
        let cd = if val.abs() > crate::MAX_DIM as i16 {
            OUT_OF_PUZ_POS
        } else {
            val * axis_sign[a]
        };
        for &p in pcs {
            if !seen_pieces.contains(&p) {
                seen_pieces.push(p);
            }
        }
        active_moves.push((ca, cd, pcs));
    }

    let mut piece_sigs: Vec<(Vec<u16>, u8)> = seen_pieces
        .iter()
        .map(|&p| {
            let mut pat = Vec::with_capacity(active_moves.len());
            for (mi, &(_, _, pcs)) in active_moves.iter().enumerate() {
                if pcs.contains(&p) {
                    pat.push(mi as u16);
                }
            }
            (pat, p)
        })
        .collect();
    piece_sigs.sort_by(|a, b| a.0.cmp(&b.0));

    let mut pid_map = [0u8; MAX_PIECES + 2];
    for (canon_id, (_, raw_p)) in piece_sigs.iter().enumerate() {
        let idx = *raw_p as usize;
        if idx < pid_map.len() {
            pid_map[idx] = canon_id as u8;
        }
    }

    let mut out = Vec::with_capacity(active_moves.len() * 6 + 4);
    out.extend_from_slice(&(total_moves as u16).to_le_bytes());
    out.extend_from_slice(&(active_moves.len() as u16).to_le_bytes());
    let mut cpcs = Vec::with_capacity(MAX_PIECES);
    for (ca, cd, pcs) in active_moves {
        out.push(ca);
        out.extend_from_slice(&cd.to_le_bytes());
        cpcs.clear();
        for &p in pcs {
            let idx = p as usize;
            let cid = if idx < pid_map.len() { pid_map[idx] } else { p };
            cpcs.push(cid);
        }
        cpcs.sort_unstable();
        out.push(cpcs.len() as u8);
        out.extend_from_slice(&cpcs);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notchable_limit_is_configurable_and_large_empty_voxels_supported() {
        // Two perpendicular intersecting 2x2 bars in an 8x6x4 grid:
        // Bar 1 spans x=0..8, y=2..4, z=1..3 (fixed ends + 4 overlap slices in x=2..6, 9^4 = 6,561 combos).
        // Bar 2 spans x=2..6, y=0..6, z=1..3 (overlapping Bar 1 across 4x2x2 = 16 voxels).
        let max = Int3D::new(8, 6, 4);
        let mut p1 = VoxelGrid::new(max);
        let mut p2 = VoxelGrid::new(max);
        let mut res = VoxelGrid::new(max);
        for x in 0..8 {
            for y in 2..4 {
                for z in 1..3 {
                    p1.set(x, y, z, 1);
                    res.set(x, y, z, 1);
                }
            }
        }
        for x in 2..6 {
            for y in 0..6 {
                for z in 1..3 {
                    p2.set(x, y, z, 2);
                    res.set(x, y, z, 1);
                }
            }
        }
        let mut puzzle = Puzzle::new();
        puzzle.result = res;
        puzzle.placement_volumes = vec![p1, p2];

        // In explicit Exhaustive mode, a tight notchable limit should cleanly reject with an informative error.
        let tight_exhaustive = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            max_notchable_combinations: 1_000,
            ..Default::default()
        };
        let err = match IncrementalGenerator::new(&puzzle, tight_exhaustive) {
            Ok(_) => panic!("expected tight notchable limit to fail in Exhaustive mode"),
            Err(e) => e,
        };
        assert!(
            err.contains("notchable combinations"),
            "unexpected error: {err}"
        );

        // In Auto / HillClimb / Sampled modes, exceeding max_notchable_combinations automatically
        // switches to low-RAM constructive notchable search instead of blocking with an error.
        puzzle.clear_must_contain();
        let tight_auto = GeneratorOptions {
            search_mode: GeneratorSearchMode::Auto,
            allow_empty: true,
            max_empty_voxels: 64,
            max_notchable_combinations: 1_000,
            max_saved: 5,
            ..Default::default()
        };
        let mut gen_auto = IncrementalGenerator::new(&puzzle, tight_auto)
            .expect("Auto mode should fall back to constructive notchable search");
        assert!(gen_auto.is_constructive());
        let _ = gen_auto.step_budget(200);
        assert!(gen_auto.stats.checked > 0);

        // Raising max_notchable_combinations (>4,096 exercises lazy RotationOffsets caching)
        // and max_empty_voxels (>32) succeeds and steps cleanly.
        let raised = GeneratorOptions {
            allow_empty: true,
            max_empty_voxels: 64,
            max_notchable_combinations: 100_000,
            max_saved: 5,
            ..Default::default()
        };
        let mut gen = IncrementalGenerator::new(&puzzle, raised)
            .expect("raised notchable limit should initialize");
        let _ = gen.step_budget(200);
        assert!(gen.stats.checked > 0);
    }

    #[test]
    fn workload_warning_triggers_on_large_non_notchable_overlap() {
        let max = Int3D::new(8, 6, 4);
        let mut p1 = VoxelGrid::new(max);
        let mut p2 = VoxelGrid::new(max);
        let mut res = VoxelGrid::new(max);
        // 5x2x2 = 20 overlap voxels (> 16).
        for x in 0..8 {
            for y in 2..4 {
                for z in 1..3 {
                    p1.set(x, y, z, 1);
                    res.set(x, y, z, 1);
                }
            }
        }
        for x in 1..6 {
            for y in 0..6 {
                for z in 1..3 {
                    p2.set(x, y, z, 2);
                    res.set(x, y, z, 1);
                }
            }
        }
        let mut puzzle = Puzzle::new();
        puzzle.result = res;
        puzzle.placement_volumes = vec![p1, p2];

        // Notchable only ON -> no non-notchable warning.
        let opts_notch = GeneratorOptions {
            notchable_only: true,
            ..Default::default()
        };
        assert!(check_generator_workload(&puzzle, &opts_notch).is_none());

        // Auto / Sampled / HillClimb -> no warning (only Exhaustive warns).
        for mode in [
            GeneratorSearchMode::Auto,
            GeneratorSearchMode::Sampled,
            GeneratorSearchMode::HillClimb,
        ] {
            let opts = GeneratorOptions {
                notchable_only: false,
                search_mode: mode,
                ..Default::default()
            };
            assert!(
                check_generator_workload(&puzzle, &opts).is_none(),
                "expected no warning for mode {mode:?}"
            );
        }

        // Notchable OFF with Exhaustive -> warns and flags force_sampled_if_exhaustive.
        let opts_exh = GeneratorOptions {
            notchable_only: false,
            search_mode: GeneratorSearchMode::Exhaustive,
            ..Default::default()
        };
        let warn = check_generator_workload(&puzzle, &opts_exh).expect("expected workload warning");
        assert!(warn.title.contains("20 voxels"));
        assert!(warn.force_sampled_if_exhaustive);
        assert!(warn.suggest_hill_climb);
    }

    #[test]
    fn max_variable_empty_voxels_matches_optional_overlap_count() {
        // Classic 6-piece burr: 32 interior overlap voxels (2x4x4 = 32? Wait: 6 rods intersect in 2^3*4 = 32).
        let max = Int3D::new(6, 6, 6);
        let rod_bounds = [
            ((0, 6), (2, 4), (1, 3)),
            ((0, 6), (2, 4), (3, 5)),
            ((1, 3), (0, 6), (2, 4)),
            ((3, 5), (0, 6), (2, 4)),
            ((2, 4), (1, 3), (0, 6)),
            ((2, 4), (3, 5), (0, 6)),
        ];
        let mut puzzle = Puzzle::new();
        puzzle.result = VoxelGrid::new(max);
        for (i, &((x0, x1), (y0, y1), (z0, z1))) in rod_bounds.iter().enumerate() {
            let mut pv = VoxelGrid::new(max);
            for z in z0..z1 {
                for y in y0..y1 {
                    for x in x0..x1 {
                        pv.set(x, y, z, (i + 1) as u8);
                        puzzle.result.set(x, y, z, 1);
                    }
                }
            }
            puzzle.placement_volumes.push(pv);
        }
        // With default outer shell required: all 32 overlap voxels on the 6-piece burr are internal.
        let with_shell = max_variable_empty_voxels(&puzzle);
        assert_eq!(with_shell, 32);

        // Clearing Must contain does not exceed total overlap count (still 32 here since all overlaps are interior).
        puzzle.clear_must_contain();
        assert_eq!(max_variable_empty_voxels(&puzzle), 32);

        // Marking one interior overlap voxel (2, 2, 2) as required reduces max variable empty to 31.
        puzzle.edge.set(2, 2, 2, 2);
        puzzle.edge_edited = true;
        assert_eq!(max_variable_empty_voxels(&puzzle), 31);
    }

    #[test]
    fn canonical_piece_set_key_collapses_mirror_twins() {
        // Chiral 3D L/twist tetracube (piece 1) and its mirror reflection across X.
        let max = Int3D::new(4, 4, 4);
        let mut g1 = VoxelGrid::new(max);
        let mut g2 = VoxelGrid::new(max);
        let pts = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (1, 1, 1)];
        for &(x, y, z) in &pts {
            g1.set(x, y, z, 1);
            g2.set(3 - x, y, z, 1);
        }
        assert_eq!(
            canonical_piece_set_key(&g1, 1),
            canonical_piece_set_key(&g2, 1)
        );
    }

    #[test]
    fn canonical_move_signature_is_rotation_reflection_and_relabel_invariant() {
        let mk = |delta, pieces| ShiftEntry {
            delta,
            pieces,
            camera: None,
        };
        let m1 = vec![
            mk(Int3D::ZERO, vec![]),
            mk(Int3D::new(0, 0, -1), vec![1, 3]),
            mk(Int3D::new(1, 0, 0), vec![2, 4]),
            mk(Int3D::new(0, 2, 0), vec![4]),
            mk(Int3D::new(-42, 0, 0), vec![3]),
        ];
        // Rotate/reflect axes (Z -> +X, X -> -Y, Y -> -Z) and relabel pieces (1->5, 2->6, 3->1, 4->2),
        // and vary exit distance 42 -> 41.
        let m2 = vec![
            mk(Int3D::ZERO, vec![]),
            mk(Int3D::new(1, 0, 0), vec![1, 5]),
            mk(Int3D::new(0, -1, 0), vec![2, 6]),
            mk(Int3D::new(0, 0, -2), vec![2]),
            mk(Int3D::new(0, 41, 0), vec![1]),
        ];
        // A different move sequence (different step magnitude on move 3).
        let m3 = vec![
            mk(Int3D::ZERO, vec![]),
            mk(Int3D::new(0, 0, -1), vec![1, 3]),
            mk(Int3D::new(1, 0, 0), vec![2, 4]),
            mk(Int3D::new(0, 1, 0), vec![4]),
            mk(Int3D::new(-42, 0, 0), vec![3]),
        ];
        assert_eq!(canonical_move_signature(&m1), canonical_move_signature(&m2));
        assert_ne!(canonical_move_signature(&m1), canonical_move_signature(&m3));
    }

    #[test]
    fn extract_pieces_orients_largest_x_then_y_then_z_with_empties_in_front() {
        // Piece 1: 2x2x8 rod along Z with 3 voxels carved out on one long face (`x = 1`, `y = 0`).
        // Piece 2: 2x6x4 asymmetric slab with 4 voxels carved out on the `x = 1` face.
        let mut sol_grid = VoxelGrid::new(Int3D::new(8, 8, 8));
        for z in 0..8 {
            for y in 0..2 {
                for x in 0..2 {
                    let carved = x == 1 && y == 0 && (2..=4).contains(&z);
                    if !carved {
                        sol_grid.set(x, y, z, 1);
                    }
                }
            }
        }
        for z in 0..4 {
            for y in 0..6 {
                for x in 4..6 {
                    let carved = x == 5 && (1..=4).contains(&y) && z == 1;
                    if !carved {
                        sol_grid.set(x, y, z, 2);
                    }
                }
            }
        }
        let sol = PuzzleSolution::new(sol_grid, Vec::new(), Vec::new());
        let pieces = extract_pieces_from_solution(&sol);
        assert_eq!(pieces.len(), 2);

        // Piece 1 must be rotated to 8x2x2 with its 3 carved voxels on the front face (z = 0).
        let p1 = &pieces[0];
        assert_eq!(p1.max, Int3D::new(8, 2, 2));
        let p1_front_empty = (0..p1.max.y)
            .flat_map(|y| (0..p1.max.x).map(move |x| (x, y)))
            .filter(|&(x, y)| p1.get(x, y, 0) == 0)
            .count();
        let p1_back_empty = (0..p1.max.y)
            .flat_map(|y| (0..p1.max.x).map(move |x| (x, y)))
            .filter(|&(x, y)| p1.get(x, y, 1) == 0)
            .count();
        assert_eq!(p1_front_empty, 3);
        assert_eq!(p1_back_empty, 0);

        // Piece 2 must be rotated to 6x4x2 with all 4 carved voxels on the front face (z = 0).
        let p2 = &pieces[1];
        assert_eq!(p2.max, Int3D::new(6, 4, 2));
        let p2_front_empty = (0..p2.max.y)
            .flat_map(|y| (0..p2.max.x).map(move |x| (x, y)))
            .filter(|&(x, y)| p2.get(x, y, 0) == 0)
            .count();
        let p2_back_empty = (0..p2.max.y)
            .flat_map(|y| (0..p2.max.x).map(move |x| (x, y)))
            .filter(|&(x, y)| p2.get(x, y, 1) == 0)
            .count();
        assert_eq!(p2_front_empty, 4);
        assert_eq!(p2_back_empty, 0);
    }

    #[test]
    fn face_count_ranking_prefers_cleaner_puzzles_with_fewer_holes() {
        let max = Int3D::new(4, 2, 2);
        let mut clean_grid = VoxelGrid::new(max);
        for z in 0..2 {
            for y in 0..2 {
                for x in 0..4 {
                    clean_grid.set(x, y, z, 1);
                }
            }
        }
        let mut holey_grid = clean_grid.clone();
        holey_grid.set(1, 0, 0, 0);

        assert_eq!(solution_piece_faces(&clean_grid), 40);
        assert_eq!(solution_piece_faces(&holey_grid), 42);

        let shifts = vec![
            ShiftEntry::default(),
            ShiftEntry {
                delta: Int3D::new(1, 0, 0),
                pieces: vec![1],
                camera: None,
            },
            ShiftEntry {
                delta: Int3D::new(OUT_OF_PUZ_POS, 0, 0),
                pieces: vec![1],
                camera: None,
            },
        ];
        let clean_sol = PuzzleSolution::new(clean_grid, Vec::new(), shifts.clone());
        let holey_sol = PuzzleSolution::new(holey_grid, Vec::new(), shifts);

        assert!(
            solution_rank_u64(&clean_sol) > solution_rank_u64(&holey_sol),
            "cleaner lower-face puzzle must rank strictly above holey puzzle at same level/moves"
        );
        assert!(
            solution_quality_key(&clean_sol) > solution_quality_key(&holey_sol),
            "cleaner lower-face puzzle must win quality replacement in same move family"
        );
    }

    #[test]
    fn generator_respects_immovable_cage_and_changes_fingerprint() {
        // 5x5x4 box with an immovable outer cage that has a 2-voxel exit window at (4, 2, 1..=2),
        // and two 3D crossing placement bars inside the 3x3x2 interior cavity (z = 1..=2).
        let max = Int3D::new(5, 5, 4);
        let mut cage = VoxelGrid::new(max);
        let mut result = VoxelGrid::new(max);
        for z in 0..4 {
            for y in 0..5 {
                for x in 0..5 {
                    let interior =
                        (1..=2).contains(&z) && (1..=3).contains(&x) && (1..=3).contains(&y);
                    if interior {
                        result.set(x, y, z, 1);
                    } else {
                        cage.set(x, y, z, 1);
                    }
                }
            }
        }
        // Exit opening on +X wall at y=2, z=1..=2.
        cage.set(4, 2, 1, 0);
        cage.set(4, 2, 2, 0);

        let mut p1 = VoxelGrid::new(max);
        let mut p2 = VoxelGrid::new(max);
        // Horizontal bar P1 primarily on z=1 along X (y=2), vertical bar P2 primarily on z=2 along Y (x=2),
        // sharing a 2-voxel vertical overlap column at (2, 2, 1..=2) plus (3, 2, 2) / (2, 3, 1).
        for x in 1..=3 {
            p1.set(x, 2, 1, 1);
        }
        p1.set(2, 2, 2, 1);
        p1.set(3, 2, 2, 1);
        for y in 1..=3 {
            p2.set(2, y, 2, 2);
        }
        p2.set(2, 2, 1, 2);
        p2.set(2, 3, 1, 2);
        // Deliberately overlap one cage voxel in p1 to verify the generator masks cage voxels out.
        p1.set(0, 2, 1, 1);

        let mut puzzle = Puzzle::new();
        puzzle.result = result;
        puzzle.cage = cage.clone();
        puzzle.placement_volumes = vec![p1, p2];
        puzzle.clear_must_contain();

        let opts = GeneratorOptions {
            require_connected: true,
            disassemble_only: true,
            notchable_only: false,
            allow_empty: true,
            max_empty_voxels: 2,
            min_piece_voxels: 3,
            min_move_level: 1,
            max_saved: 20,
            deduplicate: true,
            ..Default::default()
        };

        let fp_with_cage = checkpoint_fingerprint(&puzzle, &opts);
        let mut no_cage = puzzle.clone();
        no_cage.cage = VoxelGrid::default();
        assert_ne!(
            fp_with_cage,
            checkpoint_fingerprint(&no_cage, &opts),
            "cage must affect checkpoint_fingerprint"
        );

        // With only a 1-wide +X exit, the 3-tall vertical bar P2 is trapped inside the cage!
        let mut gen_trapped = IncrementalGenerator::new(&puzzle, opts.clone())
            .expect("trapped caged generator init");
        while gen_trapped.step_budget(10_000) == StepStatus::Running {}
        assert!(
            gen_trapped.solutions.is_empty(),
            "vertical bar P2 cannot fit through a 1-wide +X hole, so 0 solutions must disassemble"
        );

        // Open a +Y exit window at (2, 4, 1..=2) so P2 can also escape along +Y.
        puzzle.cage.set(2, 4, 1, 0);
        puzzle.cage.set(2, 4, 2, 0);
        let cage = puzzle.cage.clone();

        let mut gen = IncrementalGenerator::new(&puzzle, opts).expect("caged generator init");
        while gen.step_budget(10_000) == StepStatus::Running {}
        assert!(
            !gen.solutions.is_empty(),
            "caged generator must find valid disassemblable puzzles"
        );
        for sol in &gen.solutions {
            // Generated pieces must never occupy cage voxels.
            for (sv, cv) in sol.grid.data.iter().zip(cage.data.iter()) {
                assert!(
                    !(*sv != 0 && *cv != 0),
                    "generated puzzle must not overlap cage voxels"
                );
            }
            // Extracted pieces must solve & disassemble against the same cage!
            let mut verify = Puzzle::new();
            verify.pieces = extract_pieces_from_solution(sol);
            verify.result = puzzle.result.clone();
            verify.cage = cage.clone();
            verify.clear_must_contain();
            verify.options.disassemble = true;
            let rep = crate::solver::solve_puzzle(&verify).expect("verify caged solution");
            assert!(
                rep.stats.solutions_disassembled >= 1,
                "every generated caged puzzle must genuinely disassemble in the solver"
            );
        }
    }

    #[test]
    fn start_from_solution_evolves_and_cleans_in_pattern_and_constructive_modes() {
        // --- 1. Pattern Hill-climb mode (classic 6-piece burr with permuted piece IDs) ---
        let max = Int3D::new(6, 6, 6);
        let rod_bounds = [
            ((0, 6), (2, 4), (1, 3)), // X-rod 1
            ((0, 6), (2, 4), (3, 5)), // X-rod 2
            ((1, 3), (0, 6), (2, 4)), // Y-rod 1
            ((3, 5), (0, 6), (2, 4)), // Y-rod 2
            ((2, 4), (1, 3), (0, 6)), // Z-rod 1
            ((2, 4), (3, 5), (0, 6)), // Z-rod 2
        ];
        let mut placements = Vec::with_capacity(6);
        let mut result = VoxelGrid::new(max);
        for (i, &((x0, x1), (y0, y1), (z0, z1))) in rod_bounds.iter().enumerate() {
            let mut pv = VoxelGrid::new(max);
            for z in z0..z1 {
                for y in y0..y1 {
                    for x in x0..x1 {
                        pv.set(x, y, z, (i + 1) as u8);
                        result.set(x, y, z, 1);
                    }
                }
            }
            placements.push(pv);
        }
        let mut burr = Puzzle::new();
        burr.result = result;
        burr.placement_volumes = placements;

        // First grab a valid L1/L2 notchable holey burr as our starting seed.
        let seed_opts = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            require_connected: true,
            disassemble_only: true,
            notchable_only: true,
            no_overhang_only: false,
            allow_empty: true,
            max_empty_voxels: 8,
            min_move_level: 1,
            max_saved: 1,
            ..Default::default()
        };
        let mut init_gen = IncrementalGenerator::new(&burr, seed_opts).expect("seed gen");
        while init_gen.solutions.is_empty() && init_gen.step_budget(2_000) == StepStatus::Running {}
        let base_sol = init_gen.solutions.first().expect("must find seed burr").clone();

        // Permute piece IDs (1..=6 -> 6..=1) to verify bipartite matching aligns slots cleanly.
        let mut permuted_seed = base_sol.grid.clone();
        for v in &mut permuted_seed.data {
            if *v != 0 {
                *v = 7 - *v;
            }
        }
        let seed_level = disassembly_level(&base_sol).first_separation;
        let seed_faces = solution_piece_faces(&permuted_seed);

        let evolve_opts = GeneratorOptions {
            search_mode: GeneratorSearchMode::Auto,
            start_from_solution: true,
            require_connected: true,
            disassemble_only: true,
            notchable_only: true,
            no_overhang_only: false,
            allow_empty: true,
            max_empty_voxels: 10,
            min_move_level: 1,
            max_saved: 10,
            max_sample_attempts: 2_500,
            seed: 42,
            ..Default::default()
        };
        assert!(
            check_generator_workload(&burr, &evolve_opts).is_none(),
            "start_from_solution should not trigger exhaustive workload warning"
        );
        let mut gen = IncrementalGenerator::new_with_seed(&burr, evolve_opts, Some(&permuted_seed))
            .expect("start_from_solution pattern init");
        assert!(gen.is_pattern_hill_climb());
        assert!(gen.is_hill_climb());
        while gen.step_budget(500) == StepStatus::Running {}
        assert!(
            !gen.solutions.is_empty(),
            "pattern start_from_solution must produce solutions"
        );
        let best = &gen.solutions[0];
        let best_level = disassembly_level(best).first_separation;
        let best_faces = solution_piece_faces(&best.grid);
        assert!(
            best_level > seed_level || (best_level == seed_level && best_faces <= seed_faces),
            "expected evolved burr (L{best_level}, {best_faces}f) to match or beat seed (L{seed_level}, {seed_faces}f)"
        );

        // --- 2. Constructive Hill-climb mode (large non-notchable overlap > 16 with extra holes) ---
        let cmax = Int3D::new(8, 6, 4);
        let mut cp1 = VoxelGrid::new(cmax);
        let mut cp2 = VoxelGrid::new(cmax);
        let mut cres = VoxelGrid::new(cmax);
        for x in 0..8 {
            for y in 2..4 {
                for z in 1..3 {
                    cp1.set(x, y, z, 1);
                    cres.set(x, y, z, 1);
                }
            }
        }
        for x in 1..6 {
            for y in 0..6 {
                for z in 1..3 {
                    cp2.set(x, y, z, 2);
                    cres.set(x, y, z, 1);
                }
            }
        }
        // Build a valid but holey seed with swapped piece IDs (2 -> slot 0, 1 -> slot 1)
        // plus an outer notch on single-owner voxel (0, 2, 1) to test single-owner promotion.
        let mut cseed = VoxelGrid::new(cmax);
        for x in 0..8 {
            for y in 2..4 {
                for z in 1..3 {
                    cseed.set(x, y, z, 2);
                }
            }
        }
        for x in 1..6 {
            for y in 0..6 {
                for z in 1..3 {
                    if !(2..4).contains(&y) {
                        cseed.set(x, y, z, 1);
                    }
                }
            }
        }
        // Carve a bridge for piece 1 across z=1, y=2..4 at x=3, and punch ugly holes in piece 2 & 1.
        cseed.set(3, 2, 1, 1);
        cseed.set(3, 3, 1, 1);
        // Extra ugly holes in overlap & single-owner area:
        cseed.set(2, 2, 1, 0);
        cseed.set(4, 2, 1, 0);
        cseed.set(2, 3, 2, 0);
        cseed.set(4, 3, 2, 0);
        cseed.set(0, 2, 1, 0); // single-owner dent!
        let cseed_faces = solution_piece_faces(&cseed);

        let mut cpuzzle = Puzzle::new();
        cpuzzle.result = cres;
        cpuzzle.placement_volumes = vec![cp1, cp2];
        cpuzzle.clear_must_contain();
        let copts = GeneratorOptions {
            search_mode: GeneratorSearchMode::Auto,
            start_from_solution: true,
            require_connected: true,
            disassemble_only: true,
            notchable_only: false,
            allow_empty: true,
            max_empty_voxels: 10,
            min_move_level: 1,
            max_saved: 10,
            max_sample_attempts: 400,
            seed: 123,
            ..Default::default()
        };
        let mut cgen = IncrementalGenerator::new_with_seed(&cpuzzle, copts, Some(&cseed))
            .expect("constructive start_from_solution init");
        assert!(cgen.is_constructive());
        assert!(cgen.is_hill_climb());
        while cgen.step_budget(100) == StepStatus::Running {}
        assert!(
            !cgen.solutions.is_empty(),
            "constructive start_from_solution must produce solutions"
        );
        let cbest = &cgen.solutions[0];
        let cbest_faces = solution_piece_faces(&cbest.grid);
        assert!(
            cbest_faces < cseed_faces,
            "cleanup evolution should reduce exposed faces from {cseed_faces} to {cbest_faces}"
        );
    }

    #[test]
    fn no_overhang_geometry_check_and_rotation_invariance() {
        use crate::types::do_rot;
        use crate::uniqueness::{grid_has_no_overhang, piece_has_no_overhang};

        let max = Int3D::new(6, 4, 4);
        // Empty grid -> false
        let empty = VoxelGrid::new(max);
        assert!(!grid_has_no_overhang(&empty));
        assert!(!piece_has_no_overhang(&empty, 1));

        // Single voxel -> true
        let mut single = VoxelGrid::new(max);
        single.set(2, 1, 1, 1);
        assert!(grid_has_no_overhang(&single));

        // U-shaped bridge in XY plane: overhangs if printed upright (-Y),
        // but completely flat with no overhangs when laid on -Z/+Z.
        let mut bridge = VoxelGrid::new(max);
        for x in 0..4 {
            bridge.set(x, 2, 1, 1);
        }
        bridge.set(0, 1, 1, 1);
        bridge.set(3, 1, 1, 1);
        assert!(grid_has_no_overhang(&bridge));

        // True 3D overhang in all 6 directions: 2x2x6 rod with staggered opposing edge notches:
        // removes (2,1,0), (3,0,1), (4,1,1) -> every of the 6 build-plate orientations has an overhang.
        let mut overhang_rod = VoxelGrid::new(Int3D::new(6, 2, 2));
        for x in 0..6 {
            for y in 0..2 {
                for z in 0..2 {
                    overhang_rod.set(x, y, z, 1);
                }
            }
        }
        overhang_rod.set(2, 1, 0, 0); // breaks -Z and +Y
        overhang_rod.set(3, 0, 1, 0); // breaks +Z and -Y
        // Middle notches already break -X and +X.
        assert!(!grid_has_no_overhang(&overhang_rod));

        // Verify rotation invariance across all 24 proper octahedral rotations for both shapes.
        let rot_max = Int3D::new(6, 6, 6);
        for rot in 0..24 {
            let mut r_bridge = VoxelGrid::new(rot_max);
            let mut r_over = VoxelGrid::new(rot_max);
            for z in 0..bridge.max.z {
                for y in 0..bridge.max.y {
                    for x in 0..bridge.max.x {
                        if bridge.get(x, y, z) != 0 {
                            let (p, _) = do_rot(rot, Int3D::new(x, y, z), rot_max);
                            r_bridge.set(p.x, p.y, p.z, 1);
                        }
                    }
                }
            }
            for z in 0..overhang_rod.max.z {
                for y in 0..overhang_rod.max.y {
                    for x in 0..overhang_rod.max.x {
                        if overhang_rod.get(x, y, z) != 0 {
                            let (p, _) = do_rot(rot, Int3D::new(x, y, z), rot_max);
                            r_over.set(p.x, p.y, p.z, 1);
                        }
                    }
                }
            }
            assert!(
                grid_has_no_overhang(&r_bridge),
                "bridge should have no overhang in rot {rot}"
            );
            assert!(
                !grid_has_no_overhang(&r_over),
                "overhang_rod should still have overhang in rot {rot}"
            );
        }
    }

    #[test]
    fn generator_no_overhang_only_enforced_across_modes() {
        use crate::uniqueness::piece_has_no_overhang;

        // 2x2x6 crossing rods (16 overlap voxels) — small enough for Exhaustive, also tested in Sampled & HillClimb.
        let max = Int3D::new(6, 6, 4);
        let mut p1 = VoxelGrid::new(max);
        let mut p2 = VoxelGrid::new(max);
        let mut res = VoxelGrid::new(max);
        for x in 0..6 {
            for y in 2..4 {
                for z in 1..3 {
                    p1.set(x, y, z, 1);
                    res.set(x, y, z, 1);
                }
            }
        }
        for x in 2..4 {
            for y in 0..6 {
                for z in 1..3 {
                    p2.set(x, y, z, 2);
                    res.set(x, y, z, 1);
                }
            }
        }
        let mut puzzle = Puzzle::new();
        puzzle.result = res;
        puzzle.placement_volumes = vec![p1, p2];
        puzzle.clear_must_contain();

        // 1. Exhaustive non-notchable with no_overhang_only = true vs false
        let opts_any = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            notchable_only: false,
            no_overhang_only: false,
            allow_empty: true,
            max_empty_voxels: 4,
            max_saved: 50,
            ..Default::default()
        };
        let mut gen_any = IncrementalGenerator::new(&puzzle, opts_any).expect("init any");
        while gen_any.step_budget(500) == StepStatus::Running {}

        let opts_no_oh = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            notchable_only: false,
            no_overhang_only: true,
            allow_empty: true,
            max_empty_voxels: 4,
            max_saved: 50,
            ..Default::default()
        };
        let mut gen_no_oh = IncrementalGenerator::new(&puzzle, opts_no_oh).expect("init no_oh");
        while gen_no_oh.step_budget(500) == StepStatus::Running {}
        assert!(!gen_no_oh.solutions.is_empty());
        assert!(
            gen_no_oh.stats.unique_disassemblable <= gen_any.stats.unique_disassemblable,
            "no_overhang_only should be a subset of unrestricted solutions"
        );
        for sol in &gen_no_oh.solutions {
            for pid in 1..=2u8 {
                assert!(
                    piece_has_no_overhang(&sol.grid, pid),
                    "Exhaustive no_overhang_only produced piece {pid} with overhang"
                );
            }
        }

        // 2. Sampled (constructive) mode with no_overhang_only = true
        let opts_sampled = GeneratorOptions {
            search_mode: GeneratorSearchMode::Sampled,
            notchable_only: false,
            no_overhang_only: true,
            allow_empty: true,
            max_empty_voxels: 4,
            max_sample_attempts: 300,
            max_saved: 20,
            seed: 42,
            ..Default::default()
        };
        let mut gen_sampled =
            IncrementalGenerator::new(&puzzle, opts_sampled).expect("init sampled no_oh");
        assert!(gen_sampled.is_constructive());
        while gen_sampled.step_budget(100) == StepStatus::Running {}
        assert!(!gen_sampled.solutions.is_empty());
        for sol in &gen_sampled.solutions {
            for pid in 1..=2u8 {
                assert!(
                    piece_has_no_overhang(&sol.grid, pid),
                    "Sampled no_overhang_only produced piece {pid} with overhang"
                );
            }
        }

        // 3. HillClimb mode with no_overhang_only = true
        let opts_hc = GeneratorOptions {
            search_mode: GeneratorSearchMode::HillClimb,
            notchable_only: false,
            no_overhang_only: true,
            allow_empty: true,
            max_empty_voxels: 4,
            max_sample_attempts: 300,
            max_saved: 20,
            seed: 99,
            ..Default::default()
        };
        let mut gen_hc = IncrementalGenerator::new(&puzzle, opts_hc).expect("init hc no_oh");
        while gen_hc.step_budget(100) == StepStatus::Running {}
        assert!(!gen_hc.solutions.is_empty());
        for sol in &gen_hc.solutions {
            for pid in 1..=2u8 {
                assert!(
                    piece_has_no_overhang(&sol.grid, pid),
                    "HillClimb no_overhang_only produced piece {pid} with overhang"
                );
            }
        }
    }

    #[test]
    fn sort_by_switches_primary_key_between_level_and_total_moves() {
        // High-level short puzzle (L6, 10 moves) vs lower-level long puzzle (L4, 18 moves).
        let rank_lvl_short = pack_solution_rank_by(GeneratorSortBy::HighestLevel, 6, 10, 40, 20);
        let rank_lvl_long = pack_solution_rank_by(GeneratorSortBy::HighestLevel, 4, 18, 40, 20);
        assert!(
            rank_lvl_short > rank_lvl_long,
            "HighestLevel should prefer L6/10m over L4/18m"
        );

        let rank_mov_short =
            pack_solution_rank_by(GeneratorSortBy::HighestTotalMoves, 6, 10, 40, 20);
        let rank_mov_long =
            pack_solution_rank_by(GeneratorSortBy::HighestTotalMoves, 4, 18, 40, 20);
        assert!(
            rank_mov_long > rank_mov_short,
            "HighestTotalMoves should prefer L4/18m over L6/10m"
        );

        // Tie on total moves breaks by higher level under HighestTotalMoves.
        let tie_hi = pack_solution_rank_by(GeneratorSortBy::HighestTotalMoves, 6, 18, 40, 20);
        let tie_lo = pack_solution_rank_by(GeneratorSortBy::HighestTotalMoves, 4, 18, 40, 20);
        assert!(tie_hi > tie_lo);
    }

    #[test]
    fn verify_unique_threshold_uses_total_moves_when_sorting_by_highest_moves() {
        // Build a 6x6x6 6-piece burr frame (6 rods of 6x4x2 with 4x4x4 overlap).
        let max = Int3D::new(6, 6, 6);
        let mut puzzle = Puzzle::new();
        let mut res = VoxelGrid::new(max);
        let mut placements = Vec::new();
        let boxes = [
            (1..3, 0..6, 1..5),
            (3..5, 0..6, 1..5),
            (0..6, 1..3, 1..5),
            (0..6, 3..5, 1..5),
            (1..5, 1..3, 0..6),
            (1..5, 3..5, 0..6),
        ];
        for (i, (xr, yr, zr)) in boxes.into_iter().enumerate() {
            let mut pv = VoxelGrid::new(max);
            for x in xr {
                for y in yr.clone() {
                    for z in zr.clone() {
                        pv.set(x, y, z, (i + 1) as u8);
                        res.set(x, y, z, 1);
                    }
                }
            }
            placements.push(pv);
        }
        puzzle.result = res;
        puzzle.placement_volumes = placements;

        // With verify_unique_min_level = 10 and HighestTotalMoves, puzzles whose total moves >= 10
        // (even if first-separation level < 10) must be verified and retained.
        let opts = GeneratorOptions {
            search_mode: GeneratorSearchMode::HillClimb,
            allow_empty: true,
            max_empty_voxels: 64,
            min_move_level: 2,
            max_saved: 20,
            max_sample_attempts: 4_000,
            verify_unique: true,
            verify_unique_min_level: 10,
            reject_easier_solutions: false,
            sort_by: GeneratorSortBy::HighestTotalMoves,
            seed: 42,
            ..Default::default()
        };
        let mut gen = IncrementalGenerator::new(&puzzle, opts).expect("init generator");
        while gen.step_budget(256) == StepStatus::Running {}
        assert!(
            !gen.solutions.is_empty(),
            "HighestTotalMoves should retain puzzles reaching >=10 total moves even if level < 10"
        );
        for sol in &gen.solutions {
            let dl = disassembly_level(sol);
            assert!(dl.total_moves >= 10);
            assert!(dl.first_separation >= 2);
        }
    }
}
