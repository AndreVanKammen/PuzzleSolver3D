use std::collections::HashSet;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::analysis::{AnalysisResult, AnalyzedPiece, RotationOffsets};
use crate::solver::{Disassembler, StepStatus};
use crate::types::{
    do_rot, offset_for_max, xyz_from_offset, Int3D, PiecePlacement, Puzzle, PuzzleSolution,
    PuzzleStats, ShiftEntry, VoxelGrid, MAX_PIECES,
};
use crate::uniqueness::{
    effective_edge_grid, refine_to_unique, verify_solution_uniqueness, RefineOptions,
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
pub const DEFAULT_MAX_NON_NOTCHABLE_VOXELS: usize = 16;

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

/// Options controlling burr puzzle generation from `Puzzle.placement_volumes`.
#[derive(Debug, Clone)]
pub struct GeneratorOptions {
    /// Every voxel in the target's `edge` grid ("What must be filled") covered by the placement
    /// union must be assigned to a piece (no outer holes).
    pub outer_limits: bool,
    /// Require every generated piece to form a single 6-connected 3D component.
    pub require_connected: bool,
    /// Reject assemblies that cannot be disassembled via BFS shift moves.
    pub disassemble_only: bool,
    /// Restrict carved-out notches to straight full-width transverse saw cuts (Bill Cutler's
    /// notchable burr definition).
    pub notchable_only: bool,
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
    /// Shuffle per-slot pattern order for diverse early discoveries.
    pub randomized: bool,
    /// Deterministic PRNG seed used when `randomized` is `true`.
    pub seed: u64,
}

impl Default for GeneratorOptions {
    fn default() -> Self {
        Self {
            outer_limits: true,
            require_connected: true,
            disassemble_only: true,
            notchable_only: true,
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
            randomized: false,
            seed: 0x2026_1221_b001,
        }
    }
}

/// Live progress and discovery statistics reported by `IncrementalGenerator`.
#[derive(Debug, Clone)]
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
    pub best_moves: usize,
    /// Unique disassemblable count indexed by `level.min(15)`.
    pub level_counts: [u64; 16],
    /// Unique disassemblable count indexed by `empty_overlap_voxels.min(32)`.
    pub hole_counts: [u64; 33],
    /// Progress scaled `0..=100_000`.
    pub progress: i32,
    pub elapsed_ms: u64,
    /// True when the generator used stochastic constructive sampling instead of exhaustive search.
    pub is_sampled: bool,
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
            best_moves: 0,
            level_counts: [0; 16],
            hole_counts: [0; 33],
            progress: 0,
            elapsed_ms: 0,
            is_sampled: false,
        }
    }
}

/// Extract trimmed individual piece grids (`1..=max_pid`) from any solved/generated `PuzzleSolution`.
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
            g.trim();
            pieces.push(g);
        }
    }
    pieces
}

/// Return the first-piece shift level (number of moves until the first piece leaves) for a solution.
pub fn first_piece_shift_level(sol: &PuzzleSolution) -> usize {
    shift_level_from_entries(&sol.shifts)
}

#[derive(Clone, Debug)]
struct SlotPattern {
    /// Bitset over `0..ov_count` of overlap voxels claimed by this piece pattern.
    bits: Vec<u64>,
    /// Single-word mirror of `bits[0]` for zero-indirection fast path when `ov_count <= 64`.
    bit0: u64,
    /// Precomputed popcount of `bits`.
    bit_count: usize,
    /// Precomputed `RotationOffsets` for zero-allocation disassembly checks (swapped in/out).
    ro: Option<RotationOffsets>,
}

struct ExactCoverFrame {
    depth: usize,
    slot_idx: usize,
    next_idx: usize,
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

/// Low-RAM constructive stochastic search state used automatically when a large puzzle exceeds
/// exhaustive per-slot pattern precomputation thresholds (`rem.len() > 16` non-notchable or
/// `prod_est > 65,536` notchable) while staying within the user's configured limits.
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
    /// Optional first-move closure task list (shared read-only across parallel workers once initialized).
    first_move_tasks: Option<std::sync::Arc<Vec<FirstMoveTask>>>,
    fm_task_idx: usize,
    fm_task_end: usize,
    fm_s_idx: usize,
    fm_s_end: Option<usize>,
    fm_n_idx: usize,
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
    /// Cached `(level, shifts.len())` cutoff: once retained solutions reach `max_saved` (or a
    /// coordinator supplies a global cutoff), candidates with `rank <= min_retain_rank` are
    /// fast-rejected before allocating a `VoxelGrid` or computing fallback dedup keys.
    min_retain_rank: (usize, usize),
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
    pub stats: GeneratorStats,
    /// Generated puzzles stored as playable `PuzzleSolution`s, ranked by highest `(shift_level, shifts.len())`.
    pub solutions: Vec<PuzzleSolution>,
    finished: bool,
}

