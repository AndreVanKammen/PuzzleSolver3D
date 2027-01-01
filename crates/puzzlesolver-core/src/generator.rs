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
/// Configuration for `IncrementalGenerator`.
///
/// **Engine Parity Contract:** When adding a new constraint or search option to `GeneratorOptions`,
/// ensure it is wired into ALL applicable layers so every engine stays consistent and optimized:
/// 1. `GeneratorOptions::default()` & `checkpoint_fingerprint()`
/// 2. `puz.rs` (`GENOPTIONS`) & `preferences.rs` (`GeneratingPreferences`)
/// 3. Solid `FirstMove` (`prepare_first_move_slices` / `step_budget_first_move`)
/// 4. CPU `ExactCover` (`step_budget_u64` / `step_budget_multi` / `reset_to_exact_cover_item`)
/// 5. GPU `ExactCover` (`gpu_gen.rs` `GpuParams` + WGSL + `collect_gpu_exact_cover_tasks` + `initial_gpu_holey_orbit_work_items`)
/// 6. Zero-RAM `VoxelExhaustive` (`VoxelExhaustiveTables` + `voxel_try_advance_frame` + `evaluate_voxel_leaf`)
/// 7. `HillClimb` & `Constructive` (`step_budget_hill_climb` / `step_budget_constructive`)
/// 8. `uniqueness.rs` (`RefineOptions`) if it is a piece-geometry constraint.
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
    /// Require all generated pieces to have similar block counts (differing by at most
    /// `max_piece_diff` blocks between the largest and smallest piece).
    pub balanced_pieces: bool,
    /// Maximum allowed difference in block count between the largest and smallest piece when
    /// `balanced_pieces` is enabled (`0` = all pieces have the exact same number of blocks).
    pub max_piece_diff: usize,
    /// Require every generated piece to bridge at least one full dimension (`X`, `Y`, or `Z`)
    /// of the puzzle's bounding box.
    pub piece_fills_dimension: bool,
    /// Distribute pieces equally across the puzzle's bridgeable dimensions (`X`, `Y`, `Z`),
    /// so every dimension receives the same number of pieces (within 1 if piece count is not
    /// divisible by the number of dimensions).
    pub equal_per_dimension: bool,
    /// Maximum number of notchable slice combinations allowed per placement slot when
    /// `notchable_only` is enabled.
    pub max_notchable_combinations: usize,
    /// Maximum removable overlap voxels allowed per placement slot when `notchable_only` is off.
    /// Values above 16 automatically use low-RAM constructive generation instead of 2^N enumeration.
    pub max_non_notchable_voxels: usize,
    /// Allow empty (holey) voxels inside overlapping/non-required placement regions.
    pub allow_empty: bool,
    /// Minimum number of empty voxels required inside the placement union when `allow_empty` is on.
    pub min_empty_voxels: usize,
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
    /// Use hardware GPU compute acceleration (`wgpu`) when available on native builds.
    pub use_gpu: bool,
    /// Include mirror reflections (24× symmetry on 6-piece burrs instead of 12× chiral rotations)
    /// for an extra ~2× speedup when mirror-twin puzzles should be treated as duplicates.
    pub collapse_mirrors: bool,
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
            balanced_pieces: false,
            max_piece_diff: 1,
            piece_fills_dimension: false,
            equal_per_dimension: false,
            max_notchable_combinations: DEFAULT_MAX_NOTCHABLE_COMBINATIONS,
            max_non_notchable_voxels: DEFAULT_MAX_NON_NOTCHABLE_VOXELS,
            allow_empty: false,
            min_empty_voxels: 0,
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
            use_gpu: true,
            collapse_mirrors: false,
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
    /// High-precision progress scaled `0..=100_000_000_000` (`1` = `0.000000001%`).
    pub progress_ppb: u64,
    pub elapsed_ms: u64,
    /// True when the generator used stochastic sampling instead of exhaustive search.
    pub is_sampled: bool,
    /// True when the generator used guided hill-climbing search.
    pub is_hill_climb: bool,
    /// True when hardware GPU compute acceleration (`wgpu`) is active for this run.
    pub using_gpu: bool,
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
            progress_ppb: 0,
            elapsed_ms: 0,
            is_sampled: false,
            is_hill_climb: false,
            using_gpu: false,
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
    let total_ov = owner_count.iter().filter(|&&c| c >= 2).count();
    if max_rem > EXHAUSTIVE_NON_NOTCHABLE_MAX_REM {
        let can_voxel_exhaustive = total_ov <= MAX_VOX_BITS && slot_count <= MAX_VOX_SLOTS;
        if can_voxel_exhaustive {
            return Some(GeneratorWorkloadWarning {
                title: format!("Large non-notchable overlap (P{max_rem_slot}: {max_rem} voxels)"),
                explanation: format!(
                    "Placement P{max_rem_slot} has {max_rem} removable overlap voxels with 'Notchable only' off — up to 2^{max_rem} shapes per piece. Exhaustive mode will use the zero-RAM voxel-by-voxel compute engine (with incremental lock, connectivity, and constraint pruning), which can take a long time on loosely constrained spaces — stop anytime or switch to Hill-climb."
                ),
                suggest_hill_climb: true,
                force_sampled_if_exhaustive: false,
            });
        }
        let mode_note = format!(
            "Exhaustive enumeration cannot fit in memory (>64 overlap voxels or >16 slots), so generation started in low-RAM Sampled mode (up to {} attempts).",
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

/// Orient a trimmed piece for 3D printing using a proper 3D rotation (`rot ∈ 0..24`, never mirrored),
/// preserving voxel colors.
///
/// In PuzzleSolver's 3D view and Z-up STL export, larger grid `y` is lower (`y == max.y - 1` rests
/// flat on the build plate, and `(x, y + 1, z)` directly supports `(x, y, z)`). This chooses the
/// orientation minimizing:
/// 1. Overhanging voxels (`0` whenever any overhang-free orientation exists).
/// 2. Vertical print height (`max.y`).
/// 3. Negative bottom-layer contact voxels (`y == max.y - 1`) for maximum bed adhesion.
/// 4. Horizontal alignment preferring `max.x >= max.z` (longest footprint along X), then grid bytes.
pub fn orient_piece_for_3d_print(piece: &VoxelGrid) -> VoxelGrid {
    let mut trimmed = piece.clone();
    if !trimmed.trim() {
        return trimmed;
    }

    let mut best_grid: Option<VoxelGrid> = None;
    let mut best_key: (usize, i16, isize, u8) = (usize::MAX, i16::MAX, isize::MAX, u8::MAX);

    for rot in 0..24u8 {
        let cand = trimmed.rotated(rot);
        let mx = cand.max.x;
        let my = cand.max.y;
        let mz = cand.max.z;
        let mut overhangs = 0usize;
        let mut bottom_contact = 0isize;
        for z in 0..mz {
            for y in 0..my {
                for x in 0..mx {
                    if cand.get(x, y, z) != 0 {
                        if y + 1 == my {
                            bottom_contact += 1;
                        } else if cand.get(x, y + 1, z) == 0 {
                            overhangs += 1;
                        }
                    }
                }
            }
        }
        let x_shorter_than_z = u8::from(mx < mz);
        let key = (overhangs, my, -bottom_contact, x_shorter_than_z);
        let better = match &best_grid {
            None => true,
            Some(bg) => key < best_key || (key == best_key && cand.data < bg.data),
        };
        if better {
            best_key = key;
            best_grid = Some(cand);
        }
    }

    best_grid.unwrap_or(trimmed)
}

/// Extract trimmed individual piece grids (`1..=max_pid`) from any solved/generated `PuzzleSolution`,
/// oriented either for 3D printing (`print_orientation = true`, flat on `y = max.y - 1` with zero
/// overhangs whenever possible) or canonically (`print_orientation = false`, `max.x >= max.y >= max.z`
/// with the most empty voxels facing front `z = 0`).
pub fn extract_pieces_from_solution_oriented(
    sol: &PuzzleSolution,
    print_orientation: bool,
) -> Vec<VoxelGrid> {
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
            if print_orientation {
                pieces.push(orient_piece_for_3d_print(&g));
            } else {
                pieces.push(orient_piece_canonical(&g));
            }
        }
    }
    pieces
}

/// Extract trimmed individual piece grids (`1..=max_pid`) from any solved/generated `PuzzleSolution`,
/// oriented canonically (`max.x >= max.y >= max.z` with the most empty voxels facing front `z = 0`).
pub fn extract_pieces_from_solution(sol: &PuzzleSolution) -> Vec<VoxelGrid> {
    extract_pieces_from_solution_oriented(sol, false)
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
pub(crate) struct SlotPattern {
    /// Bitset over `0..ov_count` of overlap voxels claimed by this piece pattern.
    pub(crate) bits: Vec<u64>,
    /// Single-word mirror of `bits[0]` for zero-indirection fast path when `ov_count <= 64`.
    pub(crate) bit0: u64,
    /// Precomputed popcount of `bits`.
    pub(crate) bit_count: usize,
    /// Precomputed exposed voxel face count for this piece shape (O(1) cleanliness ranking).
    pub(crate) face_count: u32,
    /// 3-bit mask of puzzle dimensions (`bit0=X, bit1=Y, bit2=Z`) bridged by this piece pattern.
    pub(crate) dim_mask: u8,
    /// Overlap bitmask shifted by +1 along each positive axis `[+X, +Y, +Z]` for O(1) lock pruning.
    pub(crate) shifted_bit0: [u64; 3],
    /// Precomputed `RotationOffsets` for zero-allocation disassembly checks (swapped in/out).
    pub(crate) ro: Option<RotationOffsets>,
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
        u8::from(options.balanced_pieces),
        u8::from(options.piece_fills_dimension),
        u8::from(options.equal_per_dimension),
        u8::from(options.allow_empty),
        u8::from(options.deduplicate),
        u8::from(options.randomized),
        u8::from(options.collapse_mirrors),
    ]);
    mix(&(options.max_piece_diff as u64).to_le_bytes());
    mix(&(options.max_notchable_combinations as u64).to_le_bytes());
    mix(&(options.max_non_notchable_voxels as u64).to_le_bytes());
    mix(&(options.min_empty_voxels as u64).to_le_bytes());
    mix(&(options.max_empty_voxels as u64).to_le_bytes());
    mix(&(options.min_piece_voxels as u64).to_le_bytes());
    mix(&options.seed.to_le_bytes());
    // Bump format salt for generalized multi-piece first-move +X forcing in VoxelExhaustive.
    mix(&[2u8]);
    h
}

/// Distribute `CHECKPOINT_TOTAL_WEIGHT` across `weights_out` proportionally to `ests`,
/// guaranteeing every item receives weight `>= 1` (when `weights_out.len() <= CHECKPOINT_TOTAL_WEIGHT`)
/// and the sum equals `CHECKPOINT_TOTAL_WEIGHT` exactly.
fn assign_proportional_weights(weights_out: &mut [u64], ests: &[f64]) {
    let n = weights_out.len();
    if n == 0 {
        return;
    }
    let total_est: f64 = ests
        .iter()
        .copied()
        .filter(|x| x.is_finite() && *x > 0.0)
        .sum();
    if total_est <= 0.0 || (n as u64) >= CHECKPOINT_TOTAL_WEIGHT {
        let base = CHECKPOINT_TOTAL_WEIGHT / n as u64;
        let rem = CHECKPOINT_TOTAL_WEIGHT % n as u64;
        for (i, w) in weights_out.iter_mut().enumerate() {
            *w = base + u64::from((i as u64) < rem);
        }
        return;
    }
    let distributable = (CHECKPOINT_TOTAL_WEIGHT - n as u64) as f64;
    let mut assigned = 0u64;
    let mut heaviest_idx = 0usize;
    let mut heaviest_est = -1.0f64;
    for (i, (&est, w)) in ests.iter().zip(weights_out.iter_mut()).enumerate() {
        let e = if est.is_finite() && est > 0.0 {
            est
        } else {
            0.0
        };
        if e > heaviest_est {
            heaviest_est = e;
            heaviest_idx = i;
        }
        let share = ((e / total_est) * distributable).floor() as u64;
        let val = 1 + share;
        *w = val;
        assigned += val;
    }
    if assigned < CHECKPOINT_TOTAL_WEIGHT {
        weights_out[heaviest_idx] += CHECKPOINT_TOTAL_WEIGHT - assigned;
    } else if assigned > CHECKPOINT_TOTAL_WEIGHT {
        let mut excess = assigned - CHECKPOINT_TOTAL_WEIGHT;
        for w in weights_out.iter_mut() {
            if excess == 0 {
                break;
            }
            let take = (*w).saturating_sub(1).min(excess);
            *w -= take;
            excess -= take;
        }
    }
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

const MAX_LOCK_SLOTS: usize = 12;

/// Precomputed bitmask tables for O(1) incremental first-move lock pruning across the 3 axes
/// `[+X, +Y, +Z]` (negative axes are exact graph transposes with identical strong connectivity).
#[derive(Clone)]
pub(crate) struct FastLockTable {
    pub(crate) slot_count: usize,
    pub(crate) all_slots: u16,
    /// `fixed_blocks[ax][si]` = bitmask of slots `sj` blocking `si` via fixed->fixed adjacency.
    pub(crate) fixed_blocks: [[u16; MAX_LOCK_SLOTS]; 3],
    /// `ov_to_fixed_block[ax][sj]` = overlap bits `b` where `b + e_ax` is a fixed voxel of `sj`.
    pub(crate) ov_to_fixed_block: [[u64; MAX_LOCK_SLOTS]; 3],
    /// `fixed_to_ov_block[ax][si]` = overlap bits `b` where `b - e_ax` is a fixed voxel of `si`.
    pub(crate) fixed_to_ov_block: [[u64; MAX_LOCK_SLOTS]; 3],
}

impl FastLockTable {
    #[inline]
    fn apply_placed(
        &self,
        adj: &mut [[u16; MAX_LOCK_SLOTS]; 3],
        si: usize,
        pat: &SlotPattern,
        placed_mask: u64,
        slot_patterns: &[Vec<SlotPattern>],
        chosen: &[usize],
    ) {
        let p_bit = pat.bit0;
        let si_bit = 1u16 << si;
        for ax in 0..3 {
            let p_shift = pat.shifted_bit0[ax];
            for sj in 0..self.slot_count {
                if sj == si {
                    continue;
                }
                if (p_bit & self.ov_to_fixed_block[ax][sj]) != 0 {
                    adj[ax][si] |= 1u16 << sj;
                }
                if (p_bit & self.fixed_to_ov_block[ax][sj]) != 0 {
                    adj[ax][sj] |= si_bit;
                }
            }
            let mut pm = placed_mask;
            while pm != 0 {
                let sj = pm.trailing_zeros() as usize;
                pm &= pm - 1;
                if sj == si {
                    continue;
                }
                let q_pat = &slot_patterns[sj][chosen[sj]];
                if (p_shift & q_pat.bit0) != 0 {
                    adj[ax][si] |= 1u16 << sj;
                }
                if (q_pat.shifted_bit0[ax] & p_bit) != 0 {
                    adj[ax][sj] |= si_bit;
                }
            }
        }
    }

    #[inline]
    fn is_all_locked(&self, adj: &[[u16; MAX_LOCK_SLOTS]; 3]) -> bool {
        let n = self.slot_count;
        let all = self.all_slots;
        for ax in 0..3 {
            if !is_dir_strongly_connected(&adj[ax], n, all) {
                return false;
            }
        }
        true
    }

    #[inline]
    fn is_full_assignment_locked(
        &self,
        slot_patterns: &[Vec<SlotPattern>],
        chosen: &[usize],
    ) -> bool {
        let n = self.slot_count;
        let all = self.all_slots;
        for ax in 0..3 {
            let mut adj = self.fixed_blocks[ax];
            for si in 0..n {
                let p_pat = &slot_patterns[si][chosen[si]];
                let p_bit = p_pat.bit0;
                let p_shift = p_pat.shifted_bit0[ax];
                let si_bit = 1u16 << si;
                for sj in 0..n {
                    if sj == si {
                        continue;
                    }
                    if (p_bit & self.ov_to_fixed_block[ax][sj]) != 0 {
                        adj[si] |= 1u16 << sj;
                    }
                    if (p_bit & self.fixed_to_ov_block[ax][sj]) != 0 {
                        adj[sj] |= si_bit;
                    }
                    if (p_shift & slot_patterns[sj][chosen[sj]].bit0) != 0 {
                        adj[si] |= 1u16 << sj;
                    }
                }
            }
            if !is_dir_strongly_connected(&adj, n, all) {
                return false;
            }
        }
        true
    }
}

#[inline]
fn is_dir_strongly_connected(adj: &[u16], n: usize, all_slots: u16) -> bool {
    for si in 0..n {
        if (adj[si] & !(1u16 << si)) == 0 {
            return false;
        }
    }
    for si in 0..n {
        let mut reach = 1u16 << si;
        let mut frontier = reach;
        while frontier != 0 {
            let mut next = 0u16;
            let mut f = frontier;
            while f != 0 {
                let u = f.trailing_zeros() as usize;
                next |= adj[u];
                f &= f - 1;
            }
            frontier = next & !reach;
            reach |= frontier;
            if reach == all_slots {
                break;
            }
        }
        if reach != all_slots {
            return false;
        }
    }
    true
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
    /// Min and max piece voxel counts among ancestor slots placed before this frame.
    placed_min: usize,
    placed_max: usize,
    /// Per-subset counts of ancestor placed pieces whose `dim_mask` is a subset of `s` (for early Hall pruning).
    dim_only_counts: [u8; 8],
    /// Per-subset counts of ancestor placed pieces whose `dim_mask` intersects `s`.
    dim_touch_counts: [u8; 8],
    /// Permanent blocking adjacency graphs along `[+X, +Y, +Z]` from fixed voxels + ancestor placements.
    lock_adj: [[u16; MAX_LOCK_SLOTS]; 3],
    /// Pattern index placed at this depth (to undo on backtrack).
    placed: Option<usize>,
}

/// Axis-aligned bounding box of the puzzle's active placement union (excluding immovable cage).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PuzzleBounds {
    pub min_x: i16,
    pub max_x: i16,
    pub min_y: i16,
    pub max_y: i16,
    pub min_z: i16,
    pub max_z: i16,
}

impl PuzzleBounds {
    #[inline]
    pub(crate) fn active_dims_mask(self) -> u8 {
        let mut m = 0u8;
        if self.max_x > self.min_x {
            m |= 1;
        }
        if self.max_y > self.min_y {
            m |= 2;
        }
        if self.max_z > self.min_z {
            m |= 4;
        }
        m
    }

    pub(crate) fn from_owner_counts(max: Int3D, owner_count: &[u8]) -> Self {
        let mut min_x = i16::MAX;
        let mut max_x = i16::MIN;
        let mut min_y = i16::MAX;
        let mut max_y = i16::MIN;
        let mut min_z = i16::MAX;
        let mut max_z = i16::MIN;
        for (off, &cnt) in owner_count.iter().enumerate() {
            if cnt > 0 {
                let p = xyz_from_offset(max, off);
                min_x = min_x.min(p.x);
                max_x = max_x.max(p.x);
                min_y = min_y.min(p.y);
                max_y = max_y.max(p.y);
                min_z = min_z.min(p.z);
                max_z = max_z.max(p.z);
            }
        }
        if min_x > max_x {
            Self {
                min_x: 0,
                max_x: 0,
                min_y: 0,
                max_y: 0,
                min_z: 0,
                max_z: 0,
            }
        } else {
            Self {
                min_x,
                max_x,
                min_y,
                max_y,
                min_z,
                max_z,
            }
        }
    }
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
pub(crate) struct FastRotTable {
    /// Proper rotations `rot ∈ 0..24` that map every placement volume onto a placement volume.
    pub(crate) rots: Vec<u8>,
    /// `dir_perm[r][dir]` = mapped axis direction `0..6` (`+X,-X,+Y,-Y,+Z,-Z`) under `rots[r]`.
    pub(crate) dir_perm: Vec<[u8; 6]>,
    /// `slot_perm[r][slot_idx]` = target slot index after rotation `rots[r]`.
    pub(crate) slot_perm: Vec<[usize; MAX_PIECES]>,
    /// `bit_perm[r][bit_idx]` = target overlap bit index after rotation `rots[r]`.
    pub(crate) bit_perm: Vec<Vec<u8>>,
    /// True if every slot's fixed (1-owner) voxels span the full bounding box of that slot,
    /// guaranteeing no proper rotation outside `rots` can map two valid assemblies onto each other.
    pub(crate) complete_for_dedup: bool,
}

/// Canonical first-move orbit `(dir, smask)` for holey (`allow_empty == true`) exact-cover GPU search.
#[derive(Clone, Debug)]
pub(crate) struct HoleyFirstMoveOrbit {
    /// Slide direction `0..6` (`+X,-X,+Y,-Y,+Z,-Z`).
    pub(crate) dir: u8,
    /// Bitmask of slots belonging to moving subset `S`.
    pub(crate) smask: u8,
    /// Overlap bits forbidden for slots in `S` (touching fixed voxels of `NS` at `+dir`).
    pub(crate) forbidden_s: u64,
    /// Overlap bits forbidden for slots in `NS` (touching fixed voxels of `S` at `-dir`).
    pub(crate) forbidden_ns: u64,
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

const MAX_VOX_SLOTS: usize = 16;
const MAX_VOX_BITS: usize = 64;

/// Prefix tag stored in `ExactCoverWorkItem.prefix` to identify the moving-subset size `k`
/// when `VoxelExhaustive` splits 4–5 piece symmetric frames across `k = 1..=(slot_count / 2)`.
const MOVE_K_PREFIX_TAG: u8 = 255;

/// Shared read-only L1-cache-resident lookup tables for the zero-RAM voxel-by-voxel exhaustive
/// bitboard engine (`ov_count <= 64`, `slot_count <= 16`).
#[derive(Clone)]
struct VoxelExhaustiveTables {
    ov_count: usize,
    all_ov_mask: u64,
    slot_count: usize,
    slot_mask: [u64; MAX_VOX_SLOTS],
    fixed_cnt: [u16; MAX_VOX_SLOTS],
    required_mask: u64,
    nbr_mask: [u64; MAX_VOX_BITS],
    nbr_dir: [[u8; 6]; MAX_VOX_BITS],
    fixed_touch_dir: [[u16; 6]; MAX_VOX_BITS],
    fixed_touch_any: [u16; MAX_VOX_BITS],
    fixed_lock_adj: [[u16; MAX_VOX_SLOTS]; 3],
    fixed_two_blocked: u8,
    fixed_comp_adj: [Vec<u64>; MAX_VOX_SLOTS],
    coords: [(u8, u8, u8); MAX_VOX_BITS],
    slice_masks: [[u64; crate::MAX_DIM]; 3],
    below_slice_mask: [[u64; crate::MAX_DIM]; 3],
    above_slice_mask: [[u64; crate::MAX_DIM]; 3],
    fixed_coord_masks: [[u32; 3]; MAX_VOX_SLOTS],
    bounds_min: [u8; 3],
    bounds_max: [u8; 3],
    active_dims: u8,
    /// Fast uniform-stride 3D bitboard shift parameters `(sx, sy, sz, m_px, m_nx, m_py, m_ny, m_pz, m_nz)`
    /// when overlap bits lie on a regular stride (e.g. a full 4x4x4 cube).
    uniform_grid: Option<(u32, u32, u32, u64, u64, u64, u64, u64, u64)>,
    /// Piece-index symmetry breaking: if slot `s` has identical `slot_mask` and `slot_fixed` to `s - 1`,
    /// `ident_prev[s] = (s - 1) as u8`, else `255`.
    ident_prev: [u8; MAX_VOX_SLOTS],
    all_slots_identical: bool,
    /// Proper 3D rotations `rot ∈ 0..24` (plus mirrors when `collapse_mirrors`) that map `ov_offsets`
    /// onto itself and preserve `required_mask` and `cage`.
    rot_bit_perms: Vec<[u8; MAX_VOX_BITS]>,
    /// Exact first-move `+X` forcing on 6-direction-symmetric frames with identical placement volumes
    /// (and no cage): `0` = disabled; `1` = 2–3 pieces (`S={0}`); `2` = 4–5 pieces (`S={0}` or `S={0,1}`).
    force_move_px_max_k: u8,
    choices: [[u8; MAX_VOX_SLOTS + 1]; MAX_VOX_BITS],
    choice_len: [u8; MAX_VOX_BITS],
    rem_after: [u64; MAX_VOX_BITS],
    /// True iff `rem_after[d]` is non-empty and forms a single 6-connected component.
    rem_after_connected: [bool; MAX_VOX_BITS],
    /// Bitmask of voxels `0..=d` that have at least one 6-neighbor in `rem_after[d]`.
    rem_after_nbr: [u64; MAX_VOX_BITS],
    /// Optional per-slot notchable slice bitmasks `(slice_mask, valid_option_masks)` when `notchable_only`.
    notchable_slot_slices: Option<Vec<Vec<(u64, Vec<u64>)>>>,
    check_lock: bool,
}

#[derive(Clone, Copy)]
struct VoxelExhaustiveFrame {
    depth: u8,
    next_ci: u8,
    end_ci: u8,
    move_k: u8,
    placed: [u64; MAX_VOX_SLOTS],
    placed_cnt: [u16; MAX_VOX_SLOTS],
    empty_cnt: u8,
    two_blocked: u8,
    lock_adj: [[u16; MAX_VOX_SLOTS]; 3],
}

struct VoxelExhaustiveState {
    tables: Arc<VoxelExhaustiveTables>,
    stack: Vec<VoxelExhaustiveFrame>,
    base_prefix: Vec<(u8, usize)>,
    occ_scratch: Vec<u32>,
    occ_stamp: u32,
    kept_ov_scratch: Vec<usize>,
}

impl VoxelExhaustiveTables {
    #[allow(clippy::too_many_arguments)]
    fn build(
        max: Int3D,
        puzzle_bounds: PuzzleBounds,
        slot_count: usize,
        slot_fixed: &[Vec<usize>],
        slot_ov_mask0: &[u64],
        ov_offsets: &[usize],
        ov_index: &[u32],
        required_mask: u64,
        allow_empty: bool,
        disassemble_only: bool,
        deduplicate: bool,
        collapse_mirrors: bool,
        min_piece_voxels: usize,
        cage: Option<&VoxelGrid>,
        precomputed_slices: &[Vec<Vec<Vec<usize>>>],
    ) -> Self {
        let ov_count = ov_offsets.len();
        let total = VoxelGrid::calc_size(max);
        let mut slot_mask = [0u64; MAX_VOX_SLOTS];
        let mut fixed_cnt = [0u16; MAX_VOX_SLOTS];
        let mut fixed_coord_masks = [[0u32; 3]; MAX_VOX_SLOTS];
        let mut fixed_owner = vec![0u16; total];
        for s in 0..slot_count {
            slot_mask[s] = slot_ov_mask0[s];
            fixed_cnt[s] = slot_fixed[s].len() as u16;
            let bit = 1u16 << s;
            for &off in &slot_fixed[s] {
                fixed_owner[off] |= bit;
                let p = xyz_from_offset(max, off);
                fixed_coord_masks[s][0] |= 1u32 << (p.x as u32);
                fixed_coord_masks[s][1] |= 1u32 << (p.y as u32);
                fixed_coord_masks[s][2] |= 1u32 << (p.z as u32);
            }
        }

        let mut coords = [(0u8, 0u8, 0u8); MAX_VOX_BITS];
        let mut slice_masks = [[0u64; crate::MAX_DIM]; 3];
        let mut nbr_mask = [0u64; MAX_VOX_BITS];
        let mut nbr_dir = [[64u8; 6]; MAX_VOX_BITS];
        let mut fixed_touch_dir = [[0u16; 6]; MAX_VOX_BITS];
        let mut fixed_touch_any = [0u16; MAX_VOX_BITS];

        for (b, &off) in ov_offsets.iter().enumerate() {
            let p = xyz_from_offset(max, off);
            coords[b] = (p.x as u8, p.y as u8, p.z as u8);
            slice_masks[0][p.x as usize] |= 1u64 << b;
            slice_masks[1][p.y as usize] |= 1u64 << b;
            slice_masks[2][p.z as usize] |= 1u64 << b;
            for (d, &(dx, dy, dz)) in DIRS_6.iter().enumerate() {
                let nx = p.x + dx;
                let ny = p.y + dy;
                let nz = p.z + dz;
                if nx >= 0 && nx < max.x && ny >= 0 && ny < max.y && nz >= 0 && nz < max.z {
                    let noff = offset_for_max(max, Int3D::new(nx, ny, nz));
                    let nb = ov_index[noff];
                    if nb != u32::MAX {
                        nbr_dir[b][d] = nb as u8;
                        nbr_mask[b] |= 1u64 << nb;
                    }
                    let fo = fixed_owner[noff];
                    if fo != 0 {
                        fixed_touch_dir[b][d] = fo;
                        fixed_touch_any[b] |= fo;
                    }
                }
            }
        }

        // Fixed-to-fixed lock adjacency
        let mut fixed_lock_adj = [[0u16; MAX_VOX_SLOTS]; 3];
        let mut fixed_two_blocked = 0u8;
        for s in 0..slot_count {
            for &off in &slot_fixed[s] {
                let p = xyz_from_offset(max, off);
                for (d, &(dx, dy, dz)) in DIRS_6.iter().enumerate() {
                    let nx = p.x + dx;
                    let ny = p.y + dy;
                    let nz = p.z + dz;
                    if nx >= 0 && nx < max.x && ny >= 0 && ny < max.y && nz >= 0 && nz < max.z {
                        let noff = offset_for_max(max, Int3D::new(nx, ny, nz));
                        let others = fixed_owner[noff] & !(1u16 << s);
                        if others != 0 {
                            let ax = d / 2;
                            if d % 2 == 0 {
                                fixed_lock_adj[ax][s] |= others;
                            } else {
                                let mut m = others;
                                while m != 0 {
                                    let o = m.trailing_zeros() as usize;
                                    m &= m - 1;
                                    fixed_lock_adj[ax][o] |= 1u16 << s;
                                }
                            }
                            if slot_count == 2 {
                                if s == 0 && (others & 2) != 0 {
                                    fixed_two_blocked |= 1u8 << d;
                                } else if s == 1 && (others & 1) != 0 {
                                    fixed_two_blocked |= 1u8 << (d ^ 1);
                                }
                            }
                        }
                    }
                }
            }
        }

        // Fixed component adjacency masks
        let mut fixed_comp_adj: [Vec<u64>; MAX_VOX_SLOTS] = std::array::from_fn(|_| Vec::new());
        for s in 0..slot_count {
            if !slot_fixed[s].is_empty() {
                let comps = split_connected_components(max, &slot_fixed[s], total);
                for comp in comps {
                    let mut adj_m = 0u64;
                    for &off in &comp {
                        let p = xyz_from_offset(max, off);
                        for &(dx, dy, dz) in &DIRS_6 {
                            let nx = p.x + dx;
                            let ny = p.y + dy;
                            let nz = p.z + dz;
                            if nx >= 0 && nx < max.x && ny >= 0 && ny < max.y && nz >= 0 && nz < max.z {
                                let nb = ov_index[offset_for_max(max, Int3D::new(nx, ny, nz))];
                                if nb != u32::MAX {
                                    adj_m |= 1u64 << nb;
                                }
                            }
                        }
                    }
                    fixed_comp_adj[s].push(adj_m);
                }
            }
        }

        // Detect uniform bitboard strides (e.g. 4x4x4 cube -> sx=1, sy=4, sz=16) for 6-instruction flood-fill & overhang checks.
        let uniform_grid = {
            let mut strides = [0u32; 3];
            let mut ok = ov_count >= 2;
            for ax in 0..3 {
                let d_pos = ax * 2;
                let d_neg = ax * 2 + 1;
                let mut found: Option<u32> = None;
                for b in 0..ov_count {
                    let np = nbr_dir[b][d_pos];
                    if np < 64 {
                        if (np as usize) <= b {
                            ok = false;
                            break;
                        }
                        let diff = (np as usize - b) as u32;
                        if let Some(prev) = found {
                            if prev != diff {
                                ok = false;
                                break;
                            }
                        } else {
                            found = Some(diff);
                        }
                    }
                    let nn = nbr_dir[b][d_neg];
                    if nn < 64 {
                        if (nn as usize) >= b {
                            ok = false;
                            break;
                        }
                        let diff = (b - nn as usize) as u32;
                        if let Some(prev) = found {
                            if prev != diff {
                                ok = false;
                                break;
                            }
                        } else {
                            found = Some(diff);
                        }
                    }
                }
                if !ok {
                    break;
                }
                strides[ax] = found.unwrap_or(0);
            }
            if ok {
                let mut masks = [0u64; 6];
                for b in 0..ov_count {
                    for d in 0..6 {
                        if nbr_dir[b][d] < 64 {
                            masks[d] |= 1u64 << b;
                        }
                    }
                }
                Some((
                    strides[0],
                    strides[1],
                    strides[2],
                    masks[0],
                    masks[1],
                    masks[2],
                    masks[3],
                    masks[4],
                    masks[5],
                ))
            } else {
                None
            }
        };

        // Piece-index symmetry breaking for identical adjacent slots.
        let mut ident_prev = [255u8; MAX_VOX_SLOTS];
        let mut all_slots_identical = slot_count >= 2;
        for s in 1..slot_count {
            if slot_mask[s] == slot_mask[s - 1] && slot_fixed[s] == slot_fixed[s - 1] {
                if deduplicate {
                    ident_prev[s] = (s - 1) as u8;
                }
            } else {
                all_slots_identical = false;
            }
        }
        if slot_count > 0 && !slot_fixed[0].is_empty() {
            all_slots_identical = false;
        }

        // Proper 3D rotations (plus mirror reflections when `collapse_mirrors` is enabled)
        // mapping `ov_offsets` onto itself (for zero-RAM canonical-min dedup when all slots
        // share the exact same placement volume, e.g. 2-piece 4x4x4 cube).
        let mut rot_bit_perms = Vec::new();
        let mut dirs_mapped_to_px = 0u8;
        if all_slots_identical && deduplicate {
            let apply_sym = |rot: u8, mirror: bool, p: Int3D| -> Int3D {
                let pm = if mirror {
                    Int3D::new(max.x - 1 - p.x, p.y, p.z)
                } else {
                    p
                };
                do_rot(rot, pm, max).0
            };
            let mirror_modes: &[bool] = if collapse_mirrors {
                &[false, true]
            } else {
                &[false]
            };
            for &mirror in mirror_modes {
                for rot in 0..24u8 {
                    if let Some(cg) = cage {
                        if !mirror {
                            if !crate::analysis::grid_invariant_under_rot(cg, max, rot) {
                                continue;
                            }
                        } else {
                            let mut cg_ok = true;
                            for z in 0..max.z {
                                for y in 0..max.y {
                                    for x in 0..max.x {
                                        if cg.get(x, y, z) != 0 {
                                            let np = apply_sym(rot, true, Int3D::new(x, y, z));
                                            if np.x < 0
                                                || np.x >= max.x
                                                || np.y < 0
                                                || np.y >= max.y
                                                || np.z < 0
                                                || np.z >= max.z
                                                || cg.get(np.x, np.y, np.z) == 0
                                            {
                                                cg_ok = false;
                                                break;
                                            }
                                        }
                                    }
                                    if !cg_ok {
                                        break;
                                    }
                                }
                                if !cg_ok {
                                    break;
                                }
                            }
                            if !cg_ok {
                                continue;
                            }
                        }
                    }
                    let mut bp = [0u8; MAX_VOX_BITS];
                    let mut ok = true;
                    for (bi, &off) in ov_offsets.iter().enumerate() {
                        let p = xyz_from_offset(max, off);
                        let np = apply_sym(rot, mirror, p);
                        if np.x < 0
                            || np.x >= max.x
                            || np.y < 0
                            || np.y >= max.y
                            || np.z < 0
                            || np.z >= max.z
                        {
                            ok = false;
                            break;
                        }
                        let nb = ov_index[offset_for_max(max, np)];
                        if nb == u32::MAX {
                            ok = false;
                            break;
                        }
                        bp[bi] = nb as u8;
                    }
                    if ok && rotate_bits_u64(required_mask, &bp[..ov_count], ov_count) == required_mask {
                        rot_bit_perms.push(bp);
                        let o = apply_sym(rot, mirror, Int3D::ZERO);
                        for (d, &(dx, dy, dz)) in DIRS_6.iter().enumerate() {
                            let rv = apply_sym(rot, mirror, Int3D::new(dx, dy, dz));
                            if rv.x - o.x == 1 && rv.y - o.y == 0 && rv.z - o.z == 0 {
                                dirs_mapped_to_px |= 1u8 << d;
                            }
                        }
                    }
                }
            }
        }

        // Exact first-move `+X` forcing: for 2..=5-piece puzzles on 6-direction-symmetric frames
        // with identical slots (and no cage), every disassemblable puzzle has a moving subset `S`
        // of size `1 <= |S| <= slot_count / 2` able to shift 1 step along some direction `d ∈ 0..6`.
        // Rotating `d -> +X` and relabeling `S` to `0..k` prunes blocked `+X` contacts from depth 1!
        let force_move_px_max_k = if disassemble_only
            && cage.is_none()
            && deduplicate
            && all_slots_identical
            && min_piece_voxels >= 1
            && (2..=5).contains(&slot_count)
            && dirs_mapped_to_px == 0x3F
        {
            (slot_count / 2) as u8
        } else {
            0u8
        };
        if force_move_px_max_k == 1 {
            // Piece 0 is distinguished as the `+X`-moving piece; only slots >= 1 remain interchangeable.
            ident_prev[1] = 255;
        }

        let mut below_slice_mask = [[0u64; crate::MAX_DIM]; 3];
        let mut above_slice_mask = [[0u64; crate::MAX_DIM]; 3];
        for ax in 0..3 {
            let mut acc = 0u64;
            for c in 0..crate::MAX_DIM {
                below_slice_mask[ax][c] = acc;
                acc |= slice_masks[ax][c];
            }
            let mut acc_hi = 0u64;
            for c in (0..crate::MAX_DIM).rev() {
                above_slice_mask[ax][c] = acc_hi;
                acc_hi |= slice_masks[ax][c];
            }
        }

        let all_ov_mask = if ov_count >= 64 {
            u64::MAX
        } else {
            (1u64 << ov_count) - 1
        };

        let mut choices = [[0u8; MAX_VOX_SLOTS + 1]; MAX_VOX_BITS];
        let mut choice_len = [0u8; MAX_VOX_BITS];
        let mut rem_after = [0u64; MAX_VOX_BITS];
        let mut rem_after_nbr = [0u64; MAX_VOX_BITS];
        for b in 0..ov_count {
            let bit = 1u64 << b;
            let mut len = 0usize;
            for s in 0..slot_count {
                if (slot_mask[s] & bit) != 0 {
                    choices[b][len] = s as u8;
                    len += 1;
                }
            }
            if allow_empty && (required_mask & bit) == 0 {
                choices[b][len] = slot_count as u8;
                len += 1;
            }
            choice_len[b] = len as u8;
            let mut r = 0u64;
            let mut r_nbr = 0u64;
            for b2 in (b + 1)..ov_count {
                r |= 1u64 << b2;
                r_nbr |= nbr_mask[b2];
            }
            rem_after[b] = r;
            rem_after_nbr[b] = r_nbr & !r;
        }

        let mut rem_after_connected = [false; MAX_VOX_BITS];
        for b in 0..ov_count {
            let r = rem_after[b];
            if r != 0 {
                let mut f = 1u64 << r.trailing_zeros();
                let mut frontier = f;
                while frontier != 0 {
                    let mut next = 0u64;
                    let mut fr = frontier;
                    while fr != 0 {
                        let u = fr.trailing_zeros() as usize;
                        fr &= fr - 1;
                        next |= nbr_mask[u];
                    }
                    frontier = (next & r) & !f;
                    f |= frontier;
                }
                rem_after_connected[b] = f == r;
            }
        }

        let notchable_slot_slices = if !precomputed_slices.is_empty() {
            let mut per_slot = Vec::with_capacity(slot_count);
            for slices in precomputed_slices.iter().take(slot_count) {
                let mut sm_list = Vec::with_capacity(slices.len());
                for opts in slices {
                    let mut slice_mask = 0u64;
                    let mut opt_masks = Vec::with_capacity(opts.len());
                    for opt in opts {
                        let mut m = 0u64;
                        for &off in opt {
                            let bi = ov_index[off];
                            if bi != u32::MAX {
                                m |= 1u64 << bi;
                            }
                        }
                        slice_mask |= m;
                        if !opt_masks.contains(&m) {
                            opt_masks.push(m);
                        }
                    }
                    if slice_mask != 0 {
                        sm_list.push((slice_mask, opt_masks));
                    }
                }
                per_slot.push(sm_list);
            }
            Some(per_slot)
        } else {
            None
        };

        Self {
            ov_count,
            all_ov_mask,
            slot_count,
            slot_mask,
            fixed_cnt,
            required_mask,
            nbr_mask,
            nbr_dir,
            fixed_touch_dir,
            fixed_touch_any,
            fixed_lock_adj,
            fixed_two_blocked,
            fixed_comp_adj,
            coords,
            slice_masks,
            below_slice_mask,
            above_slice_mask,
            fixed_coord_masks,
            bounds_min: [
                puzzle_bounds.min_x.max(0) as u8,
                puzzle_bounds.min_y.max(0) as u8,
                puzzle_bounds.min_z.max(0) as u8,
            ],
            bounds_max: [
                puzzle_bounds.max_x.max(0) as u8,
                puzzle_bounds.max_y.max(0) as u8,
                puzzle_bounds.max_z.max(0) as u8,
            ],
            active_dims: puzzle_bounds.active_dims_mask(),
            uniform_grid,
            ident_prev,
            all_slots_identical,
            rot_bit_perms,
            force_move_px_max_k,
            choices,
            choice_len,
            rem_after,
            rem_after_connected,
            rem_after_nbr,
            notchable_slot_slices,
            check_lock: disassemble_only
                && cage.is_none()
                && slot_count >= 2
                && force_move_px_max_k == 0,
        }
    }

