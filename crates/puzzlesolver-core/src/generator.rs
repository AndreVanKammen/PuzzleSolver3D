use std::collections::HashSet;
use std::hash::{BuildHasher, Hasher};

use crate::analysis::{AnalysisResult, AnalyzedPiece, RotationOffsets};
use crate::solver::{Disassembler, StepStatus};
use crate::types::{
    do_rot, offset_for_max, xyz_from_offset, Int3D, PiecePlacement, Puzzle, PuzzleSolution,
    PuzzleStats, ShiftEntry, VoxelGrid, MAX_PIECES,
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
            allow_empty: false,
            max_empty_voxels: 0,
            min_piece_voxels: 1,
            min_move_level: 1,
            max_saved: 100,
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
    pub best_level: usize,
    pub best_moves: usize,
    /// Unique disassemblable count indexed by `level.min(15)`.
    pub level_counts: [u64; 16],
    /// Unique disassemblable count indexed by `empty_overlap_voxels.min(32)`.
    pub hole_counts: [u64; 33],
    /// Progress scaled `0..=100_000`.
    pub progress: i32,
    pub elapsed_ms: u64,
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
            best_level: 0,
            best_moves: 0,
            level_counts: [0; 16],
            hole_counts: [0; 33],
            progress: 0,
            elapsed_ms: 0,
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
struct FirstMoveTask {
    s_slots: Vec<usize>,
    ns_slots: Vec<usize>,
    s_target: u64,
    ns_target: u64,
    /// Cached exact-cover pattern index combos for `s_slots` and `ns_slots`.
    s_combos: Vec<Vec<usize>>,
    ns_combos: Vec<Vec<usize>>,
    s_idx: usize,
    ns_idx: usize,
    initialized: bool,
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
    /// Optional first-move closure task list (replaces naive backtracking when active).
    first_move_tasks: Option<Vec<FirstMoveTask>>,
    fm_task_idx: usize,
    fm_task_end: usize,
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
    /// Cached `(level, shifts.len())` of the worst retained solution once `solutions.len() == max_saved`.
    worst_saved_rank: (usize, usize),
    /// Reusable `AnalysisResult` shell for zero-allocation disassembly checks.
    direct_analysis: AnalysisResult,
    direct_placements: Vec<PiecePlacement>,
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
        let mut slot_patterns: Vec<Vec<SlotPattern>> = Vec::with_capacity(slot_count);
        let mut slot_ov_mask0 = vec![0u64; slot_count];
        let mut rng = Rng::new(options.seed);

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

            let mut pats = build_slot_patterns(
                max,
                &slot_voxels[si],
                &fixed,
                &rem,
                &ov_index,
                ov_words,
                &options,
            )?;

            if pats.is_empty() {
                return Err(format!(
                    "Placement P{} has no valid piece patterns with the selected constraints.",
                    si + 1
                ));
            }
            if options.randomized {
                rng.shuffle(&mut pats);
            }
            slot_fixed.push(fixed);
            slot_patterns.push(pats);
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

        let all_cands: Vec<Vec<usize>> = (0..slot_count)
            .map(|si| (0..slot_patterns[si].len()).collect())
            .collect();

        let max_empty_ov = if options.allow_empty {
            options.max_empty_voxels
        } else {
            0
        };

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
            first_move_tasks,
            fm_task_idx: 0,
            fm_task_end: fm_len,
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
            worst_saved_rank: (0, 0),
            direct_analysis,
            direct_placements,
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
            worst_saved_rank: (0, 0),
            direct_analysis: self.direct_analysis.clone(),
            direct_placements: self.direct_placements.clone(),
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

    /// Merge another shard generator's stats and solutions into `self` (for parallel runs).
    pub fn merge_from(&mut self, other: IncrementalGenerator) {
        self.stats.checked += other.stats.checked;
        self.stats.pruned += other.stats.pruned;
        self.stats.valid_connected += other.stats.valid_connected;
        self.stats.valid_disassemblable += other.stats.valid_disassemblable;
        self.stats.unique_disassemblable += other.stats.unique_disassemblable;
        self.stats.duplicates_skipped += other.stats.duplicates_skipped;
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
                self.worst_saved_rank = (first_piece_shift_level(last), last.shifts.len());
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

    /// Execute up to `max_steps` exact-cover search iterations.
    pub fn step_budget(&mut self, max_steps: usize) -> StepStatus {
        if self.finished {
            return StepStatus::Finished;
        }
        if self.first_move_tasks.is_some() {
            self.step_budget_first_move(max_steps)
        } else if self.single_word {
            self.step_budget_u64(max_steps)
        } else {
            self.step_budget_multi(max_steps)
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
                if let Some(tasks) = self.first_move_tasks.as_mut() {
                    let t = &mut tasks[ti];
                    t.s_combos = s_combos;
                    t.ns_combos = ns_combos;
                    t.s_idx = 0;
                    t.ns_idx = 0;
                    t.initialized = true;
                }
                steps += 1;
            }

            let next_pair = {
                let tasks = self.first_move_tasks.as_mut().unwrap();
                let t = &mut tasks[ti];
                if t.s_combos.is_empty() || t.ns_combos.is_empty() || t.s_idx >= t.s_combos.len() {
                    None
                } else {
                    let si = t.s_idx;
                    let ni = t.ns_idx;
                    t.ns_idx += 1;
                    if t.ns_idx >= t.ns_combos.len() {
                        t.ns_idx = 0;
                        t.s_idx += 1;
                    }
                    Some((si, ni))
                }
            };

            let Some((si, ni)) = next_pair else {
                self.fm_task_idx += 1;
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
                    t.s_idx as f64 / t.s_combos.len() as f64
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

        // Disassemble using precomputed `RotationOffsets` (zero heap allocation via swap!).
        let (shifts, level) = if self.options.disassemble_only {
            for si in 0..self.slot_count {
                let pi = self.chosen[si];
                let ro = self.slot_patterns[si][pi].ro.take();
                self.direct_analysis.pieces[si].block_count =
                    ro.as_ref().map_or(0, |r| r.offsets.len());
                self.direct_analysis.pieces[si].rotations[0] = ro;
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
                self.slot_patterns[si][pi].ro =
                    self.direct_analysis.pieces[si].rotations[0].take();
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
        // Only allocate full VoxelGrid for retained/unique solutions (or fallback dedup).
        let need_fallback_dedup = self.options.deduplicate && !self.use_fast_dedup;
        let cap = self.options.max_saved.max(1);
        let rank = (level, shifts.len());
        if !need_fallback_dedup {
            if self.options.disassemble_only && level < self.options.min_move_level {
                return;
            }
            if self.solutions.len() >= cap && rank <= self.worst_saved_rank {
                return;
            }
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

        // Fallback dedup when fast_rot wasn't complete/applicable.
        if need_fallback_dedup {
            let key = canonical_piece_set_key(&sol_grid, self.slot_count);
            if !self.seen_keys.insert(key) {
                self.stats.duplicates_skipped += 1;
                return;
            }
            if self.options.disassemble_only {
                self.stats.unique_disassemblable += 1;
            }
        }
        if self.options.disassemble_only && level < self.options.min_move_level {
            return;
        }
        if self.solutions.len() >= cap && rank <= self.worst_saved_rank {
            return;
        }

        let placements: Vec<PiecePlacement> = (0..self.slot_count)
            .map(|_| PiecePlacement {
                offset: 0,
                rotation: 0,
            })
            .collect();
        let sol = PuzzleSolution::new(sol_grid, placements, shifts);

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
                self.worst_saved_rank = (first_piece_shift_level(last), last.shifts.len());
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
                    s_idx: 0,
                    ns_idx: 0,
                    initialized: false,
                });
            }
        }
    }

    Some(tasks)
}

fn make_slot_pattern(
    max: Int3D,
    fixed: &[usize],
    kept_ov: &[usize],
    ov_index: &[u32],
    words: usize,
) -> SlotPattern {
    let mut bits = vec![0u64; words];
    let mut g = VoxelGrid::new(max);
    for &off in fixed {
        g.data[off] = 1;
    }
    for &off in kept_ov {
        g.data[off] = 1;
        let bi = ov_index[off] as usize;
        bits[bi / 64] |= 1u64 << (bi % 64);
    }
    let bit0 = bits[0];
    let bit_count = kept_ov.len();
    let ro = RotationOffsets::new(&g, max, 0, 0);
    SlotPattern {
        bits,
        bit0,
        bit_count,
        ro: Some(ro),
    }
}

/// Build all valid piece patterns for a single placement slot as packed bitmasks over `ov_offsets`.
fn build_slot_patterns(
    max: Int3D,
    slot_voxels: &[usize],
    fixed: &[usize],
    rem: &[usize],
    ov_index: &[u32],
    ov_words: usize,
    options: &GeneratorOptions,
) -> Result<Vec<SlotPattern>, String> {
    let words = ov_words.max(1);
    let total = VoxelGrid::calc_size(max);

    if options.notchable_only {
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
            let mut t0_vals: Vec<i16> = s_vox.iter().map(|&(_, p)| coord(p, t0)).collect();
            t0_vals.sort_unstable();
            t0_vals.dedup();
            let mut t1_vals: Vec<i16> = s_vox.iter().map(|&(_, p)| coord(p, t1)).collect();
            t1_vals.sort_unstable();
            t1_vals.dedup();

            let mut cuts: Vec<u32> = Vec::new();
            let rem_bit = |off: usize| -> Option<usize> { s_rem.iter().position(|&r| r == off) };

            for &face_v1 in &[t1_vals[0], t1_vals[t1_vals.len() - 1]] {
                let mut mask = 0u32;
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
                                mask |= 1u32 << bi;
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
                let mut mask = 0u32;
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
                                mask |= 1u32 << bi;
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

            let mut valid_miss = vec![0u32];
            for &c in &cuts {
                let len = valid_miss.len();
                for i in 0..len {
                    let m = valid_miss[i] | c;
                    if !valid_miss.contains(&m) {
                        valid_miss.push(m);
                    }
                }
            }

            let mut kept_opts = Vec::with_capacity(valid_miss.len());
            for miss_mask in valid_miss {
                let mut kept = Vec::new();
                for (bi, &off) in s_rem.iter().enumerate() {
                    if (miss_mask & (1u32 << bi)) == 0 {
                        kept.push(off);
                    }
                }
                kept_opts.push(kept);
            }
            slice_choices.push(kept_opts);
        }

        let mut out = Vec::new();
        let mut prod_est = 1usize;
        for sc in &slice_choices {
            prod_est = prod_est.saturating_mul(sc.len());
            if prod_est > 65_536 {
                return Err(
                    "Placement slot has too many notchable combinations (>65,536). Shrink or split the placement."
                        .to_string(),
                );
            }
        }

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
                out.push(make_slot_pattern(max, fixed, &kept_ov, ov_index, words));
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
        return Ok(out);
    }

    if rem.len() > 14 {
        return Err(format!(
            "A placement slot has {} removable overlap voxels (max 14 with Notchable off). Turn on 'Notchable only' or shrink the overlap.",
            rem.len()
        ));
    }

    let mut out = Vec::new();
    let mut occ_buf = vec![0u32; total];
    let mut queue = Vec::with_capacity(slot_voxels.len());
    let mut stamp = 0u32;
    let total_masks = 1usize << rem.len();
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
        out.push(make_slot_pattern(max, fixed, &kept_ov, ov_index, words));
    }
    Ok(out)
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