impl IncrementalGenerator {
    pub fn new(puzzle: &Puzzle, options: GeneratorOptions) -> Result<Self, String> {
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
        if active.len() > MAX_PIECES {
            return Err(format!(
                "Too many placement volumes ({}; max {MAX_PIECES}).",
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

        let edge_grid = if options.outer_limits {
            if puzzle.edge_edited && puzzle.edge.max == max {
                puzzle.edge.clone()
            } else {
                let mut union = VoxelGrid::new(max);
                for pv in &active {
                    for (dst, &src) in union.data.iter_mut().zip(pv.data.iter()) {
                        if src != 0 {
                            *dst = 1;
                        }
                    }
                }
                union.default_edge_grid(false)
            }
        } else {
            VoxelGrid::new(max)
        };

        let total = VoxelGrid::calc_size(max);
        let slot_count = active.len();
        let mut owner_count = vec![0u8; total];
        let mut slot_voxels: Vec<Vec<usize>> = Vec::with_capacity(slot_count);
        for pv in &active {
            let mut vs = Vec::new();
            for (off, &v) in pv.data.iter().enumerate() {
                if v != 0 {
                    owner_count[off] += 1;
                    vs.push(off);
                }
            }
            slot_voxels.push(vs);
        }

        let mut ov_index = vec![u32::MAX; total];
        let mut ov_offsets = Vec::new();
        for (off, &cnt) in owner_count.iter().enumerate() {
            if cnt >= 2 {
                ov_index[off] = ov_offsets.len() as u32;
                ov_offsets.push(off);
            }
        }

        let ov_count = ov_offsets.len();
        let ov_words = (ov_count + 63) / 64;
        let single_word = ov_count <= 64;
        let mut required_mask = vec![0u64; ov_words.max(1)];
        for (bit, &off) in ov_offsets.iter().enumerate() {
            let req = !options.allow_empty || (options.outer_limits && edge_grid.data[off] != 0);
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
                if owner_count[off] == 1 {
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
            let res_grid = if puzzle.result.max == max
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
                    return Err(format!(
                        "Placement P{} has {prod_est} notchable combinations (limit {max_notchable}). Increase 'Max notchable pieces' or shrink/split the placement.",
                        si + 1
                    ));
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
            pieces: pieces_shell,
            sorted_indices: (0..slot_count).collect(),
            result_symmetry: [false; 24],
        };

        let max_empty_ov = if options.allow_empty {
            options.max_empty_voxels
        } else {
            0
        };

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
                .map(|&off| !options.allow_empty || (options.outer_limits && edge_grid.data[off] != 0))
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
                first_move_tasks: None,
                fm_task_idx: 0,
                fm_task_end: 0,
                fm_s_idx: 0,
                fm_s_end: None,
                fm_n_idx: 0,
                used: vec![0u64; ov_words.max(1)],
                used0: 0,
                chosen: vec![0usize; slot_count],
                used_ov_count: 0,
                max_empty_ov,
                stack: Vec::new(),
                disasm: Disassembler::new(),
                seen_fast: HashSet::with_hasher(GenFxBuildHasher),
                seen_keys: HashSet::with_hasher(GenFxBuildHasher),
                fast_rot: None,
                use_fast_dedup: false,
                canonical_tree_pruning: false,
                rot_to_root: Vec::new(),
                min_retain_rank: (0, 0),
                direct_analysis,
                direct_placements,
                verify_result_grid,
                verify_edge_grid,
                verify_placements,
                cancel: None,
                cached_ro_count: 0,
                constructive: Some(state),
                stats: GeneratorStats {
                    is_sampled: true,
                    ..Default::default()
                },
                solutions: Vec::new(),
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
            try_build_fast_rot_table(&active, &slot_fixed, &ov_offsets, &ov_index, max)
        } else {
            None
        };
        let use_fast_dedup = single_word
            && slot_count <= 8
            && fast_rot.as_ref().is_some_and(|rt| rt.complete_for_dedup);

        let all_cands: Vec<Vec<usize>> = (0..slot_count)
            .map(|si| (0..slot_patterns[si].len()).collect())
            .collect();

        let first_move_tasks = if options.disassemble_only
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
            first_move_tasks: first_move_tasks.map(std::sync::Arc::new),
            fm_task_idx: 0,
            fm_task_end: fm_len,
            fm_s_idx: 0,
            fm_s_end: None,
            fm_n_idx: 0,
            used: vec![0u64; ov_words.max(1)],
            used0: 0,
            chosen: vec![0usize; slot_count],
            used_ov_count: 0,
            max_empty_ov,
            stack: Vec::with_capacity(slot_count + 1),
            disasm: Disassembler::new(),
            seen_fast: HashSet::with_hasher(GenFxBuildHasher),
            seen_keys: HashSet::with_hasher(GenFxBuildHasher),
            fast_rot,
            use_fast_dedup,
            canonical_tree_pruning,
            rot_to_root,
            min_retain_rank: (0, 0),
            direct_analysis,
            direct_placements,
            verify_result_grid,
            verify_edge_grid,
            verify_placements,
            cancel: None,
            cached_ro_count,
            constructive: None,
            stats: GeneratorStats::default(),
            solutions: Vec::new(),
            finished: false,
        };

        if ov_count == 0 {
            gen.evaluate_leaf();
            gen.finished = true;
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
            first_move_tasks: None,
            fm_task_idx: 0,
            fm_task_end: 0,
            fm_s_idx: 0,
            fm_s_end: None,
            fm_n_idx: 0,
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
            min_retain_rank: (0, 0),
            direct_analysis: self.direct_analysis.clone(),
            direct_placements: self.direct_placements.clone(),
            verify_result_grid: self.verify_result_grid.clone(),
            verify_edge_grid: self.verify_edge_grid.clone(),
            verify_placements: self.verify_placements.clone(),
            cancel: self.cancel.clone(),
            cached_ro_count: self.cached_ro_count,
            constructive: None,
            stats: GeneratorStats::default(),
            solutions: Vec::new(),
            finished: false,
        };
        let all_cands: Vec<Vec<usize>> = (0..self.slot_count)
            .map(|si| (0..self.slot_patterns[si].len()).collect())
            .collect();
        probe.stack.push(ExactCoverFrame {
            depth: 0,
            slot_idx: self.root_slot,
            next_idx: root_idx,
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
        } else {
            return false;
        }
        let _ = self.step_budget_u64(1);
        let Some(f1) = self.stack.get_mut(1) else {
            return false;
        };
        let s1 = f1.slot_idx;
        let Some(&pat1) = f1.slot_cands[s1].get(child_idx) else {
            return false;
        };
        f1.slot_cands[s1] = vec![pat1];
        f1.next_idx = 0;
        true
    }

    pub fn is_constructive(&self) -> bool {
        self.constructive.is_some()
    }

    pub fn uses_first_move_tasks(&self) -> bool {
        self.first_move_tasks.is_some()
    }

    pub fn uses_fast_dedup(&self) -> bool {
        self.use_fast_dedup
    }

    pub fn uses_exact_canonical_dedup(&self) -> bool {
        self.canonical_tree_pruning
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
        self.stats = GeneratorStats::default();
        self.solutions.clear();
        self.finished = s_start >= s_end;
    }

    pub fn supports_depth1_sharding(&self) -> bool {
        self.constructive.is_none()
            && self.single_word
            && self.first_move_tasks.is_none()
            && !self.slot_patterns.is_empty()
            && !self.slot_patterns[self.root_slot].is_empty()
    }

    pub fn constructive_max_attempts(&self) -> u64 {
        self.constructive.as_ref().map_or(0, |c| c.max_attempts)
    }

    pub fn constructive_attempts(&self) -> u64 {
        self.constructive.as_ref().map_or(0, |c| c.attempts)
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
            first_move_tasks: self.first_move_tasks.clone(),
            fm_task_idx: 0,
            fm_task_end: self.first_move_tasks.as_ref().map_or(0, |t| t.len()),
            fm_s_idx: 0,
            fm_s_end: None,
            fm_n_idx: 0,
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
            min_retain_rank: (0, 0),
            direct_analysis: self.direct_analysis.clone(),
            direct_placements: self.direct_placements.clone(),
            verify_result_grid: self.verify_result_grid.clone(),
            verify_edge_grid: self.verify_edge_grid.clone(),
            verify_placements: self.verify_placements.clone(),
            cancel: self.cancel.clone(),
            cached_ro_count: self.cached_ro_count,
            constructive: None,
            stats: GeneratorStats::default(),
            solutions: Vec::new(),
            finished: false,
        };
        if !self.slot_patterns.is_empty() {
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
        self.used.fill(0);
        self.used0 = 0;
        self.used_ov_count = 0;
        self.stack.clear();
        self.stats = GeneratorStats::default();
        self.solutions.clear();
        self.finished = s >= e;
        if !self.finished {
            let all_cands: Vec<Vec<usize>> = (0..self.slot_count)
                .map(|si| (0..self.slot_patterns[si].len()).collect())
                .collect();
            self.stack.push(ExactCoverFrame {
                depth: 0,
                slot_idx: self.root_slot,
                next_idx: s,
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

    /// Raise the fast-reject rank cutoff `(level, shifts.len())` from a coordinator's global top-N
    /// worst solution so parallel workers skip building and sending weaker candidates.
    pub fn raise_min_retain_rank(&mut self, rank: (usize, usize)) {
        if rank > self.min_retain_rank {
            self.min_retain_rank = rank;
        }
    }

    /// Drain incremental stats and newly retained solutions since the previous drain (preserving
    /// `min_retain_rank` so workers continue fast-rejecting worse candidates).
    pub fn take_delta_update(&mut self) -> (GeneratorStats, Vec<PuzzleSolution>) {
        let is_sampled = self.constructive.is_some();
        let stats = std::mem::replace(
            &mut self.stats,
            GeneratorStats {
                is_sampled,
                ..Default::default()
            },
        );
        let sols = std::mem::take(&mut self.solutions);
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
        self.stats.best_level = self.stats.best_level.max(other.stats.best_level);
        self.stats.best_moves = self.stats.best_moves.max(other.stats.best_moves);
        for i in 0..16 {
            self.stats.level_counts[i] += other.stats.level_counts[i];
        }
        for i in 0..33 {
            self.stats.hole_counts[i] += other.stats.hole_counts[i];
        }
        self.solutions.extend(other.solutions);
        let cap = self.options.max_saved.max(1);
        self.solutions.sort_by(|a, b| {
            let ka = (first_piece_shift_level(a), a.shifts.len());
            let kb = (first_piece_shift_level(b), b.shifts.len());
            kb.cmp(&ka)
        });
        if self.solutions.len() > cap {
            self.solutions.truncate(cap);
        }
        if self.solutions.len() >= cap {
            if let Some(last) = self.solutions.last() {
                self.min_retain_rank = (first_piece_shift_level(last), last.shifts.len());
            }
        }
    }

    /// Compute the exact canonical dedup key for a `PuzzleSolution` (used when merging parallel shards).
    pub fn solution_dedup_key(&self, sol: &PuzzleSolution) -> Vec<u8> {
        canonical_piece_set_key(&sol.grid, self.slot_count)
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
        } else if self.first_move_tasks.is_some() {
            self.step_budget_first_move(max_steps)
        } else if self.single_word {
            self.step_budget_u64(max_steps)
        } else {
            self.step_budget_multi(max_steps)
        }
    }

    fn step_budget_constructive(&mut self, max_steps: usize) -> StepStatus {
        let batch = max_steps.min(64).max(1);
        for _ in 0..batch {
            let (done, built) = {
                let state = self.constructive.as_mut().unwrap();
                if state.attempts >= state.max_attempts {
                    (true, false)
                } else {
                    state.attempts += 1;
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
                    (false, ok)
                }
            };
            if done {
                self.stats.progress = 100_000;
                self.finished = true;
                return StepStatus::Finished;
            }
            if built {
                self.evaluate_constructed();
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

    fn evaluate_constructed(&mut self) {
        self.stats.checked += 1;
        self.stats.valid_connected += 1;

        let piece_voxels = &self.constructive.as_ref().unwrap().piece_voxels;

        let (shifts, level) = if self.options.disassemble_only {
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
            let maybe_sh = self.disasm.disassemble(
                &self.direct_analysis,
                &self.direct_placements,
                self.slot_count,
                &mut dummy_stats,
            );
            for si in 0..self.slot_count {
                self.direct_analysis.pieces[si].rotations[0] = None;
            }
            let Some(sh) = maybe_sh else {
                return;
            };
            self.stats.valid_disassemblable += 1;
            let lvl = shift_level_from_entries(&sh);
            (sh, lvl)
        } else {
            (
                vec![ShiftEntry {
                    delta: Int3D::ZERO,
                    pieces: Vec::new(),
                    camera: None,
                }],
                0,
            )
        };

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
        if level > self.stats.best_level {
            self.stats.best_level = level;
        }
        let move_count = shifts.len().saturating_sub(1);
        if move_count > self.stats.best_moves {
            self.stats.best_moves = move_count;
        }
        if self.options.disassemble_only && level < self.options.min_move_level {
            return;
        }
        let cap = self.options.max_saved.max(1);
        let rank = (level, shifts.len());
        if rank <= self.min_retain_rank {
            return;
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
                return;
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
        if !self.maybe_verify_uniqueness(&mut sol, level) {
            return;
        }
        let final_level = first_piece_shift_level(&sol);
        let final_rank = (final_level, sol.shifts.len());
        if final_level > self.stats.best_level {
            self.stats.best_level = final_level;
        }
        let final_moves = sol.shifts.len().saturating_sub(1);
        if final_moves > self.stats.best_moves {
            self.stats.best_moves = final_moves;
        }
        let insert_at = self.solutions.partition_point(|existing| {
            let erank = (first_piece_shift_level(existing), existing.shifts.len());
            erank >= final_rank
        });
        self.solutions.insert(insert_at, sol);
        if self.solutions.len() > cap {
            self.solutions.truncate(cap);
        }
        if self.solutions.len() >= cap {
            if let Some(last) = self.solutions.last() {
                self.min_retain_rank = (first_piece_shift_level(last), last.shifts.len());
            }
        }
    }

    /// Optional full-solver uniqueness check on top-N high-level candidates.
    /// Returns `true` if `sol` should be retained, or `false` if rejected for having an easier assembly.
    fn maybe_verify_uniqueness(&mut self, sol: &mut PuzzleSolution, level: usize) -> bool {
        if !self.options.verify_unique
            || !self.options.disassemble_only
            || level < self.options.verify_unique_min_level
        {
            return true;
        }
        let Some(ref res_grid) = self.verify_result_grid else {
            return true;
        };
        self.stats.uniqueness_checked += 1;
        let report = verify_solution_uniqueness(
            sol,
            res_grid,
            self.verify_edge_grid.as_ref(),
            self.options.outer_limits,
            self.options.reject_easier_solutions,
            DEFAULT_UNIQUENESS_MAX_STEPS,
        );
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
                outer_limits: self.options.outer_limits,
                require_connected: self.options.require_connected,
                notchable_only: self.options.notchable_only,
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
                steps += 1;
            }

            let next_pair = {
                let t = &self.first_move_tasks.as_ref().unwrap()[ti];
                let s_limit = self.fm_s_end.map_or(t.s_combos.len(), |e| e.min(t.s_combos.len()));
                if t.s_combos.is_empty() || t.ns_combos.is_empty() || self.fm_s_idx >= s_limit {
                    None
                } else {
                    let si = self.fm_s_idx;
                    let ni = self.fm_n_idx;
                    self.fm_n_idx += 1;
                    if self.fm_n_idx >= t.ns_combos.len() {
                        self.fm_n_idx = 0;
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

            let limit = if depth == 0 {
                root_end.min(frame.slot_cands[slot_idx].len())
            } else {
                frame.slot_cands[slot_idx].len()
            };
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
                    self.stack.push(ExactCoverFrame {
                        depth: depth + 1,
                        slot_idx: best_next_slot,
                        next_idx: 0,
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

            let limit = if depth == 0 {
                root_end.min(frame.slot_cands[slot_idx].len())
            } else {
                frame.slot_cands[slot_idx].len()
            };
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
                    self.stack.push(ExactCoverFrame {
                        depth: depth + 1,
                        slot_idx: best_next_slot,
                        next_idx: 0,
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

    fn evaluate_leaf(&mut self) {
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
                        return;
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
                    return;
                }
            }
        }

        // Disassemble using cached or on-demand `RotationOffsets` (zero heap allocation via swap
        // when cached; bounded lazy cache when pattern sets are very large).
        let (shifts, level) = if self.options.disassemble_only {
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
            let maybe_sh = self.disasm.disassemble(
                &self.direct_analysis,
                &self.direct_placements,
                self.slot_count,
                &mut dummy_stats,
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
                return;
            };
            self.stats.valid_disassemblable += 1;
            let lvl = shift_level_from_entries(&sh);
            (sh, lvl)
        } else {
            (
                vec![ShiftEntry {
                    delta: Int3D::ZERO,
                    pieces: Vec::new(),
                    camera: None,
                }],
                0,
            )
        };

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

        if level > self.stats.best_level {
            self.stats.best_level = level;
        }
        let move_count = shifts.len().saturating_sub(1);
        if move_count > self.stats.best_moves {
            self.stats.best_moves = move_count;
        }
        // Fast-reject candidates that cannot enter the top-N retained list BEFORE allocating a
        // full `VoxelGrid` or computing fallback dedup keys (keeps memory strictly bounded!).
        let need_fallback_dedup = self.options.deduplicate && !self.use_fast_dedup;
        let cap = self.options.max_saved.max(1);
        let rank = (level, shifts.len());
        if self.options.disassemble_only && level < self.options.min_move_level {
            return;
        }
        if rank <= self.min_retain_rank {
            return;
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
                return;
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
        if !self.maybe_verify_uniqueness(&mut sol, level) {
            return;
        }
        let final_level = first_piece_shift_level(&sol);
        if final_level > self.stats.best_level {
            self.stats.best_level = final_level;
        }
        let final_moves = sol.shifts.len().saturating_sub(1);
        if final_moves > self.stats.best_moves {
            self.stats.best_moves = final_moves;
        }

        self.solutions.push(sol);
        self.solutions.sort_by(|a, b| {
            let ka = (first_piece_shift_level(a), a.shifts.len());
            let kb = (first_piece_shift_level(b), b.shifts.len());
            kb.cmp(&ka)
        });
        if self.solutions.len() > cap {
            self.solutions.truncate(cap);
        }
        if self.solutions.len() >= cap {
            if let Some(last) = self.solutions.last() {
                self.min_retain_rank = (first_piece_shift_level(last), last.shifts.len());
            }
        }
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

fn make_slot_pattern(
    max: Int3D,
    fixed: &[usize],
    kept_ov: &[usize],
    ov_index: &[u32],
    words: usize,
    precompute_ro: bool,
) -> SlotPattern {
    let mut bits = vec![0u64; words];
    for &off in kept_ov {
        let bi = ov_index[off] as usize;
        bits[bi / 64] |= 1u64 << (bi % 64);
    }
    let bit0 = bits[0];
    let bit_count = kept_ov.len();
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
        {
            out.push(make_slot_pattern(
                max,
                fixed,
                &kept_ov,
                ov_index,
                words,
                precompute_ro,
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
        out.push(make_slot_pattern(
            max,
            fixed,
            &kept_ov,
            ov_index,
            words,
            precompute_ro,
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
                            if nx < 0 || nx >= max.x || ny < 0 || ny >= max.y || nz < 0 || nz >= max.z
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
            let target_len = (state.piece_voxels[si].len() + extra_target).max(options.min_piece_voxels);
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
            if !options.require_connected
                || is_connected_offsets(
                    max,
                    &state.piece_voxels[si],
                    &[],
                    &mut state.occ_buf,
                    &mut state.conn_queue,
                    &mut state.conn_stamp,
                )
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

fn shift_level_from_entries(shifts: &[ShiftEntry]) -> usize {
    let mut level = 0usize;
    for sh in shifts.iter().skip(1) {
        level += 1;
        if sh.pieces.len() == 1
            && (sh.delta.x.abs() >= 20 || sh.delta.y.abs() >= 20 || sh.delta.z.abs() >= 20)
        {
            return level;
        }
    }
    level
}

/// Fast canonical key for deduplicating generated assemblies regardless of piece numbering
/// (checks all 24 proper rotations and sorts normalized piece shapes).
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
                min_x = min_x.min(np.x);
                min_y = min_y.min(np.y);
                min_z = min_z.min(np.z);
                rpts.push((np.x, np.y, np.z));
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
    best.unwrap_or_default()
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

        // A tight notchable limit should cleanly reject with an informative error.
        let tight = GeneratorOptions {
            max_notchable_combinations: 1_000,
            ..Default::default()
        };
        let err = match IncrementalGenerator::new(&puzzle, tight) {
            Ok(_) => panic!("expected tight notchable limit to fail"),
            Err(e) => e,
        };
        assert!(
            err.contains("notchable combinations"),
            "unexpected error: {err}"
        );

        // Raising max_notchable_combinations (>4,096 exercises lazy RotationOffsets caching)
        // and max_empty_voxels (>32) succeeds and steps cleanly.
        let raised = GeneratorOptions {
            outer_limits: false,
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
}