    /// Returns `true` iff `p_mask` can slide 1 step in ANY of the 6 cardinal directions
    /// without colliding with `others_mask`.
    #[inline(always)]
    fn is_unblocked_any_dir(&self, p_mask: u64, others_mask: u64) -> bool {
        if let Some((sx, sy, sz, m_px, m_nx, m_py, m_ny, m_pz, m_nz)) = self.uniform_grid {
            if sx == 0 || (((p_mask & m_px) << sx) & others_mask) == 0 {
                return true;
            }
            if sx == 0 || (((p_mask & m_nx) >> sx) & others_mask) == 0 {
                return true;
            }
            if sy == 0 || (((p_mask & m_py) << sy) & others_mask) == 0 {
                return true;
            }
            if sy == 0 || (((p_mask & m_ny) >> sy) & others_mask) == 0 {
                return true;
            }
            if sz == 0 || (((p_mask & m_pz) << sz) & others_mask) == 0 {
                return true;
            }
            if sz == 0 || (((p_mask & m_nz) >> sz) & others_mask) == 0 {
                return true;
            }
            return false;
        }
        for d in 0..6 {
            let mut m = p_mask;
            let mut blocked = false;
            while m != 0 {
                let b = m.trailing_zeros() as usize;
                m &= m - 1;
                let nb = self.nbr_dir[b][d];
                if nb < 64 && ((others_mask >> nb) & 1) != 0 {
                    blocked = true;
                    break;
                }
            }
            if !blocked {
                return true;
            }
        }
        false
    }

    /// Returns `true` iff `p0_mask` has no voxel immediately to the `-X` of any voxel in `others_mask`
    /// (i.e. `p0_mask` can slide 1 step in `+X` without colliding with `others_mask`).
    #[inline(always)]
    fn is_unblocked_px(&self, p0_mask: u64, others_mask: u64) -> bool {
        if let Some((sx, _, _, m_px, _, _, _, _, _)) = self.uniform_grid {
            if sx > 0 {
                return (((p0_mask & m_px) << sx) & others_mask) == 0;
            }
            return true;
        }
        let mut m = p0_mask;
        while m != 0 {
            let b = m.trailing_zeros() as usize;
            m &= m - 1;
            let nb = self.nbr_dir[b][0];
            if nb < 64 && ((others_mask >> nb) & 1) != 0 {
                return false;
            }
        }
        true
    }

    #[inline(always)]
    fn flood_fill(&self, seed: u64, allowed: u64) -> u64 {
        let mut f = seed & allowed;
        if let Some((sx, sy, sz, m_px, m_nx, m_py, m_ny, m_pz, m_nz)) = self.uniform_grid {
            loop {
                let mut n = f;
                if sx > 0 {
                    n |= ((f & m_px) << sx) | ((f & m_nx) >> sx);
                }
                if sy > 0 {
                    n |= ((f & m_py) << sy) | ((f & m_ny) >> sy);
                }
                if sz > 0 {
                    n |= ((f & m_pz) << sz) | ((f & m_nz) >> sz);
                }
                n &= allowed;
                if n == f {
                    return f;
                }
                f = n;
            }
        } else {
            let mut frontier = f;
            while frontier != 0 {
                let mut next = 0u64;
                let mut fr = frontier;
                while fr != 0 {
                    let b = fr.trailing_zeros() as usize;
                    fr &= fr - 1;
                    next |= self.nbr_mask[b];
                }
                frontier = (next & allowed) & !f;
                f |= frontier;
            }
            f
        }
    }

    #[inline(always)]
    fn slot_connectivity_feasible(&self, s: usize, placed: u64, possible: u64) -> bool {
        let comps = &self.fixed_comp_adj[s];
        if comps.is_empty() {
            if placed.count_ones() <= 1 {
                return true;
            }
            let seed = 1u64 << placed.trailing_zeros();
            let reached = self.flood_fill(seed, possible);
            (reached & placed) == placed
        } else {
            let seed = comps[0] & possible;
            if seed == 0 {
                return placed == 0 && comps.len() == 1;
            }
            let reached = self.flood_fill(seed, possible);
            if (reached & placed) != placed {
                return false;
            }
            for &c_adj in &comps[1..] {
                if (reached & c_adj) == 0 {
                    return false;
                }
            }
            true
        }
    }

    /// Sound O(1) incremental `no_overhang_only` check on uniform-stride bitboards (e.g. 4x4x4 cube).
    /// Returns `false` only when NO print orientation among the 6 axes can possibly avoid overhangs.
    #[inline(always)]
    fn slot_no_overhang_feasible(&self, s: usize, placed: u64, possible: u64) -> bool {
        if self.fixed_cnt[s] > 0 || placed.count_ones() <= 1 {
            return true;
        }
        let Some((sx, sy, sz, m_px, m_nx, m_py, m_ny, m_pz, m_nz)) = self.uniform_grid else {
            return true;
        };
        // Check +Z first (in X-fastest Z-slowest DFS order, +Z support lies in rem_after for most
        // depths so this exits in 3 instructions whenever feasible).
        if sz > 0 {
            let unsup = placed & !((possible & m_nz) >> sz);
            if unsup == 0 {
                return true;
            }
            let c0 = self.coords[unsup.trailing_zeros() as usize].2 as usize;
            if (unsup & self.slice_masks[2][c0]) == unsup
                && (placed & self.above_slice_mask[2][c0]) == 0
            {
                return true;
            }
            let unsup = placed & !((possible & m_pz) << sz);
            if unsup == 0 {
                return true;
            }
            let c0 = self.coords[unsup.trailing_zeros() as usize].2 as usize;
            if (unsup & self.slice_masks[2][c0]) == unsup
                && (placed & self.below_slice_mask[2][c0]) == 0
            {
                return true;
            }
        } else {
            return true;
        }
        if sy > 0 {
            let unsup = placed & !((possible & m_ny) >> sy);
            if unsup == 0 {
                return true;
            }
            let c0 = self.coords[unsup.trailing_zeros() as usize].1 as usize;
            if (unsup & self.slice_masks[1][c0]) == unsup
                && (placed & self.above_slice_mask[1][c0]) == 0
            {
                return true;
            }
            let unsup = placed & !((possible & m_py) << sy);
            if unsup == 0 {
                return true;
            }
            let c0 = self.coords[unsup.trailing_zeros() as usize].1 as usize;
            if (unsup & self.slice_masks[1][c0]) == unsup
                && (placed & self.below_slice_mask[1][c0]) == 0
            {
                return true;
            }
        } else {
            return true;
        }
        if sx > 0 {
            let unsup = placed & !((possible & m_nx) >> sx);
            if unsup == 0 {
                return true;
            }
            let c0 = self.coords[unsup.trailing_zeros() as usize].0 as usize;
            if (unsup & self.slice_masks[0][c0]) == unsup
                && (placed & self.above_slice_mask[0][c0]) == 0
            {
                return true;
            }
            let unsup = placed & !((possible & m_px) << sx);
            if unsup == 0 {
                return true;
            }
            let c0 = self.coords[unsup.trailing_zeros() as usize].0 as usize;
            if (unsup & self.slice_masks[0][c0]) == unsup
                && (placed & self.below_slice_mask[0][c0]) == 0
            {
                return true;
            }
        } else {
            return true;
        }
        false
    }

    #[inline(always)]
    fn slot_dim_mask(&self, s: usize, mask: u64) -> u8 {
        let mut dm = 0u8;
        for ax in 0..3 {
            if (self.active_dims & (1u8 << ax)) == 0 {
                continue;
            }
            let lo = self.bounds_min[ax] as usize;
            let hi = self.bounds_max[ax] as usize;
            let has_lo = (mask & self.slice_masks[ax][lo]) != 0
                || (self.fixed_coord_masks[s][ax] & (1u32 << lo)) != 0;
            let has_hi = (mask & self.slice_masks[ax][hi]) != 0
                || (self.fixed_coord_masks[s][ax] & (1u32 << hi)) != 0;
            if has_lo && has_hi {
                dm |= 1u8 << ax;
            }
        }
        dm
    }
}

impl VoxelExhaustiveState {
    fn new(tables: Arc<VoxelExhaustiveTables>, total_grid_voxels: usize) -> Self {
        let mut stack = Vec::with_capacity(tables.ov_count + 2);
        let mk_range = if tables.force_move_px_max_k >= 2 {
            1..=tables.force_move_px_max_k
        } else {
            tables.force_move_px_max_k..=tables.force_move_px_max_k
        };
        for mk in mk_range.rev() {
            stack.push(VoxelExhaustiveFrame {
                depth: 0,
                next_ci: 0,
                end_ci: tables.choice_len[0],
                move_k: mk,
                placed: [0u64; MAX_VOX_SLOTS],
                placed_cnt: [0u16; MAX_VOX_SLOTS],
                empty_cnt: 0,
                two_blocked: tables.fixed_two_blocked,
                lock_adj: tables.fixed_lock_adj,
            });
        }
        Self {
            tables,
            stack,
            base_prefix: Vec::new(),
            occ_scratch: vec![0u32; total_grid_voxels],
            occ_stamp: 0,
            kept_ov_scratch: Vec::with_capacity(MAX_VOX_BITS),
        }
    }

    fn clone_fresh(&self) -> Self {
        Self::new(self.tables.clone(), self.occ_scratch.len())
    }

    fn try_split_work(&mut self, cur_weight: u64) -> Option<(ExactCoverWorkItem, u64)> {
        let split_idx = self
            .stack
            .iter()
            .position(|f| f.end_ci.saturating_sub(f.next_ci) >= 2)?;
        let f = &mut self.stack[split_idx];
        let rem = f.end_ci - f.next_ci;
        let mid = f.next_ci + rem / 2;
        let old_end = f.end_ci;
        let depth = f.depth;
        let move_k = f.move_k;
        f.end_ci = mid;

        let mut prefix = self.base_prefix.clone();
        if self.tables.force_move_px_max_k >= 2
            && prefix.first().is_none_or(|&(tag, _)| tag != MOVE_K_PREFIX_TAG)
        {
            prefix.insert(0, (MOVE_K_PREFIX_TAG, move_k as usize));
        }
        for anc in &self.stack[..split_idx] {
            if anc.move_k == move_k {
                let chosen_ci = anc.next_ci.saturating_sub(1) as usize;
                prefix.push((anc.depth, chosen_ci));
            }
        }

        let stolen_w = if cur_weight > 1 {
            (cur_weight / 2).clamp(1, cur_weight - 1)
        } else {
            0
        };
        Some((
            ExactCoverWorkItem {
                prefix,
                slot_idx: depth,
                start_idx: mid as usize,
                end_idx: old_end as usize,
                weight: stolen_w,
            },
            cur_weight - stolen_w,
        ))
    }

    fn export_remaining_work(&self, cur_weight: u64) -> Vec<ExactCoverWorkItem> {
        let mut out = Vec::new();
        for (idx, f) in self.stack.iter().enumerate() {
            if f.next_ci < f.end_ci {
                let mut prefix = self.base_prefix.clone();
                if self.tables.force_move_px_max_k >= 2
                    && prefix.first().is_none_or(|&(tag, _)| tag != MOVE_K_PREFIX_TAG)
                {
                    prefix.insert(0, (MOVE_K_PREFIX_TAG, f.move_k as usize));
                }
                for anc in &self.stack[..idx] {
                    if anc.move_k == f.move_k {
                        let chosen_ci = anc.next_ci.saturating_sub(1) as usize;
                        prefix.push((anc.depth, chosen_ci));
                    }
                }
                out.push(ExactCoverWorkItem {
                    prefix,
                    slot_idx: f.depth,
                    start_idx: f.next_ci as usize,
                    end_idx: f.end_ci as usize,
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
}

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
    puzzle_bounds: PuzzleBounds,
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
    min_empty_ov: usize,
    max_empty_ov: usize,
    stack: Vec<ExactCoverFrame>,
    free_cands: Vec<Vec<Vec<usize>>>,
    lock_table: Option<Arc<FastLockTable>>,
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
    /// Canonical first-move orbits for holey (`allow_empty == true`) GPU exact-cover search.
    holey_orbits: Vec<HoleyFirstMoveOrbit>,
    /// Currently active holey first-move orbit index when executing an orbit-scoped work item.
    active_holey_orbit: Option<usize>,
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
    voxel_exhaustive: Option<VoxelExhaustiveState>,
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
        let puzzle_bounds = PuzzleBounds::from_owner_counts(max, &owner_count);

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
        let min_empty_ov = if options.allow_empty {
            let m = options.min_empty_voxels.min(max_empty_ov);
            if seed_occ_mapped.is_some() {
                m.min(seed_empty_ov)
            } else {
                m
            }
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
                        if single_word && ov_count > 0 && slot_count <= MAX_VOX_SLOTS {
                            let tables = Arc::new(VoxelExhaustiveTables::build(
                                max,
                                puzzle_bounds,
                                slot_count,
                                &slot_fixed,
                                &slot_ov_mask0,
                                &ov_offsets,
                                &ov_index,
                                required_bit0,
                                options.allow_empty,
                                options.disassemble_only,
                                options.deduplicate,
                                options.collapse_mirrors,
                                options.min_piece_voxels,
                                aligned_cage.as_ref(),
                                &precomputed_slices,
                            ));
                            let fast_rot = try_build_fast_rot_table(
                                &active,
                                &slot_fixed,
                                &ov_offsets,
                                &ov_index,
                                max,
                                aligned_cage.as_ref(),
                                options.collapse_mirrors,
                            );
                            let use_fast_dedup = slot_count <= 8
                                && fast_rot.as_ref().is_some_and(|rt| rt.complete_for_dedup);
                            let canonical_tree_pruning =
                                options.deduplicate && !tables.rot_bit_perms.is_empty();
                            let vex_state = VoxelExhaustiveState::new(tables, total);
                            return Ok(Self {
                                options,
                                max,
                                puzzle_bounds,
                                slot_count,
                                ov_offsets,
                                ov_words,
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
                                used: vec![0u64; ov_words],
                                used0: 0,
                                chosen: vec![0usize; slot_count],
                                used_ov_count: 0,
                                min_empty_ov,
                                max_empty_ov,
                                stack: Vec::new(),
                                free_cands: Vec::new(),
                                lock_table: None,
                                disasm: Disassembler::new(),
                                seen_fast: HashSet::with_hasher(GenFxBuildHasher),
                                seen_keys: HashSet::with_hasher(GenFxBuildHasher),
                                fast_rot,
                                use_fast_dedup,
                                canonical_tree_pruning,
                                rot_to_root: Vec::new(),
                                holey_orbits: Vec::new(),
                                active_holey_orbit: None,
                                min_retain_rank: 0,
                                direct_analysis,
                                direct_placements,
                                verify_result_grid,
                                verify_edge_grid,
                                verify_placements,
                                cancel: None,
                                cached_ro_count: 0,
                                constructive: None,
                                hill_climb: None,
                                voxel_exhaustive: Some(vex_state),
                                stats: GeneratorStats::default(),
                                solutions: Vec::new(),
                                retained_keys: Vec::new(),
                                finished: false,
                            });
                        }
                        return Err(
                            "One or more placement slots exceed exhaustive limits (>64 total overlap voxels or >16 placement slots). Switch Search mode to 'Auto', 'Sampled', or 'Hill-climb'."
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
                if options.no_overhang_only
                    || options.piece_fills_dimension
                    || options.equal_per_dimension
                    || options.balanced_pieces
                {
                    let mut tmp_occ = vec![0u32; total];
                    let mut tmp_stamp = 0u32;
                    let mut counts = Vec::with_capacity(slot_count);
                    let mut dmasks = Vec::with_capacity(slot_count);
                    for si in 0..slot_count {
                        let id = (si + 1) as u8;
                        let voxels: Vec<usize> = occ
                            .iter()
                            .enumerate()
                            .filter_map(|(off, &v)| (v == id).then_some(off))
                            .collect();
                        counts.push(voxels.len());
                        let dm = bridged_dims_mask(max, puzzle_bounds, &voxels, &[]);
                        dmasks.push(dm);
                        if options.no_overhang_only
                            && !has_no_overhang_offsets(
                                max,
                                &voxels,
                                &[],
                                &mut tmp_occ,
                                &mut tmp_stamp,
                            )
                        {
                            return Err(format!(
                                "Starting solution piece for placement P{} has overhangs. Turn off 'No overhang' if the starting solution has pieces with overhangs.",
                                si + 1
                            ));
                        }
                        if (options.piece_fills_dimension || options.equal_per_dimension)
                            && !fills_dimension_offsets(max, puzzle_bounds, &voxels, &[])
                        {
                            return Err(format!(
                                "Starting solution piece for placement P{} does not bridge a full dimension of the puzzle. Turn off 'Piece fills dimension' / 'Equal on each dimension' to evolve from this solution.",
                                si + 1
                            ));
                        }
                    }
                    if options.equal_per_dimension
                        && !dim_masks_can_be_equal(&dmasks, puzzle_bounds.active_dims_mask())
                    {
                        return Err(
                            "Starting solution pieces are not equally distributed across the puzzle's dimensions. Turn off 'Equal on each dimension' to evolve from this solution."
                                .to_string(),
                        );
                    }
                    if options.balanced_pieces
                        && !counts_are_balanced(&counts, options.max_piece_diff)
                    {
                        let lo = counts.iter().copied().min().unwrap_or(0);
                        let hi = counts.iter().copied().max().unwrap_or(0);
                        return Err(format!(
                            "Starting solution pieces differ by {} blocks ({lo}..{hi}), exceeding max difference {}. Increase 'Max block difference' or turn off 'Balanced pieces'.",
                            hi.saturating_sub(lo),
                            options.max_piece_diff
                        ));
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
                puzzle_bounds,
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
                min_empty_ov,
                max_empty_ov,
                stack: Vec::new(),
                free_cands: Vec::new(),
                lock_table: None,
                disasm,
                seen_fast: HashSet::with_hasher(GenFxBuildHasher),
                seen_keys: HashSet::with_hasher(GenFxBuildHasher),
                fast_rot: None,
                use_fast_dedup: false,
                canonical_tree_pruning: false,
                rot_to_root: Vec::new(),
                holey_orbits: Vec::new(),
                active_holey_orbit: None,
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
                voxel_exhaustive: None,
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
                    puzzle_bounds,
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
                    puzzle_bounds,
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

        let lock_table = if single_word
            && ov_count > 0
            && options.disassemble_only
            && !has_cage
            && (2..=MAX_LOCK_SLOTS).contains(&slot_count)
        {
            let (lt, ov_shift_next) =
                build_fast_lock_table(max, slot_count, &slot_fixed, &ov_offsets, &ov_index);
            for pats in &mut slot_patterns {
                for pat in pats.iter_mut() {
                    let mut m = pat.bit0;
                    let mut shifted = [0u64; 3];
                    while m != 0 {
                        let b = m.trailing_zeros() as usize;
                        m &= m - 1;
                        for ax in 0..3 {
                            let nb = ov_shift_next[b][ax];
                            if nb < 64 {
                                shifted[ax] |= 1u64 << nb;
                            }
                        }
                    }
                    pat.shifted_bit0 = shifted;
                }
            }
            Some(Arc::new(lt))
        } else {
            None
        };

        if single_word {
            if let Some(err) = find_incompatible_slot_pairs_u64(
                &slot_patterns,
                &slot_ov_mask0,
                options.require_connected,
            ) {
                return Err(err);
            }
        }

        // Early feasibility checks before starting search.
        if options.balanced_pieces && slot_count > 1 {
            let mut max_of_mins = 0usize;
            let mut min_of_maxs = usize::MAX;
            for si in 0..slot_count {
                let fixed_len = slot_fixed[si].len();
                let mut lo = usize::MAX;
                let mut hi = 0usize;
                for p in &slot_patterns[si] {
                    let v = fixed_len + p.bit_count;
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
                max_of_mins = max_of_mins.max(lo);
                min_of_maxs = min_of_maxs.min(hi);
            }
            if max_of_mins.saturating_sub(min_of_maxs) > options.max_piece_diff {
                return Err(format!(
                    "No balanced puzzle is possible with max block difference {} (placement piece sizes cannot overlap within that range).",
                    options.max_piece_diff
                ));
            }
        }
        if options.equal_per_dimension && slot_count > 1 {
            let active_dims = puzzle_bounds.active_dims_mask();
            let slot_union_masks: Vec<u8> = (0..slot_count)
                .map(|si| {
                    slot_patterns[si]
                        .iter()
                        .fold(0u8, |acc, p| acc | (p.dim_mask & active_dims))
                })
                .collect();
            if !dim_masks_can_be_equal(&slot_union_masks, active_dims) {
                return Err(
                    "Placement volumes cannot be distributed equally across the puzzle's dimensions with the selected constraints."
                        .to_string(),
                );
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
                options.collapse_mirrors,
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

        let holey_orbits = if !want_hill_climb
            && !has_cage
            && options.disassemble_only
            && options.allow_empty
            && single_word
            && ov_count > 0
            && canonical_tree_pruning
            && (3..=8).contains(&slot_count)
        {
            build_holey_first_move_orbits(
                max,
                slot_count,
                &slot_fixed,
                &slot_patterns,
                &ov_offsets,
                &ov_index,
                fast_rot.as_ref().unwrap(),
            )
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
                        let mut turn_off = Vec::new();
                        if options.notchable_only {
                            turn_off.push("'Notchable only'");
                        }
                        if options.no_overhang_only {
                            turn_off.push("'No overhang'");
                        }
                        if options.piece_fills_dimension || options.equal_per_dimension {
                            turn_off.push("'Piece fills dimension'");
                        }
                        let hint = if turn_off.is_empty() {
                            String::new()
                        } else {
                            format!(
                                " Turn off {} if the starting solution does not satisfy those constraints.",
                                turn_off.join(" or ")
                            )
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
                if options.equal_per_dimension {
                    let dmasks: Vec<u8> = (0..slot_count)
                        .map(|si| slot_patterns[si][seed_chosen[si]].dim_mask)
                        .collect();
                    if !dim_masks_can_be_equal(&dmasks, puzzle_bounds.active_dims_mask()) {
                        return Err(
                            "Starting solution pieces are not equally distributed across the puzzle's dimensions. Turn off 'Equal on each dimension' to evolve from this solution."
                                .to_string(),
                        );
                    }
                }
                if options.balanced_pieces {
                    let counts: Vec<usize> = (0..slot_count)
                        .map(|si| slot_fixed[si].len() + slot_patterns[si][seed_chosen[si]].bit_count)
                        .collect();
                    if !counts_are_balanced(&counts, options.max_piece_diff) {
                        let lo = counts.iter().copied().min().unwrap_or(0);
                        let hi = counts.iter().copied().max().unwrap_or(0);
                        return Err(format!(
                            "Starting solution pieces differ by {} blocks ({lo}..{hi}), exceeding max difference {}. Increase 'Max block difference' or turn off 'Balanced pieces'.",
                            hi.saturating_sub(lo),
                            options.max_piece_diff
                        ));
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
            puzzle_bounds,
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
            min_empty_ov,
            max_empty_ov,
            stack: Vec::with_capacity(slot_count + 1),
            free_cands: Vec::with_capacity(slot_count + 1),
            lock_table: lock_table.clone(),
            disasm,
            seen_fast: HashSet::with_hasher(GenFxBuildHasher),
            seen_keys: HashSet::with_hasher(GenFxBuildHasher),
            fast_rot,
            use_fast_dedup,
            canonical_tree_pruning,
            rot_to_root,
            holey_orbits,
            active_holey_orbit: None,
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
            voxel_exhaustive: None,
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
            let init_lock_adj = lock_table
                .as_deref()
                .map_or([[0u16; MAX_LOCK_SLOTS]; 3], |lt| lt.fixed_blocks);
            gen.stack.push(ExactCoverFrame {
                depth: 0,
                slot_idx: root_slot,
                next_idx: 0,
                end_idx: root_len,
                slot_cands: all_cands,
                assigned_slots_mask: 1u64 << root_slot,
                placed_min: usize::MAX,
                placed_max: 0,
                dim_only_counts: [0; 8],
                dim_touch_counts: [0; 8],
                lock_adj: init_lock_adj,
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
            puzzle_bounds: self.puzzle_bounds,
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
            min_empty_ov: self.min_empty_ov,
            max_empty_ov: self.max_empty_ov,
            stack: Vec::with_capacity(self.slot_count + 1),
            free_cands: Vec::with_capacity(self.slot_count + 1),
            lock_table: self.lock_table.clone(),
            disasm: Disassembler::new(),
            seen_fast: HashSet::with_hasher(GenFxBuildHasher),
            seen_keys: HashSet::with_hasher(GenFxBuildHasher),
            fast_rot: self.fast_rot.clone(),
            use_fast_dedup: self.use_fast_dedup,
            canonical_tree_pruning: self.canonical_tree_pruning,
            rot_to_root: self.rot_to_root.clone(),
            holey_orbits: self.holey_orbits.clone(),
            active_holey_orbit: None,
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
            voxel_exhaustive: None,
            stats: GeneratorStats::default(),
            solutions: Vec::new(),
            retained_keys: Vec::new(),
            finished: false,
        };
        let all_cands: Vec<Vec<usize>> = (0..self.slot_count)
            .map(|si| (0..self.slot_patterns[si].len()).collect())
            .collect();
        let init_lock_adj = self
            .lock_table
            .as_deref()
            .map_or([[0u16; MAX_LOCK_SLOTS]; 3], |lt| lt.fixed_blocks);
        probe.stack.push(ExactCoverFrame {
            depth: 0,
            slot_idx: self.root_slot,
            next_idx: root_idx,
            end_idx: root_idx + 1,
            slot_cands: all_cands,
            assigned_slots_mask: 1u64 << self.root_slot,
            placed_min: usize::MAX,
            placed_max: 0,
            dim_only_counts: [0; 8],
            dim_touch_counts: [0; 8],
            lock_adj: init_lock_adj,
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

    /// True if this generator can offload its last 2 exact-cover depths (`slot_count - 2`)
    /// to the `wgpu` GPU compute shader.
    pub fn supports_gpu_exact_cover(&self) -> bool {
        self.options.use_gpu
            && self.single_word
            && self.first_move_tasks.is_none()
            && self.constructive.is_none()
            && self.hill_climb.is_none()
            && self.voxel_exhaustive.is_none()
            && !self.slot_patterns.is_empty()
            && (4..=8).contains(&self.slot_count)
            && self.slot_patterns.iter().all(|p| p.len() <= u16::MAX as usize)
    }

    /// True if this generator can use Holey First-Move Closure orbits on the GPU.
    pub fn has_gpu_holey_orbits(&self) -> bool {
        self.supports_gpu_exact_cover() && !self.holey_orbits.is_empty()
    }

    /// Build weighted depth-1 `ExactCoverWorkItem`s across all canonical Holey First-Move Orbits
    /// (`prefix[0] = (0x80 | orbit_idx, 0)`), summing to `CHECKPOINT_TOTAL_WEIGHT`.
    pub fn initial_gpu_holey_orbit_work_items(&self) -> Vec<ExactCoverWorkItem> {
        if self.holey_orbits.is_empty() || self.slot_patterns.is_empty() {
            return Vec::new();
        }
        const TARGET_SHARDS: usize = 4_096;
        let ov_count = self.ov_offsets.len();
        let max_filled = ov_count.saturating_sub(self.min_empty_ov);
        let min_filled = ov_count.saturating_sub(self.max_empty_ov);
        let req_mask = self.required_bit0;
        let balanced = self.options.balanced_pieces;
        let max_diff = self.options.max_piece_diff;

        // (orbit_idx, s0, pi0, s1, cc1, est)
        let mut roots: Vec<(usize, usize, usize, usize, usize, f64)> = Vec::new();
        let mut total_cc = 0usize;
        let mut total_est = 0.0f64;

        for (oi, orb) in self.holey_orbits.iter().enumerate() {
            let ax = (orb.dir / 2) as usize;
            let is_neg = (orb.dir & 1) != 0;
            // Pre-filter each slot's patterns by static fixed-voxel bans.
            let mut slot_allowed: Vec<Vec<usize>> = Vec::with_capacity(self.slot_count);
            let mut ok_orb = true;
            for si in 0..self.slot_count {
                let in_s = (orb.smask & (1u8 << si)) != 0;
                let forb = if in_s {
                    orb.forbidden_s
                } else {
                    orb.forbidden_ns
                };
                let cands: Vec<usize> = self.slot_patterns[si]
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| (p.bit0 & forb) == 0)
                    .map(|(pi, _)| pi)
                    .collect();
                if cands.is_empty() {
                    ok_orb = false;
                    break;
                }
                slot_allowed.push(cands);
            }
            if !ok_orb {
                continue;
            }
            let s0 = (0..self.slot_count)
                .min_by_key(|&si| slot_allowed[si].len())
                .unwrap_or(0);
            let s0_in_s = (orb.smask & (1u8 << s0)) != 0;
            let fixed_s0 = self.slot_fixed[s0].len();

            for &pi0 in &slot_allowed[s0] {
                let p0 = &self.slot_patterns[s0][pi0];
                if p0.bit_count > max_filled {
                    continue;
                }
                let v0 = fixed_s0 + p0.bit_count;
                let u0 = p0.bit0;
                let s0_sh = p0.shifted_bit0[ax];

                let mut best_s1 = 0usize;
                let mut best_len = usize::MAX;
                let mut rem_union = 0u64;
                let mut sum_min_b = 0usize;
                let mut sum_max_b = 0usize;
                let mut est = 1.0f64;
                let mut possible = true;

                for s2 in 0..self.slot_count {
                    if s2 == s0 {
                        continue;
                    }
                    let s2_in_s = (orb.smask & (1u8 << s2)) != 0;
                    let fixed_s2 = self.slot_fixed[s2].len();
                    let mut cnt = 0usize;
                    let mut s_min = usize::MAX;
                    let mut s_max = 0usize;
                    for &pi2 in &slot_allowed[s2] {
                        let p2 = &self.slot_patterns[s2][pi2];
                        if (p2.bit0 & u0) != 0 {
                            continue;
                        }
                        if s0_in_s != s2_in_s {
                            let clash = if s0_in_s {
                                if !is_neg {
                                    (s0_sh & p2.bit0) != 0
                                } else {
                                    (p2.shifted_bit0[ax] & u0) != 0
                                }
                            } else if !is_neg {
                                (p2.shifted_bit0[ax] & u0) != 0
                            } else {
                                (s0_sh & p2.bit0) != 0
                            };
                            if clash {
                                continue;
                            }
                        }
                        if balanced {
                            let v2 = fixed_s2 + p2.bit_count;
                            if v2.max(v0) - v2.min(v0) > max_diff {
                                continue;
                            }
                        }
                        cnt += 1;
                        rem_union |= p2.bit0;
                        s_min = s_min.min(p2.bit_count);
                        s_max = s_max.max(p2.bit_count);
                    }
                    if cnt == 0 {
                        possible = false;
                        break;
                    }
                    sum_min_b += s_min;
                    sum_max_b += s_max;
                    est *= cnt as f64;
                    if cnt < best_len {
                        best_len = cnt;
                        best_s1 = s2;
                    }
                }
                if !possible {
                    continue;
                }
                let req_ok = ((u0 | rem_union) & req_mask) == req_mask;
                let max_p = p0.bit_count
                    + ((rem_union & !u0).count_ones() as usize).min(sum_max_b);
                let min_p = p0.bit_count + sum_min_b;
                if req_ok && max_p >= min_filled && min_p <= max_filled {
                    let est = est.clamp(1.0, 1e200);
                    total_cc = total_cc.saturating_add(best_len);
                    total_est += est;
                    roots.push((oi, s0, pi0, best_s1, best_len, est));
                }
            }
        }

        let mut items = Vec::new();
        let mut item_ests = Vec::new();
        if total_cc <= TARGET_SHARDS {
            items.reserve(total_cc);
            item_ests.reserve(total_cc);
            for (oi, s0, pi0, s1, cc, est) in roots {
                let per = est / (cc as f64);
                for c in 0..cc {
                    items.push(ExactCoverWorkItem {
                        prefix: vec![(0x80 | (oi as u8), 0), (s0 as u8, pi0)],
                        slot_idx: s1 as u8,
                        start_idx: c,
                        end_idx: c + 1,
                        weight: 0,
                    });
                    item_ests.push(per);
                }
            }
        } else {
            let inv_total = if total_est > 0.0 { 1.0 / total_est } else { 0.0 };
            for (oi, s0, pi0, s1, cc, est) in roots {
                let target_chunks = if inv_total > 0.0 {
                    ((est * inv_total) * (TARGET_SHARDS as f64)).round() as usize
                } else {
                    1
                };
                let chunks = target_chunks.clamp(1, cc);
                let base = cc / chunks;
                let rem = cc % chunks;
                let mut cur = 0usize;
                for k in 0..chunks {
                    let len = base + usize::from(k < rem);
                    let end = cur + len;
                    items.push(ExactCoverWorkItem {
                        prefix: vec![(0x80 | (oi as u8), 0), (s0 as u8, pi0)],
                        slot_idx: s1 as u8,
                        start_idx: cur,
                        end_idx: end,
                        weight: 0,
                    });
                    item_ests.push(est * (len as f64 / cc as f64));
                    cur = end;
                }
            }
        }

        if !items.is_empty() {
            let mut weights = vec![0u64; items.len()];
            assign_proportional_weights(&mut weights, &item_ests);
            for (it, w) in items.iter_mut().zip(weights) {
                it.weight = w;
            }
            if self.options.randomized && items.len() > 1 {
                let mut rng = Rng::new(self.options.seed ^ 0x517c_c1b7_2722_0a95);
                rng.shuffle(&mut items);
            }
        }
        items
    }

    /// Create a reusable GPU exact-cover compute engine for this generator's pattern tables.
    #[cfg(feature = "gpu")]
    pub fn create_gpu_exact_cover_engine(
        &self,
    ) -> Result<crate::gpu_gen::GpuExactCoverEngine, String> {
        let ov_count = self.ov_offsets.len();
        let min_filled = ov_count.saturating_sub(self.max_empty_ov);
        let max_filled = ov_count.saturating_sub(self.min_empty_ov);
        let fixed_lens: Vec<usize> = self.slot_fixed.iter().map(Vec::len).collect();
        crate::gpu_gen::GpuExactCoverEngine::new(
            self.slot_count,
            ov_count,
            min_filled,
            max_filled,
            self.required_bit0,
            &fixed_lens,
            &self.slot_patterns,
            self.lock_table.as_deref(),
            self.fast_rot.as_ref(),
            self.canonical_tree_pruning,
            self.options.balanced_pieces,
            self.options.max_piece_diff,
            self.options.equal_per_dimension,
            self.puzzle_bounds.active_dims_mask(),
            &self.holey_orbits,
        )
    }

    /// Advance the CPU exact-cover DFS only down to depth `slot_count - 2`, pushing surviving
    /// `(slot_count - 2)`-piece prefixes into `out` for batch GPU evaluation.
    #[cfg(feature = "gpu")]
    pub fn collect_gpu_exact_cover_tasks(
        &mut self,
        max_tasks: usize,
        out: &mut Vec<crate::gpu_gen::GpuExactCoverTask>,
    ) -> StepStatus {
        if self.finished {
            return StepStatus::Finished;
        }
        let ov_count = self.ov_offsets.len();
        let req_mask = self.required_bit0;
        let max_filled = ov_count.saturating_sub(self.min_empty_ov);
        let min_filled = ov_count.saturating_sub(self.max_empty_ov);
        let slot_count = self.slot_count;
        let target_depth = slot_count.saturating_sub(2);
        let balanced = self.options.balanced_pieces;
        let max_diff = self.options.max_piece_diff;
        let active_orb = self
            .active_holey_orbit
            .and_then(|oi| self.holey_orbits.get(oi).map(|o| (oi, o.clone())));

        while out.len() < max_tasks {
            let Some(frame) = self.stack.last_mut() else {
                self.stats.progress = 100_000;
                self.finished = true;
                return StepStatus::Finished;
            };
            let depth = frame.depth;
            let slot_idx = frame.slot_idx;

            if let Some(prev_pi) = frame.placed.take() {
                let prev = &self.slot_patterns[slot_idx][prev_pi];
                self.used0 &= !prev.bit0;
                self.used[0] = self.used0;
                self.used_ov_count -= prev.bit_count;
            }

            if frame.next_idx >= frame.end_idx
                || frame.next_idx >= frame.slot_cands[slot_idx].len()
            {
                let popped = self.stack.pop().unwrap();
                self.free_cands.push(popped.slot_cands);
                continue;
            }

            let pat_idx = frame.slot_cands[slot_idx][frame.next_idx];
            frame.next_idx += 1;

            let pat_bit0 = self.slot_patterns[slot_idx][pat_idx].bit0;
            if (pat_bit0 & self.used0) != 0 {
                continue;
            }

            if active_orb.is_none() && self.canonical_tree_pruning && depth > 0 {
                let root_bit0 = self.slot_patterns[self.root_slot][self.chosen[self.root_slot]].bit0;
                let rt = self.fast_rot.as_ref().unwrap();
                let mut smaller = false;
                for &r in &self.rot_to_root[slot_idx] {
                    if rotate_bits_u64(pat_bit0, &rt.bit_perm[r], ov_count) < root_bit0 {
                        smaller = true;
                        break;
                    }
                }
                if smaller {
                    self.stats.pruned += 1;
                    continue;
                }
            }

            let added = self.slot_patterns[slot_idx][pat_idx].bit_count;
            if self.used_ov_count + added > max_filled {
                self.stats.pruned += 1;
                continue;
            }
            let piece_voxels = self.slot_fixed[slot_idx].len() + added;
            let new_min = frame.placed_min.min(piece_voxels);
            let new_max = frame.placed_max.max(piece_voxels);
            if balanced && new_max.saturating_sub(new_min) > max_diff {
                self.stats.pruned += 1;
                continue;
            }

            let mut new_lock_adj = frame.lock_adj;
            let mut orb_s_used = 0u64;
            let mut orb_ns_used = 0u64;
            let mut orb_s_sh = 0u64;
            let mut orb_ns_sh = 0u64;
            if let Some((_, ref orb)) = active_orb {
                let ax = (orb.dir / 2) as usize;
                let is_neg = (orb.dir & 1) != 0;
                let in_s = (orb.smask & (1u8 << slot_idx)) != 0;
                let forb = if in_s { orb.forbidden_s } else { orb.forbidden_ns };
                if (pat_bit0 & forb) != 0 {
                    self.stats.pruned += 1;
                    continue;
                }
                let prev_placed_mask = frame.assigned_slots_mask & !(1u64 << slot_idx);
                let mut pm = prev_placed_mask;
                while pm != 0 {
                    let sj = pm.trailing_zeros() as usize;
                    pm &= pm - 1;
                    let qp = &self.slot_patterns[sj][self.chosen[sj]];
                    if (orb.smask & (1u8 << sj)) != 0 {
                        orb_s_used |= qp.bit0;
                        orb_s_sh |= qp.shifted_bit0[ax];
                    } else {
                        orb_ns_used |= qp.bit0;
                        orb_ns_sh |= qp.shifted_bit0[ax];
                    }
                }
                let p_sh = self.slot_patterns[slot_idx][pat_idx].shifted_bit0[ax];
                if in_s {
                    orb_s_used |= pat_bit0;
                    orb_s_sh |= p_sh;
                } else {
                    orb_ns_used |= pat_bit0;
                    orb_ns_sh |= p_sh;
                }
                let blocked = if !is_neg {
                    (orb_s_sh & orb_ns_used) != 0
                } else {
                    (orb_ns_sh & orb_s_used) != 0
                };
                if blocked {
                    self.stats.pruned += 1;
                    continue;
                }
            } else if let Some(ref lt) = self.lock_table {
                let prev_placed_mask = frame.assigned_slots_mask & !(1u64 << slot_idx);
                lt.apply_placed(
                    &mut new_lock_adj,
                    slot_idx,
                    &self.slot_patterns[slot_idx][pat_idx],
                    prev_placed_mask,
                    &self.slot_patterns,
                    &self.chosen,
                );
                if lt.is_all_locked(&new_lock_adj) {
                    self.stats.pruned += 1;
                    continue;
                }
            }

            let new_used = self.used0 | pat_bit0;
            self.used0 = new_used;
            self.used[0] = new_used;
            self.used_ov_count += added;
            self.chosen[slot_idx] = pat_idx;
            frame.placed = Some(pat_idx);
            let assigned_mask = frame.assigned_slots_mask;

            if depth + 1 == target_depth {
                // Exactly 2 unassigned slots remain -> hand off to GPU!
                let mut rem_slots = [0usize; 2];
                let mut ri = 0usize;
                for s2 in 0..slot_count {
                    if (assigned_mask & (1u64 << s2)) == 0 {
                        rem_slots[ri] = s2;
                        ri += 1;
                    }
                }
                // Pick the slot with fewer patterns as `last_slot_a` to minimize Y workgroups.
                let (sa, sb) = if self.slot_patterns[rem_slots[0]].len()
                    <= self.slot_patterns[rem_slots[1]].len()
                {
                    (rem_slots[0], rem_slots[1])
                } else {
                    (rem_slots[1], rem_slots[0])
                };
                let mut ch = [0u32; 8];
                for s in 0..slot_count {
                    if (assigned_mask & (1u64 << s)) != 0 {
                        ch[s] = self.chosen[s] as u32;
                    }
                }
                let mut la = [0u32; 24];
                let orbit_id = if let Some((oi, _)) = active_orb {
                    // Pack orbit bitmasks directly into `lock_adj[0..8]`!
                    la[0] = orb_s_used as u32;
                    la[1] = (orb_s_used >> 32) as u32;
                    la[2] = orb_ns_used as u32;
                    la[3] = (orb_ns_used >> 32) as u32;
                    la[4] = orb_s_sh as u32;
                    la[5] = (orb_s_sh >> 32) as u32;
                    la[6] = orb_ns_sh as u32;
                    la[7] = (orb_ns_sh >> 32) as u32;
                    oi as u32
                } else {
                    for ax in 0..3 {
                        for s in 0..slot_count {
                            la[ax * 8 + s] = new_lock_adj[ax][s] as u32;
                        }
                    }
                    u32::MAX
                };
                out.push(crate::gpu_gen::GpuExactCoverTask {
                    chosen: ch,
                    used_lo: new_used as u32,
                    used_hi: (new_used >> 32) as u32,
                    used_ov_count: self.used_ov_count as u32,
                    placed_min: new_min as u32,
                    placed_max: new_max as u32,
                    last_slot_a: sa as u32,
                    last_slot_b: sb as u32,
                    orbit_idx: orbit_id,
                    lock_adj: la,
                });
                continue;
            }

            // Forward-check remaining unassigned slots and pick MRV slot for depth + 1.
            let canon_filter_d0 = active_orb.is_none() && depth == 0 && self.canonical_tree_pruning;
            let mut next_cands: Vec<Vec<usize>> = if let Some(mut recycled) = self.free_cands.pop() {
                for v in &mut recycled {
                    v.clear();
                }
                recycled
            } else {
                vec![Vec::new(); slot_count]
            };
            let mut rem_union = 0u64;
            let mut sum_rem_min_bits = 0usize;
            let mut sum_rem_max_bits = 0usize;
            let mut possible = true;
            let mut best_next_slot = 0usize;
            let mut best_next_len = usize::MAX;
            {
                let parent_cands = &self.stack.last().unwrap().slot_cands;
                let root_bit0 = if canon_filter_d0 {
                    self.slot_patterns[self.root_slot][self.chosen[self.root_slot]].bit0
                } else {
                    0
                };
                for s2 in 0..slot_count {
                    if (assigned_mask & (1u64 << s2)) != 0 {
                        continue;
                    }
                    let pats = &self.slot_patterns[s2];
                    let fixed_len = self.slot_fixed[s2].len();
                    let dst = &mut next_cands[s2];
                    let mut s_min_b = usize::MAX;
                    let mut s_max_b = 0usize;
                    let orb_s2 = active_orb.as_ref().map(|(_, orb)| {
                        let in_s = (orb.smask & (1u8 << s2)) != 0;
                        let ax = (orb.dir / 2) as usize;
                        let is_neg = (orb.dir & 1) != 0;
                        (in_s, ax, is_neg)
                    });
                    for &pi in &parent_cands[s2] {
                        let pat = &pats[pi];
                        let b = pat.bit0;
                        if (b & new_used) == 0 {
                            if let Some((in_s, ax, is_neg)) = orb_s2 {
                                let clash = if in_s {
                                    if !is_neg {
                                        (pat.shifted_bit0[ax] & orb_ns_used) != 0
                                    } else {
                                        (orb_ns_sh & b) != 0
                                    }
                                } else if !is_neg {
                                    (orb_s_sh & b) != 0
                                } else {
                                    (pat.shifted_bit0[ax] & orb_s_used) != 0
                                };
                                if clash {
                                    continue;
                                }
                            }
                            if canon_filter_d0 {
                                let rt = self.fast_rot.as_ref().unwrap();
                                if self.rot_to_root[s2]
                                    .iter()
                                    .any(|&r| rotate_bits_u64(b, &rt.bit_perm[r], ov_count) < root_bit0)
                                {
                                    continue;
                                }
                            }
                            if balanced {
                                let v2 = fixed_len + pat.bit_count;
                                if v2.max(new_max) - v2.min(new_min) > max_diff {
                                    continue;
                                }
                            }
                            dst.push(pi);
                            rem_union |= b;
                            s_min_b = s_min_b.min(pat.bit_count);
                            s_max_b = s_max_b.max(pat.bit_count);
                        }
                    }
                    let len = dst.len();
                    if len == 0 {
                        possible = false;
                        break;
                    }
                    sum_rem_min_bits += s_min_b;
                    sum_rem_max_bits += s_max_b;
                    if len < best_next_len {
                        best_next_len = len;
                        best_next_slot = s2;
                    }
                }
            }

            if possible {
                let req_ok = ((new_used | rem_union) & req_mask) == req_mask;
                let max_possible = self.used_ov_count
                    + ((rem_union & !new_used).count_ones() as usize).min(sum_rem_max_bits);
                let min_possible = self.used_ov_count + sum_rem_min_bits;
                if req_ok && max_possible >= min_filled && min_possible <= max_filled {
                    let child_end = next_cands[best_next_slot].len();
                    self.stack.push(ExactCoverFrame {
                        depth: depth + 1,
                        slot_idx: best_next_slot,
                        next_idx: 0,
                        end_idx: child_end,
                        slot_cands: next_cands,
                        assigned_slots_mask: assigned_mask | (1u64 << best_next_slot),
                        placed_min: new_min,
                        placed_max: new_max,
                        dim_only_counts: [0; 8],
                        dim_touch_counts: [0; 8],
                        lock_adj: new_lock_adj,
                        placed: None,
                    });
                } else {
                    self.free_cands.push(next_cands);
                    self.stats.pruned += 1;
                }
            } else {
                self.free_cands.push(next_cands);
                self.stats.pruned += 1;
            }
        }
        StepStatus::Running
    }

    /// Record aggregate checked / duplicate / locked counts already computed by a GPU batch.
    pub fn apply_gpu_batch_counts(&mut self, checked: u64, dups: u64, locked: u64) {
        self.stats.checked += checked;
        self.stats.valid_connected += checked;
        self.stats.duplicates_skipped += dups;
        self.stats.pruned += locked;
    }

    /// Evaluate a single surviving unlocked, canonical-min leaf tuple returned by the GPU.
    /// Runs disassembly and top-N retention without redoing GPU-completed lock/canonical checks,
    /// and without mutating DFS traversal state (`self.chosen` / `self.used_ov_count`).
    pub fn evaluate_gpu_survivor(&mut self, chosen_u16: &[u16; 8]) {
        let n = self.slot_count;
        let mut local_chosen = [0usize; MAX_PIECES];
        let mut used_ov = 0usize;
        for si in 0..n {
            let pi = chosen_u16[si] as usize;
            local_chosen[si] = pi;
            used_ov += self.slot_patterns[si][pi].bit_count;
        }

        // If canonical_tree_pruning was NOT active on GPU, run seen_fast dedup on CPU if applicable.
        if self.options.deduplicate && self.use_fast_dedup && !self.canonical_tree_pruning {
            let rt = self.fast_rot.as_ref().unwrap();
            let mut cur = [0u64; 8];
            for si in 0..n {
                cur[si] = self.slot_patterns[si][local_chosen[si]].bit0;
            }
            let ov_len = self.ov_offsets.len();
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
                return;
            }
        }

        let (shifts, dlevel) = if self.options.disassemble_only {
            let mut was_cached = [false; MAX_PIECES];
            for si in 0..n {
                let pi = local_chosen[si];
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
            let maybe_sh = self.disasm.disassemble_cancellable(
                &self.direct_analysis,
                &self.direct_placements,
                n,
                &mut dummy_stats,
                None,
            );
            for si in 0..n {
                let pi = local_chosen[si];
                let ro = self.direct_analysis.pieces[si].rotations[0].take();
                if was_cached[si] {
                    self.slot_patterns[si][pi].ro = ro;
                } else if self.cached_ro_count < MAX_CACHED_PATTERN_ROS {
                    self.slot_patterns[si][pi].ro = ro;
                    self.cached_ro_count += 1;
                }
            }
            let Some(sh) = maybe_sh else {
                return;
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
                let holes = self.ov_offsets.len().saturating_sub(used_ov);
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

        let cap = self.options.max_saved.max(1);
        let mut total_faces = 0usize;
        let mut total_filled = 0usize;
        for si in 0..n {
            let pat = &self.slot_patterns[si][local_chosen[si]];
            total_faces += pat.face_count as usize;
            total_filled += self.slot_fixed[si].len() + pat.bit_count;
        }
        if self.options.disassemble_only {
            if level < self.options.min_move_level {
                return;
            }
            if self.options.verify_unique
                && primary_sort_metric(self.options.sort_by, level, move_count)
                    < self.options.verify_unique_min_level
            {
                return;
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
            return;
        }

        let mut sol_grid = VoxelGrid::new(self.max);
        for si in 0..n {
            let color = (si + 1) as u8;
            for &off in &self.slot_fixed[si] {
                sol_grid.data[off] = color;
            }
            let pat = &self.slot_patterns[si][local_chosen[si]];
            for (bit, &off) in self.ov_offsets.iter().enumerate() {
                if (pat.bits[bit / 64] & (1u64 << (bit % 64))) != 0 {
                    sol_grid.data[off] = color;
                }
            }
        }

        let need_fallback_dedup = self.options.deduplicate && !self.use_fast_dedup;
        if need_fallback_dedup {
            let key = canonical_piece_set_key(&sol_grid, n);
            if !self.seen_keys.insert(key) {
                self.stats.duplicates_skipped += 1;
                return;
            }
            if self.seen_keys.len() > cap.saturating_mul(8).max(4_096) {
                self.seen_keys.clear();
                for s in &self.solutions {
                    self.seen_keys
                        .insert(canonical_piece_set_key(&s.grid, n));
                }
                self.seen_keys
                    .insert(canonical_piece_set_key(&sol_grid, n));
            }
            if self.options.disassemble_only {
                self.stats.unique_disassemblable += 1;
            }
        }

        let placements: Vec<PiecePlacement> = (0..n)
            .map(|_| PiecePlacement {
                offset: 0,
                rotation: 0,
            })
            .collect();
        let mut sol = PuzzleSolution::new(sol_grid, placements, shifts);
        if !self.maybe_verify_uniqueness(&mut sol, level, move_count) {
            return;
        }
        self.retain_solution(sol, cap);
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
                let balance = self
                    .options
                    .balanced_pieces
                    .then_some((self.slot_fixed.as_slice(), self.options.max_piece_diff));
                let active_dims = self.puzzle_bounds.active_dims_mask();
                let dim_cap = (self.options.equal_per_dimension
                    && active_dims.count_ones() >= 2
                    && self.slot_count > 1)
                    .then_some((
                        active_dims,
                        self.slot_count.div_ceil(active_dims.count_ones() as usize),
                    ));
                let s_combos = enumerate_exact_cover_u64(
                    &self.slot_patterns,
                    &t.s_slots,
                    t.s_target,
                    balance,
                    dim_cap,
                );
                let ns_combos = if s_combos.is_empty() {
                    Vec::new()
                } else {
                    enumerate_exact_cover_u64(
                        &self.slot_patterns,
                        &t.ns_slots,
                        t.ns_target,
                        balance,
                        dim_cap,
                    )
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
        if self.options.randomized && items.len() > 1 {
            let mut rng = Rng::new(self.options.seed ^ 0x517c_c1b7_2722_0a95);
            rng.shuffle(&mut items);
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
    ///
    /// For single-word exact-cover trees with up to 8,192 roots, each root is probed 1 step to
    /// drop immediately-pruned roots, estimate each surviving root's combinatorial subtree size
    /// from its forward-checked depth-1 candidate counts, shard heavy roots into fine-grained
    /// depth-1 work items proportionally to their estimated size, and weight every item
    /// proportionally so progress and ETA track real work instead of raw root count.
    ///
    /// When `options.randomized` is enabled, the resulting work items are deterministically
    /// shuffled so heavy and light subtrees are interleaved uniformly across `0%..100%`.
    pub fn initial_exact_cover_work_items(&self) -> Vec<ExactCoverWorkItem> {
        if self.voxel_exhaustive.is_some() {
            return self.initial_voxel_exhaustive_work_items();
        }
        if self.slot_patterns.is_empty() || self.first_move_tasks.is_some() {
            return Vec::new();
        }
        let root_count = self.root_pattern_count();
        if root_count == 0 {
            return Vec::new();
        }
        const MAX_PROBE_ROOTS: usize = 8_192;
        const TARGET_SHARDS: usize = 4_096;

        let mut items: Vec<ExactCoverWorkItem> = Vec::new();
        let mut item_ests: Vec<f64> = Vec::new();

        if self.supports_depth1_sharding() && self.slot_count >= 2 && root_count <= MAX_PROBE_ROOTS
        {
            let mut probe = self.clone_fresh_worker();
            // (root_idx, depth1_slot, depth1_cand_count, estimated_subtree_volume)
            let mut roots: Vec<(usize, u8, usize, f64)> = Vec::new();
            let mut total_cc: usize = 0;
            let mut total_est: f64 = 0.0;

            for r in 0..root_count {
                probe.reset_to_root_range(r, r + 1);
                let _ = probe.step_budget_u64(1);
                if let Some(f1) = probe.stack.get(1) {
                    let s1 = f1.slot_idx as u8;
                    let cc = f1.slot_cands[f1.slot_idx].len();
                    if cc == 0 {
                        continue;
                    }
                    let mut est = 1.0f64;
                    for s in 0..self.slot_count {
                        if s != self.root_slot {
                            est *= (f1.slot_cands[s].len().max(1)) as f64;
                        }
                    }
                    let est = est.clamp(1.0, 1e200);
                    total_cc = total_cc.saturating_add(cc);
                    total_est += est;
                    roots.push((r, s1, cc, est));
                }
            }

            if total_cc <= TARGET_SHARDS {
                items.reserve(total_cc);
                item_ests.reserve(total_cc);
                for (r, s1, cc, est) in roots {
                    let per_child = est / (cc as f64);
                    for c in 0..cc {
                        items.push(ExactCoverWorkItem {
                            prefix: vec![(self.root_slot as u8, r)],
                            slot_idx: s1,
                            start_idx: c,
                            end_idx: c + 1,
                            weight: 0,
                        });
                        item_ests.push(per_child);
                    }
                }
            } else {
                let inv_total = if total_est > 0.0 {
                    1.0 / total_est
                } else {
                    0.0
                };
                for (r, s1, cc, est) in roots {
                    let target_chunks = if inv_total > 0.0 {
                        ((est * inv_total) * (TARGET_SHARDS as f64)).round() as usize
                    } else {
                        1
                    };
                    let chunks = target_chunks.clamp(1, cc);
                    let base = cc / chunks;
                    let rem = cc % chunks;
                    let mut cur = 0usize;
                    for k in 0..chunks {
                        let len = base + usize::from(k < rem);
                        let end = cur + len;
                        items.push(ExactCoverWorkItem {
                            prefix: vec![(self.root_slot as u8, r)],
                            slot_idx: s1,
                            start_idx: cur,
                            end_idx: end,
                            weight: 0,
                        });
                        item_ests.push(est * (len as f64 / cc as f64));
                        cur = end;
                    }
                }
            }
        } else {
            items.reserve(root_count);
            item_ests.reserve(root_count);
            for r in 0..root_count {
                items.push(ExactCoverWorkItem {
                    prefix: Vec::new(),
                    slot_idx: self.root_slot as u8,
                    start_idx: r,
                    end_idx: r + 1,
                    weight: 0,
                });
                item_ests.push(1.0);
            }
        }

        if !items.is_empty() {
            let mut weights = vec![0u64; items.len()];
            assign_proportional_weights(&mut weights, &item_ests);
            for (it, w) in items.iter_mut().zip(weights) {
                it.weight = w;
            }
            if self.options.randomized && items.len() > 1 {
                let mut rng = Rng::new(self.options.seed ^ 0x517c_c1b7_2722_0a95);
                rng.shuffle(&mut items);
            }
        }
        items
    }

    /// Reset this exact-cover worker (`u64` or `multi`) to execute a single `ExactCoverWorkItem`
    /// (from initial sharding, dynamic work-stealing, or a resumed `.puz` checkpoint).
    pub fn reset_to_exact_cover_item(&mut self, item: &ExactCoverWorkItem) -> bool {
        if self.voxel_exhaustive.is_some() {
            return self.reset_to_voxel_work_item(item);
        }
        if self.slot_patterns.is_empty() || self.first_move_tasks.is_some() {
            self.finished = true;
            return false;
        }
        self.used.fill(0);
        self.used0 = 0;
        self.used_ov_count = 0;
        self.stack.clear();
        self.base_prefix.clear();
        self.active_holey_orbit = None;
        self.stats = GeneratorStats::default();
        self.solutions.clear();
        self.retained_keys.clear();

        let slot_idx = item.slot_idx as usize;
        if slot_idx >= self.slot_count || item.start_idx >= item.end_idx {
            self.finished = true;
            return false;
        }

        // Optional leading orbit tag `(0x80 | orbit_idx, 0)` for Holey First-Move Closure GPU items.
        let (active_orb, slot_prefix): (Option<(usize, HoleyFirstMoveOrbit)>, &[(u8, usize)]) =
            if let Some(&(tag, _)) = item.prefix.first() {
                if (tag & 0x80) != 0 {
                    let oi = (tag & 0x7F) as usize;
                    let Some(orb) = self.holey_orbits.get(oi).cloned() else {
                        self.finished = true;
                        return false;
                    };
                    self.active_holey_orbit = Some(oi);
                    (Some((oi, orb)), &item.prefix[1..])
                } else {
                    (None, &item.prefix[..])
                }
            } else {
                (None, &item.prefix[..])
            };

        let mut assigned_mask = 0u64;
        let mut placed_min = usize::MAX;
        let mut placed_max = 0usize;
        let active_dims = self.puzzle_bounds.active_dims_mask();
        let active_dim_cnt = active_dims.count_ones() as usize;
        let check_eq_dim =
            self.options.equal_per_dimension && active_dim_cnt >= 2 && self.slot_count > 1;
        let dim_hi = if check_eq_dim {
            self.slot_count.div_ceil(active_dim_cnt)
        } else {
            self.slot_count
        };
        let mut dim_only_counts = [0u8; 8];
        let mut dim_touch_counts = [0u8; 8];
        let mut lock_adj = self
            .lock_table
            .as_deref()
            .map_or([[0u16; MAX_LOCK_SLOTS]; 3], |lt| lt.fixed_blocks);
        let mut orb_s_used = 0u64;
        let mut orb_ns_used = 0u64;
        let mut orb_s_sh = 0u64;
        let mut orb_ns_sh = 0u64;
        for &(s_u8, pat_idx) in slot_prefix {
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
            if let Some((_, ref orb)) = active_orb {
                let ax = (orb.dir / 2) as usize;
                let is_neg = (orb.dir & 1) != 0;
                let in_s = (orb.smask & (1u8 << s)) != 0;
                let forb = if in_s { orb.forbidden_s } else { orb.forbidden_ns };
                if (pat.bit0 & forb) != 0 {
                    self.finished = true;
                    return false;
                }
                if in_s {
                    orb_s_used |= pat.bit0;
                    orb_s_sh |= pat.shifted_bit0[ax];
                } else {
                    orb_ns_used |= pat.bit0;
                    orb_ns_sh |= pat.shifted_bit0[ax];
                }
                let blocked = if !is_neg {
                    (orb_s_sh & orb_ns_used) != 0
                } else {
                    (orb_ns_sh & orb_s_used) != 0
                };
                if blocked {
                    self.finished = true;
                    return false;
                }
            }
            let v = self.slot_fixed[s].len() + pat.bit_count;
            placed_min = placed_min.min(v);
            placed_max = placed_max.max(v);
            if self.options.balanced_pieces
                && placed_max.saturating_sub(placed_min) > self.options.max_piece_diff
            {
                self.finished = true;
                return false;
            }
            if check_eq_dim {
                let dm = pat.dim_mask & active_dims;
                if dm == 0 {
                    self.finished = true;
                    return false;
                }
                for sub in 1u8..8 {
                    if (sub & active_dims) != sub {
                        continue;
                    }
                    if (dm & sub) == dm {
                        dim_only_counts[sub as usize] =
                            dim_only_counts[sub as usize].saturating_add(1);
                        if dim_only_counts[sub as usize] as usize
                            > (sub.count_ones() as usize) * dim_hi
                        {
                            self.finished = true;
                            return false;
                        }
                    }
                    if (dm & sub) != 0 {
                        dim_touch_counts[sub as usize] =
                            dim_touch_counts[sub as usize].saturating_add(1);
                    }
                }
            }
            if active_orb.is_none() {
                if let Some(ref lt) = self.lock_table {
                    lt.apply_placed(
                        &mut lock_adj,
                        s,
                        pat,
                        assigned_mask,
                        &self.slot_patterns,
                        &self.chosen,
                    );
                    if lt.is_all_locked(&lock_adj) {
                        self.finished = true;
                        return false;
                    }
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
        // identical to incremental parent filtering).
        let check_bal = self.options.balanced_pieces && !slot_prefix.is_empty();
        let max_diff = self.options.max_piece_diff;
        let sat_bits = if check_eq_dim && !slot_prefix.is_empty() {
            dim_saturated_subsets(&dim_only_counts, active_dims, dim_hi)
        } else {
            0u8
        };
        let canon_root_bit =
            if active_orb.is_none() && self.canonical_tree_pruning && !slot_prefix.is_empty() {
                Some(self.slot_patterns[self.root_slot][self.chosen[self.root_slot]].bit0)
            } else {
                None
            };
        let ov_count = self.ov_offsets.len();
        let mut slot_cands: Vec<Vec<usize>> = vec![Vec::new(); self.slot_count];
        for s2 in 0..self.slot_count {
            if (assigned_mask & (1u64 << s2)) != 0 {
                continue;
            }
            let pats = &self.slot_patterns[s2];
            let fixed_len = self.slot_fixed[s2].len();
            let dst = &mut slot_cands[s2];
            if self.single_word {
                let u = self.used0;
                let orb_s2 = active_orb.as_ref().map(|(_, orb)| {
                    let in_s = (orb.smask & (1u8 << s2)) != 0;
                    let forb = if in_s { orb.forbidden_s } else { orb.forbidden_ns };
                    let ax = (orb.dir / 2) as usize;
                    let is_neg = (orb.dir & 1) != 0;
                    (in_s, forb, ax, is_neg)
                });
                for (pi, p) in pats.iter().enumerate() {
                    if (p.bit0 & u) == 0 {
                        if let Some((in_s, forb, ax, is_neg)) = orb_s2 {
                            if (p.bit0 & forb) != 0 {
                                continue;
                            }
                            let clash = if in_s {
                                if !is_neg {
                                    (p.shifted_bit0[ax] & orb_ns_used) != 0
                                } else {
                                    (orb_ns_sh & p.bit0) != 0
                                }
                            } else if !is_neg {
                                (orb_s_sh & p.bit0) != 0
                            } else {
                                (p.shifted_bit0[ax] & orb_s_used) != 0
                            };
                            if clash {
                                continue;
                            }
                        }
                        if let Some(rb) = canon_root_bit {
                            let rt = self.fast_rot.as_ref().unwrap();
                            if self.rot_to_root[s2]
                                .iter()
                                .any(|&r| rotate_bits_u64(p.bit0, &rt.bit_perm[r], ov_count) < rb)
                            {
                                continue;
                            }
                        }
                        if check_bal {
                            let v = fixed_len + p.bit_count;
                            if v.max(placed_max) - v.min(placed_min) > max_diff {
                                continue;
                            }
                        }
                        if sat_bits != 0 && dim_mask_hits_saturated(p.dim_mask & active_dims, sat_bits)
                        {
                            continue;
                        }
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
                        if check_bal {
                            let v = fixed_len + p.bit_count;
                            if v.max(placed_max) - v.min(placed_min) > max_diff {
                                continue;
                            }
                        }
                        if sat_bits != 0 && dim_mask_hits_saturated(p.dim_mask & active_dims, sat_bits)
                        {
                            continue;
                        }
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
        self.root_range = if slot_prefix.is_empty() {
            (start, end)
        } else {
            let r = slot_prefix[0].1;
            (r, r + 1)
        };
        self.stack.push(ExactCoverFrame {
            depth: slot_prefix.len(),
            slot_idx,
            next_idx: start,
            end_idx: end,
            slot_cands,
            assigned_slots_mask: assigned_mask | (1u64 << slot_idx),
            placed_min,
            placed_max,
            dim_only_counts,
            dim_touch_counts,
            lock_adj,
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
        if let Some(ref mut vex) = self.voxel_exhaustive {
            if self.finished {
                return None;
            }
            return vex.try_split_work(cur_weight);
        }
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
        if let Some(ref vex) = self.voxel_exhaustive {
            if self.finished {
                return Vec::new();
            }
            return vex.export_remaining_work(cur_weight);
        }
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
            puzzle_bounds: self.puzzle_bounds,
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
            min_empty_ov: self.min_empty_ov,
            max_empty_ov: self.max_empty_ov,
            stack: Vec::with_capacity(self.slot_count + 1),
            free_cands: Vec::with_capacity(self.slot_count + 1),
            lock_table: self.lock_table.clone(),
            disasm: Disassembler::new(),
            seen_fast: HashSet::with_hasher(GenFxBuildHasher),
            seen_keys: HashSet::with_hasher(GenFxBuildHasher),
            fast_rot: self.fast_rot.clone(),
            use_fast_dedup: self.use_fast_dedup,
            canonical_tree_pruning: self.canonical_tree_pruning,
            rot_to_root: self.rot_to_root.clone(),
            holey_orbits: self.holey_orbits.clone(),
            active_holey_orbit: None,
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
            voxel_exhaustive: self.voxel_exhaustive.as_ref().map(VoxelExhaustiveState::clone_fresh),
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
            let init_lock_adj = self
                .lock_table
                .as_deref()
                .map_or([[0u16; MAX_LOCK_SLOTS]; 3], |lt| lt.fixed_blocks);
            self.stack.push(ExactCoverFrame {
                depth: 0,
                slot_idx: self.root_slot,
                next_idx: s,
                end_idx: e,
                slot_cands: all_cands,
                assigned_slots_mask: 1u64 << self.root_slot,
                placed_min: usize::MAX,
                placed_max: 0,
                dim_only_counts: [0; 8],
                dim_touch_counts: [0; 8],
                lock_adj: init_lock_adj,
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
        } else if self.voxel_exhaustive.is_some() {
            self.step_budget_voxel_exhaustive(max_steps)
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
        let min_empty = self.min_empty_ov;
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
                let balanced = self.options.balanced_pieces;
                let max_diff = self.options.max_piece_diff;
                let active_dims = self.puzzle_bounds.active_dims_mask();
                let eq_dim = self.options.equal_per_dimension
                    && active_dims.count_ones() >= 2
                    && slot_count > 1;
                let dim_hi = if eq_dim {
                    slot_count.div_ceil(active_dims.count_ones() as usize)
                } else {
                    slot_count
                };
                'restart: for _ in 0..16 {
                    hc.rng.shuffle(&mut hc.slot_order);
                    let mut used0 = 0u64;
                    let mut used_cnt = 0usize;
                    let mut cur_min = usize::MAX;
                    let mut cur_max = 0usize;
                    let mut only_cnt = [0u8; 8];
                    let mut placed_dmasks = [0u8; MAX_PIECES];
                    let mut ok = true;
                    for (step_i, &si) in hc.slot_order.iter().enumerate() {
                        let pats = &self.slot_patterns[si];
                        let fixed_len = self.slot_fixed[si].len();
                        let is_last = step_i + 1 == slot_count;
                        let sat_bits = if eq_dim && step_i > 0 {
                            dim_saturated_subsets(&only_cnt, active_dims, dim_hi)
                        } else {
                            0u8
                        };
                        let mut picked: Option<usize> = None;
                        let mut seen = 0u64;
                        for (pi, pat) in pats.iter().enumerate() {
                            if (pat.bit0 & used0) != 0 {
                                continue;
                            }
                            if balanced && step_i > 0 {
                                let v = fixed_len + pat.bit_count;
                                if v.max(cur_max) - v.min(cur_min) > max_diff {
                                    continue;
                                }
                            }
                            if eq_dim {
                                let dm = pat.dim_mask & active_dims;
                                if dm == 0 || (sat_bits != 0 && dim_mask_hits_saturated(dm, sat_bits))
                                {
                                    continue;
                                }
                                if is_last {
                                    placed_dmasks[step_i] = dm;
                                    if !dim_masks_can_be_equal(
                                        &placed_dmasks[..slot_count],
                                        active_dims,
                                    ) {
                                        continue;
                                    }
                                }
                            }
                            if is_last {
                                let nu = used0 | pat.bit0;
                                if (nu & req_mask) != req_mask {
                                    continue;
                                }
                                let emp = ov_count.saturating_sub(used_cnt + pat.bit_count);
                                if emp < min_empty || emp > max_empty {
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
                            let v = fixed_len + pats[pi].bit_count;
                            cur_min = cur_min.min(v);
                            cur_max = cur_max.max(v);
                            if eq_dim {
                                let dm = pats[pi].dim_mask & active_dims;
                                placed_dmasks[step_i] = dm;
                                for sub in 1u8..8 {
                                    if (sub & active_dims) == sub && (dm & sub) == dm {
                                        only_cnt[sub as usize] =
                                            only_cnt[sub as usize].saturating_add(1);
                                    }
                                }
                            }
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

                let balanced = self.options.balanced_pieces;
                let max_diff = self.options.max_piece_diff;
                let active_dims = self.puzzle_bounds.active_dims_mask();
                let eq_dim = self.options.equal_per_dimension
                    && active_dims.count_ones() >= 2
                    && slot_count > 1;
                let mut cur_dmasks = [0u8; MAX_PIECES];
                if eq_dim {
                    for si in 0..slot_count {
                        cur_dmasks[si] = self.slot_patterns[si][self.chosen[si]].dim_mask;
                    }
                }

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
                    let mut other_min = usize::MAX;
                    let mut other_max = 0usize;
                    if balanced && slot_count > 1 {
                        for si in 0..slot_count {
                            if si == s {
                                continue;
                            }
                            let v = self.slot_fixed[si].len()
                                + self.slot_patterns[si][self.chosen[si]].bit_count;
                            other_min = other_min.min(v);
                            other_max = other_max.max(v);
                        }
                    }
                    let s_fixed = self.slot_fixed[s].len();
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
                        if balanced && slot_count > 1 {
                            let v = s_fixed + pat.bit_count;
                            if v.max(other_max) - v.min(other_min) > max_diff {
                                continue;
                            }
                        }
                        if eq_dim {
                            let saved_dm = cur_dmasks[s];
                            cur_dmasks[s] = pat.dim_mask;
                            let dm_ok =
                                dim_masks_can_be_equal(&cur_dmasks[..slot_count], active_dims);
                            cur_dmasks[s] = saved_dm;
                            if !dm_ok {
                                continue;
                            }
                        }
                        let nu = other_used | pat.bit0;
                        if (nu & req_mask) != req_mask {
                            continue;
                        }
                        let emp = ov_count.saturating_sub(other_cnt + pat.bit_count);
                        if emp < min_empty || emp > max_empty {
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
                    let mut other_min = usize::MAX;
                    let mut other_max = 0usize;
                    if balanced && slot_count > 2 {
                        for si in 0..slot_count {
                            if si == s1 || si == s2 {
                                continue;
                            }
                            let v = self.slot_fixed[si].len()
                                + self.slot_patterns[si][self.chosen[si]].bit_count;
                            other_min = other_min.min(v);
                            other_max = other_max.max(v);
                        }
                    }
                    let s1_fixed = self.slot_fixed[s1].len();
                    let s2_fixed = self.slot_fixed[s2].len();

                    let pats1 = &self.slot_patterns[s1];
                    let mut pick1_local: Option<usize> = None;
                    let mut seen1_local = 0u64;
                    let mut pick1_any: Option<usize> = None;
                    let mut seen1_any = 0u64;
                    for (pi, pat) in pats1.iter().enumerate() {
                        if (pat.bit0 & other_used) != 0 {
                            continue;
                        }
                        if balanced && slot_count > 2 {
                            let v1 = s1_fixed + pat.bit_count;
                            if v1.max(other_max) - v1.min(other_min) > max_diff {
                                continue;
                            }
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
                        let v1 = s1_fixed + pats1[pi1].bit_count;
                        let m1_min = other_min.min(v1);
                        let m1_max = other_max.max(v1);
                        let pats2 = &self.slot_patterns[s2];
                        let mut pick2_local: Option<usize> = None;
                        let mut seen2_local = 0u64;
                        let mut pick2_any: Option<usize> = None;
                        let mut seen2_any = 0u64;
                        for (pi, pat) in pats2.iter().enumerate() {
                            if (pi1 == old1 && pi == old2) || (pat.bit0 & u1) != 0 {
                                continue;
                            }
                            if balanced {
                                let v2 = s2_fixed + pat.bit_count;
                                if v2.max(m1_max) - v2.min(m1_min) > max_diff {
                                    continue;
                                }
                            }
                            if eq_dim {
                                let saved1 = cur_dmasks[s1];
                                let saved2 = cur_dmasks[s2];
                                cur_dmasks[s1] = pats1[pi1].dim_mask;
                                cur_dmasks[s2] = pat.dim_mask;
                                let dm_ok =
                                    dim_masks_can_be_equal(&cur_dmasks[..slot_count], active_dims);
                                cur_dmasks[s1] = saved1;
                                cur_dmasks[s2] = saved2;
                                if !dm_ok {
                                    continue;
                                }
                            }
                            let nu = u1 | pat.bit0;
                            if (nu & req_mask) != req_mask {
                                continue;
                            }
                            let emp = ov_count.saturating_sub(c1 + pat.bit_count);
                            if emp < min_empty || emp > max_empty {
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
                                self.puzzle_bounds,
                                self.slot_count,
                                &self.slot_fixed,
                                &self.ov_offsets,
                                self.min_empty_ov,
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
                                        self.puzzle_bounds,
                                        self.slot_count,
                                        &self.slot_fixed,
                                        &self.ov_offsets,
                                        self.min_empty_ov,
                                        self.max_empty_ov,
                                        &self.options,
                                    )
                                } else {
                                    try_construct_general(
                                        state,
                                        self.max,
                                        self.puzzle_bounds,
                                        self.slot_count,
                                        &self.slot_fixed,
                                        &self.ov_offsets,
                                        self.min_empty_ov,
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
                self.puzzle_bounds,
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
        if unassigned.len() < self.min_empty_ov {
            return false;
        }
        if unassigned.len() <= self.max_empty_ov {
            let state = self.constructive.as_ref().unwrap();
            if (self.options.piece_fills_dimension || self.options.equal_per_dimension)
                && (0..self.slot_count).any(|si| {
                    !fills_dimension_offsets(
                        self.max,
                        self.puzzle_bounds,
                        &[],
                        &state.piece_voxels[si],
                    )
                })
            {
                return false;
            }
            if self.options.equal_per_dimension {
                let dmasks: Vec<u8> = (0..self.slot_count)
                    .map(|si| {
                        bridged_dims_mask(
                            self.max,
                            self.puzzle_bounds,
                            &[],
                            &state.piece_voxels[si],
                        )
                    })
                    .collect();
                if !dim_masks_can_be_equal(&dmasks, self.puzzle_bounds.active_dims_mask()) {
                    return false;
                }
            }
            if self.options.balanced_pieces
                && !piece_voxels_are_balanced(&state.piece_voxels, self.options.max_piece_diff)
            {
                return false;
            }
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
                    if self.options.balanced_pieces {
                        cands.sort_by_key(|&si| state.piece_voxels[si].len());
                    }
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
        if pool.len() > max_empty || pool.len() < self.min_empty_ov {
            return false;
        }
        let state = self.constructive.as_ref().unwrap();
        if (self.options.piece_fills_dimension || self.options.equal_per_dimension)
            && (0..self.slot_count).any(|si| {
                !fills_dimension_offsets(
                    self.max,
                    self.puzzle_bounds,
                    &[],
                    &state.piece_voxels[si],
                )
            })
        {
            return false;
        }
        if self.options.equal_per_dimension {
            let dmasks: Vec<u8> = (0..self.slot_count)
                .map(|si| {
                    bridged_dims_mask(
                        self.max,
                        self.puzzle_bounds,
                        &[],
                        &state.piece_voxels[si],
                    )
                })
                .collect();
            if !dim_masks_can_be_equal(&dmasks, self.puzzle_bounds.active_dims_mask()) {
                return false;
            }
        }
        if self.options.balanced_pieces
            && !piece_voxels_are_balanced(&state.piece_voxels, self.options.max_piece_diff)
        {
            return false;
        }
        true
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
                balanced_pieces: self.options.balanced_pieces,
                max_piece_diff: self.options.max_piece_diff,
                piece_fills_dimension: self.options.piece_fills_dimension,
                equal_per_dimension: self.options.equal_per_dimension,
                allow_empty: self.options.allow_empty,
                min_empty_voxels: self.options.min_empty_voxels,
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
                let balance = self
                    .options
                    .balanced_pieces
                    .then_some((self.slot_fixed.as_slice(), self.options.max_piece_diff));
                let active_dims = self.puzzle_bounds.active_dims_mask();
                let dim_cap = (self.options.equal_per_dimension
                    && active_dims.count_ones() >= 2
                    && self.slot_count > 1)
                    .then_some((
                        active_dims,
                        self.slot_count.div_ceil(active_dims.count_ones() as usize),
                    ));
                let s_combos = enumerate_exact_cover_u64(
                    &self.slot_patterns,
                    &s_slots,
                    s_target,
                    balance,
                    dim_cap,
                );
                let ns_combos = if s_combos.is_empty() {
                    Vec::new()
                } else {
                    enumerate_exact_cover_u64(
                        &self.slot_patterns,
                        &ns_slots,
                        ns_target,
                        balance,
                        dim_cap,
                    )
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
            if self.options.balanced_pieces && self.slot_count > 1 {
                let mut lo = usize::MAX;
                let mut hi = 0usize;
                for s in 0..self.slot_count {
                    let v = self.slot_fixed[s].len()
                        + self.slot_patterns[s][self.chosen[s]].bit_count;
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
                if hi.saturating_sub(lo) > self.options.max_piece_diff {
                    self.stats.pruned += 1;
                    steps += 1;
                    continue;
                }
            }
            if self.options.equal_per_dimension && self.slot_count > 1 {
                let mut dmasks = [0u8; MAX_PIECES];
                for s in 0..self.slot_count {
                    dmasks[s] = self.slot_patterns[s][self.chosen[s]].dim_mask;
                }
                if !dim_masks_can_be_equal(
                    &dmasks[..self.slot_count],
                    self.puzzle_bounds.active_dims_mask(),
                ) {
                    self.stats.pruned += 1;
                    steps += 1;
                    continue;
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
        let min_empty = self.min_empty_ov;
        let max_empty = self.max_empty_ov;
        let max_filled = ov_count.saturating_sub(min_empty);
        let min_filled = ov_count.saturating_sub(max_empty);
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
                if let Some(popped) = self.stack.pop() {
                    self.free_cands.push(popped.slot_cands);
                }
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
            if self.used_ov_count + added > max_filled {
                self.stats.pruned += 1;
                continue;
            }
            let piece_voxels = self.slot_fixed[slot_idx].len() + added;
            let prev_min = frame.placed_min;
            let prev_max = frame.placed_max;
            let new_min = prev_min.min(piece_voxels);
            let new_max = prev_max.max(piece_voxels);
            if self.options.balanced_pieces
                && new_max.saturating_sub(new_min) > self.options.max_piece_diff
            {
                self.stats.pruned += 1;
                continue;
            }
            let mut new_lock_adj = frame.lock_adj;
            if let Some(ref lt) = self.lock_table {
                let prev_placed_mask = frame.assigned_slots_mask & !(1u64 << slot_idx);
                lt.apply_placed(
                    &mut new_lock_adj,
                    slot_idx,
                    &self.slot_patterns[slot_idx][pat_idx],
                    prev_placed_mask,
                    &self.slot_patterns,
                    &self.chosen,
                );
                if lt.is_all_locked(&new_lock_adj) {
                    self.stats.pruned += 1;
                    continue;
                }
            }
            let active_dims = self.puzzle_bounds.active_dims_mask();
            let active_dim_cnt = active_dims.count_ones() as usize;
            let eq_dim =
                self.options.equal_per_dimension && active_dim_cnt >= 2 && slot_count > 1;
            let dim_lo = if eq_dim {
                slot_count / active_dim_cnt
            } else {
                0
            };
            let dim_hi = if eq_dim {
                slot_count.div_ceil(active_dim_cnt)
            } else {
                slot_count
            };
            let mut new_only = frame.dim_only_counts;
            let mut new_touch = frame.dim_touch_counts;
            let prev_sat = if eq_dim {
                dim_saturated_subsets(&frame.dim_only_counts, active_dims, dim_hi)
            } else {
                0u8
            };
            let mut new_sat = 0u8;
            if eq_dim {
                let dm = self.slot_patterns[slot_idx][pat_idx].dim_mask & active_dims;
                if dm == 0 {
                    self.stats.pruned += 1;
                    continue;
                }
                let mut dim_over = false;
                for sub in 1u8..8 {
                    if (sub & active_dims) != sub {
                        continue;
                    }
                    if (dm & sub) == dm {
                        new_only[sub as usize] = new_only[sub as usize].saturating_add(1);
                        if new_only[sub as usize] as usize > (sub.count_ones() as usize) * dim_hi {
                            dim_over = true;
                            break;
                        }
                    }
                    if (dm & sub) != 0 {
                        new_touch[sub as usize] = new_touch[sub as usize].saturating_add(1);
                    }
                }
                if dim_over {
                    self.stats.pruned += 1;
                    continue;
                }
                new_sat = dim_saturated_subsets(&new_only, active_dims, dim_hi);
            }
            let new_used = self.used0 | pat_bit0;
            self.used0 = new_used;
            self.used[0] = new_used;
            self.used_ov_count += added;
            self.chosen[slot_idx] = pat_idx;
            frame.placed = Some(pat_idx);

            if depth + 1 == slot_count {
                let empty_ov = ov_count.saturating_sub(self.used_ov_count);
                let dim_ok = !eq_dim
                    || (1u8..8).all(|sub| {
                        (sub & active_dims) != sub
                            || new_touch[sub as usize] as usize
                                >= (sub.count_ones() as usize) * dim_lo
                    });
                if dim_ok
                    && (new_used & req_mask) == req_mask
                    && empty_ov >= min_empty
                    && empty_ov <= max_empty
                {
                    self.evaluate_leaf();
                } else {
                    self.stats.pruned += 1;
                }
                continue;
            }

            // Forward-check ONLY the parent's already-filtered candidate lists, and pick the
            // remaining slot with the fewest compatible candidates (MRV!).
            let assigned_mask = frame.assigned_slots_mask;
            let balanced = self.options.balanced_pieces;
            let max_diff = self.options.max_piece_diff;
            let bounds_changed = balanced && (new_min != prev_min || new_max != prev_max);
            let sat_changed = eq_dim && (new_sat != prev_sat);
            let canon_filter_d0 = depth == 0 && self.canonical_tree_pruning;
            let mut next_cands: Vec<Vec<usize>> =
                self.free_cands.pop().unwrap_or_else(|| vec![Vec::new(); slot_count]);
            if next_cands.len() != slot_count {
                next_cands.resize_with(slot_count, Vec::new);
            }
            for v in &mut next_cands {
                v.clear();
            }
            let mut rem_union = 0u64;
            let mut sum_rem_min_bits = 0usize;
            let mut sum_rem_max_bits = 0usize;
            let mut rem_touch = [0u8; 8];
            let mut best_next_slot = 0usize;
            let mut best_next_len = usize::MAX;
            let mut possible = true;

            for s2 in 0..slot_count {
                if (assigned_mask & (1u64 << s2)) != 0 {
                    continue;
                }
                let src = &frame.slot_cands[s2];
                // Fast skip: if slot `s2` does not intersect the slot we just placed and neither
                // balance bounds, saturated dimension subsets, nor depth-0 canonical filter apply,
                // reuse its exact candidate list without re-scanning!
                if (self.slot_ov_mask0[s2] & pat_bit0) == 0
                    && !bounds_changed
                    && !sat_changed
                    && !canon_filter_d0
                {
                    if src.is_empty() {
                        possible = false;
                        break;
                    }
                    let pats = &self.slot_patterns[s2];
                    let mut slot_dm_union = 0u8;
                    let mut s_min_b = usize::MAX;
                    let mut s_max_b = 0usize;
                    for &pi in src {
                        let pat = &pats[pi];
                        rem_union |= pat.bit0;
                        s_min_b = s_min_b.min(pat.bit_count);
                        s_max_b = s_max_b.max(pat.bit_count);
                        if eq_dim {
                            slot_dm_union |= pat.dim_mask & active_dims;
                        }
                    }
                    sum_rem_min_bits += s_min_b;
                    sum_rem_max_bits += s_max_b;
                    if eq_dim {
                        for sub in 1u8..8 {
                            if (sub & active_dims) == sub && (slot_dm_union & sub) != 0 {
                                rem_touch[sub as usize] = rem_touch[sub as usize].saturating_add(1);
                            }
                        }
                    }
                    let len = src.len();
                    if len < best_next_len {
                        best_next_len = len;
                        best_next_slot = s2;
                    }
                    next_cands[s2].extend_from_slice(src);
                } else {
                    let pats = &self.slot_patterns[s2];
                    let fixed_len = self.slot_fixed[s2].len();
                    let dst = &mut next_cands[s2];
                    let mut slot_dm_union = 0u8;
                    let mut s_min_b = usize::MAX;
                    let mut s_max_b = 0usize;
                    let rt_opt = canon_filter_d0.then(|| self.fast_rot.as_ref().unwrap());
                    for &pi in src {
                        let pat = &pats[pi];
                        let b = pat.bit0;
                        if (b & new_used) == 0 {
                            if let Some(rt) = rt_opt {
                                if self.rot_to_root[s2]
                                    .iter()
                                    .any(|&r| rotate_bits_u64(b, &rt.bit_perm[r], ov_count) < pat_bit0)
                                {
                                    continue;
                                }
                            }
                            if balanced {
                                let v2 = fixed_len + pat.bit_count;
                                if v2.max(new_max) - v2.min(new_min) > max_diff {
                                    continue;
                                }
                            }
                            if eq_dim {
                                let dm = pat.dim_mask & active_dims;
                                if new_sat != 0 && dim_mask_hits_saturated(dm, new_sat) {
                                    continue;
                                }
                                slot_dm_union |= dm;
                            }
                            dst.push(pi);
                            rem_union |= b;
                            s_min_b = s_min_b.min(pat.bit_count);
                            s_max_b = s_max_b.max(pat.bit_count);
                        }
                    }
                    let len = dst.len();
                    if len == 0 {
                        possible = false;
                        break;
                    }
                    sum_rem_min_bits += s_min_b;
                    sum_rem_max_bits += s_max_b;
                    if eq_dim {
                        for sub in 1u8..8 {
                            if (sub & active_dims) == sub && (slot_dm_union & sub) != 0 {
                                rem_touch[sub as usize] = rem_touch[sub as usize].saturating_add(1);
                            }
                        }
                    }
                    if len < best_next_len {
                        best_next_len = len;
                        best_next_slot = s2;
                    }
                }
            }

            if possible && eq_dim {
                for sub in 1u8..8 {
                    if (sub & active_dims) == sub
                        && (new_touch[sub as usize] as usize + rem_touch[sub as usize] as usize)
                            < (sub.count_ones() as usize) * dim_lo
                    {
                        possible = false;
                        break;
                    }
                }
            }

            if possible {
                let req_ok = ((new_used | rem_union) & req_mask) == req_mask;
                let max_possible = self.used_ov_count
                    + ((rem_union & !new_used).count_ones() as usize).min(sum_rem_max_bits);
                let min_possible = self.used_ov_count + sum_rem_min_bits;
                if req_ok && max_possible >= min_filled && min_possible <= max_filled {
                    let child_end = next_cands[best_next_slot].len();
                    self.stack.push(ExactCoverFrame {
                        depth: depth + 1,
                        slot_idx: best_next_slot,
                        next_idx: 0,
                        end_idx: child_end,
                        slot_cands: next_cands,
                        assigned_slots_mask: assigned_mask | (1u64 << best_next_slot),
                        placed_min: new_min,
                        placed_max: new_max,
                        dim_only_counts: new_only,
                        dim_touch_counts: new_touch,
                        lock_adj: new_lock_adj,
                        placed: None,
                    });
                } else {
                    self.free_cands.push(next_cands);
                    self.stats.pruned += 1;
                }
            } else {
                self.free_cands.push(next_cands);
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
        let min_empty = self.min_empty_ov;
        let max_empty = self.max_empty_ov;
        let max_filled = ov_count.saturating_sub(min_empty);
        let min_filled = ov_count.saturating_sub(max_empty);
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
                if let Some(popped) = self.stack.pop() {
                    self.free_cands.push(popped.slot_cands);
                }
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

            let added = self.slot_patterns[slot_idx][pat_idx].bit_count;
            let piece_voxels = self.slot_fixed[slot_idx].len() + added;
            let new_min = frame.placed_min.min(piece_voxels);
            let new_max = frame.placed_max.max(piece_voxels);
            if self.options.balanced_pieces
                && new_max.saturating_sub(new_min) > self.options.max_piece_diff
            {
                self.stats.pruned += 1;
                continue;
            }
            let active_dims = self.puzzle_bounds.active_dims_mask();
            let active_dim_cnt = active_dims.count_ones() as usize;
            let eq_dim =
                self.options.equal_per_dimension && active_dim_cnt >= 2 && slot_count > 1;
            let dim_lo = if eq_dim {
                slot_count / active_dim_cnt
            } else {
                0
            };
            let dim_hi = if eq_dim {
                slot_count.div_ceil(active_dim_cnt)
            } else {
                slot_count
            };
            let mut new_only = frame.dim_only_counts;
            let mut new_touch = frame.dim_touch_counts;
            let mut new_sat = 0u8;
            if eq_dim {
                let dm = self.slot_patterns[slot_idx][pat_idx].dim_mask & active_dims;
                if dm == 0 {
                    self.stats.pruned += 1;
                    continue;
                }
                let mut dim_over = false;
                for sub in 1u8..8 {
                    if (sub & active_dims) != sub {
                        continue;
                    }
                    if (dm & sub) == dm {
                        new_only[sub as usize] = new_only[sub as usize].saturating_add(1);
                        if new_only[sub as usize] as usize > (sub.count_ones() as usize) * dim_hi {
                            dim_over = true;
                            break;
                        }
                    }
                    if (dm & sub) != 0 {
                        new_touch[sub as usize] = new_touch[sub as usize].saturating_add(1);
                    }
                }
                if dim_over {
                    self.stats.pruned += 1;
                    continue;
                }
                new_sat = dim_saturated_subsets(&new_only, active_dims, dim_hi);
            }
            for w in 0..self.ov_words {
                self.used[w] |= pat_bits[w];
            }
            self.used_ov_count += added;
            self.chosen[slot_idx] = pat_idx;
            frame.placed = Some(pat_idx);

            if depth + 1 == slot_count {
                let req_ok = (0..self.ov_words)
                    .all(|w| (self.used[w] & self.required_mask[w]) == self.required_mask[w]);
                let empty_ov = ov_count.saturating_sub(self.used_ov_count);
                let dim_ok = !eq_dim
                    || (1u8..8).all(|sub| {
                        (sub & active_dims) != sub
                            || new_touch[sub as usize] as usize
                                >= (sub.count_ones() as usize) * dim_lo
                    });
                if dim_ok && req_ok && empty_ov >= min_empty && empty_ov <= max_empty {
                    self.evaluate_leaf();
                } else {
                    self.stats.pruned += 1;
                }
                continue;
            }

            let assigned_mask = frame.assigned_slots_mask;
            let balanced = self.options.balanced_pieces;
            let max_diff = self.options.max_piece_diff;
            let mut next_cands: Vec<Vec<usize>> =
                self.free_cands.pop().unwrap_or_else(|| vec![Vec::new(); slot_count]);
            if next_cands.len() != slot_count {
                next_cands.resize_with(slot_count, Vec::new);
            }
            for v in &mut next_cands {
                v.clear();
            }
            rem_union.fill(0);
            let mut sum_rem_min_bits = 0usize;
            let mut sum_rem_max_bits = 0usize;
            let mut rem_touch = [0u8; 8];
            let mut best_next_slot = 0usize;
            let mut best_next_len = usize::MAX;
            let mut possible = true;

            for s2 in 0..slot_count {
                if (assigned_mask & (1u64 << s2)) != 0 {
                    continue;
                }
                let src = &frame.slot_cands[s2];
                let pats = &self.slot_patterns[s2];
                let fixed_len = self.slot_fixed[s2].len();
                let dst = &mut next_cands[s2];
                let mut slot_dm_union = 0u8;
                let mut s_min_b = usize::MAX;
                let mut s_max_b = 0usize;
                for &pi in src {
                    let pat = &pats[pi];
                    let pb = &pat.bits;
                    let mut c = false;
                    for w in 0..self.ov_words {
                        if (pb[w] & self.used[w]) != 0 {
                            c = true;
                            break;
                        }
                    }
                    if !c {
                        if balanced {
                            let v2 = fixed_len + pat.bit_count;
                            if v2.max(new_max) - v2.min(new_min) > max_diff {
                                continue;
                            }
                        }
                        if eq_dim {
                            let dm = pat.dim_mask & active_dims;
                            if new_sat != 0 && dim_mask_hits_saturated(dm, new_sat) {
                                continue;
                            }
                            slot_dm_union |= dm;
                        }
                        dst.push(pi);
                        s_min_b = s_min_b.min(pat.bit_count);
                        s_max_b = s_max_b.max(pat.bit_count);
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
                sum_rem_min_bits += s_min_b;
                sum_rem_max_bits += s_max_b;
                if eq_dim {
                    for sub in 1u8..8 {
                        if (sub & active_dims) == sub && (slot_dm_union & sub) != 0 {
                            rem_touch[sub as usize] = rem_touch[sub as usize].saturating_add(1);
                        }
                    }
                }
                if len < best_next_len {
                    best_next_len = len;
                    best_next_slot = s2;
                }
            }

            if possible && eq_dim {
                for sub in 1u8..8 {
                    if (sub & active_dims) == sub
                        && (new_touch[sub as usize] as usize + rem_touch[sub as usize] as usize)
                            < (sub.count_ones() as usize) * dim_lo
                    {
                        possible = false;
                        break;
                    }
                }
            }

            if possible {
                let req_ok = (0..self.ov_words).all(|w| {
                    ((self.used[w] | rem_union[w]) & self.required_mask[w]) == self.required_mask[w]
                });
                let rem_union_bits: usize = (0..self.ov_words)
                    .map(|w| (rem_union[w] & !self.used[w]).count_ones() as usize)
                    .sum();
                let max_possible = self.used_ov_count + rem_union_bits.min(sum_rem_max_bits);
                let min_possible = self.used_ov_count + sum_rem_min_bits;
                if req_ok && max_possible >= min_filled && min_possible <= max_filled {
                    let child_end = next_cands[best_next_slot].len();
                    self.stack.push(ExactCoverFrame {
                        depth: depth + 1,
                        slot_idx: best_next_slot,
                        next_idx: 0,
                        end_idx: child_end,
                        slot_cands: next_cands,
                        assigned_slots_mask: assigned_mask | (1u64 << best_next_slot),
                        placed_min: new_min,
                        placed_max: new_max,
                        dim_only_counts: new_only,
                        dim_touch_counts: new_touch,
                        lock_adj: [[0; MAX_LOCK_SLOTS]; 3],
                        placed: None,
                    });
                } else {
                    self.free_cands.push(next_cands);
                    self.stats.pruned += 1;
                }
            } else {
                self.free_cands.push(next_cands);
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
        if self.options.balanced_pieces && self.slot_count > 1 {
            let mut lo = usize::MAX;
            let mut hi = 0usize;
            for si in 0..self.slot_count {
                let v = self.slot_fixed[si].len()
                    + self.slot_patterns[si][self.chosen[si]].bit_count;
                lo = lo.min(v);
                hi = hi.max(v);
            }
            if hi.saturating_sub(lo) > self.options.max_piece_diff {
                self.stats.pruned += 1;
                return None;
            }
        }
        if self.options.equal_per_dimension && self.slot_count > 1 {
            let mut dmasks = [0u8; MAX_PIECES];
            for si in 0..self.slot_count {
                dmasks[si] = self.slot_patterns[si][self.chosen[si]].dim_mask;
            }
            if !dim_masks_can_be_equal(
                &dmasks[..self.slot_count],
                self.puzzle_bounds.active_dims_mask(),
            ) {
                self.stats.pruned += 1;
                return None;
            }
        }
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

        // O(1) bitmask first-move reject BEFORE touching Disassembler or RotationOffsets!
        if self.options.disassemble_only && self.first_move_tasks.is_none() {
            if let Some(ref lt) = self.lock_table {
                if lt.is_full_assignment_locked(&self.slot_patterns, &self.chosen) {
                    return None;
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

    /// Try applying choice `choice` (`0..slot_count` for a piece, `slot_count` for Empty) at voxel
    /// `depth` to `frame`. Returns `Some(child_frame)` if all incremental constraints remain feasible,
    /// or `None` if the subtree is pruned immediately.
    ///
    /// Const-generic specialization lets LLVM bake active constraints directly into tight native loops
    /// with dead-code elimination on disabled checks (works identically on native and wasm32).
    #[inline(always)]
    fn voxel_try_advance_frame<
        const TWO_SLOTS: bool,
        const ALLOW_EMPTY: bool,
        const CHECK_LOCK: bool,
        const CHECK_NO_OVERHANG: bool,
    >(
        tables: &VoxelExhaustiveTables,
        opts: &GeneratorOptions,
        min_empty: usize,
        max_empty: usize,
        frame: &VoxelExhaustiveFrame,
        choice: usize,
    ) -> Option<VoxelExhaustiveFrame> {
        let depth = frame.depth as usize;
        let slot_count = if TWO_SLOTS { 2 } else { tables.slot_count };
        let bit = 1u64 << depth;
        let rem_after = tables.rem_after[depth];
        let move_k = frame.move_k as usize;

        // 1. Piece-index symmetry breaking, sealed-piece early reject, and exact first-move `+X` forcing.
        if choice < slot_count {
            if move_k > 0 {
                // Moving subset `0..move_k` and stationary subset `move_k..slot_count` are each
                // internally interchangeable.
                if choice < move_k {
                    if choice > 0
                        && frame.placed[choice] == 0
                        && frame.placed[choice - 1] == 0
                    {
                        return None;
                    }
                    let nb_px = tables.nbr_dir[depth][0];
                    if nb_px < 64 {
                        let mut other_hit = false;
                        for s in move_k..slot_count {
                            if ((frame.placed[s] >> nb_px) & 1) != 0 {
                                other_hit = true;
                                break;
                            }
                        }
                        if other_hit {
                            return None;
                        }
                    }
                } else {
                    if choice > move_k
                        && frame.placed[choice] == 0
                        && frame.placed[choice - 1] == 0
                    {
                        return None;
                    }
                    let nb_nx = tables.nbr_dir[depth][1];
                    if nb_nx < 64 {
                        let mut s_hit = ((frame.placed[0] >> nb_nx) & 1) != 0;
                        if !TWO_SLOTS && move_k > 1 {
                            for s in 1..move_k {
                                s_hit |= ((frame.placed[s] >> nb_nx) & 1) != 0;
                            }
                        }
                        if s_hit {
                            return None;
                        }
                    }
                }
            } else {
                let prev = tables.ident_prev[choice];
                if prev != 255 && frame.placed[choice] == 0 && frame.placed[prev as usize] == 0 {
                    return None;
                }
            }

            // Sealed-piece O(1) early reject: if `choice` already has placed voxels (and no fixed
            // voxels) with zero 6-neighbors in `{depth..ov_count}`, adding `depth` can NEVER connect
            // to `frame.placed[choice]`.
            if opts.require_connected
                && depth > 0
                && frame.placed[choice] != 0
                && tables.fixed_comp_adj[choice].is_empty()
                && (frame.placed[choice] & tables.rem_after_nbr[depth - 1]) == 0
            {
                return None;
            }
        }

        // 2. Empty-voxel bounds (compiled away when ALLOW_EMPTY == false).
        let new_empty = if ALLOW_EMPTY {
            let ne = frame.empty_cnt as usize + usize::from(choice == slot_count);
            if ne > max_empty {
                return None;
            }
            let max_future_empty = (rem_after & !tables.required_mask).count_ones() as usize;
            if ne + max_future_empty < min_empty {
                return None;
            }
            ne as u8
        } else {
            0u8
        };

        let mut placed = frame.placed;
        let mut placed_cnt = frame.placed_cnt;
        let mut two_blocked = frame.two_blocked;
        let mut lock_adj = frame.lock_adj;

        if choice < slot_count {
            placed[choice] |= bit;
            placed_cnt[choice] += 1;

            // 3. Incremental 3-axis lock pruning (compiled away when CHECK_LOCK == false).
            if CHECK_LOCK {
                if TWO_SLOTS {
                    let other = 1 - choice;
                    let other_m = placed[other];
                    if (other_m & tables.nbr_mask[depth]) != 0 || tables.fixed_touch_any[depth] != 0
                    {
                        let dirs = &tables.nbr_dir[depth];
                        let fdirs = &tables.fixed_touch_dir[depth];
                        let other_bit = 1u16 << other;
                        for d in 0..6 {
                            let nb = dirs[d];
                            let hit = (nb < 64 && ((other_m >> nb) & 1) != 0)
                                || (fdirs[d] & other_bit) != 0;
                            if hit {
                                let bdir = if choice == 0 { d } else { d ^ 1 };
                                two_blocked |= 1u8 << bdir;
                            }
                        }
                        if two_blocked == 0x3F {
                            return None;
                        }
                    }
                } else {
                    let mut all_other = 0u64;
                    for s in 0..slot_count {
                        if s != choice {
                            all_other |= placed[s];
                        }
                    }
                    let my_bit = 1u16 << choice;
                    if (all_other & tables.nbr_mask[depth]) != 0
                        || (tables.fixed_touch_any[depth] & !my_bit) != 0
                    {
                        let dirs = &tables.nbr_dir[depth];
                        let fdirs = &tables.fixed_touch_dir[depth];
                        for ax in 0..3 {
                            let nb_pos = dirs[ax * 2];
                            if nb_pos < 64 && ((all_other >> nb_pos) & 1) != 0 {
                                for o in 0..slot_count {
                                    if o != choice && ((placed[o] >> nb_pos) & 1) != 0 {
                                        lock_adj[ax][choice] |= 1u16 << o;
                                        break;
                                    }
                                }
                            }
                            lock_adj[ax][choice] |= fdirs[ax * 2] & !my_bit;

                            let nb_neg = dirs[ax * 2 + 1];
                            if nb_neg < 64 && ((all_other >> nb_neg) & 1) != 0 {
                                for o in 0..slot_count {
                                    if o != choice && ((placed[o] >> nb_neg) & 1) != 0 {
                                        lock_adj[ax][o] |= my_bit;
                                        break;
                                    }
                                }
                            }
                            let mut fm = fdirs[ax * 2 + 1] & !my_bit;
                            while fm != 0 {
                                let o = fm.trailing_zeros() as usize;
                                fm &= fm - 1;
                                lock_adj[ax][o] |= my_bit;
                            }
                        }
                        let all_mask = (1u16 << slot_count) - 1;
                        if is_dir_strongly_connected(&lock_adj[0], slot_count, all_mask)
                            && is_dir_strongly_connected(&lock_adj[1], slot_count, all_mask)
                            && is_dir_strongly_connected(&lock_adj[2], slot_count, all_mask)
                        {
                            return None;
                        }
                    }
                }
            }
        }

        // 4. Piece size, balanced_pieces, connectivity, no_overhang_only, and piece_fills_dimension.
        let min_pv = opts.min_piece_voxels;
        let check_bal = opts.balanced_pieces && slot_count > 1;
        let check_conn = opts.require_connected;
        let check_fills = opts.piece_fills_dimension;
        let is_leaf = depth + 1 == tables.ov_count;
        let rem_voxels = tables.ov_count - (depth + 1);
        let rem_filled_max = if ALLOW_EMPTY {
            rem_voxels.saturating_sub(min_empty.saturating_sub(new_empty as usize))
        } else {
            rem_voxels
        };
        let rem_filled_min = if ALLOW_EMPTY {
            rem_voxels.saturating_sub(max_empty - new_empty as usize)
        } else {
            rem_voxels
        };
        let rem_conn = tables.rem_after_connected[depth];
        let rem_nbr = tables.rem_after_nbr[depth];
        let bit_nbr = tables.nbr_mask[depth];

        let mut hi_min = 0usize;
        let mut lo_max = usize::MAX;
        let mut cur_szs = [0usize; MAX_VOX_SLOTS];
        let mut max_szs = [0usize; MAX_VOX_SLOTS];
        let mut min_needed_sum = 0usize;

        for s in 0..slot_count {
            let p_s = placed[s];
            let no_fixed = tables.fixed_comp_adj[s].is_empty();
            // A piece with placed voxels and no fixed voxels that touches zero remaining voxels
            // is completely sealed: it cannot legally gain any more voxels when `require_connected`.
            let sealed = check_conn && !is_leaf && no_fixed && p_s != 0 && (p_s & rem_nbr) == 0;
            let avail_s = if sealed {
                0u64
            } else {
                tables.slot_mask[s] & rem_after
            };
            let cur_sz = tables.fixed_cnt[s] as usize + placed_cnt[s] as usize;
            let max_sz = cur_sz + avail_s.count_ones() as usize;
            if max_sz < min_pv {
                return None;
            }
            cur_szs[s] = cur_sz;
            max_szs[s] = max_sz;
            min_needed_sum += min_pv.saturating_sub(cur_sz);
            if check_bal {
                hi_min = hi_min.max(cur_sz);
                lo_max = lo_max.min(max_sz);
            }
            let lost_voxel = s != choice && (tables.slot_mask[s] & bit) != 0;
            let touches_bit = (bit_nbr & p_s) != 0;
            if check_conn && (lost_voxel || is_leaf) {
                if is_leaf {
                    if !tables.slot_connectivity_feasible(s, p_s, p_s) {
                        return None;
                    }
                } else if rem_conn && no_fixed && tables.slot_mask[s] == tables.all_ov_mask {
                    if p_s.count_ones() > 1 && touches_bit {
                        let touch = p_s & rem_nbr;
                        if touch != p_s {
                            let seed = if touch != 0 {
                                touch
                            } else {
                                1u64 << p_s.trailing_zeros()
                            };
                            if tables.flood_fill(seed, p_s) != p_s {
                                return None;
                            }
                        }
                    }
                } else {
                    let possible = p_s | avail_s;
                    if !tables.slot_connectivity_feasible(s, p_s, possible) {
                        return None;
                    }
                }
            }
            if CHECK_NO_OVERHANG && p_s != 0 && (s == choice || (lost_voxel && touches_bit)) {
                let possible = p_s | avail_s;
                if !tables.slot_no_overhang_feasible(s, p_s, possible) {
                    return None;
                }
            }
            if check_fills && (lost_voxel || (sealed && touches_bit)) {
                let possible = p_s | avail_s;
                if tables.slot_dim_mask(s, possible) == 0 {
                    return None;
                }
            }
        }
        if min_needed_sum > rem_filled_max {
            return None;
        }
        if check_bal {
            if hi_min > lo_max.saturating_add(opts.max_piece_diff) {
                return None;
            }
            let target_lo = hi_min.saturating_sub(opts.max_piece_diff).max(min_pv);
            let target_hi = lo_max.saturating_add(opts.max_piece_diff);
            let mut bal_needed = 0usize;
            let mut max_addable = 0usize;
            for s in 0..slot_count {
                bal_needed += target_lo.saturating_sub(cur_szs[s]);
                max_addable += max_szs[s].min(target_hi) - cur_szs[s];
            }
            if bal_needed > rem_filled_max || max_addable < rem_filled_min {
                return None;
            }
        }

        let next_depth = depth + 1;
        let end_ci = if next_depth < tables.ov_count {
            tables.choice_len[next_depth]
        } else {
            0
        };
        Some(VoxelExhaustiveFrame {
            depth: next_depth as u8,
            next_ci: 0,
            end_ci,
            move_k: frame.move_k,
            placed,
            placed_cnt,
            empty_cnt: new_empty,
            two_blocked,
            lock_adj,
        })
    }

    #[inline]
    fn voxel_try_advance_dyn(
        tables: &VoxelExhaustiveTables,
        opts: &GeneratorOptions,
        min_empty: usize,
        max_empty: usize,
        frame: &VoxelExhaustiveFrame,
        choice: usize,
    ) -> Option<VoxelExhaustiveFrame> {
        match (
            tables.slot_count == 2,
            opts.allow_empty,
            tables.check_lock,
            opts.no_overhang_only,
        ) {
            (true, false, false, false) => Self::voxel_try_advance_frame::<true, false, false, false>(
                tables, opts, min_empty, max_empty, frame, choice,
            ),
            (true, false, false, true) => Self::voxel_try_advance_frame::<true, false, false, true>(
                tables, opts, min_empty, max_empty, frame, choice,
            ),
            (true, false, true, false) => Self::voxel_try_advance_frame::<true, false, true, false>(
                tables, opts, min_empty, max_empty, frame, choice,
            ),
            (true, false, true, true) => Self::voxel_try_advance_frame::<true, false, true, true>(
                tables, opts, min_empty, max_empty, frame, choice,
            ),
            (true, true, false, false) => Self::voxel_try_advance_frame::<true, true, false, false>(
                tables, opts, min_empty, max_empty, frame, choice,
            ),
            (true, true, false, true) => Self::voxel_try_advance_frame::<true, true, false, true>(
                tables, opts, min_empty, max_empty, frame, choice,
            ),
            (true, true, true, false) => Self::voxel_try_advance_frame::<true, true, true, false>(
                tables, opts, min_empty, max_empty, frame, choice,
            ),
            (true, true, true, true) => Self::voxel_try_advance_frame::<true, true, true, true>(
                tables, opts, min_empty, max_empty, frame, choice,
            ),
            (false, false, false, false) => Self::voxel_try_advance_frame::<false, false, false, false>(
                tables, opts, min_empty, max_empty, frame, choice,
            ),
            (false, false, false, true) => Self::voxel_try_advance_frame::<false, false, false, true>(
                tables, opts, min_empty, max_empty, frame, choice,
            ),
            (false, false, true, false) => Self::voxel_try_advance_frame::<false, false, true, false>(
                tables, opts, min_empty, max_empty, frame, choice,
            ),
            (false, false, true, true) => Self::voxel_try_advance_frame::<false, false, true, true>(
                tables, opts, min_empty, max_empty, frame, choice,
            ),
            (false, true, false, false) => Self::voxel_try_advance_frame::<false, true, false, false>(
                tables, opts, min_empty, max_empty, frame, choice,
            ),
            (false, true, false, true) => Self::voxel_try_advance_frame::<false, true, false, true>(
                tables, opts, min_empty, max_empty, frame, choice,
            ),
            (false, true, true, false) => Self::voxel_try_advance_frame::<false, true, true, false>(
                tables, opts, min_empty, max_empty, frame, choice,
            ),
            (false, true, true, true) => Self::voxel_try_advance_frame::<false, true, true, true>(
                tables, opts, min_empty, max_empty, frame, choice,
            ),
        }
    }

    fn initial_voxel_exhaustive_work_items(&self) -> Vec<ExactCoverWorkItem> {
        let Some(ref vex) = self.voxel_exhaustive else {
            return Vec::new();
        };
        let tables = &vex.tables;
        if tables.ov_count == 0 {
            return Vec::new();
        }
        // Expand breadth-first from depth 0 until we have 512..=4096 surviving frontier prefixes.
        const TARGET_MIN_SHARDS: usize = 512;
        const TARGET_MAX_SHARDS: usize = 4_096;

        let mut frontier: Vec<(Vec<(u8, usize)>, VoxelExhaustiveFrame)> = if tables.force_move_px_max_k >= 2 {
            (1..=tables.force_move_px_max_k)
                .map(|mk| {
                    (
                        vec![(MOVE_K_PREFIX_TAG, mk as usize)],
                        VoxelExhaustiveFrame {
                            depth: 0,
                            next_ci: 0,
                            end_ci: tables.choice_len[0],
                            move_k: mk,
                            placed: [0u64; MAX_VOX_SLOTS],
                            placed_cnt: [0u16; MAX_VOX_SLOTS],
                            empty_cnt: 0,
                            two_blocked: tables.fixed_two_blocked,
                            lock_adj: tables.fixed_lock_adj,
                        },
                    )
                })
                .collect()
        } else {
            vec![(
                Vec::new(),
                VoxelExhaustiveFrame {
                    depth: 0,
                    next_ci: 0,
                    end_ci: tables.choice_len[0],
                    move_k: tables.force_move_px_max_k,
                    placed: [0u64; MAX_VOX_SLOTS],
                    placed_cnt: [0u16; MAX_VOX_SLOTS],
                    empty_cnt: 0,
                    two_blocked: tables.fixed_two_blocked,
                    lock_adj: tables.fixed_lock_adj,
                },
            )]
        };
        while !frontier.is_empty()
            && frontier.len() < TARGET_MIN_SHARDS
            && (frontier[0].1.depth as usize) + 1 < tables.ov_count
        {
            let mut next_frontier = Vec::with_capacity(frontier.len() * 3);
            let mut overflowed = false;
            for (prefix, frame) in &frontier {
                let d = frame.depth as usize;
                let len = tables.choice_len[d] as usize;
                for ci in 0..len {
                    let choice = tables.choices[d][ci] as usize;
                    let child = Self::voxel_try_advance_dyn(
                        tables,
                        &self.options,
                        self.min_empty_ov,
                        self.max_empty_ov,
                        frame,
                        choice,
                    );
                    if let Some(cf) = child {
                        let mut p = prefix.clone();
                        p.push((d as u8, ci));
                        next_frontier.push((p, cf));
                        if next_frontier.len() > TARGET_MAX_SHARDS {
                            overflowed = true;
                            break;
                        }
                    }
                }
                if overflowed {
                    break;
                }
            }
            if overflowed || next_frontier.is_empty() {
                break;
            }
            frontier = next_frontier;
        }

        let mut items: Vec<ExactCoverWorkItem> = frontier
            .into_iter()
            .map(|(prefix, f)| ExactCoverWorkItem {
                prefix,
                slot_idx: f.depth,
                start_idx: 0,
                end_idx: f.end_ci as usize,
                weight: 0,
            })
            .collect();
        if !items.is_empty() {
            let n = items.len() as u64;
            let base = CHECKPOINT_TOTAL_WEIGHT / n;
            let rem = CHECKPOINT_TOTAL_WEIGHT % n;
            for (i, it) in items.iter_mut().enumerate() {
                it.weight = base + u64::from((i as u64) < rem);
            }
            if self.options.randomized && items.len() > 1 {
                let mut rng = Rng::new(self.options.seed ^ 0x517c_c1b7_2722_0a95);
                rng.shuffle(&mut items);
            }
        }
        items
    }

    fn reset_to_voxel_work_item(&mut self, item: &ExactCoverWorkItem) -> bool {
        let Some(ref mut vex) = self.voxel_exhaustive else {
            self.finished = true;
            return false;
        };
        let tables = vex.tables.clone();
        self.stats = GeneratorStats::default();
        self.solutions.clear();
        self.retained_keys.clear();
        vex.stack.clear();
        vex.base_prefix.clear();

        let (move_k, prefix_slice) = if let Some(&(MOVE_K_PREFIX_TAG, mk)) = item.prefix.first() {
            if mk == 0 || mk > tables.force_move_px_max_k as usize {
                self.finished = true;
                return false;
            }
            (mk as u8, &item.prefix[1..])
        } else {
            if tables.force_move_px_max_k >= 2 {
                self.finished = true;
                return false;
            }
            (tables.force_move_px_max_k, &item.prefix[..])
        };

        let mut frame = VoxelExhaustiveFrame {
            depth: 0,
            next_ci: 0,
            end_ci: tables.choice_len[0],
            move_k,
            placed: [0u64; MAX_VOX_SLOTS],
            placed_cnt: [0u16; MAX_VOX_SLOTS],
            empty_cnt: 0,
            two_blocked: tables.fixed_two_blocked,
            lock_adj: tables.fixed_lock_adj,
        };
        for &(d_u8, ci) in prefix_slice {
            let d = d_u8 as usize;
            if d != frame.depth as usize || d >= tables.ov_count || ci >= tables.choice_len[d] as usize {
                self.finished = true;
                return false;
            }
            let choice = tables.choices[d][ci] as usize;
            let next = Self::voxel_try_advance_dyn(
                &tables,
                &self.options,
                self.min_empty_ov,
                self.max_empty_ov,
                &frame,
                choice,
            );
            let Some(nf) = next else {
                self.finished = true;
                return false;
            };
            frame = nf;
        }

        let target_depth = item.slot_idx as usize;
        if target_depth != frame.depth as usize || target_depth >= tables.ov_count {
            self.finished = true;
            return false;
        }
        let max_ci = tables.choice_len[target_depth] as usize;
        let start = item.start_idx.min(max_ci);
        let end = item.end_idx.min(max_ci);
        if start >= end {
            self.finished = true;
            return false;
        }
        frame.next_ci = start as u8;
        frame.end_ci = end as u8;
        vex.base_prefix = item.prefix.clone();
        vex.stack.push(frame);
        self.finished = false;
        true
    }

    fn step_budget_voxel_exhaustive(&mut self, max_steps: usize) -> StepStatus {
        let (two_slots, allow_empty, check_lock, check_no_ovh) = {
            let Some(ref vex) = self.voxel_exhaustive else {
                self.finished = true;
                return StepStatus::Finished;
            };
            (
                vex.tables.slot_count == 2,
                self.options.allow_empty,
                vex.tables.check_lock,
                self.options.no_overhang_only,
            )
        };
        match (two_slots, allow_empty, check_lock, check_no_ovh) {
            (true, false, false, false) => self.step_voxel_dfs_impl::<true, false, false, false>(max_steps),
            (true, false, false, true) => self.step_voxel_dfs_impl::<true, false, false, true>(max_steps),
            (true, false, true, false) => self.step_voxel_dfs_impl::<true, false, true, false>(max_steps),
            (true, false, true, true) => self.step_voxel_dfs_impl::<true, false, true, true>(max_steps),
            (true, true, false, false) => self.step_voxel_dfs_impl::<true, true, false, false>(max_steps),
            (true, true, false, true) => self.step_voxel_dfs_impl::<true, true, false, true>(max_steps),
            (true, true, true, false) => self.step_voxel_dfs_impl::<true, true, true, false>(max_steps),
            (true, true, true, true) => self.step_voxel_dfs_impl::<true, true, true, true>(max_steps),
            (false, false, false, false) => self.step_voxel_dfs_impl::<false, false, false, false>(max_steps),
            (false, false, false, true) => self.step_voxel_dfs_impl::<false, false, false, true>(max_steps),
            (false, false, true, false) => self.step_voxel_dfs_impl::<false, false, true, false>(max_steps),
            (false, false, true, true) => self.step_voxel_dfs_impl::<false, false, true, true>(max_steps),
            (false, true, false, false) => self.step_voxel_dfs_impl::<false, true, false, false>(max_steps),
            (false, true, false, true) => self.step_voxel_dfs_impl::<false, true, false, true>(max_steps),
            (false, true, true, false) => self.step_voxel_dfs_impl::<false, true, true, false>(max_steps),
            (false, true, true, true) => self.step_voxel_dfs_impl::<false, true, true, true>(max_steps),
        }
    }

    fn step_voxel_dfs_impl<
        const TWO_SLOTS: bool,
        const ALLOW_EMPTY: bool,
        const CHECK_LOCK: bool,
        const CHECK_NO_OVERHANG: bool,
    >(
        &mut self,
        max_steps: usize,
    ) -> StepStatus {
        let tables = self.voxel_exhaustive.as_ref().unwrap().tables.clone();
        let ov_count = tables.ov_count;
        let min_empty = self.min_empty_ov;
        let max_empty = self.max_empty_ov;
        let mut steps = 0usize;

        while steps < max_steps {
            let (frame, choice) = {
                let vex = self.voxel_exhaustive.as_mut().unwrap();
                let Some(top) = vex.stack.last_mut() else {
                    self.stats.progress = 100_000;
                    self.finished = true;
                    return StepStatus::Finished;
                };
                if top.next_ci >= top.end_ci {
                    vex.stack.pop();
                    continue;
                }
                let ci = top.next_ci as usize;
                top.next_ci += 1;
                let c = tables.choices[top.depth as usize][ci] as usize;
                (*top, c)
            };
            steps += 1;

            let Some(child) = Self::voxel_try_advance_frame::<
                TWO_SLOTS,
                ALLOW_EMPTY,
                CHECK_LOCK,
                CHECK_NO_OVERHANG,
            >(
                &tables,
                &self.options,
                min_empty,
                max_empty,
                &frame,
                choice,
            ) else {
                self.stats.pruned += 1;
                continue;
            };

            if child.depth as usize == ov_count {
                self.evaluate_voxel_leaf(
                    &tables,
                    &child.placed,
                    &child.placed_cnt,
                    child.empty_cnt as usize,
                    child.move_k,
                );
            } else {
                self.voxel_exhaustive.as_mut().unwrap().stack.push(child);
            }
        }

        if let Some(root) = self.voxel_exhaustive.as_ref().and_then(|v| v.stack.first()) {
            let span = (root.end_ci as usize).max(1) as f64;
            let done = root.next_ci.saturating_sub(1) as f64;
            self.stats.progress = ((done / span) * 100_000.0).clamp(0.0, 99_999.0) as i32;
        }
        StepStatus::Running
    }

    fn evaluate_voxel_leaf(
        &mut self,
        tables: &VoxelExhaustiveTables,
        placed: &[u64; MAX_VOX_SLOTS],
        placed_cnt: &[u16; MAX_VOX_SLOTS],
        empty_ov: usize,
        move_k: u8,
    ) {
        let n = tables.slot_count;
        let ov_count = tables.ov_count;

        // Exact leaf checks for constraints that couldn't be fully decided incrementally.
        if self.options.equal_per_dimension && n > 1 {
            let mut dmasks = [0u8; MAX_VOX_SLOTS];
            for s in 0..n {
                dmasks[s] = tables.slot_dim_mask(s, placed[s]);
            }
            if !dim_masks_can_be_equal(&dmasks[..n], tables.active_dims) {
                self.stats.pruned += 1;
                return;
            }
        }
        if let Some(ref slot_slices) = tables.notchable_slot_slices {
            for s in 0..n {
                let m = placed[s];
                for (sm, opts) in &slot_slices[s] {
                    let masked = m & *sm;
                    if !opts.contains(&masked) {
                        self.stats.pruned += 1;
                        return;
                    }
                }
            }
        }
        if self.options.no_overhang_only {
            let vex = self.voxel_exhaustive.as_mut().unwrap();
            for s in 0..n {
                if tables.fixed_cnt[s] > 0 || tables.uniform_grid.is_none() {
                    vex.kept_ov_scratch.clear();
                    let mut m = placed[s];
                    while m != 0 {
                        let b = m.trailing_zeros() as usize;
                        m &= m - 1;
                        vex.kept_ov_scratch.push(self.ov_offsets[b]);
                    }
                    if !has_no_overhang_offsets(
                        self.max,
                        &self.slot_fixed[s],
                        &vex.kept_ov_scratch,
                        &mut vex.occ_scratch,
                        &mut vex.occ_stamp,
                    ) {
                        self.stats.pruned += 1;
                        return;
                    }
                }
            }
        }

        self.stats.checked += 1;
        self.stats.valid_connected += 1;

        // Zero-RAM exact canonical-min deduplication when all slots are identical (e.g. 2-4 piece 4x4x4 cube).
        let mut fast_dedup_done = false;
        if self.options.deduplicate && tables.all_slots_identical && !tables.rot_bit_perms.is_empty() {
            if move_k == 1 {
                // Only representatives whose Piece 0 is unblocked in `+X` are visited by the search;
                // accept iff `(placed[0], sorted(placed[1..n]))` is lexicographically smallest among
                // ALL visited `(rot, p0_cand)` representatives in the G-orbit!
                let mut cur = [0u64; MAX_VOX_SLOTS];
                cur[..n].copy_from_slice(&placed[..n]);
                cur[1..n].sort_unstable();
                for bp in &tables.rot_bit_perms {
                    let mut rot_m = [0u64; MAX_VOX_SLOTS];
                    let mut all_m = 0u64;
                    for s in 0..n {
                        let rm = rotate_bits_u64(placed[s], &bp[..ov_count], ov_count);
                        rot_m[s] = rm;
                        all_m |= rm;
                    }
                    for p0_cand in 0..n {
                        let p0 = rot_m[p0_cand];
                        let others = all_m & !p0;
                        if !tables.is_unblocked_px(p0, others) {
                            continue;
                        }
                        let mut cand = [0u64; MAX_VOX_SLOTS];
                        cand[0] = p0;
                        let mut idx = 1usize;
                        for s in 0..n {
                            if s != p0_cand {
                                cand[idx] = rot_m[s];
                                idx += 1;
                            }
                        }
                        cand[1..n].sort_unstable();
                        if cand[..n] < cur[..n] {
                            self.stats.duplicates_skipped += 1;
                            return;
                        }
                    }
                }
            } else if move_k == 2 {
                // Disjointness with `move_k == 1`: if ANY single piece can move 1 step in ANY
                // direction, this puzzle is already covered by the `move_k == 1` branch!
                let mut all_placed = 0u64;
                for s in 0..n {
                    all_placed |= placed[s];
                }
                for s in 0..n {
                    if tables.is_unblocked_any_dir(placed[s], all_placed & !placed[s]) {
                        self.stats.duplicates_skipped += 1;
                        return;
                    }
                }
                // Accept iff `(sorted(placed[0..2]), sorted(placed[2..n]))` is lexicographically
                // smallest among all `(rot, pair (a, b))` unblocked in `+X` in the G-orbit.
                let mut cur = [0u64; MAX_VOX_SLOTS];
                cur[..n].copy_from_slice(&placed[..n]);
                cur[0..2].sort_unstable();
                cur[2..n].sort_unstable();
                for bp in &tables.rot_bit_perms {
                    let mut rot_m = [0u64; MAX_VOX_SLOTS];
                    let mut all_m = 0u64;
                    for s in 0..n {
                        let rm = rotate_bits_u64(placed[s], &bp[..ov_count], ov_count);
                        rot_m[s] = rm;
                        all_m |= rm;
                    }
                    for a in 0..n {
                        for b in (a + 1)..n {
                            let s_mask = rot_m[a] | rot_m[b];
                            let ns_mask = all_m & !s_mask;
                            if !tables.is_unblocked_px(s_mask, ns_mask) {
                                continue;
                            }
                            let mut cand = [0u64; MAX_VOX_SLOTS];
                            if rot_m[a] <= rot_m[b] {
                                cand[0] = rot_m[a];
                                cand[1] = rot_m[b];
                            } else {
                                cand[0] = rot_m[b];
                                cand[1] = rot_m[a];
                            }
                            let mut idx = 2usize;
                            for s in 0..n {
                                if s != a && s != b {
                                    cand[idx] = rot_m[s];
                                    idx += 1;
                                }
                            }
                            cand[2..n].sort_unstable();
                            if cand[..n] < cur[..n] {
                                self.stats.duplicates_skipped += 1;
                                return;
                            }
                        }
                    }
                }
            } else {
                let mut cur = [0u64; MAX_VOX_SLOTS];
                cur[..n].copy_from_slice(&placed[..n]);
                cur[..n].sort_unstable();
                for bp in &tables.rot_bit_perms {
                    let mut tmp = [0u64; MAX_VOX_SLOTS];
                    for s in 0..n {
                        tmp[s] = rotate_bits_u64(placed[s], &bp[..ov_count], ov_count);
                    }
                    tmp[..n].sort_unstable();
                    if tmp[..n] < cur[..n] {
                        self.stats.duplicates_skipped += 1;
                        return;
                    }
                }
            }
            fast_dedup_done = true;
        } else if self.options.deduplicate && self.use_fast_dedup {
            let rt = self.fast_rot.as_ref().unwrap();
            let mut best = [u64::MAX; 8];
            for v in &mut best[n..] {
                *v = 0;
            }
            for r in 0..rt.rots.len() {
                let sperm = &rt.slot_perm[r];
                let bperm = &rt.bit_perm[r];
                let mut tmp = [0u64; 8];
                for si in 0..n {
                    tmp[sperm[si]] = rotate_bits_u64(placed[si], bperm, ov_count);
                }
                if tmp[..n] < best[..n] {
                    best[..n].copy_from_slice(&tmp[..n]);
                }
            }
            if !self.seen_fast.insert(best) {
                self.stats.duplicates_skipped += 1;
                return;
            }
            if self.seen_fast.len() > 250_000 {
                self.seen_fast.clear();
                self.seen_fast.insert(best);
            }
            fast_dedup_done = true;
        }

        // Disassemble directly from the u64 piece bitmasks.
        let (shifts, dlevel) = if self.options.disassemble_only {
            for si in 0..n {
                let ro = build_pattern_ro(
                    self.max,
                    &self.slot_fixed[si],
                    &[placed[si]],
                    &self.ov_offsets,
                );
                self.direct_analysis.pieces[si].block_count = ro.offsets.len();
                self.direct_analysis.pieces[si].rotations[0] = Some(ro);
            }
            let mut dummy_stats = PuzzleStats::default();
            let maybe_sh = self.disasm.disassemble_cancellable(
                &self.direct_analysis,
                &self.direct_placements,
                n,
                &mut dummy_stats,
                None,
            );
            for si in 0..n {
                let _ = self.direct_analysis.pieces[si].rotations[0].take();
            }
            let Some(sh) = maybe_sh else {
                return;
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
        if fast_dedup_done {
            self.stats.unique_disassemblable += 1;
            if self.options.disassemble_only {
                self.stats.level_counts[level.min(15)] += 1;
                self.stats.hole_counts[empty_ov.min(32)] += 1;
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

        let cap = self.options.max_saved.max(1);
        let mut total_filled = 0usize;
        for s in 0..n {
            total_filled += tables.fixed_cnt[s] as usize + placed_cnt[s] as usize;
        }
        if self.options.disassemble_only {
            if level < self.options.min_move_level {
                return;
            }
            if self.options.verify_unique
                && primary_sort_metric(self.options.sort_by, level, move_count)
                    < self.options.verify_unique_min_level
            {
                return;
            }
        }
        // Conservative upper-bound rank check (0 faces) before allocating VoxelGrid.
        let optimistic_rank = pack_solution_rank_by(
            self.options.sort_by,
            level,
            shifts.len(),
            0,
            total_filled,
        );
        if optimistic_rank <= self.min_retain_rank {
            return;
        }

        let mut sol_grid = VoxelGrid::new(self.max);
        for si in 0..n {
            let color = (si + 1) as u8;
            for &off in &self.slot_fixed[si] {
                sol_grid.data[off] = color;
            }
            let mut m = placed[si];
            while m != 0 {
                let b = m.trailing_zeros() as usize;
                m &= m - 1;
                sol_grid.data[self.ov_offsets[b]] = color;
            }
        }

        let total_faces = solution_piece_faces(&sol_grid);
        let exact_rank = pack_solution_rank_by(
            self.options.sort_by,
            level,
            shifts.len(),
            total_faces,
            total_filled,
        );
        if exact_rank <= self.min_retain_rank {
            return;
        }

        if self.options.deduplicate && !fast_dedup_done {
            let key = canonical_piece_set_key(&sol_grid, n);
            if !self.seen_keys.insert(key) {
                self.stats.duplicates_skipped += 1;
                return;
            }
            if self.seen_keys.len() > cap.saturating_mul(8).max(4_096) {
                self.seen_keys.clear();
                for s in &self.solutions {
                    self.seen_keys.insert(canonical_piece_set_key(&s.grid, n));
                }
                self.seen_keys.insert(canonical_piece_set_key(&sol_grid, n));
            }
            if self.options.disassemble_only {
                self.stats.unique_disassemblable += 1;
            }
        }

        let placements: Vec<PiecePlacement> = (0..n)
            .map(|_| PiecePlacement {
                offset: 0,
                rotation: 0,
            })
            .collect();
        let mut sol = PuzzleSolution::new(sol_grid, placements, shifts);
        if !self.maybe_verify_uniqueness(&mut sol, level, move_count) {
            return;
        }
        self.retain_solution(sol, cap);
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
    include_mirrors: bool,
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

    let apply_sym = |rot: u8, mirror: bool, p: Int3D| -> Int3D {
        let pm = if mirror {
            Int3D::new(max.x - 1 - p.x, p.y, p.z)
        } else {
            p
        };
        do_rot(rot, pm, rot_max).0
    };

    let mirror_modes: &[bool] = if include_mirrors {
        &[false, true]
    } else {
        &[false]
    };
    for &mirror in mirror_modes {
        for rot in 0..24u8 {
            if let Some(cg) = cage {
                if !mirror {
                    if !crate::analysis::grid_invariant_under_rot(cg, max, rot) {
                        continue;
                    }
                } else {
                    let mut cg_ok = true;
                    for z in 0..max.z {
                        for y in 0..max.y {
                            for x in 0..max.x {
                                if cg.get(x, y, z) != 0 {
                                    let np = apply_sym(rot, true, Int3D::new(x, y, z));
                                    if np.x < 0
                                        || np.x >= max.x
                                        || np.y < 0
                                        || np.y >= max.y
                                        || np.z < 0
                                        || np.z >= max.z
                                        || cg.get(np.x, np.y, np.z) == 0
                                    {
                                        cg_ok = false;
                                        break;
                                    }
                                }
                            }
                            if !cg_ok {
                                break;
                            }
                        }
                        if !cg_ok {
                            break;
                        }
                    }
                    if !cg_ok {
                        continue;
                    }
                }
            }
            let mut bp = vec![0u8; ov_offsets.len()];
            let mut ok = true;
            for (bi, &off) in ov_offsets.iter().enumerate() {
                let p = xyz_from_offset(max, off);
                let np = apply_sym(rot, mirror, p);
                if np.x < 0 || np.x >= max.x || np.y < 0 || np.y >= max.y || np.z < 0 || np.z >= max.z
                {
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
                                    let np = apply_sym(rot, mirror, Int3D::new(x, y, z));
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
            let p0 = apply_sym(rot, mirror, Int3D::new(0, 0, 0));
            let mut dp = [0u8; 6];
            for (di, &(dx, dy, dz)) in DIRS_6.iter().enumerate() {
                let p1 = apply_sym(rot, mirror, Int3D::new(dx, dy, dz));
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

            rots.push(if mirror { rot + 24 } else { rot });
            dir_perm.push(dp);
            slot_perm.push(sp);
            bit_perm.push(bp);
        }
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
    balance: Option<(&[Vec<usize>], usize)>,
    dim_cap: Option<(u8, usize)>,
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

    #[allow(clippy::too_many_arguments)]
    fn rec(
        slot_patterns: &[Vec<SlotPattern>],
        slots: &[usize],
        target: u64,
        balance: Option<(&[Vec<usize>], usize)>,
        dim_cap: Option<(u8, usize)>,
        placed_min: usize,
        placed_max: usize,
        only_counts: [u8; 8],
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
            let slot_id = slots[best_local];
            let pats = &slot_patterns[slot_id];
            for &pi in &cands[best_local] {
                if (used | pats[pi].bit0) == target {
                    if let Some((slot_fixed, max_diff)) = balance {
                        let v = slot_fixed[slot_id].len() + pats[pi].bit_count;
                        if v.max(placed_max).saturating_sub(v.min(placed_min)) > max_diff {
                            continue;
                        }
                    }
                    if let Some((active_dims, dim_hi)) = dim_cap {
                        let dm = pats[pi].dim_mask & active_dims;
                        if dm == 0 {
                            continue;
                        }
                        let mut over = false;
                        for sub in 1u8..8 {
                            if (sub & active_dims) == sub
                                && (dm & sub) == dm
                                && (only_counts[sub as usize] as usize + 1)
                                    > (sub.count_ones() as usize) * dim_hi
                            {
                                over = true;
                                break;
                            }
                        }
                        if over {
                            continue;
                        }
                    }
                    chosen[best_local] = pi;
                    out.push(chosen.to_vec());
                }
            }
            return;
        }

        let nmask = rem_mask & !(1u32 << best_local);
        let slot_id = slots[best_local];
        let pats = &slot_patterns[slot_id];
        for &pi in &cands[best_local] {
            let b = pats[pi].bit0;
            let (new_min, new_max) = if let Some((slot_fixed, max_diff)) = balance {
                let v = slot_fixed[slot_id].len() + pats[pi].bit_count;
                let lo = placed_min.min(v);
                let hi = placed_max.max(v);
                if hi.saturating_sub(lo) > max_diff {
                    continue;
                }
                (lo, hi)
            } else {
                (placed_min, placed_max)
            };
            let mut next_only = only_counts;
            let mut sat_bits = 0u8;
            if let Some((active_dims, dim_hi)) = dim_cap {
                let dm = pats[pi].dim_mask & active_dims;
                if dm == 0 {
                    continue;
                }
                let mut over = false;
                for sub in 1u8..8 {
                    if (sub & active_dims) == sub && (dm & sub) == dm {
                        next_only[sub as usize] = next_only[sub as usize].saturating_add(1);
                        if next_only[sub as usize] as usize > (sub.count_ones() as usize) * dim_hi {
                            over = true;
                            break;
                        }
                    }
                }
                if over {
                    continue;
                }
                sat_bits = dim_saturated_subsets(&next_only, active_dims, dim_hi);
            }
            let nu = used | b;
            chosen[best_local] = pi;
            let mut next_cands: Vec<Vec<usize>> = vec![Vec::new(); n];
            let mut ok = true;
            for i in 0..n {
                if (nmask & (1u32 << i)) == 0 {
                    continue;
                }
                let s_i = slots[i];
                let sp = &slot_patterns[s_i];
                let dst = &mut next_cands[i];
                for &qj in &cands[i] {
                    if (sp[qj].bit0 & nu) == 0 {
                        if let Some((slot_fixed, max_diff)) = balance {
                            let v2 = slot_fixed[s_i].len() + sp[qj].bit_count;
                            if v2.max(new_max) - v2.min(new_min) > max_diff {
                                continue;
                            }
                        }
                        if let Some((active_dims, _)) = dim_cap {
                            if sat_bits != 0
                                && dim_mask_hits_saturated(sp[qj].dim_mask & active_dims, sat_bits)
                            {
                                continue;
                            }
                        }
                        dst.push(qj);
                    }
                }
                if dst.is_empty() {
                    ok = false;
                    break;
                }
            }
            if ok {
                rec(
                    slot_patterns,
                    slots,
                    target,
                    balance,
                    dim_cap,
                    new_min,
                    new_max,
                    next_only,
                    nmask,
                    nu,
                    &next_cands,
                    chosen,
                    out,
                );
            }
        }
    }

    rec(
        slot_patterns,
        slots,
        target,
        balance,
        dim_cap,
        usize::MAX,
        0,
        [0u8; 8],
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
/// Build canonical first-move orbits `(dir, smask)` for holey (`allow_empty == true`) exact-cover
/// GPU search. Each orbit forbids fixed-voxel collisions (`forbidden_s`, `forbidden_ns`) and
/// guarantees every surviving leaf can make at least the 1-step move `(smask, dir)`.
fn build_holey_first_move_orbits(
    max: Int3D,
    slot_count: usize,
    slot_fixed: &[Vec<usize>],
    slot_patterns: &[Vec<SlotPattern>],
    ov_offsets: &[usize],
    ov_index: &[u32],
    fast_rot: &FastRotTable,
) -> Vec<HoleyFirstMoveOrbit> {
    let ov_count = ov_offsets.len();
    if ov_count == 0 || ov_count > 64 || !(3..=8).contains(&slot_count) {
        return Vec::new();
    }
    let all_slots = (1u64 << slot_count) - 1;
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

    let mut seen_orbits: HashSet<(u8, u64)> = HashSet::new();
    let mut orbits = Vec::new();

    for (di, &(dx, dy, dz)) in DIRS_6.iter().enumerate() {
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

        for smask in 1..all_slots {
            let sz = smask.count_ones() as usize;
            if sz * 2 > slot_count {
                continue;
            }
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

            let opp_di = di ^ 1;
            let mut canon = (di as u8, smask);
            for r in 0..fast_rot.rots.len() {
                let dp = &fast_rot.dir_perm[r];
                let sp = &fast_rot.slot_perm[r];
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
            if !seen_orbits.insert(canon) {
                continue;
            }

            // Static fixed-voxel bans for this orbit:
            // - `forbidden_ns`: overlap bit `bi` where `bi - d` is a fixed voxel of `S`
            // - `forbidden_s`: overlap bit `bi` where `bi + d` is a fixed voxel of `NS`
            let mut forbidden_ns = 0u64;
            let mut forbidden_s = 0u64;
            for si in 0..slot_count {
                if (smask & (1u64 << si)) != 0 {
                    for &off in &slot_fixed[si] {
                        if let Some(noff) = step_off(off, dx, dy, dz) {
                            let bi = ov_index[noff];
                            if bi != u32::MAX {
                                forbidden_ns |= 1u64 << bi;
                            }
                        }
                    }
                } else {
                    for &off in &slot_fixed[si] {
                        if let Some(noff) = step_off(off, -dx, -dy, -dz) {
                            let bi = ov_index[noff];
                            if bi != u32::MAX {
                                forbidden_s |= 1u64 << bi;
                            }
                        }
                    }
                }
            }

            // Verify every slot has at least 1 allowed pattern in this orbit.
            let feasible = (0..slot_count).all(|si| {
                let forb = if (smask & (1u64 << si)) != 0 {
                    forbidden_s
                } else {
                    forbidden_ns
                };
                slot_patterns[si].iter().any(|p| (p.bit0 & forb) == 0)
            });
            if feasible {
                orbits.push(HoleyFirstMoveOrbit {
                    dir: di as u8,
                    smask: smask as u8,
                    forbidden_s,
                    forbidden_ns,
                });
            }
        }
    }
    orbits
}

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
    dim_mask: u8,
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
        dim_mask,
        shifted_bit0: [0; 3],
        ro,
    }
}

fn build_fast_lock_table(
    max: Int3D,
    slot_count: usize,
    slot_fixed: &[Vec<usize>],
    ov_offsets: &[usize],
    ov_index: &[u32],
) -> (FastLockTable, [[u8; 3]; 64]) {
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

    const POS_DIRS: [(i16, i16, i16); 3] = [(1, 0, 0), (0, 1, 0), (0, 0, 1)];
    let mut fixed_blocks = [[0u16; MAX_LOCK_SLOTS]; 3];
    let mut ov_to_fixed_block = [[0u64; MAX_LOCK_SLOTS]; 3];
    let mut fixed_to_ov_block = [[0u64; MAX_LOCK_SLOTS]; 3];
    let mut ov_shift_next = [[64u8; 3]; 64];

    for (ax, &(dx, dy, dz)) in POS_DIRS.iter().enumerate() {
        for (si, fvs) in slot_fixed.iter().enumerate() {
            for &off in fvs {
                if let Some(noff) = step_off(off, dx, dy, dz) {
                    let fo = fixed_owner[noff];
                    if fo != u8::MAX && (fo as usize) != si {
                        fixed_blocks[ax][si] |= 1u16 << (fo as usize);
                    }
                    let obi = ov_index[noff];
                    if obi != u32::MAX {
                        fixed_to_ov_block[ax][si] |= 1u64 << (obi as u32);
                    }
                }
            }
        }
        for (bi, &off) in ov_offsets.iter().enumerate() {
            if let Some(noff) = step_off(off, dx, dy, dz) {
                let fo = fixed_owner[noff];
                if fo != u8::MAX {
                    ov_to_fixed_block[ax][fo as usize] |= 1u64 << bi;
                }
                let obi = ov_index[noff];
                if obi != u32::MAX {
                    ov_shift_next[bi][ax] = obi as u8;
                }
            }
        }
    }

    (
        FastLockTable {
            slot_count,
            all_slots: ((1u32 << slot_count) - 1) as u16,
            fixed_blocks,
            ov_to_fixed_block,
            fixed_to_ov_block,
        },
        ov_shift_next,
    )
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
    puzzle_bounds: PuzzleBounds,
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
        let dim_mask = bridged_dims_mask(max, puzzle_bounds, fixed, &kept_ov);
        let need_fill = options.piece_fills_dimension || options.equal_per_dimension;
        let fill_ok = !need_fill
            || puzzle_bounds.active_dims_mask() == 0
            || (dim_mask & puzzle_bounds.active_dims_mask()) != 0;
        if voxel_count >= options.min_piece_voxels
            && fill_ok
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
                dim_mask,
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
    puzzle_bounds: PuzzleBounds,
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
        let dim_mask = bridged_dims_mask(max, puzzle_bounds, fixed, &kept_ov);
        if (options.piece_fills_dimension || options.equal_per_dimension)
            && puzzle_bounds.active_dims_mask() != 0
            && (dim_mask & puzzle_bounds.active_dims_mask()) == 0
        {
            continue;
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
            dim_mask,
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
#[allow(clippy::too_many_arguments)]
fn try_construct_general_skeleton(
    state: &mut ConstructiveState,
    max: Int3D,
    puzzle_bounds: PuzzleBounds,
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

    let slot_target_axis = if options.equal_per_dimension {
        Some(assign_balanced_slot_axes(
            state,
            max,
            puzzle_bounds,
            slot_count,
        )?)
    } else {
        None
    };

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
            if let Some(ref axes) = slot_target_axis {
                if let Some(ax) = axes[si] {
                    if !grow_piece_to_bridge_axis(state, max, puzzle_bounds, si, ax, true) {
                        return None;
                    }
                }
            } else if options.piece_fills_dimension
                && !fills_dimension_offsets(max, puzzle_bounds, &[], &state.piece_voxels[si])
                && !grow_piece_to_bridge_dimension(state, max, puzzle_bounds, si, true)
            {
                return None;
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
            if let Some(ref axes) = slot_target_axis {
                if let Some(ax) = axes[si] {
                    if !grow_piece_to_bridge_axis(state, max, puzzle_bounds, si, ax, false) {
                        return None;
                    }
                }
            } else if options.piece_fills_dimension
                && !fills_dimension_offsets(max, puzzle_bounds, &[], &state.piece_voxels[si])
                && !grow_piece_to_bridge_dimension(state, max, puzzle_bounds, si, false)
            {
                return None;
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
                let mut best_sz = usize::MAX;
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
                        if options.balanced_pieces {
                            let sz = state.piece_voxels[si].len();
                            if sz < best_sz {
                                best_sz = sz;
                                seen = 1;
                                pick = Some(si);
                            } else if sz == best_sz {
                                seen += 1;
                                if (state.rng.next_u64() as usize) % seen == 0 {
                                    pick = Some(si);
                                }
                            }
                        } else {
                            seen += 1;
                            if (state.rng.next_u64() as usize) % seen == 0 {
                                pick = Some(si);
                            }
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

#[allow(clippy::too_many_arguments)]
fn try_construct_general(
    state: &mut ConstructiveState,
    max: Int3D,
    puzzle_bounds: PuzzleBounds,
    slot_count: usize,
    slot_fixed: &[Vec<usize>],
    ov_offsets: &[usize],
    min_empty_ov: usize,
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

    let slot_target_axis = if options.equal_per_dimension {
        let Some(axes) = assign_balanced_slot_axes(state, max, puzzle_bounds, slot_count) else {
            return false;
        };
        Some(axes)
    } else {
        None
    };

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

            if let Some(ref axes) = slot_target_axis {
                if let Some(ax) = axes[si] {
                    if !grow_piece_to_bridge_axis(state, max, puzzle_bounds, si, ax, true) {
                        return false;
                    }
                }
            } else if options.piece_fills_dimension
                && !fills_dimension_offsets(max, puzzle_bounds, &[], &state.piece_voxels[si])
                && !grow_piece_to_bridge_dimension(state, max, puzzle_bounds, si, true)
            {
                return false;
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
            if let Some(ref axes) = slot_target_axis {
                if let Some(ax) = axes[si] {
                    if !grow_piece_to_bridge_axis(state, max, puzzle_bounds, si, ax, false) {
                        return false;
                    }
                }
            } else if options.piece_fills_dimension
                && !fills_dimension_offsets(max, puzzle_bounds, &[], &state.piece_voxels[si])
                && !grow_piece_to_bridge_dimension(state, max, puzzle_bounds, si, false)
            {
                return false;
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
                let mut best_sz = usize::MAX;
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
                        if options.balanced_pieces {
                            let sz = state.piece_voxels[si].len();
                            if sz < best_sz {
                                best_sz = sz;
                                seen = 1;
                                pick = Some(si);
                            } else if sz == best_sz {
                                seen += 1;
                                if (state.rng.next_u64() as usize) % seen == 0 {
                                    pick = Some(si);
                                }
                            }
                        } else {
                            seen += 1;
                            if (state.rng.next_u64() as usize) % seen == 0 {
                                pick = Some(si);
                            }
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
    if unassigned.len() < min_empty_ov {
        return false;
    }
    let target_empty = if max_empty_ov > min_empty_ov {
        min_empty_ov + (state.rng.next_u64() as usize) % (max_empty_ov - min_empty_ov + 1)
    } else {
        min_empty_ov
    };
    if unassigned.len() > target_empty && !assign_pool(&mut unassigned, target_empty, state) {
        if unassigned.len() > max_empty_ov {
            return false;
        }
    }
    if unassigned.len() < min_empty_ov || unassigned.len() > max_empty_ov {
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
    if options.piece_fills_dimension || options.equal_per_dimension {
        for si in 0..slot_count {
            if !fills_dimension_offsets(max, puzzle_bounds, &[], &state.piece_voxels[si]) {
                return false;
            }
        }
    }
    if options.equal_per_dimension {
        let dmasks: Vec<u8> = (0..slot_count)
            .map(|si| bridged_dims_mask(max, puzzle_bounds, &[], &state.piece_voxels[si]))
            .collect();
        if !dim_masks_can_be_equal(&dmasks, puzzle_bounds.active_dims_mask()) {
            return false;
        }
    }
    if options.balanced_pieces
        && !piece_voxels_are_balanced(&state.piece_voxels, options.max_piece_diff)
    {
        return false;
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

#[allow(clippy::too_many_arguments)]
fn try_construct_notchable(
    state: &mut ConstructiveState,
    max: Int3D,
    puzzle_bounds: PuzzleBounds,
    slot_count: usize,
    slot_fixed: &[Vec<usize>],
    ov_offsets: &[usize],
    min_empty_ov: usize,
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
        if options.balanced_pieces {
            cands.sort_by_key(|&(si, _, _)| state.piece_voxels[si].len());
        }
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
    if cur_empty < min_empty_ov || cur_empty > max_empty_ov {
        return false;
    }
    if options.piece_fills_dimension || options.equal_per_dimension {
        for si in 0..slot_count {
            if !fills_dimension_offsets(max, puzzle_bounds, &[], &state.piece_voxels[si]) {
                return false;
            }
        }
    }
    if options.equal_per_dimension {
        let dmasks: Vec<u8> = (0..slot_count)
            .map(|si| bridged_dims_mask(max, puzzle_bounds, &[], &state.piece_voxels[si]))
            .collect();
        if !dim_masks_can_be_equal(&dmasks, puzzle_bounds.active_dims_mask()) {
            return false;
        }
    }
    if options.balanced_pieces
        && !piece_voxels_are_balanced(&state.piece_voxels, options.max_piece_diff)
    {
        return false;
    }
    true
}

/// Check whether piece voxel counts differ by at most `max_diff`.
#[inline]
pub(crate) fn counts_are_balanced(counts: &[usize], max_diff: usize) -> bool {
    if counts.len() <= 1 {
        return true;
    }
    let mut lo = usize::MAX;
    let mut hi = 0usize;
    for &c in counts {
        if c < lo {
            lo = c;
        }
        if c > hi {
            hi = c;
        }
    }
    hi.saturating_sub(lo) <= max_diff
}

#[inline]
fn piece_voxels_are_balanced(piece_voxels: &[Vec<usize>], max_diff: usize) -> bool {
    if piece_voxels.len() <= 1 {
        return true;
    }
    let mut lo = usize::MAX;
    let mut hi = 0usize;
    for pv in piece_voxels {
        let c = pv.len();
        if c < lo {
            lo = c;
        }
        if c > hi {
            hi = c;
        }
    }
    hi.saturating_sub(lo) <= max_diff
}

/// Return the 3-bit mask (`bit0=X, bit1=Y, bit2=Z`) of non-degenerate dimensions of `bounds`
/// bridged by `fixed ∪ kept_ov`.
#[inline]
pub(crate) fn bridged_dims_mask(
    max: Int3D,
    bounds: PuzzleBounds,
    fixed: &[usize],
    kept_ov: &[usize],
) -> u8 {
    let mut min_x = i16::MAX;
    let mut max_x = i16::MIN;
    let mut min_y = i16::MAX;
    let mut max_y = i16::MIN;
    let mut min_z = i16::MAX;
    let mut max_z = i16::MIN;
    let mut any = false;
    for &off in fixed.iter().chain(kept_ov.iter()) {
        let p = xyz_from_offset(max, off);
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
        min_z = min_z.min(p.z);
        max_z = max_z.max(p.z);
        any = true;
    }
    if !any {
        return 0;
    }
    let mut mask = 0u8;
    if bounds.max_x > bounds.min_x && min_x <= bounds.min_x && max_x >= bounds.max_x {
        mask |= 1;
    }
    if bounds.max_y > bounds.min_y && min_y <= bounds.min_y && max_y >= bounds.max_y {
        mask |= 2;
    }
    if bounds.max_z > bounds.min_z && min_z <= bounds.min_z && max_z >= bounds.max_z {
        mask |= 4;
    }
    mask
}

/// Exact O(1) Hall's Marriage Theorem check over `<= 3` active dimensions: returns `true` iff
/// every piece can be assigned to one of its bridged dimensions in `active_dims` so that all
/// active dimensions receive the same count of pieces (within 1 when `masks.len()` is not
/// divisible by `active_dims.count_ones()`).
#[inline]
pub(crate) fn dim_masks_can_be_equal(masks: &[u8], active_dims: u8) -> bool {
    let d = active_dims.count_ones() as usize;
    let k = masks.len();
    if d <= 1 || k <= 1 {
        return true;
    }
    let lo = k / d;
    let hi = k.div_ceil(d);
    let mut only_in = [0usize; 8];
    let mut touching = [0usize; 8];
    for &raw_m in masks {
        let m = raw_m & active_dims;
        if m == 0 {
            return false;
        }
        for sub in 1u8..8 {
            if (sub & active_dims) != sub {
                continue;
            }
            if (m & sub) == m {
                only_in[sub as usize] += 1;
            }
            if (m & sub) != 0 {
                touching[sub as usize] += 1;
            }
        }
    }
    for sub in 1u8..8 {
        if (sub & active_dims) != sub {
            continue;
        }
        let sz = sub.count_ones() as usize;
        if only_in[sub as usize] > sz * hi || touching[sub as usize] < sz * lo {
            return false;
        }
    }
    true
}

/// Bitmask of non-empty dimension subsets `sub ∈ 1..8` whose `only_in` quota `|sub| * hi` is
/// already saturated by ancestor placements (bit `sub` set in returned `u8`).
#[inline]
fn dim_saturated_subsets(only_counts: &[u8; 8], active_dims: u8, dim_hi: usize) -> u8 {
    let mut sat = 0u8;
    for sub in 1u8..8 {
        if (sub & active_dims) == sub
            && only_counts[sub as usize] as usize >= (sub.count_ones() as usize) * dim_hi
        {
            sat |= 1u8 << sub;
        }
    }
    sat
}

/// Returns `true` if `dm` is a subset of any saturated dimension subset in `sat_bits`.
#[inline]
fn dim_mask_hits_saturated(dm: u8, sat_bits: u8) -> bool {
    if dm == 0 {
        return true;
    }
    for sub in 1u8..8 {
        if (sat_bits & (1u8 << sub)) != 0 && (dm & sub) == dm {
            return true;
        }
    }
    false
}

/// Check whether the piece formed by `fixed ∪ kept_ov` bridges at least one full dimension
/// (`X`, `Y`, or `Z`) of `bounds` (ignoring degenerate 1-voxel-thick axes unless all axes are 1).
pub(crate) fn fills_dimension_offsets(
    max: Int3D,
    bounds: PuzzleBounds,
    fixed: &[usize],
    kept_ov: &[usize],
) -> bool {
    if fixed.is_empty() && kept_ov.is_empty() {
        return false;
    }
    let active = bounds.active_dims_mask();
    if active == 0 {
        return true;
    }
    (bridged_dims_mask(max, bounds, fixed, kept_ov) & active) != 0
}

/// Assign a balanced target dimension axis (`Some(0|1|2)`) to each slot in constructive mode so
/// pieces naturally distribute equally across all active dimensions from the start.
fn assign_balanced_slot_axes(
    state: &mut ConstructiveState,
    max: Int3D,
    bounds: PuzzleBounds,
    slot_count: usize,
) -> Option<Vec<Option<u8>>> {
    let active = bounds.active_dims_mask();
    let mut axes = Vec::with_capacity(3);
    for ax in 0..3u8 {
        if (active & (1u8 << ax)) != 0 {
            axes.push(ax);
        }
    }
    if axes.is_empty() {
        return Some(vec![None; slot_count]);
    }
    let slot_masks: Vec<u8> = (0..slot_count)
        .map(|si| bridged_dims_mask(max, bounds, &state.slot_voxels[si], &[]))
        .collect();
    if !dim_masks_can_be_equal(&slot_masks, active) {
        return None;
    }
    let d = axes.len();
    let lo = slot_count / d;
    let rem = slot_count % d;
    state.rng.shuffle(&mut axes);
    let mut quotas = [0usize; 3];
    for (i, &ax) in axes.iter().enumerate() {
        quotas[ax as usize] = lo + usize::from(i < rem);
    }

    // Assign constrained slots (fewer bridgeable axes) first with randomized tie-breaking.
    let mut order: Vec<usize> = (0..slot_count).collect();
    state.rng.shuffle(&mut order);
    order.sort_by_key(|&si| (slot_masks[si] & active).count_ones());

    let mut assigned = vec![None; slot_count];
    fn backtrack(
        pos: usize,
        order: &[usize],
        slot_masks: &[u8],
        quotas: &mut [usize; 3],
        axes_order: &[u8],
        assigned: &mut [Option<u8>],
    ) -> bool {
        if pos == order.len() {
            return true;
        }
        let si = order[pos];
        let m = slot_masks[si];
        for &ax in axes_order {
            if (m & (1u8 << ax)) != 0 && quotas[ax as usize] > 0 {
                quotas[ax as usize] -= 1;
                assigned[si] = Some(ax);
                if backtrack(pos + 1, order, slot_masks, quotas, axes_order, assigned) {
                    return true;
                }
                assigned[si] = None;
                quotas[ax as usize] += 1;
            }
        }
        false
    }

    if backtrack(0, &order, &slot_masks, &mut quotas, &axes, &mut assigned) {
        Some(assigned)
    } else {
        None
    }
}

/// Constructively grow `state.piece_voxels[si]` so that it bridges `axis` (`0=X, 1=Y, 2=Z`) of `bounds`.
fn grow_piece_to_bridge_axis(
    state: &mut ConstructiveState,
    max: Int3D,
    bounds: PuzzleBounds,
    si: usize,
    axis: u8,
    require_connected: bool,
) -> bool {
    let (lo, hi) = match axis {
        0 => (bounds.min_x, bounds.max_x),
        1 => (bounds.min_y, bounds.max_y),
        _ => (bounds.min_z, bounds.max_z),
    };
    if hi <= lo {
        return true;
    }
    let id = (si + 1) as u8;
    let bit = 1u32 << si;
    let mut dir_order = [0usize, 1, 2, 3, 4, 5];
    let coord_of = |p: Int3D, ax: u8| -> i16 {
        match ax {
            0 => p.x,
            1 => p.y,
            _ => p.z,
        }
    };

    for &(is_hi, target_c) in &[(false, lo), (true, hi)] {
        let already = state.piece_voxels[si].iter().any(|&off| {
            let c = coord_of(xyz_from_offset(max, off), axis);
            if is_hi { c >= target_c } else { c <= target_c }
        });
        if already {
            continue;
        }
        if !require_connected {
            let mut pick = None;
            let mut seen = 0usize;
            for &off in &state.slot_voxels[si] {
                if state.occ[off] == 0 {
                    let c = coord_of(xyz_from_offset(max, off), axis);
                    if (is_hi && c >= target_c) || (!is_hi && c <= target_c) {
                        seen += 1;
                        if (state.rng.next_u64() as usize) % seen == 0 {
                            pick = Some(off);
                        }
                    }
                }
            }
            let Some(off) = pick else {
                return false;
            };
            state.occ[off] = id;
            state.piece_voxels[si].push(off);
            continue;
        }

        state.parent.fill(u32::MAX);
        state.bfs_queue.clear();
        let mut seeds = state.piece_voxels[si].clone();
        state.rng.shuffle(&mut seeds);
        for &v in &seeds {
            state.parent[v] = v as u32;
            state.bfs_queue.push(v);
        }
        let mut found = None;
        let mut head = 0usize;
        while head < state.bfs_queue.len() && found.is_none() {
            let u = state.bfs_queue[head];
            head += 1;
            let p = xyz_from_offset(max, u);
            state.rng.shuffle(&mut dir_order);
            for &di in &dir_order {
                let (dx, dy, dz) = DIRS_6[di];
                let (nx, ny, nz) = (p.x + dx, p.y + dy, p.z + dz);
                if nx < 0 || nx >= max.x || ny < 0 || ny >= max.y || nz < 0 || nz >= max.z {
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
                let c = coord_of(Int3D::new(nx, ny, nz), axis);
                if (is_hi && c >= target_c) || (!is_hi && c <= target_c) {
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
            let pv = state.parent[v] as usize;
            if pv == v {
                break;
            }
            v = pv;
        }
    }
    true
}

/// Constructively grow `state.piece_voxels[si]` so that it bridges at least one full dimension
/// of `bounds` (using shortest randomized BFS paths when `require_connected` is true).
fn grow_piece_to_bridge_dimension(
    state: &mut ConstructiveState,
    max: Int3D,
    bounds: PuzzleBounds,
    si: usize,
    require_connected: bool,
) -> bool {
    let id = (si + 1) as u8;
    let bit = 1u32 << si;
    let mut axes: Vec<(u8, i16, i16)> = Vec::with_capacity(3);
    if bounds.max_x > bounds.min_x {
        axes.push((0, bounds.min_x, bounds.max_x));
    }
    if bounds.max_y > bounds.min_y {
        axes.push((1, bounds.min_y, bounds.max_y));
    }
    if bounds.max_z > bounds.min_z {
        axes.push((2, bounds.min_z, bounds.max_z));
    }
    if axes.is_empty() {
        return true;
    }
    state.rng.shuffle(&mut axes);
    let mut dir_order = [0usize, 1, 2, 3, 4, 5];

    let coord_of = |p: Int3D, axis: u8| -> i16 {
        match axis {
            0 => p.x,
            1 => p.y,
            _ => p.z,
        }
    };

    for (axis, lo, hi) in axes {
        let mut has_lo_cand = false;
        let mut has_hi_cand = false;
        for &off in &state.slot_voxels[si] {
            if state.occ[off] != 0 && state.occ[off] != id {
                continue;
            }
            let c = coord_of(xyz_from_offset(max, off), axis);
            if c <= lo {
                has_lo_cand = true;
            }
            if c >= hi {
                has_hi_cand = true;
            }
            if has_lo_cand && has_hi_cand {
                break;
            }
        }
        if !has_lo_cand || !has_hi_cand {
            continue;
        }

        let mut ok_axis = true;
        for &(is_hi, target_c) in &[(false, lo), (true, hi)] {
            let already = state.piece_voxels[si].iter().any(|&off| {
                let c = coord_of(xyz_from_offset(max, off), axis);
                if is_hi { c >= target_c } else { c <= target_c }
            });
            if already {
                continue;
            }
            if !require_connected {
                let mut pick = None;
                let mut seen = 0usize;
                for &off in &state.slot_voxels[si] {
                    if state.occ[off] == 0 {
                        let c = coord_of(xyz_from_offset(max, off), axis);
                        if (is_hi && c >= target_c) || (!is_hi && c <= target_c) {
                            seen += 1;
                            if (state.rng.next_u64() as usize) % seen == 0 {
                                pick = Some(off);
                            }
                        }
                    }
                }
                if let Some(off) = pick {
                    state.occ[off] = id;
                    state.piece_voxels[si].push(off);
                } else {
                    ok_axis = false;
                    break;
                }
                continue;
            }

            state.parent.fill(u32::MAX);
            state.bfs_queue.clear();
            let mut seeds = state.piece_voxels[si].clone();
            state.rng.shuffle(&mut seeds);
            for &v in &seeds {
                state.parent[v] = v as u32;
                state.bfs_queue.push(v);
            }
            let mut found = None;
            let mut head = 0usize;
            while head < state.bfs_queue.len() && found.is_none() {
                let u = state.bfs_queue[head];
                head += 1;
                let p = xyz_from_offset(max, u);
                state.rng.shuffle(&mut dir_order);
                for &di in &dir_order {
                    let (dx, dy, dz) = DIRS_6[di];
                    let (nx, ny, nz) = (p.x + dx, p.y + dy, p.z + dz);
                    if nx < 0 || nx >= max.x || ny < 0 || ny >= max.y || nz < 0 || nz >= max.z {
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
                    let c = coord_of(Int3D::new(nx, ny, nz), axis);
                    if (is_hi && c >= target_c) || (!is_hi && c <= target_c) {
                        found = Some(nv);
                        break;
                    }
                    state.bfs_queue.push(nv);
                }
            }
            let Some(mut v) = found else {
                ok_axis = false;
                break;
            };
            loop {
                if state.occ[v] == 0 {
                    state.occ[v] = id;
                    state.piece_voxels[si].push(v);
                }
                let pv = state.parent[v] as usize;
                if pv == v {
                    break;
                }
                v = pv;
            }
        }
        if ok_axis {
            return true;
        }
    }
    fills_dimension_offsets(max, bounds, &[], &state.piece_voxels[si])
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
#[allow(clippy::too_many_arguments)]
fn try_mutate_constructive(
    state: &mut ConstructiveState,
    max: Int3D,
    puzzle_bounds: PuzzleBounds,
    slot_count: usize,
    slot_fixed: &[Vec<usize>],
    ov_offsets: &[usize],
    min_empty_ov: usize,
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
    if empty < min_empty_ov {
        return (false, parent_lvl);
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
        if (options.piece_fills_dimension || options.equal_per_dimension)
            && !fills_dimension_offsets(max, puzzle_bounds, &[], &state.piece_voxels[si])
        {
            return (false, parent_lvl);
        }
    }
    if options.equal_per_dimension {
        let dmasks: Vec<u8> = (0..slot_count)
            .map(|si| bridged_dims_mask(max, puzzle_bounds, &[], &state.piece_voxels[si]))
            .collect();
        if !dim_masks_can_be_equal(&dmasks, puzzle_bounds.active_dims_mask()) {
            return (false, parent_lvl);
        }
    }
    if options.balanced_pieces
        && !piece_voxels_are_balanced(&state.piece_voxels, options.max_piece_diff)
    {
        return (false, parent_lvl);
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

        // Notchable OFF with Exhaustive -> warns, and for <= 64 total overlap voxels allows
        // continuing in Exhaustive via the zero-RAM voxel-by-voxel compute engine.
        let opts_exh = GeneratorOptions {
            notchable_only: false,
            search_mode: GeneratorSearchMode::Exhaustive,
            ..Default::default()
        };
        let warn = check_generator_workload(&puzzle, &opts_exh).expect("expected workload warning");
        assert!(warn.title.contains("20 voxels"));
        assert!(!warn.force_sampled_if_exhaustive);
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

    #[test]
    fn generator_balanced_pieces_enforced_across_modes() {
        // Two crossing 2x2x6 rods (16 overlap voxels, 16 fixed voxels each -> 32..=48 total).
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

        let assert_balanced = |sols: &[PuzzleSolution], max_diff: usize, label: &str| {
            assert!(!sols.is_empty(), "{label} should produce at least one solution");
            for sol in sols {
                let mut counts = [0usize; 2];
                for &v in &sol.grid.data {
                    if v == 1 {
                        counts[0] += 1;
                    } else if v == 2 {
                        counts[1] += 1;
                    }
                }
                let diff = counts[0].abs_diff(counts[1]);
                assert!(
                    diff <= max_diff,
                    "{label}: pieces {:?} differ by {diff} > {max_diff}",
                    counts
                );
            }
        };

        // 1. Exhaustive solid (FirstMove path) with exact balance (diff == 0).
        let opts_fm = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            notchable_only: true,
            balanced_pieces: true,
            max_piece_diff: 0,
            allow_empty: false,
            max_saved: 50,
            ..Default::default()
        };
        let mut g_fm = IncrementalGenerator::new(&puzzle, opts_fm.clone()).expect("init fm");
        assert!(g_fm.uses_first_move_tasks());
        while g_fm.step_budget(2_000) == StepStatus::Running {}
        assert_balanced(&g_fm.solutions, 0, "Exhaustive FirstMove diff=0");

        // 2. Exhaustive holey (exact-cover u64 path) with max_piece_diff == 1.
        let opts_ec = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            notchable_only: true,
            balanced_pieces: true,
            max_piece_diff: 1,
            allow_empty: true,
            max_empty_voxels: 4,
            max_saved: 50,
            ..Default::default()
        };
        let mut g_ec = IncrementalGenerator::new(&puzzle, opts_ec).expect("init ec");
        assert!(!g_ec.uses_first_move_tasks());
        while g_ec.step_budget(2_000) == StepStatus::Running {}
        assert_balanced(&g_ec.solutions, 1, "Exhaustive u64 diff=1");

        // 3. Pattern HillClimb with max_piece_diff == 2.
        let opts_hc = GeneratorOptions {
            search_mode: GeneratorSearchMode::HillClimb,
            notchable_only: false,
            balanced_pieces: true,
            max_piece_diff: 2,
            allow_empty: true,
            max_empty_voxels: 4,
            max_saved: 30,
            max_sample_attempts: 400,
            seed: 7,
            ..Default::default()
        };
        let mut g_hc = IncrementalGenerator::new(&puzzle, opts_hc).expect("init hc");
        assert!(g_hc.is_pattern_hill_climb());
        while g_hc.step_budget(200) == StepStatus::Running {}
        assert_balanced(&g_hc.solutions, 2, "Pattern HillClimb diff=2");

        // 4. Constructive Sampled with max_piece_diff == 2.
        let opts_samp = GeneratorOptions {
            search_mode: GeneratorSearchMode::Sampled,
            notchable_only: false,
            balanced_pieces: true,
            max_piece_diff: 2,
            allow_empty: true,
            max_empty_voxels: 4,
            max_saved: 30,
            max_sample_attempts: 400,
            seed: 19,
            ..Default::default()
        };
        let mut g_samp = IncrementalGenerator::new(&puzzle, opts_samp).expect("init sampled");
        assert!(g_samp.is_constructive());
        while g_samp.step_budget(200) == StepStatus::Running {}
        assert_balanced(&g_samp.solutions, 2, "Constructive Sampled diff=2");

        // Fingerprint must reflect balanced_pieces and max_piece_diff.
        let mut opts_diff = opts_fm.clone();
        opts_diff.max_piece_diff = 3;
        assert_ne!(
            checkpoint_fingerprint(&puzzle, &opts_fm),
            checkpoint_fingerprint(&puzzle, &opts_diff)
        );
    }

    #[test]
    fn generator_piece_fills_dimension_enforced_across_modes() {
        // Direct unit check on flat 4x4x1 grid: 1-voxel-thick Z axis must NOT count as bridged.
        let flat_max = Int3D::new(4, 4, 1);
        let flat_bounds = PuzzleBounds {
            min_x: 0,
            max_x: 3,
            min_y: 0,
            max_y: 3,
            min_z: 0,
            max_z: 0,
        };
        let small_piece = vec![
            offset_for_max(flat_max, Int3D::new(1, 1, 0)),
            offset_for_max(flat_max, Int3D::new(2, 1, 0)),
        ];
        assert!(!fills_dimension_offsets(flat_max, flat_bounds, &small_piece, &[]));
        let full_x_piece = vec![
            offset_for_max(flat_max, Int3D::new(0, 1, 0)),
            offset_for_max(flat_max, Int3D::new(1, 1, 0)),
            offset_for_max(flat_max, Int3D::new(2, 1, 0)),
            offset_for_max(flat_max, Int3D::new(3, 1, 0)),
        ];
        assert!(fills_dimension_offsets(flat_max, flat_bounds, &full_x_piece, &[]));

        // 3x2x2 block with 2 identical full-box placement volumes (12 overlap voxels, 0 fixed).
        // Without `piece_fills_dimension`, 1-voxel corner pieces are valid; with it, every piece
        // must bridge X (0..=2), Y (0..=1), or Z (0..=1).
        let max = Int3D::new(3, 2, 2);
        let mut p1 = VoxelGrid::new(max);
        let mut p2 = VoxelGrid::new(max);
        let mut res = VoxelGrid::new(max);
        for z in 0..2 {
            for y in 0..2 {
                for x in 0..3 {
                    p1.set(x, y, z, 1);
                    p2.set(x, y, z, 2);
                    res.set(x, y, z, 1);
                }
            }
        }
        let mut puzzle = Puzzle::new();
        puzzle.result = res;
        puzzle.placement_volumes = vec![p1, p2];
        puzzle.clear_must_contain();

        let bounds = PuzzleBounds {
            min_x: 0,
            max_x: 2,
            min_y: 0,
            max_y: 1,
            min_z: 0,
            max_z: 1,
        };
        let assert_fills_dim = |sols: &[PuzzleSolution], label: &str| {
            assert!(!sols.is_empty(), "{label} should produce at least one solution");
            for sol in sols {
                for pid in 1..=2u8 {
                    let vs: Vec<usize> = sol
                        .grid
                        .data
                        .iter()
                        .enumerate()
                        .filter_map(|(i, &v)| (v == pid).then_some(i))
                        .collect();
                    assert!(
                        fills_dimension_offsets(max, bounds, &vs, &[]),
                        "{label}: piece {pid} does not bridge any full dimension"
                    );
                }
            }
        };

        // 1. Exhaustive
        let opts_ex = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            notchable_only: false,
            piece_fills_dimension: true,
            allow_empty: false,
            max_saved: 50,
            ..Default::default()
        };
        let mut g_ex = IncrementalGenerator::new(&puzzle, opts_ex.clone()).expect("init ex");
        while g_ex.step_budget(2_000) == StepStatus::Running {}
        assert_fills_dim(&g_ex.solutions, "Exhaustive piece_fills_dimension");

        // 2. Constructive Sampled + Balanced
        let opts_samp = GeneratorOptions {
            search_mode: GeneratorSearchMode::Sampled,
            notchable_only: false,
            piece_fills_dimension: true,
            balanced_pieces: true,
            max_piece_diff: 2,
            allow_empty: false,
            max_saved: 30,
            max_sample_attempts: 400,
            seed: 99,
            ..Default::default()
        };
        let mut g_samp = IncrementalGenerator::new(&puzzle, opts_samp).expect("init sampled");
        while g_samp.step_budget(200) == StepStatus::Running {}
        assert_fills_dim(&g_samp.solutions, "Sampled piece_fills_dimension");

        // 3. Pattern HillClimb
        let opts_hc = GeneratorOptions {
            search_mode: GeneratorSearchMode::HillClimb,
            notchable_only: false,
            piece_fills_dimension: true,
            allow_empty: true,
            max_empty_voxels: 2,
            max_saved: 30,
            max_sample_attempts: 400,
            seed: 123,
            ..Default::default()
        };
        let mut g_hc = IncrementalGenerator::new(&puzzle, opts_hc).expect("init hc");
        while g_hc.step_budget(200) == StepStatus::Running {}
        assert_fills_dim(&g_hc.solutions, "HillClimb piece_fills_dimension");

        // Fingerprint must reflect piece_fills_dimension.
        let mut opts_off = opts_ex.clone();
        opts_off.piece_fills_dimension = false;
        assert_ne!(
            checkpoint_fingerprint(&puzzle, &opts_ex),
            checkpoint_fingerprint(&puzzle, &opts_off)
        );
    }

    #[test]
    fn orient_piece_for_3d_print_places_flat_with_zero_overhangs_and_preserves_color() {
        // An upside-down U-bridge in XY (height 2 along Y, thickness 1 along Z) has 2 overhangs
        // if stood upright, but 0 overhangs and height 1 when laid flat on y = max.y - 1!
        let mut g = VoxelGrid::new(Int3D::new(4, 3, 2));
        for x in 0..4 {
            g.set(x, 0, 0, 3);
        }
        g.set(0, 1, 0, 3);
        g.set(3, 1, 0, 3);

        let oriented = orient_piece_for_3d_print(&g);
        assert_eq!(oriented.max.y, 1, "should lie flat with height 1 along Y");
        assert!(oriented.max.x >= oriented.max.z, "longest horizontal axis along X");
        assert_eq!(oriented.count_nonzero(), 6);
        for &v in &oriented.data {
            assert!(v == 0 || v == 3, "should preserve voxel color");
        }

        // Verify via extract_pieces_from_solution_oriented(_, true) on a 3D stepped L-piece.
        let mut sol_grid = VoxelGrid::new(Int3D::new(4, 3, 3));
        // Piece 1: a flat base with an overhang unless flipped upside-down onto its flat top.
        for x in 0..4 {
            for z in 0..2 {
                sol_grid.set(x, 0, z, 1);
            }
        }
        sol_grid.set(0, 1, 0, 1);
        sol_grid.set(3, 1, 0, 1);
        let sol = PuzzleSolution::new(sol_grid, Vec::new(), Vec::new());
        let pieces = extract_pieces_from_solution_oriented(&sol, true);
        assert_eq!(pieces.len(), 1);
        let p = &pieces[0];
        // Every voxel not on y == p.max.y - 1 must be supported by (x, y + 1, z).
        for z in 0..p.max.z {
            for y in 0..p.max.y.saturating_sub(1) {
                for x in 0..p.max.x {
                    if p.get(x, y, z) != 0 {
                        assert_ne!(
                            p.get(x, y + 1, z),
                            0,
                            "voxel ({x},{y},{z}) has overhang in 3D print orientation"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn generator_equal_per_dimension_enforced_and_pruned_early() {
        // Direct Hall's Marriage Theorem checks over 3 active dimensions (mask = 0b111).
        assert!(dim_masks_can_be_equal(&[1, 2, 4], 7)); // 1 X, 1 Y, 1 Z
        assert!(dim_masks_can_be_equal(&[1, 1, 2, 2, 4, 4], 7)); // 2 X, 2 Y, 2 Z
        assert!(!dim_masks_can_be_equal(&[1, 1, 1, 2, 4, 4], 7)); // 3 X-only > 2
        assert!(dim_masks_can_be_equal(&[1, 3, 2, 4, 4, 5], 7)); // flexible multi-axis pieces can balance 2-2-2
        assert!(!dim_masks_can_be_equal(&[3, 3, 3, 3, 3, 4], 7)); // only 1 piece touches Z < 2

        // 3x2x2 block with 3 full-box placement volumes (12 overlap voxels, 3 bridgeable dims -> 1 per dim).
        let max = Int3D::new(3, 2, 2);
        let mut p1 = VoxelGrid::new(max);
        let mut p2 = VoxelGrid::new(max);
        let mut p3 = VoxelGrid::new(max);
        let mut res = VoxelGrid::new(max);
        for z in 0..2 {
            for y in 0..2 {
                for x in 0..3 {
                    p1.set(x, y, z, 1);
                    p2.set(x, y, z, 2);
                    p3.set(x, y, z, 3);
                    res.set(x, y, z, 1);
                }
            }
        }
        let mut puzzle = Puzzle::new();
        puzzle.result = res;
        puzzle.placement_volumes = vec![p1, p2, p3];
        puzzle.clear_must_contain();

        let bounds = PuzzleBounds {
            min_x: 0,
            max_x: 2,
            min_y: 0,
            max_y: 1,
            min_z: 0,
            max_z: 1,
        };
        let assert_eq_dim = |sols: &[PuzzleSolution], label: &str| {
            assert!(!sols.is_empty(), "{label} should produce at least one solution");
            for sol in sols {
                let dmasks: Vec<u8> = (1..=3u8)
                    .map(|pid| {
                        let vs: Vec<usize> = sol
                            .grid
                            .data
                            .iter()
                            .enumerate()
                            .filter_map(|(i, &v)| (v == pid).then_some(i))
                            .collect();
                        bridged_dims_mask(max, bounds, &vs, &[])
                    })
                    .collect();
                assert!(
                    dim_masks_can_be_equal(&dmasks, 7),
                    "{label}: piece dim masks {:?} cannot be equal across X/Y/Z",
                    dmasks
                );
            }
        };

        // 1. Exhaustive holey (exact-cover u64 with early Hall pruning)
        let opts_ec = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            notchable_only: false,
            piece_fills_dimension: true,
            equal_per_dimension: true,
            allow_empty: true,
            max_empty_voxels: 1,
            max_saved: 30,
            ..Default::default()
        };
        let mut g_ec = IncrementalGenerator::new(&puzzle, opts_ec.clone()).expect("init ec");
        while g_ec.step_budget(2_000) == StepStatus::Running {}
        assert_eq_dim(&g_ec.solutions, "Exhaustive u64 equal_per_dimension");

        // 2. Exhaustive solid (FirstMove path)
        let opts_fm = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            notchable_only: false,
            piece_fills_dimension: true,
            equal_per_dimension: true,
            allow_empty: false,
            max_saved: 30,
            ..Default::default()
        };
        let mut g_fm = IncrementalGenerator::new(&puzzle, opts_fm).expect("init fm");
        while g_fm.step_budget(2_000) == StepStatus::Running {}
        assert_eq_dim(&g_fm.solutions, "Exhaustive FirstMove equal_per_dimension");

        // 3. Pattern HillClimb
        let opts_hc = GeneratorOptions {
            search_mode: GeneratorSearchMode::HillClimb,
            notchable_only: false,
            piece_fills_dimension: true,
            equal_per_dimension: true,
            allow_empty: true,
            max_empty_voxels: 2,
            max_saved: 20,
            max_sample_attempts: 400,
            seed: 55,
            ..Default::default()
        };
        let mut g_hc = IncrementalGenerator::new(&puzzle, opts_hc).expect("init hc");
        while g_hc.step_budget(200) == StepStatus::Running {}
        assert_eq_dim(&g_hc.solutions, "Pattern HillClimb equal_per_dimension");

        // 4. Constructive Sampled (balanced axis pre-assignment + balanced piece size)
        let opts_samp = GeneratorOptions {
            search_mode: GeneratorSearchMode::Sampled,
            notchable_only: false,
            piece_fills_dimension: true,
            equal_per_dimension: true,
            balanced_pieces: true,
            max_piece_diff: 2,
            allow_empty: false,
            max_saved: 20,
            max_sample_attempts: 400,
            seed: 77,
            ..Default::default()
        };
        let mut g_samp = IncrementalGenerator::new(&puzzle, opts_samp).expect("init sampled");
        while g_samp.step_budget(200) == StepStatus::Running {}
        assert_eq_dim(&g_samp.solutions, "Constructive Sampled equal_per_dimension");

        // Fingerprint must reflect equal_per_dimension.
        let mut opts_off = opts_ec.clone();
        opts_off.equal_per_dimension = false;
        assert_ne!(
            checkpoint_fingerprint(&puzzle, &opts_ec),
            checkpoint_fingerprint(&puzzle, &opts_off)
        );
    }

    #[test]
    fn generator_min_empty_voxels_prunes_and_enforces_exact_hole_band() {
        // Two crossing 2x2x6 rods (16 overlap voxels, 0 required overlap voxels).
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

        // Exhaustive notchable with min_empty = 3, max_empty = 4 -> every result must have 3 or 4 holes.
        let opts_band = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            notchable_only: true,
            allow_empty: true,
            min_empty_voxels: 3,
            max_empty_voxels: 4,
            max_saved: 50,
            ..Default::default()
        };
        let mut g_band = IncrementalGenerator::new(&puzzle, opts_band.clone()).expect("init band");
        while g_band.step_budget(2_000) == StepStatus::Running {}
        assert!(!g_band.solutions.is_empty());
        assert_eq!(g_band.stats.hole_counts[0], 0);
        assert_eq!(g_band.stats.hole_counts[1], 0);
        assert_eq!(g_band.stats.hole_counts[2], 0);
        assert!(g_band.stats.hole_counts[3] + g_band.stats.hole_counts[4] > 0);
        let union_voxels = puzzle.result.count_nonzero();
        for sol in &g_band.solutions {
            let holes = union_voxels.saturating_sub(sol.grid.count_nonzero());
            assert!((3..=4).contains(&holes), "expected 3..=4 holes, got {holes}");
        }

        // Compare against full 0..=4 run: exact band count must equal hole_counts[3] + hole_counts[4].
        let mut opts_full = opts_band.clone();
        opts_full.min_empty_voxels = 0;
        let mut g_full = IncrementalGenerator::new(&puzzle, opts_full.clone()).expect("init full");
        while g_full.step_budget(2_000) == StepStatus::Running {}
        assert_eq!(
            g_band.stats.unique_disassemblable,
            g_full.stats.hole_counts[3] + g_full.stats.hole_counts[4]
        );
        assert!(
            g_band.stats.checked < g_full.stats.checked,
            "min_empty_voxels should prune low-hole leaves early ({} vs {})",
            g_band.stats.checked,
            g_full.stats.checked
        );
        assert_ne!(
            checkpoint_fingerprint(&puzzle, &opts_band),
            checkpoint_fingerprint(&puzzle, &opts_full)
        );
    }

    #[test]
    fn initial_exact_cover_work_items_weighted_and_shuffled_preserve_exact_count() {
        let mut puzzle = Puzzle::new();
        puzzle.result = VoxelGrid::new(Int3D::new(6, 4, 4));
        let mut p1 = VoxelGrid::new(Int3D::new(6, 4, 4));
        let mut p2 = VoxelGrid::new(Int3D::new(6, 4, 4));
        for x in 0..6 {
            for y in 1..3 {
                for z in 1..3 {
                    p1.set(x, y, z, 1);
                }
            }
        }
        for x in 2..4 {
            for y in 0..4 {
                for z in 1..3 {
                    p2.set(x, y, z, 1);
                }
            }
        }
        for x in 0..6 {
            for y in 0..4 {
                for z in 0..4 {
                    if p1.get(x, y, z) != 0 || p2.get(x, y, z) != 0 {
                        puzzle.result.set(x, y, z, 1);
                    }
                }
            }
        }
        puzzle.placement_volumes = vec![p1, p2];
        puzzle.clear_must_contain();

        let opts_det = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            notchable_only: true,
            allow_empty: true,
            min_empty_voxels: 0,
            max_empty_voxels: 4,
            max_saved: 100,
            randomized: false,
            seed: 42,
            ..Default::default()
        };
        let gen_det = IncrementalGenerator::new(&puzzle, opts_det.clone()).expect("init det");
        let items_det = gen_det.initial_exact_cover_work_items();
        assert!(!items_det.is_empty());
        assert_eq!(
            items_det.iter().map(|it| it.weight).sum::<u64>(),
            CHECKPOINT_TOTAL_WEIGHT
        );
        assert!(items_det.iter().all(|it| it.weight >= 1));

        let mut opts_rand = opts_det.clone();
        opts_rand.randomized = true;
        let gen_rand = IncrementalGenerator::new(&puzzle, opts_rand).expect("init rand");
        let items_rand = gen_rand.initial_exact_cover_work_items();
        assert_eq!(
            items_rand.iter().map(|it| it.weight).sum::<u64>(),
            CHECKPOINT_TOTAL_WEIGHT
        );
        assert!(items_rand.iter().all(|it| it.weight >= 1));
        assert_ne!(
            items_det
                .iter()
                .map(|it| (&it.prefix, it.slot_idx, it.start_idx, it.end_idx))
                .collect::<Vec<_>>(),
            items_rand
                .iter()
                .map(|it| (&it.prefix, it.slot_idx, it.start_idx, it.end_idx))
                .collect::<Vec<_>>(),
            "randomized exhaustive work items should be shuffled"
        );

        // Execute every work item in both orders and confirm exact total disassemblable count matches.
        let run_items = |base: &IncrementalGenerator, items: &[ExactCoverWorkItem]| -> u64 {
            let mut w = base.clone_fresh_worker();
            let mut total = 0u64;
            for it in items {
                if w.reset_to_exact_cover_item(it) {
                    while w.step_budget(2_000) == StepStatus::Running {}
                    total += w.stats.valid_disassemblable;
                }
            }
            total
        };
        let count_det = run_items(&gen_det, &items_det);
        let count_rand = run_items(&gen_rand, &items_rand);
        assert!(count_det > 0);
        assert_eq!(count_det, count_rand);
    }

    #[test]
    fn voxel_exhaustive_2piece_4x4x4_and_sharding_works() {
        // 1) 2-piece 4x4x4 cube (64 non-notchable overlap voxels): must initialize in zero-RAM
        // VoxelExhaustive mode, shard cleanly, and find valid no-overhang balanced puzzles.
        let max4 = Int3D::new(4, 4, 4);
        let mut p1 = VoxelGrid::new(max4);
        let mut p2 = VoxelGrid::new(max4);
        let mut res4 = VoxelGrid::new(max4);
        for z in 0..4 {
            for y in 0..4 {
                for x in 0..4 {
                    p1.set(x, y, z, 1);
                    p2.set(x, y, z, 2);
                    res4.set(x, y, z, 1);
                }
            }
        }
        let mut cube = Puzzle::new();
        cube.result = res4;
        cube.placement_volumes = vec![p1, p2];

        let opts4 = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            notchable_only: false,
            no_overhang_only: true,
            balanced_pieces: true,
            max_piece_diff: 4,
            allow_empty: false,
            randomized: true,
            seed: 7,
            max_saved: 10,
            ..Default::default()
        };
        let gen4 = IncrementalGenerator::new(&cube, opts4).expect("2-piece 4x4x4 exhaustive init");
        assert!(gen4.voxel_exhaustive.is_some());
        assert!(
            gen4.voxel_exhaustive
                .as_ref()
                .unwrap()
                .tables
                .force_move_px_max_k
                == 1,
            "symmetric 2-piece 4x4x4 cube should enable exact first-move +X forcing"
        );
        let items4 = gen4.initial_exact_cover_work_items();
        assert!(items4.len() >= 64);
        assert_eq!(
            items4.iter().map(|it| it.weight).sum::<u64>(),
            CHECKPOINT_TOTAL_WEIGHT
        );
        let mut w4 = gen4.clone_fresh_worker();
        assert!(w4.reset_to_exact_cover_item(&items4[0]));
        let _ = w4.step_budget(2_000);
        // Verify dynamic split & export work cleanly.
        let rem4 = w4.export_remaining_exact_cover_work(1_000);
        assert!(!rem4.is_empty());

        // 2) Full exhaustive parity on a 2-piece 3x3x2 block (18 overlap voxels > 16):
        // non-cubic (not 6-dir symmetric) -> force_p0_move_px must stay false!
        // sequential vs sharded randomized must produce the exact same unique count.
        let max3 = Int3D::new(3, 3, 2);
        let mut a1 = VoxelGrid::new(max3);
        let mut a2 = VoxelGrid::new(max3);
        let mut res3 = VoxelGrid::new(max3);
        for z in 0..2 {
            for y in 0..3 {
                for x in 0..3 {
                    a1.set(x, y, z, 1);
                    a2.set(x, y, z, 2);
                    res3.set(x, y, z, 1);
                }
            }
        }
        let mut blk = Puzzle::new();
        blk.result = res3;
        blk.placement_volumes = vec![a1, a2];

        let opts3 = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            notchable_only: false,
            no_overhang_only: true,
            balanced_pieces: true,
            max_piece_diff: 0,
            allow_empty: false,
            randomized: true,
            seed: 99,
            max_saved: 50,
            ..Default::default()
        };
        let mut seq = IncrementalGenerator::new(&blk, opts3.clone()).expect("init 3x3x2 seq");
        assert!(seq.voxel_exhaustive.is_some());
        assert!(
            seq.voxel_exhaustive
                .as_ref()
                .unwrap()
                .tables
                .force_move_px_max_k
                == 0,
            "non-cubic 3x3x2 must NOT force +X first move"
        );
        while seq.step_budget(4_000) == StepStatus::Running {}
        assert!(seq.stats.unique_disassemblable > 0);
        assert!(!seq.solutions.is_empty());

        let base = IncrementalGenerator::new(&blk, opts3).expect("init 3x3x2 sharded");
        let shards = base.initial_exact_cover_work_items();
        assert_eq!(
            shards.iter().map(|it| it.weight).sum::<u64>(),
            CHECKPOINT_TOTAL_WEIGHT
        );
        let mut w = base.clone_fresh_worker();
        let mut sharded_unique = 0u64;
        for it in &shards {
            if w.reset_to_exact_cover_item(it) {
                while w.step_budget(4_000) == StepStatus::Running {}
                sharded_unique += w.stats.unique_disassemblable;
            }
        }
        assert_eq!(seq.stats.unique_disassemblable, sharded_unique);

        // 3) Exact parity on a 2-piece 3x3x3 cube (27 voxels): force_p0_move_px=true must match
        // brute-force 6-dir lock pruning (force_p0_move_px=false) on exact unique count while
        // visiting dramatically fewer nodes!
        let max_c3 = Int3D::new(3, 3, 3);
        let mut c1 = VoxelGrid::new(max_c3);
        let mut c2 = VoxelGrid::new(max_c3);
        let mut res_c3 = VoxelGrid::new(max_c3);
        for z in 0..3 {
            for y in 0..3 {
                for x in 0..3 {
                    c1.set(x, y, z, 1);
                    c2.set(x, y, z, 2);
                    res_c3.set(x, y, z, 1);
                }
            }
        }
        let mut cube3 = Puzzle::new();
        cube3.result = res_c3;
        cube3.placement_volumes = vec![c1, c2];
        let opts_c3 = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            notchable_only: false,
            no_overhang_only: true,
            balanced_pieces: true,
            max_piece_diff: 1,
            allow_empty: false,
            max_saved: 50,
            ..Default::default()
        };
        let mut fast_c3 = IncrementalGenerator::new(&cube3, opts_c3.clone()).expect("init 3x3x3 fast");
        assert_eq!(
            fast_c3
                .voxel_exhaustive
                .as_ref()
                .unwrap()
                .tables
                .force_move_px_max_k,
            1
        );
        while fast_c3.step_budget(4_000) == StepStatus::Running {}
        assert!(fast_c3.stats.unique_disassemblable > 0);

        let mut slow_c3 = IncrementalGenerator::new(&cube3, opts_c3).expect("init 3x3x3 slow");
        {
            let vex = slow_c3.voxel_exhaustive.as_mut().unwrap();
            let mut t = (*vex.tables).clone();
            t.force_move_px_max_k = 0;
            t.check_lock = true;
            t.ident_prev[1] = 0;
            vex.tables = Arc::new(t);
            vex.stack[0].move_k = 0;
        }
        while slow_c3.step_budget(4_000) == StepStatus::Running {}
        assert_eq!(
            fast_c3.stats.unique_disassemblable, slow_c3.stats.unique_disassemblable,
            "first-move +X forcing must preserve exact unique disassemblable count on 2-piece 3x3x3 cube"
        );
        assert!(
            fast_c3.stats.pruned + fast_c3.stats.checked
                < (slow_c3.stats.pruned + slow_c3.stats.checked) / 3,
            "first-move +X forcing should dramatically reduce DFS work ({} vs {})",
            fast_c3.stats.pruned + fast_c3.stats.checked,
            slow_c3.stats.pruned + slow_c3.stats.checked
        );
    }

    #[test]
    fn voxel_exhaustive_4piece_move_k_parity_and_sharding() {
        // 1) Exact parity on a 4-piece 2x2x2 cube (8 voxels) run directly through VoxelExhaustive
        // (both `force_move_px_max_k == 2` and brute-force `force_move_px_max_k == 0`, plus sharded
        // & dynamically split work items) — exercises BOTH `move_k == 1` and `move_k == 2`,
        // `no_overhang_only`, `balanced_pieces`, `allow_empty`, and `collapse_mirrors` in <50ms!
        let max2 = Int3D::new(2, 2, 2);
        let mut res2 = VoxelGrid::new(max2);
        let mut pvs2 = Vec::with_capacity(4);
        for p in 0..4 {
            let mut pv = VoxelGrid::new(max2);
            for z in 0..2 {
                for y in 0..2 {
                    for x in 0..2 {
                        pv.set(x, y, z, (p + 1) as u8);
                        res2.set(x, y, z, 1);
                    }
                }
            }
            pvs2.push(pv);
        }
        let mut cube2 = Puzzle::new();
        cube2.result = res2;
        cube2.placement_volumes = pvs2;
        cube2.clear_must_contain();

        let opts2 = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            require_connected: true,
            disassemble_only: true,
            notchable_only: false,
            no_overhang_only: true,
            balanced_pieces: true,
            max_piece_diff: 2,
            piece_fills_dimension: false,
            allow_empty: true,
            min_empty_voxels: 0,
            max_empty_voxels: 1,
            min_piece_voxels: 1,
            deduplicate: true,
            collapse_mirrors: true,
            randomized: true,
            seed: 42,
            max_saved: 50,
            ..Default::default()
        };

        // Build a VoxelExhaustive instance on the same 2x2x2x4 cube by attaching VoxelExhaustiveState.
        let make_vex = |force_zero: bool| -> IncrementalGenerator {
            let mut g = IncrementalGenerator::new(&cube2, opts2.clone()).expect("init 2x2x2x4");
            let total = VoxelGrid::calc_size(g.max);
            let mut ov_index = vec![u32::MAX; total];
            for (i, &off) in g.ov_offsets.iter().enumerate() {
                ov_index[off] = i as u32;
            }
            let mut t = VoxelExhaustiveTables::build(
                g.max,
                g.puzzle_bounds,
                g.slot_count,
                &g.slot_fixed,
                &g.slot_ov_mask0,
                &g.ov_offsets,
                &ov_index,
                g.required_bit0,
                g.options.allow_empty,
                g.options.disassemble_only,
                g.options.deduplicate,
                g.options.collapse_mirrors,
                g.options.min_piece_voxels,
                None,
                &[],
            );
            assert_eq!(t.force_move_px_max_k, 2);
            if force_zero {
                t.force_move_px_max_k = 0;
                t.check_lock = true;
                t.ident_prev[1] = 0;
                t.ident_prev[2] = 1;
                t.ident_prev[3] = 2;
            }
            g.voxel_exhaustive = Some(VoxelExhaustiveState::new(Arc::new(t), total));
            g
        };

        let mut fast = make_vex(false);
        while fast.step_budget(10_000) == StepStatus::Running {}
        assert!(fast.stats.unique_disassemblable > 0);

        let mut slow = make_vex(true);
        while slow.step_budget(10_000) == StepStatus::Running {}

        assert_eq!(
            fast.stats.unique_disassemblable, slow.stats.unique_disassemblable,
            "4-piece move_k=1..=2 forcing must match brute-force VoxelExhaustive exactly"
        );

        // Sharded + dynamically split parity on the same 4-piece move_k=1..=2 instance!
        let base = make_vex(false);
        let mut queue = base.initial_exact_cover_work_items();
        assert!(!queue.is_empty());
        assert_eq!(
            queue.iter().map(|it| it.weight).sum::<u64>(),
            CHECKPOINT_TOTAL_WEIGHT
        );
        let mut w = base.clone_fresh_worker();
        let mut sharded_unique = 0u64;
        let mut did_split = false;
        while let Some(it) = queue.pop() {
            if !w.reset_to_exact_cover_item(&it) {
                continue;
            }
            if !did_split {
                let st = w.step_budget(20);
                if st == StepStatus::Running {
                    if let Some((stolen, _rem_w)) = w.try_split_exact_cover_work(it.weight) {
                        queue.push(stolen);
                        did_split = true;
                    }
                }
            }
            while w.step_budget(10_000) == StepStatus::Running {}
            sharded_unique += w.stats.unique_disassemblable;
        }
        assert!(did_split, "expected dynamic work split on 4-piece move_k shard");
        assert_eq!(
            fast.stats.unique_disassemblable, sharded_unique,
            "sharded + split 4-piece VoxelExhaustive must match sequential count exactly"
        );

        // 2) Verify 4-piece 4x4x4 cube (444_freeform_4_pieces_printable.puz config) initializes
        // with `force_move_px_max_k == 2`, shards cleanly, and rapidly finds unique disassemblables.
        let max4 = Int3D::new(4, 4, 4);
        let mut res4 = VoxelGrid::new(max4);
        let mut pvs4 = Vec::with_capacity(4);
        for p in 0..4 {
            let mut pv = VoxelGrid::new(max4);
            for z in 0..4 {
                for y in 0..4 {
                    for x in 0..4 {
                        pv.set(x, y, z, (p + 1) as u8);
                        res4.set(x, y, z, 1);
                    }
                }
            }
            pvs4.push(pv);
        }
        let mut cube4 = Puzzle::new();
        cube4.result = res4;
        cube4.placement_volumes = pvs4;
        let opts4 = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            require_connected: true,
            disassemble_only: true,
            notchable_only: false,
            no_overhang_only: true,
            balanced_pieces: true,
            max_piece_diff: 12,
            piece_fills_dimension: true,
            allow_empty: true,
            min_empty_voxels: 1,
            max_empty_voxels: 8,
            deduplicate: true,
            collapse_mirrors: true,
            randomized: true,
            seed: 26509049,
            max_saved: 20,
            ..Default::default()
        };
        let gen4 = IncrementalGenerator::new(&cube4, opts4).expect("init 4x4x4x4");
        assert_eq!(
            gen4.voxel_exhaustive
                .as_ref()
                .unwrap()
                .tables
                .force_move_px_max_k,
            2
        );
        let items4 = gen4.initial_exact_cover_work_items();
        assert!(items4.len() >= 64);
        assert_eq!(
            items4.iter().map(|it| it.weight).sum::<u64>(),
            CHECKPOINT_TOTAL_WEIGHT
        );
        let mut w4 = gen4.clone_fresh_worker();
        assert!(w4.reset_to_exact_cover_item(&items4[0]));
        let _ = w4.step_budget(200_000);
        let rem4 = w4.export_remaining_exact_cover_work(1_000);
        assert!(!rem4.is_empty());
        assert_eq!(rem4[0].prefix.first().map(|&(tag, _)| tag), Some(MOVE_K_PREFIX_TAG));
    }

    #[test]
    fn all_engines_agree_on_combined_options_parity() {
        // 4-piece crossing frame (2 X-rods + 2 Y-rods in 4x4x2) exercising balanced_pieces,
        // piece_fills_dimension, equal_per_dimension, no_overhang_only, min/max_empty_voxels,
        // and collapse_mirrors across CPU ExactCover and GPU ExactCover (when enabled).
        let max = Int3D::new(4, 4, 2);
        let mut p1 = VoxelGrid::new(max);
        let mut p2 = VoxelGrid::new(max);
        let mut p3 = VoxelGrid::new(max);
        let mut p4 = VoxelGrid::new(max);
        let mut res = VoxelGrid::new(max);
        for x in 0..4 {
            for z in 0..2 {
                p1.set(x, 1, z, 1);
                res.set(x, 1, z, 1);
                p2.set(x, 2, z, 2);
                res.set(x, 2, z, 1);
            }
        }
        for y in 0..4 {
            for z in 0..2 {
                p3.set(1, y, z, 3);
                res.set(1, y, z, 1);
                p4.set(2, y, z, 4);
                res.set(2, y, z, 1);
            }
        }
        let mut puzzle = Puzzle::new();
        puzzle.result = res;
        puzzle.placement_volumes = vec![p1, p2, p3, p4];
        puzzle.clear_must_contain();

        let opts = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            notchable_only: false,
            no_overhang_only: true,
            balanced_pieces: true,
            max_piece_diff: 2,
            piece_fills_dimension: true,
            equal_per_dimension: true,
            allow_empty: true,
            min_empty_voxels: 0,
            max_empty_voxels: 2,
            collapse_mirrors: true,
            use_gpu: true,
            max_saved: 50,
            ..Default::default()
        };

        let mut cpu = IncrementalGenerator::new(&puzzle, opts.clone()).expect("cpu init");
        assert!(cpu.supports_gpu_exact_cover());
        while cpu.step_budget(4_000) == StepStatus::Running {}
        assert!(
            cpu.stats.unique_disassemblable > 0,
            "expected >0 unique disassemblable, got stats={:?}",
            cpu.stats
        );

        #[cfg(feature = "gpu")]
        if crate::gpu_adapter_name().is_some() {
            let gpu_gen = IncrementalGenerator::new(&puzzle, opts.clone()).expect("gpu init");
            let engine = gpu_gen
                .create_gpu_exact_cover_engine()
                .expect("create gpu engine");
            let items = if gpu_gen.has_gpu_holey_orbits() {
                gpu_gen.initial_gpu_holey_orbit_work_items()
            } else {
                gpu_gen.initial_exact_cover_work_items()
            };
            let mut w = gpu_gen.clone_fresh_worker();
            let mut tasks = Vec::new();
            let mut gpu_unique = 0u64;
            for it in &items {
                if !w.reset_to_exact_cover_item(it) {
                    continue;
                }
                loop {
                    tasks.clear();
                    let st = w.collect_gpu_exact_cover_tasks(2_048, &mut tasks);
                    if !tasks.is_empty() {
                        let batch = engine.evaluate_batch(&tasks).expect("gpu batch");
                        w.apply_gpu_batch_counts(
                            batch.checked,
                            batch.duplicates_skipped,
                            batch.pruned_locked,
                        );
                        for ch in &batch.survivors {
                            w.evaluate_gpu_survivor(ch);
                        }
                    }
                    if st == StepStatus::Finished {
                        break;
                    }
                }
                gpu_unique += w.stats.unique_disassemblable;
            }
            assert_eq!(
                gpu_unique, cpu.stats.unique_disassemblable,
                "GPU ExactCover (with equal_per_dimension + collapse_mirrors) must match CPU exactly"
            );
        }

        // Also verify VoxelExhaustive supports collapse_mirrors cleanly on a 2-piece 3x3x3 cube.
        let max3 = Int3D::new(3, 3, 3);
        let mut c1 = VoxelGrid::new(max3);
        let mut c2 = VoxelGrid::new(max3);
        let mut r3 = VoxelGrid::new(max3);
        for z in 0..3 {
            for y in 0..3 {
                for x in 0..3 {
                    c1.set(x, y, z, 1);
                    c2.set(x, y, z, 2);
                    r3.set(x, y, z, 1);
                }
            }
        }
        let mut cube3 = Puzzle::new();
        cube3.result = r3;
        cube3.placement_volumes = vec![c1, c2];
        let mut opts_v = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            notchable_only: false,
            no_overhang_only: true,
            balanced_pieces: true,
            max_piece_diff: 1,
            collapse_mirrors: false,
            ..Default::default()
        };
        let mut g_chiral = IncrementalGenerator::new(&cube3, opts_v.clone()).expect("chiral");
        while g_chiral.step_budget(4_000) == StepStatus::Running {}
        opts_v.collapse_mirrors = true;
        let mut g_achiral = IncrementalGenerator::new(&cube3, opts_v).expect("achiral");
        while g_achiral.step_budget(4_000) == StepStatus::Running {}
        assert!(g_achiral.stats.unique_disassemblable > 0);
        assert!(
            g_achiral.stats.unique_disassemblable <= g_chiral.stats.unique_disassemblable,
            "collapse_mirrors should never increase unique count ({} vs {})",
            g_achiral.stats.unique_disassemblable,
            g_chiral.stats.unique_disassemblable
        );
    }

    #[test]
    #[ignore]
    fn voxel_exhaustive_4piece_bench() {
        let make_cube = |dx: i16, dy: i16, dz: i16, pieces: usize| -> Puzzle {
            let max = Int3D::new(dx, dy, dz);
            let mut res = VoxelGrid::new(max);
            let mut pvs = Vec::with_capacity(pieces);
            for p in 0..pieces {
                let mut pv = VoxelGrid::new(max);
                for z in 0..dz {
                    for y in 0..dy {
                        for x in 0..dx {
                            pv.set(x, y, z, (p + 1) as u8);
                            res.set(x, y, z, 1);
                        }
                    }
                }
                pvs.push(pv);
            }
            let mut puz = Puzzle::new();
            puz.result = res;
            puz.placement_volumes = pvs;
            puz
        };

        // 1. Profile 4-piece 4x4x4 with exact options from 444_freeform_4_pieces_printable.puz
        // vs toggling each restriction off for 1,000,000 steps.
        let cube444 = make_cube(4, 4, 4, 4);
        let base_opts = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            require_connected: true,
            disassemble_only: true,
            notchable_only: false,
            no_overhang_only: true,
            balanced_pieces: true,
            max_piece_diff: 12,
            piece_fills_dimension: true,
            equal_per_dimension: false,
            allow_empty: true,
            min_empty_voxels: 1,
            max_empty_voxels: 8,
            min_piece_voxels: 1,
            min_move_level: 4,
            max_saved: 200,
            deduplicate: true,
            collapse_mirrors: true,
            randomized: true,
            seed: 26509049,
            ..Default::default()
        };

        let cases: Vec<(&str, GeneratorOptions)> = vec![
            ("ALL (puz default)", base_opts.clone()),
            ("no_overhang=OFF", GeneratorOptions { no_overhang_only: false, ..base_opts.clone() }),
            ("balanced=OFF", GeneratorOptions { balanced_pieces: false, ..base_opts.clone() }),
            ("fills_dim=OFF", GeneratorOptions { piece_fills_dimension: false, ..base_opts.clone() }),
            ("allow_empty=OFF", GeneratorOptions { allow_empty: false, min_empty_voxels: 0, max_empty_voxels: 0, ..base_opts.clone() }),
        ];

        for (label, opts) in cases {
            let gen = IncrementalGenerator::new(&cube444, opts).expect("init 444");
            let items = gen.initial_exact_cover_work_items();
            let mut w = gen.clone_fresh_worker();
            let t0 = std::time::Instant::now();
            let mut total_steps = 0usize;
            let mut idx = 0usize;
            let (mut pruned, mut checked, mut dup, mut disasm, mut uniq) = (0u64, 0u64, 0u64, 0u64, 0u64);
            while total_steps < 2_000_000 && idx < items.len() {
                if w.reset_to_exact_cover_item(&items[idx]) {
                    let _ = w.step_budget(200_000);
                    pruned += w.stats.pruned;
                    checked += w.stats.checked;
                    dup += w.stats.duplicates_skipped;
                    disasm += w.stats.valid_disassemblable;
                    uniq += w.stats.unique_disassemblable;
                    total_steps += 200_000;
                }
                idx += 1;
            }
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            let nodes = pruned + checked;
            eprintln!(
                "4x4x4x4 [{label:18}]: shards={:4} time={:7.1}ms | nodes={:9} ({:5.1}M/s) checked={:6} dup={:6} disasm={:4} uniq={:4}",
                items.len(),
                ms,
                nodes,
                (nodes as f64) / (ms * 1000.0),
                checked,
                dup,
                disasm,
                uniq,
            );
        }

        // 2. Full exhaustive completion on 3-piece 3x3x3 solid (no_overhang + balanced)
        let cube333_3 = make_cube(3, 3, 3, 3);
        let opts_333_3 = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            require_connected: true,
            disassemble_only: true,
            notchable_only: false,
            no_overhang_only: true,
            balanced_pieces: true,
            max_piece_diff: 3,
            piece_fills_dimension: true,
            allow_empty: false,
            deduplicate: true,
            collapse_mirrors: true,
            max_saved: 50,
            ..Default::default()
        };
        let t0 = std::time::Instant::now();
        let mut g3 = IncrementalGenerator::new(&cube333_3, opts_333_3).expect("init 333x3");
        while g3.step_budget(50_000) == StepStatus::Running {}
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        eprintln!(
            "3x3x3x3 FULL: time={:7.1}ms | pruned={:9} checked={:6} dup={:6} disasm={:4} uniq={:4}",
            ms,
            g3.stats.pruned,
            g3.stats.checked,
            g3.stats.duplicates_skipped,
            g3.stats.valid_disassemblable,
            g3.stats.unique_disassemblable,
        );

        // 3. Full exhaustive completion on 4-piece 3x3x2 solid (18 voxels)
        let cube332_4 = make_cube(3, 3, 2, 4);
        let opts_332_4 = GeneratorOptions {
            search_mode: GeneratorSearchMode::Exhaustive,
            require_connected: true,
            disassemble_only: true,
            notchable_only: false,
            no_overhang_only: true,
            balanced_pieces: true,
            max_piece_diff: 2,
            piece_fills_dimension: true,
            allow_empty: false,
            deduplicate: true,
            collapse_mirrors: true,
            max_saved: 50,
            ..Default::default()
        };
        let t0 = std::time::Instant::now();
        let mut g4 = IncrementalGenerator::new(&cube332_4, opts_332_4).expect("init 332x4");
        while g4.step_budget(50_000) == StepStatus::Running {}
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        eprintln!(
            "3x3x2x4 FULL: time={:7.1}ms | pruned={:9} checked={:6} dup={:6} disasm={:4} uniq={:4}",
            ms,
            g4.stats.pruned,
            g4.stats.checked,
            g4.stats.duplicates_skipped,
            g4.stats.valid_disassemblable,
            g4.stats.unique_disassemblable,
        );
    }
}
