use std::collections::HashSet;
use std::hash::{BuildHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

use crate::analysis::{
    analyze_puzzle_cancellable, AnalysisError, AnalysisResult, RotationOffsets,
};
use crate::types::{
    disassembly_level_of_shifts, offset_for_max, xyz_from_offset, Int3D, PiecePlacement, Puzzle,
    PuzzleSolution, PuzzleStats, ShiftEntry, SolveOptions, VoxelGrid, MAX_MOVES_PER_PIECE,
    MAX_PIECES, OUT_OF_PUZ_POS,
};

/// Default number of easiest (fewest-move) solutions retained in interactive UI mode.
pub const DEFAULT_MAX_EASIEST_SOLUTIONS: usize = 50;
/// Default number of hardest (most-move) solutions retained in interactive UI mode.
pub const DEFAULT_MAX_HARDEST_SOLUTIONS: usize = 50;
/// Default total cap for retained solutions in interactive UI mode (`50` easiest + `50` hardest).
pub const DEFAULT_MAX_SAVED_SOLUTIONS: usize =
    DEFAULT_MAX_EASIEST_SOLUTIONS + DEFAULT_MAX_HARDEST_SOLUTIONS;

/// Retention limits for `SolutionCollector`: keeps up to `easiest` fewest-move solutions and up to
/// `hardest` most-move solutions, without duplicating a solution across both buckets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SolutionLimits {
    pub easiest: usize,
    pub hardest: usize,
}

impl Default for SolutionLimits {
    fn default() -> Self {
        Self {
            easiest: DEFAULT_MAX_EASIEST_SOLUTIONS,
            hardest: DEFAULT_MAX_HARDEST_SOLUTIONS,
        }
    }
}

impl SolutionLimits {
    pub const fn new(easiest: usize, hardest: usize) -> Self {
        Self { easiest, hardest }
    }

    pub const fn total(self) -> usize {
        self.easiest.saturating_add(self.hardest)
    }
}

#[inline]
fn shifts_difficulty_key(shifts: &[ShiftEntry], grid_max: Int3D) -> (usize, usize) {
    (
        shifts.len(),
        disassembly_level_of_shifts(shifts, grid_max).first_separation,
    )
}

/// Difficulty ordering key for a solution: total move count first, then official separation level.
#[inline]
pub fn solution_difficulty_key(sol: &PuzzleSolution) -> (usize, usize) {
    shifts_difficulty_key(&sol.shifts, sol.grid.max)
}

/// Fast non-cryptographic hasher (FxHash-style) for short integer BFS/dedup keys.
#[derive(Clone, Copy, Default)]
struct FxBuildHasher;

impl BuildHasher for FxBuildHasher {
    type Hasher = FxHasher;
    #[inline]
    fn build_hasher(&self) -> FxHasher {
        FxHasher(0)
    }
}

struct FxHasher(u64);

const FX_K: u64 = 0x517c_c1b7_2722_0a95;

impl FxHasher {
    #[inline]
    fn add_to_hash(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(FX_K);
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        while bytes.len() >= 8 {
            let word = u64::from_ne_bytes(bytes[..8].try_into().unwrap());
            self.add_to_hash(word);
            bytes = &bytes[8..];
        }
        if bytes.len() >= 4 {
            let word = u32::from_ne_bytes(bytes[..4].try_into().unwrap()) as u64;
            self.add_to_hash(word);
            bytes = &bytes[4..];
        }
        if bytes.len() >= 2 {
            let word = u16::from_ne_bytes(bytes[..2].try_into().unwrap()) as u64;
            self.add_to_hash(word);
            bytes = &bytes[2..];
        }
        if !bytes.is_empty() {
            self.add_to_hash(bytes[0] as u64);
        }
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.add_to_hash(i);
    }

    #[inline]
    fn write_i16(&mut self, i: i16) {
        self.add_to_hash(i as u16 as u64);
    }
}

#[derive(Debug, Clone)]
pub struct SolveReport {
    pub analysis: AnalysisResult,
    pub stats: PuzzleStats,
    pub solutions: Vec<PuzzleSolution>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepStatus {
    Running,
    Finished,
}

/// Packed bitboard representation of a single candidate piece placement (`TPieceBitInfo`).
struct PieceBitInfo {
    /// 1-based canonical index in `sorted_indices` (`FromPieceNr`).
    from_piece_nr: u16,
    /// 0-based index within that piece's `placements` vector.
    place_idx: u16,
    /// Bitset over `0..nr_of_bits` packed into `u64` words.
    bits: Vec<u64>,
}

struct ScanFrame {
    depth: usize,
    piece_mask: u64,
    candidates: Vec<usize>,
    count_to: usize,
    next_mo_idx: usize,
    placed_cand: Option<(usize, u16)>,
}

/// Assembled candidate ready for (potentially parallel) disassembly checking.
#[derive(Debug, Clone)]
pub struct AssemblyCandidate {
    pub grid: VoxelGrid,
    pub placements: Vec<PiecePlacement>,
}

/// Reusable disassembly solver instance (one per worker thread) that preserves internal
/// BFS buffers across calls to avoid repeated heap allocations.
pub struct DisassemblyWorker {
    inner: Disassembler,
}

impl Default for DisassemblyWorker {
    fn default() -> Self {
        Self::new()
    }
}

impl DisassemblyWorker {
    pub fn new() -> Self {
        Self {
            inner: Disassembler::new(),
        }
    }

    pub fn disassemble(
        &mut self,
        analysis: &AnalysisResult,
        placements: &[PiecePlacement],
        piece_count: usize,
        stats: &mut PuzzleStats,
    ) -> Option<Vec<ShiftEntry>> {
        self.inner
            .disassemble_cancellable(analysis, placements, piece_count, stats, None)
    }

    pub fn disassemble_cancellable(
        &mut self,
        analysis: &AnalysisResult,
        placements: &[PiecePlacement],
        piece_count: usize,
        stats: &mut PuzzleStats,
        cancel: Option<&AtomicBool>,
    ) -> Option<Vec<ShiftEntry>> {
        self.inner
            .disassemble_cancellable(analysis, placements, piece_count, stats, cancel)
    }
}

/// Deduplicates solutions (48 octahedral symmetries + relabeling via `O(1)` canonical hash set)
/// and optionally retains only the `easiest` fewest-move and `hardest` most-move solutions.
pub struct SolutionCollector {
    allow_doubles: bool,
    save_solutions: bool,
    piece_count: usize,
    limits: Option<SolutionLimits>,
    /// Optional symmetry filter `(rot, mirrored)` that preserve the fixed cage; `None` = all 48.
    cage_symmetries: Option<Vec<(u8, bool)>>,
    seen_keys: HashSet<Box<[u8]>, FxBuildHasher>,
    pub solutions: Vec<PuzzleSolution>,
    pub newly_found: Vec<PuzzleSolution>,
    dirty: bool,
}

impl SolutionCollector {
    pub fn new(
        options: SolveOptions,
        piece_count: usize,
        max_saved: Option<usize>,
    ) -> Self {
        Self::with_limits(
            options,
            piece_count,
            max_saved.map(|n| SolutionLimits::new(n, 0)),
        )
    }

    pub fn with_limits(
        options: SolveOptions,
        piece_count: usize,
        limits: Option<SolutionLimits>,
    ) -> Self {
        Self {
            allow_doubles: options.allow_doubles,
            save_solutions: options.save_solutions,
            piece_count,
            limits,
            cage_symmetries: None,
            seen_keys: HashSet::with_hasher(FxBuildHasher),
            solutions: Vec::new(),
            newly_found: Vec::new(),
            dirty: false,
        }
    }

    /// Restrict solution symmetry deduplication to octahedral symmetries that preserve `cage`.
    pub fn with_cage(mut self, cage: Option<&VoxelGrid>) -> Self {
        self.cage_symmetries = cage.map(compute_grid_octahedral_symmetries);
        self
    }

    /// Restrict solution symmetry deduplication to octahedral symmetries that preserve both
    /// `cage` (occupancy) and `result_colors` (exact color values).
    pub fn with_constraints(
        mut self,
        cage: Option<&VoxelGrid>,
        result_colors: Option<&VoxelGrid>,
    ) -> Self {
        self.cage_symmetries = match (cage, result_colors) {
            (None, None) => None,
            (Some(cg), None) => Some(compute_grid_octahedral_symmetries(cg)),
            (None, Some(rc)) => Some(compute_color_grid_octahedral_symmetries(rc)),
            (Some(cg), Some(rc)) => {
                let cg_syms = compute_grid_octahedral_symmetries(cg);
                let rc_syms = compute_color_grid_octahedral_symmetries(rc);
                let mut both: Vec<(u8, bool)> = cg_syms
                    .into_iter()
                    .filter(|s| rc_syms.contains(s))
                    .collect();
                if both.is_empty() {
                    both.push((0, false));
                }
                Some(both)
            }
        };
        self
    }

    pub fn set_max_saved(&mut self, max_saved: Option<usize>) {
        self.limits = max_saved.map(|n| SolutionLimits::new(n, 0));
    }

    pub fn set_limits(&mut self, limits: Option<SolutionLimits>) {
        self.limits = limits;
    }

    /// Returns `true` when retention limits are configured and the solution list has already
    /// reached its capacity (`limits.total()`).
    #[inline]
    pub fn is_full(&self) -> bool {
        self.limits.is_some_and(|l| self.solutions.len() >= l.total())
    }

    pub fn record(
        &mut self,
        sol_grid: VoxelGrid,
        placements: Vec<PiecePlacement>,
        shifts: Vec<ShiftEntry>,
        stats: &mut PuzzleStats,
    ) {
        if !self.save_solutions {
            stats.solutions_disassembled += 1;
            return;
        }
        if !self.allow_doubles {
            let key = canonical_solution_key(
                &sol_grid,
                self.piece_count,
                self.cage_symmetries.as_deref(),
            );
            if !self.seen_keys.insert(key) {
                return;
            }
        }
        stats.solutions_disassembled += 1;

        if let Some(limits) = self.limits {
            let cap = limits.total();
            if cap == 0 {
                return;
            }
            // When solving without disassembly (`shifts.is_empty()`), every assembly has identical
            // difficulty `(0, 0, 0)`. Once the saved list is full, stop trying to rank/insert and
            // just count.
            if shifts.is_empty() && self.solutions.len() >= cap {
                return;
            }
            let key = shifts_difficulty_key(&shifts, sol_grid.max);
            if self.solutions.len() < cap {
                let sol = PuzzleSolution::new(sol_grid, placements, shifts);
                let insert_at = self
                    .solutions
                    .partition_point(|existing| solution_difficulty_key(existing) <= key);
                self.solutions.insert(insert_at, sol);
                self.dirty = true;
            } else {
                let easiest = limits.easiest;
                let hardest = limits.hardest;
                if easiest > 0 && key < solution_difficulty_key(&self.solutions[easiest - 1]) {
                    let sol = PuzzleSolution::new(sol_grid, placements, shifts);
                    let insert_at = self.solutions[..easiest]
                        .partition_point(|existing| solution_difficulty_key(existing) <= key);
                    self.solutions.insert(insert_at, sol);
                    self.solutions.remove(easiest);
                    self.dirty = true;
                } else if hardest > 0 && key > solution_difficulty_key(&self.solutions[easiest]) {
                    let sol = PuzzleSolution::new(sol_grid, placements, shifts);
                    let rel = self.solutions[easiest..]
                        .partition_point(|existing| solution_difficulty_key(existing) < key);
                    self.solutions.insert(easiest + rel, sol);
                    self.solutions.remove(easiest);
                    self.dirty = true;
                }
            }
        } else {
            let sol = PuzzleSolution::new(sol_grid, placements, shifts);
            self.newly_found.push(sol.clone());
            self.solutions.push(sol);
            self.dirty = true;
        }
    }

    pub fn take_snapshot(&mut self) -> Option<Vec<PuzzleSolution>> {
        if self.dirty {
            self.dirty = false;
            Some(self.solutions.clone())
        } else {
            None
        }
    }

    pub fn drain_new(&mut self) -> Vec<PuzzleSolution> {
        std::mem::take(&mut self.newly_found)
    }
}

/// Cooperative, explicit-stack solver that can be driven incrementally on a background
/// thread (native) or per animation frame (WebAssembly) without blocking the UI.
pub struct IncrementalSolver {
    options: SolveOptions,
    piece_count: usize,
    pub analysis: AnalysisResult,
    all_placements: Vec<PieceBitInfo>,
    all_piece_counts: [usize; MAX_PIECES + 1],
    solution_bits: Vec<u64>,
    pre_filler_bits: Vec<u64>,
    filler_scratch: Vec<u64>,
    num_words: usize,
    chosen: Vec<usize>,
    stack: Vec<ScanFrame>,
    disasm: Disassembler,
    collector: SolutionCollector,
    defer_disassembly: bool,
    pending_assemblies: Vec<AssemblyCandidate>,
    scan_count: u64,
    pub stats: PuzzleStats,
    pub solutions: Vec<PuzzleSolution>,
    pub newly_found: Vec<PuzzleSolution>,
    finished: bool,
}

impl IncrementalSolver {
    pub fn new(puzzle: &Puzzle) -> Result<Self, AnalysisError> {
        Self::new_with_cancel(puzzle, None)
    }

    pub fn new_with_cancel(
        puzzle: &Puzzle,
        cancel: Option<&AtomicBool>,
    ) -> Result<Self, AnalysisError> {
        let analysis = analyze_puzzle_cancellable(puzzle, cancel)?;
        let piece_count = puzzle.pieces.len();

        let nr_of_bits = analysis.result_offsets.len();
        let num_words = (nr_of_bits + 63) / 64;
        let total_grid_size = VoxelGrid::calc_size(analysis.result_max);
        let mut offset_to_bit = vec![0usize; total_grid_size];
        for (bit, &off) in analysis.result_offsets.iter().enumerate() {
            offset_to_bit[off as usize] = bit;
        }

        let mut all_piece_counts = [0usize; MAX_PIECES + 1];
        let mut all_placements: Vec<PieceBitInfo> = Vec::new();

        for (sorted_pos, &orig_idx) in analysis.sorted_indices.iter().enumerate() {
            let piece = &analysis.pieces[orig_idx];
            if piece.group_count == 0 {
                continue;
            }
            let from_piece_nr = (sorted_pos + 1) as u16;
            all_piece_counts[from_piece_nr as usize] = piece.group_count;

            for (pl_idx, pl) in piece.placements.iter().enumerate() {
                let Some(ref ro) = piece.rotations[pl.rotation as usize] else {
                    continue;
                };
                let mut bits = vec![0u64; num_words];
                for &rel_off in &ro.offsets {
                    let bit = offset_to_bit[pl.offset as usize + rel_off as usize];
                    bits[bit / 64] |= 1u64 << (bit % 64);
                }
                all_placements.push(PieceBitInfo {
                    from_piece_nr,
                    place_idx: pl_idx as u16,
                    bits,
                });
            }
        }

        let mut solution_bits = vec![!0u64; num_words];
        for bit in 0..nr_of_bits {
            solution_bits[bit / 64] &= !(1u64 << (bit % 64));
        }

        let pre_filler_bits = if analysis.empty_room == 0 {
            vec![0u64; num_words]
        } else {
            let mut pf = vec![!0u64; num_words];
            for &off in &analysis.edge_offsets {
                let bit = offset_to_bit[off as usize];
                pf[bit / 64] &= !(1u64 << (bit % 64));
            }
            pf
        };

        let mut initial_piece_mask = !0u64;
        for sorted_pos in 0..piece_count {
            let from_piece_nr = sorted_pos + 1;
            if all_piece_counts[from_piece_nr] > 0 {
                initial_piece_mask &= !(1u64 << from_piece_nr);
            }
        }

        let initial_indices: Vec<usize> = (0..all_placements.len()).collect();
        let collector = SolutionCollector::new(puzzle.options, piece_count, None).with_constraints(
            analysis.cage_ro.as_ref().map(|ro| &ro.rot_grid),
            analysis.result_colors.as_ref(),
        );
        let mut solver = Self {
            options: puzzle.options,
            piece_count,
            analysis,
            all_placements,
            all_piece_counts,
            solution_bits,
            pre_filler_bits,
            filler_scratch: vec![0u64; num_words],
            num_words,
            chosen: Vec::with_capacity(piece_count),
            stack: Vec::with_capacity(piece_count + 1),
            disasm: Disassembler::new(),
            collector,
            defer_disassembly: false,
            pending_assemblies: Vec::new(),
            scan_count: 0,
            stats: PuzzleStats::default(),
            solutions: Vec::new(),
            newly_found: Vec::new(),
            finished: false,
        };

        if let Some(frame) = solver.push_frame(0, initial_piece_mask, &initial_indices, 0, 0) {
            solver.stack.push(frame);
        } else {
            solver.stats.total_piece_checked += solver.scan_count;
            solver.scan_count = 0;
            solver.stats.progress = 100_000;
            solver.finished = true;
        }
        Ok(solver)
    }

    /// Cap how many solutions are kept in memory (retaining the fewest-move solutions).
    /// `stats.solutions_disassembled` continues counting all unique disassemblable solutions.
    pub fn with_max_saved_solutions(mut self, max_saved: Option<usize>) -> Self {
        self.collector.set_max_saved(max_saved);
        self
    }

    /// Cap how many solutions are kept in memory using separate easiest and hardest buckets.
    /// `stats.solutions_disassembled` continues counting all unique disassemblable solutions.
    pub fn with_solution_limits(mut self, limits: Option<SolutionLimits>) -> Self {
        self.collector.set_limits(limits);
        self
    }

    /// When enabled, `step_budget` only performs assembly search and buffers assembled candidates
    /// for callers to drain via `drain_pending_assemblies()` and disassemble on a worker pool.
    pub fn with_defer_disassembly(mut self, defer: bool) -> Self {
        self.defer_disassembly = defer;
        self
    }

    pub fn drain_pending_assemblies(&mut self) -> Vec<AssemblyCandidate> {
        std::mem::take(&mut self.pending_assemblies)
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn drain_new_solutions(&mut self) -> Vec<PuzzleSolution> {
        std::mem::take(&mut self.newly_found)
    }

    /// When `max_saved_solutions` is set, returns a fresh sorted snapshot only if the top-N set
    /// changed since the last call.
    pub fn take_solutions_snapshot(&mut self) -> Option<Vec<PuzzleSolution>> {
        self.collector.take_snapshot()
    }

    fn push_frame(
        &mut self,
        depth: usize,
        prev_piece_mask: u64,
        prev_candidates: &[usize],
        mut remove_piece_nr: u16,
        copy_from: usize,
    ) -> Option<ScanFrame> {
        if remove_piece_nr != 0 && self.all_piece_counts[remove_piece_nr as usize] > 0 {
            remove_piece_nr = 0;
        }
        let mut piece_mask = prev_piece_mask;
        if remove_piece_nr != 0 {
            piece_mask |= 1u64 << remove_piece_nr;
        }

        let slice = if copy_from > 0 {
            if copy_from >= prev_candidates.len() {
                self.stats.total_piece_checked += self.scan_count;
                self.stats.total_piece_backtrack += 1;
                self.scan_count = 0;
                return None;
            }
            &prev_candidates[copy_from..]
        } else {
            prev_candidates
        };

        self.scan_count += slice.len() as u64;

        self.filler_scratch.fill(0);
        let mut piece_set_bits = piece_mask;
        let mut next_candidates = Vec::with_capacity(slice.len());

        for &idx in slice {
            let info = &self.all_placements[idx];
            if info.from_piece_nr == remove_piece_nr {
                continue;
            }
            let mut fits = true;
            for w in 0..self.num_words {
                if (self.solution_bits[w] & info.bits[w]) != 0 {
                    fits = false;
                    break;
                }
            }
            if !fits {
                continue;
            }
            for w in 0..self.num_words {
                self.filler_scratch[w] |= info.bits[w];
            }
            piece_set_bits |= 1u64 << info.from_piece_nr;
            next_candidates.push(idx);
        }

        let coverage_ok = (0..self.num_words).all(|w| {
            (self.solution_bits[w] | self.pre_filler_bits[w] | self.filler_scratch[w]) == !0u64
        });
        if !coverage_ok || piece_set_bits != !0u64 || next_candidates.is_empty() {
            self.stats.total_piece_checked += self.scan_count;
            self.stats.total_piece_backtrack += 1;
            self.scan_count = 0;
            return None;
        }

        let mut tail_bits = piece_mask;
        let mut count_to = next_candidates.len();
        for i in (0..next_candidates.len()).rev() {
            let info = &self.all_placements[next_candidates[i]];
            tail_bits |= 1u64 << info.from_piece_nr;
            if tail_bits == !0u64 {
                count_to = i + 1;
                break;
            }
        }

        self.stats.recurse_count_to[depth] = count_to;
        self.stats.total_piece_checked += self.scan_count;
        self.stats.total_piece_fit += count_to as u64;
        self.scan_count = 0;

        Some(ScanFrame {
            depth,
            piece_mask,
            candidates: next_candidates,
            count_to,
            next_mo_idx: 0,
            placed_cand: None,
        })
    }

    fn update_progress(&mut self) {
        let depth = self.stack.last().map_or(0, |f| f.depth + 1);
        let mut max = 1.0f64;
        let mut prog = 0.0f64;
        for d in 0..depth.min(MAX_PIECES) {
            let ct = self.stats.recurse_count_to[d];
            if ct == 0 {
                self.stats.progress = 0;
                return;
            }
            max *= ct as f64;
            let rp = self.stats.recurse_progress[d];
            if rp > 0 {
                prog += ((rp - 1) as f64) / max;
            }
        }
        self.stats.progress = (prog * 100_000.0).clamp(0.0, 99_999.0) as i32;
    }

    /// Execute up to `max_steps` search iterations.
    pub fn step_budget(&mut self, max_steps: usize) -> StepStatus {
        self.step_budget_cancellable(max_steps, None)
    }

    /// Execute up to `max_steps` search iterations, aborting promptly when `cancel` becomes true.
    pub fn step_budget_cancellable(
        &mut self,
        max_steps: usize,
        cancel: Option<&AtomicBool>,
    ) -> StepStatus {
        if self.finished {
            return StepStatus::Finished;
        }

        let mut steps = 0usize;
        while steps < max_steps {
            if (steps & 63) == 0 && cancel.is_some_and(|c| c.load(AtomicOrdering::Relaxed)) {
                break;
            }
            steps += 1;

            let Some(frame) = self.stack.last_mut() else {
                self.stats.total_piece_checked += self.scan_count;
                self.scan_count = 0;
                self.stats.progress = 100_000;
                self.collector.solutions.sort_by_key(solution_difficulty_key);
                self.solutions = self.collector.solutions.clone();
                self.finished = true;
                return StepStatus::Finished;
            };

            // Unwind previously placed candidate from this frame if returning from recursion.
            if let Some((cand_idx, rem)) = frame.placed_cand.take() {
                let bits = &self.all_placements[cand_idx].bits;
                for w in 0..self.num_words {
                    self.solution_bits[w] &= !bits[w];
                }
                self.all_piece_counts[rem as usize] += 1;
                self.chosen.pop();
            }

            if frame.next_mo_idx >= frame.count_to {
                self.stats.recurse_progress[frame.depth] = 1;
                self.stack.pop();
                continue;
            }

            let mo_idx = frame.next_mo_idx;
            frame.next_mo_idx += 1;
            let depth = frame.depth;
            let piece_mask = frame.piece_mask;
            let cand_idx = frame.candidates[mo_idx];
            self.stats.recurse_progress[depth] = mo_idx + 1;

            let p_left = self.piece_count - (depth + 1);
            if p_left == 0 {
                let bits = &self.all_placements[cand_idx].bits;
                let covers_required = (0..self.num_words).all(|w| {
                    (self.solution_bits[w] | self.pre_filler_bits[w] | bits[w]) == !0u64
                });
                if !covers_required {
                    continue;
                }
                self.chosen.push(cand_idx);
                self.on_solution_found(cancel);
                self.chosen.pop();
                if cancel.is_some_and(|c| c.load(AtomicOrdering::Relaxed)) {
                    break;
                }
            } else {
                let bits = &self.all_placements[cand_idx].bits;
                for w in 0..self.num_words {
                    self.solution_bits[w] |= bits[w];
                }
                let rem = self.all_placements[cand_idx].from_piece_nr;
                self.all_piece_counts[rem as usize] -= 1;
                self.chosen.push(cand_idx);
                frame.placed_cand = Some((cand_idx, rem));

                let child = self.push_frame_from_parent(depth, piece_mask, rem, mo_idx + 1);
                if let Some(child) = child {
                    self.stack.push(child);
                }
            }
        }

        self.update_progress();
        if self.collector.limits.is_some() && self.collector.dirty {
            self.solutions = self.collector.solutions.clone();
        }
        StepStatus::Running
    }

    fn push_frame_from_parent(
        &mut self,
        parent_depth: usize,
        prev_piece_mask: u64,
        mut remove_piece_nr: u16,
        copy_from: usize,
    ) -> Option<ScanFrame> {
        if remove_piece_nr != 0 && self.all_piece_counts[remove_piece_nr as usize] > 0 {
            remove_piece_nr = 0;
        }
        let mut piece_mask = prev_piece_mask;
        if remove_piece_nr != 0 {
            piece_mask |= 1u64 << remove_piece_nr;
        }

        let parent_cands = &self.stack[parent_depth].candidates;
        if copy_from >= parent_cands.len() {
            self.stats.total_piece_checked += self.scan_count;
            self.stats.total_piece_backtrack += 1;
            self.scan_count = 0;
            return None;
        }
        let slice = &parent_cands[copy_from..];
        self.scan_count += slice.len() as u64;

        self.filler_scratch.fill(0);
        let mut piece_set_bits = piece_mask;
        let mut next_candidates = Vec::with_capacity(slice.len());

        for &idx in slice {
            let info = &self.all_placements[idx];
            if info.from_piece_nr == remove_piece_nr {
                continue;
            }
            let mut fits = true;
            for w in 0..self.num_words {
                if (self.solution_bits[w] & info.bits[w]) != 0 {
                    fits = false;
                    break;
                }
            }
            if !fits {
                continue;
            }
            for w in 0..self.num_words {
                self.filler_scratch[w] |= info.bits[w];
            }
            piece_set_bits |= 1u64 << info.from_piece_nr;
            next_candidates.push(idx);
        }

        let coverage_ok = (0..self.num_words).all(|w| {
            (self.solution_bits[w] | self.pre_filler_bits[w] | self.filler_scratch[w]) == !0u64
        });
        if !coverage_ok || piece_set_bits != !0u64 || next_candidates.is_empty() {
            self.stats.total_piece_checked += self.scan_count;
            self.stats.total_piece_backtrack += 1;
            self.scan_count = 0;
            return None;
        }

        let mut tail_bits = piece_mask;
        let mut count_to = next_candidates.len();
        for i in (0..next_candidates.len()).rev() {
            let info = &self.all_placements[next_candidates[i]];
            tail_bits |= 1u64 << info.from_piece_nr;
            if tail_bits == !0u64 {
                count_to = i + 1;
                break;
            }
        }

        let depth = parent_depth + 1;
        self.stats.recurse_count_to[depth] = count_to;
        self.stats.total_piece_checked += self.scan_count;
        self.stats.total_piece_fit += count_to as u64;
        self.scan_count = 0;

        Some(ScanFrame {
            depth,
            piece_mask,
            candidates: next_candidates,
            count_to,
            next_mo_idx: 0,
            placed_cand: None,
        })
    }

    fn on_solution_found(&mut self, cancel: Option<&AtomicBool>) {
        self.stats.solutions_assembled += 1;

        // Fast path when solving without disassembly: if solutions aren't being saved or the
        // retention cap is already full and doubles are allowed, count immediately without
        // allocating a viewable `VoxelGrid` or `Vec<PiecePlacement>`.
        if !self.options.disassemble
            && (!self.options.save_solutions
                || (self.options.allow_doubles && self.collector.is_full()))
        {
            self.stats.solutions_disassembled += 1;
            return;
        }

        let (sol_grid, placements) = self.build_viewable_assembly();

        if self.defer_disassembly && self.options.disassemble {
            self.pending_assemblies.push(AssemblyCandidate {
                grid: sol_grid,
                placements,
            });
            return;
        }

        let shifts = if self.options.disassemble {
            let Some(shifts) = self.disasm.disassemble_cancellable(
                &self.analysis,
                &placements,
                self.piece_count,
                &mut self.stats,
                cancel,
            ) else {
                return;
            };
            shifts
        } else {
            Vec::new()
        };

        self.collector
            .record(sol_grid, placements, shifts, &mut self.stats);
        if self.collector.limits.is_none() {
            if let Some(last) = self.collector.solutions.last() {
                self.solutions.push(last.clone());
            }
            if !self.collector.newly_found.is_empty() {
                self.newly_found.extend(self.collector.drain_new());
            }
        }
    }

    fn build_viewable_assembly(&self) -> (VoxelGrid, Vec<PiecePlacement>) {
        let mut grid = self.analysis.empty_board();
        let mut placements = vec![
            PiecePlacement {
                offset: 0,
                rotation: 255,
            };
            self.piece_count
        ];
        let mut used_copies = [0usize; MAX_PIECES + 1];

        for &cand_idx in self.chosen.iter().rev() {
            let info = &self.all_placements[cand_idx];
            let from = info.from_piece_nr as usize;
            let rep_orig_idx = self.analysis.sorted_indices[from - 1];
            let canon_id = self.analysis.pieces[rep_orig_idx].canonical_index;

            // Find the Nth original piece belonging to this canonical group.
            let copy_num = used_copies[from];
            used_copies[from] += 1;
            let orig_idx = self
                .analysis
                .pieces
                .iter()
                .enumerate()
                .filter(|(_, p)| p.canonical_index == canon_id)
                .nth(copy_num)
                .map(|(i, _)| i)
                .expect("duplicate piece group slot out of range");

            let piece = &self.analysis.pieces[orig_idx];
            let pl = piece.placements[info.place_idx as usize];
            placements[orig_idx] = pl;
            if let Some(ref ro) = piece.rotations[pl.rotation as usize] {
                ro.place_in(&mut grid, pl.offset as usize, piece.color);
            }
        }

        // Normalize out-of-result sentinel bytes (255) to empty (0) so consumers/renderers
        // never mistake them for piece voxels.
        for v in &mut grid.data {
            if *v == 255 || *v == 123 {
                *v = 0;
            }
        }

        (grid, placements)
    }
}

/// Precompute all octahedral symmetries `(rot, mirrored)` (out of 48) that preserve exact voxel
/// values (e.g. constraint colors) of `grid`.
fn compute_color_grid_octahedral_symmetries(grid: &VoxelGrid) -> Vec<(u8, bool)> {
    let mut syms = Vec::new();
    for rot in 0..24u8 {
        let rotated = grid.rotated(rot);
        if rotated.max != grid.max {
            continue;
        }
        if rotated.data == grid.data {
            syms.push((rot, false));
        }
        let mirrored = rotated.mirrored(1);
        if mirrored.data == grid.data {
            syms.push((rot, true));
        }
    }
    if syms.is_empty() {
        syms.push((0, false));
    }
    syms
}

/// Precompute all octahedral symmetries `(rot, mirrored)` (out of 48) that map `grid` onto itself.
fn compute_grid_octahedral_symmetries(grid: &VoxelGrid) -> Vec<(u8, bool)> {
    let mut syms = Vec::new();
    for rot in 0..24u8 {
        let rotated = grid.rotated(rot);
        if rotated.max != grid.max {
            continue;
        }
        if rotated
            .data
            .iter()
            .zip(grid.data.iter())
            .all(|(&a, &b)| (a != 0) == (b != 0))
        {
            syms.push((rot, false));
        }
        let mirrored = rotated.mirrored(1);
        if mirrored
            .data
            .iter()
            .zip(grid.data.iter())
            .all(|(&a, &b)| (a != 0) == (b != 0))
        {
            syms.push((rot, true));
        }
    }
    if syms.is_empty() {
        syms.push((0, false));
    }
    syms
}

/// Compute a canonical symmetry- and relabeling-invariant byte key for a solved grid across all
/// allowed octahedral symmetries (all 48 when `allowed_syms` is `None`, or only cage-preserving
/// symmetries when a fixed cage is present).
/// Nibble-packs IDs when `piece_count <= 15` to halve memory usage.
fn canonical_solution_key(
    grid: &VoxelGrid,
    piece_count: usize,
    allowed_syms: Option<&[(u8, bool)]>,
) -> Box<[u8]> {
    let pack4 = piece_count <= 15;
    let out_len = if pack4 {
        (grid.data.len() + 1) / 2
    } else {
        grid.data.len()
    };
    let mut best = vec![0u8; out_len];
    let mut buf = vec![0u8; out_len];
    let mut has_best = false;

    let mut consider = |g: &VoxelGrid| {
        let mut map = [0u8; MAX_PIECES + 1];
        let mut next_id = 1u8;
        if pack4 {
            buf.fill(0);
            for (i, &raw) in g.data.iter().enumerate() {
                let id = if raw > 0 && (raw as usize) <= MAX_PIECES {
                    let m = map[raw as usize];
                    if m == 0 {
                        let assigned = next_id;
                        map[raw as usize] = assigned;
                        next_id += 1;
                        assigned
                    } else {
                        m
                    }
                } else {
                    0
                };
                if (i & 1) == 0 {
                    buf[i >> 1] = id << 4;
                } else {
                    buf[i >> 1] |= id;
                }
            }
        } else {
            for (i, &raw) in g.data.iter().enumerate() {
                buf[i] = if raw > 0 && (raw as usize) <= MAX_PIECES {
                    let m = map[raw as usize];
                    if m == 0 {
                        let assigned = next_id;
                        map[raw as usize] = assigned;
                        next_id += 1;
                        assigned
                    } else {
                        m
                    }
                } else {
                    0
                };
            }
        }
        if !has_best || buf < best {
            std::mem::swap(&mut best, &mut buf);
            has_best = true;
        }
    };

    if let Some(syms) = allowed_syms {
        for &(rot, mirrored) in syms {
            let rotated = if rot == 0 {
                grid.clone()
            } else {
                grid.rotated(rot)
            };
            if rotated.max != grid.max {
                continue;
            }
            if mirrored {
                let m = rotated.mirrored(1);
                consider(&m);
            } else {
                consider(&rotated);
            }
        }
    } else {
        for rot in 0..24u8 {
            let rotated = grid.rotated(rot);
            if rotated.max != grid.max {
                continue;
            }
            consider(&rotated);
            let mirrored = rotated.mirrored(1);
            consider(&mirrored);
        }
    }

    best.into_boxed_slice()
}

/// Pure-Rust port of the Delphi 5 bitboard assembly solver + BFS disassembly solver.
pub fn solve_puzzle(puzzle: &Puzzle) -> Result<SolveReport, AnalysisError> {
    let mut solver = IncrementalSolver::new(puzzle)?;
    while solver.step_budget(usize::MAX / 2) == StepStatus::Running {}
    Ok(SolveReport {
        analysis: solver.analysis,
        stats: solver.stats,
        solutions: solver.solutions,
    })
}

/// Disassemble an arbitrary assembled placement using the BFS rectilinear sliding solver.
pub fn disassemble_solution(
    analysis: &AnalysisResult,
    placements: &[PiecePlacement],
    piece_count: usize,
) -> Option<Vec<ShiftEntry>> {
    let mut stats = PuzzleStats::default();
    let mut disasm = Disassembler::new();
    disasm.disassemble(analysis, placements, piece_count, &mut stats)
}

#[derive(Clone, Copy)]
struct RelKey {
    len: u8,
    deltas: [[i8; 3]; MAX_PIECES],
}

impl PartialEq for RelKey {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len
            && self.deltas[..self.len as usize] == other.deltas[..other.len as usize]
    }
}

impl Eq for RelKey {}

impl Hash for RelKey {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        let slice = &self.deltas[..self.len as usize];
        // Pack 3-byte deltas into fast word writes via byte slice.
        for d in slice {
            let packed = ((d[0] as u8) as u32)
                | (((d[1] as u8) as u32) << 8)
                | (((d[2] as u8) as u32) << 16);
            state.write_u64(packed as u64);
        }
    }
}

#[derive(Clone, Copy)]
struct BfsNode {
    from_idx: usize,
    positions: [Int3D; MAX_PIECES],
    /// Axis (`0..3`) of the move that reached this node, or `255` for the root.
    from_axis: u8,
    /// Canonical anchor-free moving subset mask (`piece1_index` bit is 0) of the move
    /// that reached this node.
    from_s_mask: u64,
}

#[derive(Clone, Copy)]
struct FoundExit {
    move_count: usize,
    from_idx: usize,
    new_pos: [Int3D; MAX_PIECES],
    move_mask: u64,
}

#[derive(Clone, Copy)]
struct PrevNode {
    from_idx: usize,
    piece1_ofs: Int3D,
    /// Relative positions for pieces `piece1_index + 1 .. piece_count` (0 for removed pieces).
    rel_positions: [Int3D; MAX_PIECES],
}

pub(crate) struct Disassembler {
    /// `dist[p1][p2][axis]` (`axis` in `0..3` for X, Y, Z):
    /// `0` = direct contact (moving `p1` toward `+axis` pushes `p2`),
    /// `>0` = free slide gap before collision,
    /// `127` = no collision along that axis.
    dist: [[[i8; 3]; MAX_PIECES]; MAX_PIECES],
    /// Distance piece `p` can move in `+axis` before hitting the immovable cage.
    cage_dist_pos: [[i8; 3]; MAX_PIECES],
    /// Distance piece `p` can move in `-axis` before hitting the immovable cage.
    cage_dist_neg: [[i8; 3]; MAX_PIECES],
    cache_pos: [Int3D; MAX_PIECES],
    cache_pl: [PiecePlacement; MAX_PIECES],
    // Reusable BFS buffers (avoid heap reallocations across thousands of assemblies).
    prev_nodes: Vec<PrevNode>,
    visited: HashSet<RelKey, FxBuildHasher>,
    cur_frontier: Vec<BfsNode>,
    next_frontier: Vec<BfsNode>,
    history: Vec<[Int3D; MAX_PIECES]>,
}

fn all_same_nonzero_group(
    analysis: &AnalysisResult,
    active_list: &[usize],
    active_len: usize,
) -> bool {
    if active_len == 0 {
        return false;
    }
    let g = analysis.pieces[active_list[0]].disasm_group;
    g != 0
        && active_list[1..active_len]
            .iter()
            .all(|&idx| analysis.pieces[idx].disasm_group == g)
}

impl Disassembler {
    pub(crate) fn new() -> Self {
        Self {
            dist: [[[127; 3]; MAX_PIECES]; MAX_PIECES],
            cage_dist_pos: [[127; 3]; MAX_PIECES],
            cage_dist_neg: [[127; 3]; MAX_PIECES],
            cache_pos: [Int3D::new(i16::MIN, i16::MIN, i16::MIN); MAX_PIECES],
            cache_pl: [PiecePlacement {
                offset: u16::MAX,
                rotation: 255,
            }; MAX_PIECES],
            prev_nodes: Vec::with_capacity(256),
            visited: HashSet::with_hasher(FxBuildHasher),
            cur_frontier: Vec::with_capacity(128),
            next_frontier: Vec::with_capacity(128),
            history: Vec::with_capacity(64),
        }
    }

    fn reset_cache(&mut self) {
        self.cache_pos = [Int3D::new(i16::MIN, i16::MIN, i16::MIN); MAX_PIECES];
        self.cache_pl = [PiecePlacement {
            offset: u16::MAX,
            rotation: 255,
        }; MAX_PIECES];
    }

    #[inline]
    fn make_key(
        pos: &[Int3D; MAX_PIECES],
        out: &[bool; MAX_PIECES],
        piece1_index: usize,
        piece_count: usize,
        cage_active: bool,
    ) -> RelKey {
        if cage_active {
            let mut deltas = [[0i8; 3]; MAX_PIECES];
            for t in 0..piece_count {
                if !out[t] {
                    let d = pos[t];
                    deltas[t] = [
                        d.x.clamp(-127, 127) as i8,
                        d.y.clamp(-127, 127) as i8,
                        d.z.clamp(-127, 127) as i8,
                    ];
                }
            }
            return RelKey {
                len: piece_count as u8,
                deltas,
            };
        }
        let anchor = pos[piece1_index];
        let mut deltas = [[0i8; 3]; MAX_PIECES];
        let mut len = 0usize;
        for t in (piece1_index + 1)..piece_count {
            if !out[t] {
                let d = pos[t].sub(anchor);
                deltas[len] = [
                    d.x.clamp(-127, 127) as i8,
                    d.y.clamp(-127, 127) as i8,
                    d.z.clamp(-127, 127) as i8,
                ];
            }
            len += 1;
        }
        RelKey {
            len: len as u8,
            deltas,
        }
    }

    #[inline]
    fn make_rel(
        pos: &[Int3D; MAX_PIECES],
        out: &[bool; MAX_PIECES],
        piece1_index: usize,
        piece_count: usize,
        cage_active: bool,
    ) -> [Int3D; MAX_PIECES] {
        if cage_active {
            let mut rel = [Int3D::ZERO; MAX_PIECES];
            for t in 0..piece_count {
                if !out[t] {
                    rel[t] = pos[t];
                }
            }
            return rel;
        }
        let anchor = pos[piece1_index];
        let mut rel = [Int3D::ZERO; MAX_PIECES];
        for t in (piece1_index + 1)..piece_count {
            if !out[t] {
                rel[t] = pos[t].sub(anchor);
            }
        }
        rel
    }

    pub(crate) fn disassemble(
        &mut self,
        analysis: &AnalysisResult,
        placements: &[PiecePlacement],
        piece_count: usize,
        stats: &mut PuzzleStats,
    ) -> Option<Vec<ShiftEntry>> {
        self.disassemble_cancellable(analysis, placements, piece_count, stats, None)
    }

    pub(crate) fn disassemble_cancellable(
        &mut self,
        analysis: &AnalysisResult,
        placements: &[PiecePlacement],
        piece_count: usize,
        stats: &mut PuzzleStats,
        cancel: Option<&AtomicBool>,
    ) -> Option<Vec<ShiftEntry>> {
        let mut out_of_puzzle = [false; MAX_PIECES];
        let mut sub_move_level = [0u8; MAX_PIECES];
        let mut pieces_remaining = piece_count;
        let mut current_pos = [Int3D::ZERO; MAX_PIECES];
        let mut cage_present = analysis.cage_ro.is_some();
        let mut cage_sub_level = 0u8;
        let mut piece_weights = [1u32; MAX_PIECES];
        for (i, p) in analysis.pieces.iter().enumerate().take(piece_count) {
            piece_weights[i] = p.weight.max(1);
        }

        // If no cage is present and every piece belongs to the same non-zero disassembly group,
        // the entire assembly is already considered complete (BurrTools semantics).
        if !cage_present && piece_count >= 1 {
            let g0 = analysis.pieces[0].disasm_group;
            if g0 != 0
                && analysis.pieces[..piece_count]
                    .iter()
                    .all(|p| p.disasm_group == g0)
            {
                return Some(vec![ShiftEntry {
                    delta: Int3D::ZERO,
                    pieces: Vec::new(),
                    camera: None,
                }]);
            }
        }

        // Fast-fail for immediately locked assemblies (~85-99% of generated candidates):
        // compute initial pairwise distances once and bail before seeding BFS/history if no
        // non-empty proper closed subset can slide even 1 voxel in any of the 6 directions.
        if piece_count > 1 || cage_present {
            self.reset_cache();
            self.update_distance_array(
                analysis,
                placements,
                &current_pos,
                &out_of_puzzle,
                piece_count,
                cage_present,
                stats,
            );
            let mut any_movable = false;
            for angle in [-3i8, -2, -1, 1, 2, 3] {
                if self.has_any_initial_move(angle, piece_count, cage_present) {
                    any_movable = true;
                    break;
                }
            }
            if !any_movable {
                stats.disasm_diag.immediately_locked += 1;
                if stats.disasm_diag.best_removed_count == 0
                    && stats.disasm_diag.best_locked_mask == 0
                {
                    let all_mask = if piece_count == 64 {
                        u64::MAX
                    } else {
                        (1u64 << piece_count) - 1
                    };
                    stats.disasm_diag.best_locked_mask = all_mask;
                    stats.disasm_diag.best_locked_with_cage = cage_present;
                }
                return None;
            }
        } else {
            self.reset_cache();
        }

        self.history.clear();
        self.history.push(current_pos);
        let mut first_wave = true;

        while pieces_remaining > 0 {
            let cage_active = cage_present && cage_sub_level == 0;
            let mut inactive = [false; MAX_PIECES];
            let mut active_list = [0usize; MAX_PIECES];
            let mut active_len = 0usize;
            let mut active_mask = 0u64;
            for i in 0..piece_count {
                inactive[i] = out_of_puzzle[i] || sub_move_level[i] != 0;
                if !inactive[i] {
                    active_list[active_len] = i;
                    active_len += 1;
                    active_mask |= 1u64 << i;
                }
            }
            if active_len == 0 {
                return None;
            }
            let piece1_index = active_list[0];
            let anchor_bit = 1u64 << piece1_index;

            // Single remaining piece in a cage-free sub-assembly (or all remaining active pieces
            // belonging to the same non-zero disassembly group) is considered done.
            // When `cage_active` is true, even a single piece must navigate out of the cage via BFS.
            if !cage_active
                && (active_len == 1 || all_same_nonzero_group(analysis, &active_list, active_len))
            {
                if active_len == 1 {
                    let exit_pos = apply_move_mask(&current_pos, anchor_bit, -3, OUT_OF_PUZ_POS);
                    stats.total_piece_moved += 1;
                    self.history.push(exit_pos);
                    current_pos = exit_pos;
                    out_of_puzzle[piece1_index] = true;
                    pieces_remaining -= 1;
                } else {
                    for &p in &active_list[..active_len] {
                        out_of_puzzle[p] = true;
                    }
                    pieces_remaining -= active_len;
                }
                first_wave = false;
                if pieces_remaining == 0 {
                    for q in 0..piece_count {
                        if sub_move_level[q] != 0 {
                            sub_move_level[q] -= 1;
                            if sub_move_level[q] == 0 {
                                pieces_remaining += 1;
                            }
                        }
                    }
                    if cage_present && cage_sub_level > 0 {
                        cage_sub_level -= 1;
                    }
                }
                continue;
            }

            if !first_wave {
                self.reset_cache();
            }
            first_wave = false;

            self.prev_nodes.clear();
            self.visited.clear();
            self.cur_frontier.clear();
            self.next_frontier.clear();

            // Seed BFS with current state (relative to cage when caged, or piece1_index when free).
            let seed_key = Self::make_key(
                &current_pos,
                &inactive,
                piece1_index,
                piece_count,
                cage_active,
            );
            self.visited.insert(seed_key);
            self.prev_nodes.push(PrevNode {
                from_idx: usize::MAX,
                piece1_ofs: if cage_active {
                    Int3D::ZERO
                } else {
                    current_pos[piece1_index]
                },
                rel_positions: Self::make_rel(
                    &current_pos,
                    &inactive,
                    piece1_index,
                    piece_count,
                    cage_active,
                ),
            });
            self.next_frontier.push(BfsNode {
                from_idx: 0,
                positions: current_pos,
                from_axis: 255,
                from_s_mask: 0,
            });

            let mut found_exit: Option<(usize, usize, bool, [Int3D; MAX_PIECES])> = None;
            let mut tree_depth = 0usize;

            while !self.next_frontier.is_empty() && found_exit.is_none() {
                tree_depth += 1;
                std::mem::swap(&mut self.cur_frontier, &mut self.next_frontier);
                self.next_frontier.clear();

                let mut best_exit: Option<FoundExit> = None;
                let frontier_len = self.cur_frontier.len();

                'expand: for fi in 0..frontier_len {
                    if (fi & 31) == 0 && cancel.is_some_and(|c| c.load(AtomicOrdering::Relaxed)) {
                        return None;
                    }
                    let node = self.cur_frontier[fi];
                    self.update_distance_array(
                        analysis,
                        placements,
                        &node.positions,
                        &inactive,
                        piece_count,
                        cage_active,
                        stats,
                    );

                    for angle in [-3i8, -2, -1, 1, 2, 3] {
                        let axis = (angle.abs() - 1) as usize;

                        // Backward 0-edge BFS from the fixed anchor (the cage when `cage_active`,
                        // otherwise `piece1_index`): any piece that can reach the anchor via 0-gap
                        // pushes can never belong to a moving subset.
                        let (mut reaches_anchor, mut b_frontier) = if cage_active {
                            let mut blocked = 0u64;
                            let mut am = active_mask;
                            while am != 0 {
                                let u = am.trailing_zeros() as usize;
                                am &= am - 1;
                                let hit = if angle > 0 {
                                    self.cage_dist_neg[u][axis]
                                } else {
                                    self.cage_dist_pos[u][axis]
                                };
                                if hit == 0 {
                                    blocked |= 1u64 << u;
                                }
                            }
                            (blocked, blocked)
                        } else {
                            (anchor_bit, anchor_bit)
                        };
                        while b_frontier != 0 && reaches_anchor != active_mask {
                            let target = b_frontier.trailing_zeros() as usize;
                            b_frontier &= b_frontier - 1;
                            let mut rem = active_mask & !reaches_anchor;
                            while rem != 0 {
                                let u = rem.trailing_zeros() as usize;
                                rem &= rem - 1;
                                let hit = if angle > 0 {
                                    self.dist[target][u][axis]
                                } else {
                                    self.dist[u][target][axis]
                                };
                                if hit == 0 {
                                    let bit = 1u64 << u;
                                    reaches_anchor |= bit;
                                    b_frontier |= bit;
                                }
                            }
                        }

                        let cand_mask = active_mask & !reaches_anchor;
                        if cand_mask == 0 {
                            continue;
                        }

                        // Fast path: only 1 unconstrained piece -> unique valid subset `cand_mask`.
                        if (cand_mask & (cand_mask - 1)) == 0 {
                            if self.eval_subset_move(
                                &node,
                                cand_mask,
                                angle,
                                axis,
                                active_mask,
                                active_len,
                                piece1_index,
                                piece_count,
                                &inactive,
                                &piece_weights,
                                cage_active,
                                analysis.result_max,
                                stats,
                                &mut best_exit,
                            ) {
                                break 'expand;
                            }
                            continue;
                        }

                        // Build 0-distance forced-push digraph over `cand_mask` only (guaranteed
                        // to have no 0-edges into `reaches_anchor`) and take transitive closure.
                        let mut cand_list = [0usize; MAX_PIECES];
                        let mut cand_len = 0usize;
                        let mut cm = cand_mask;
                        while cm != 0 {
                            let u = cm.trailing_zeros() as usize;
                            cm &= cm - 1;
                            cand_list[cand_len] = u;
                            cand_len += 1;
                        }

                        let mut reach = [0u64; MAX_PIECES];
                        for idx_u in 0..cand_len {
                            let u = cand_list[idx_u];
                            let mut mask = 1u64 << u;
                            for idx_v in 0..cand_len {
                                let v = cand_list[idx_v];
                                if v == u {
                                    continue;
                                }
                                let hit = if angle > 0 {
                                    self.dist[v][u][axis]
                                } else {
                                    self.dist[u][v][axis]
                                };
                                if hit == 0 {
                                    mask |= 1u64 << v;
                                }
                            }
                            reach[u] = mask;
                        }
                        for idx_k in 0..cand_len {
                            let k = cand_list[idx_k];
                            let rk = reach[k];
                            let kbit = 1u64 << k;
                            for idx_i in 0..cand_len {
                                let i = cand_list[idx_i];
                                if (reach[i] & kbit) != 0 {
                                    reach[i] |= rk;
                                }
                            }
                        }

                        // Compress `cand_list` into distinct SCCs (`u, v` share an SCC iff
                        // `reach[u] == reach[v]`).
                        let mut scc_bits = [0u64; MAX_PIECES];
                        let mut scc_reach = [0u64; MAX_PIECES];
                        let mut num_sccs = 0usize;
                        for idx_u in 0..cand_len {
                            let u = cand_list[idx_u];
                            let ru = reach[u];
                            let mut found = None;
                            for s in 0..num_sccs {
                                if scc_reach[s] == ru {
                                    found = Some(s);
                                    break;
                                }
                            }
                            if let Some(s) = found {
                                scc_bits[s] |= 1u64 << u;
                            } else {
                                scc_bits[num_sccs] = 1u64 << u;
                                scc_reach[num_sccs] = ru;
                                num_sccs += 1;
                            }
                        }

                        // Sort SCCs in topological order (ascending closure size) so every
                        // dependency of SCC `i` has index `< i`.
                        for i in 1..num_sccs {
                            let mut j = i;
                            while j > 0
                                && scc_reach[j].count_ones() < scc_reach[j - 1].count_ones()
                            {
                                scc_bits.swap(j, j - 1);
                                scc_reach.swap(j, j - 1);
                                j -= 1;
                            }
                        }
                        let mut scc_dep = [0u64; MAX_PIECES];
                        for i in 0..num_sccs {
                            let mut dep = 0u64;
                            let ri = scc_reach[i];
                            for j in 0..i {
                                if (ri & scc_bits[j]) != 0 {
                                    dep |= 1u64 << j;
                                }
                            }
                            scc_dep[i] = dep;
                        }

                        // 1. Evaluate all single-SCC closures first (fast path for immediate
                        //    1-piece exits and single-group moves).
                        for s in 0..num_sccs {
                            if self.eval_subset_move(
                                &node,
                                scc_reach[s],
                                angle,
                                axis,
                                active_mask,
                                active_len,
                                piece1_index,
                                piece_count,
                                &inactive,
                                &piece_weights,
                                cage_active,
                                analysis.result_max,
                                stats,
                                &mut best_exit,
                            ) {
                                break 'expand;
                            }
                        }

                        // 2. Evaluate all multi-SCC closed subsets (simultaneous moves of 2+
                        //    independent pieces/groups in the same direction).
                        if num_sccs > 1 {
                            const MAX_MULTI_SUBSETS_PER_DIR: usize = 4096;
                            let mut dfs_stack = [(0u8, 0u64, 0u64, 0u8); MAX_PIECES + 2];
                            let mut sp = 1usize;
                            dfs_stack[0] = (0, 0, 0, 0);
                            let mut multi_checked = 0usize;

                            while sp > 0 {
                                sp -= 1;
                                let (idx_u8, chosen, piece_mask, hi_u8) = dfs_stack[sp];
                                let idx = idx_u8 as usize;
                                if idx == num_sccs {
                                    if chosen != 0 {
                                        let hi = hi_u8 as usize;
                                        if chosen != ((1u64 << hi) | scc_dep[hi]) {
                                            if self.eval_subset_move(
                                                &node,
                                                piece_mask,
                                                angle,
                                                axis,
                                                active_mask,
                                                active_len,
                                                piece1_index,
                                                piece_count,
                                                &inactive,
                                                &piece_weights,
                                                cage_active,
                                                analysis.result_max,
                                                stats,
                                                &mut best_exit,
                                            ) {
                                                break 'expand;
                                            }
                                            multi_checked += 1;
                                            if multi_checked >= MAX_MULTI_SUBSETS_PER_DIR {
                                                break;
                                            }
                                        }
                                    }
                                    continue;
                                }
                                // Push WITH `idx` first so LIFO explores smaller subsets first.
                                if (chosen & scc_dep[idx]) == scc_dep[idx] {
                                    dfs_stack[sp] = (
                                        (idx + 1) as u8,
                                        chosen | (1u64 << idx),
                                        piece_mask | scc_bits[idx],
                                        idx as u8,
                                    );
                                    sp += 1;
                                }
                                dfs_stack[sp] = ((idx + 1) as u8, chosen, piece_mask, hi_u8);
                                sp += 1;
                            }
                        }
                    }
                }

                if let Some(ex) = best_exit {
                    // Commit the winning separation move at this BFS depth.
                    let idx = self.prev_nodes.len();
                    self.prev_nodes.push(PrevNode {
                        from_idx: ex.from_idx,
                        piece1_ofs: if cage_active {
                            Int3D::ZERO
                        } else {
                            ex.new_pos[piece1_index]
                        },
                        rel_positions: Self::make_rel(
                            &ex.new_pos,
                            &inactive,
                            piece1_index,
                            piece_count,
                            cage_active,
                        ),
                    });
                    if ex.move_count > 1 {
                        let escaped_all_from_cage = cage_active && ex.move_mask == active_mask;
                        if !escaped_all_from_cage {
                            for q in 0..piece_count {
                                if (ex.move_mask & (1u64 << q)) == 0 && !out_of_puzzle[q] {
                                    if sub_move_level[q] == 0 {
                                        pieces_remaining -= 1;
                                    }
                                    sub_move_level[q] += 1;
                                }
                            }
                            if cage_present {
                                cage_sub_level += 1;
                            }
                        }
                        found_exit = Some((idx, 0, escaped_all_from_cage, ex.new_pos));
                    } else {
                        let exit_piece = ex.move_mask.trailing_zeros() as usize;
                        pieces_remaining -= 1;
                        found_exit = Some((idx, exit_piece + 1, false, ex.new_pos));
                    }
                }
            }

            let Some((mut exit_idx, exit_piece_1based, escaped_all_from_cage, exit_pos)) =
                found_exit
            else {
                if !cancel.is_some_and(|c| c.load(AtomicOrdering::Relaxed)) {
                    let removed_count = out_of_puzzle
                        .iter()
                        .take(piece_count)
                        .filter(|&&b| b)
                        .count() as u8;
                    if removed_count == 0 {
                        stats.disasm_diag.locked_with_zero_removed += 1;
                    } else {
                        stats.disasm_diag.partially_locked += 1;
                    }
                    if removed_count > stats.disasm_diag.best_removed_count
                        || (removed_count == 0 && stats.disasm_diag.best_locked_mask == 0)
                    {
                        stats.disasm_diag.best_removed_count = removed_count;
                        stats.disasm_diag.best_locked_mask = active_mask;
                        stats.disasm_diag.best_locked_with_cage = cage_active;
                    }
                }
                return None;
            };

            // Reconstruct wave path in reverse.
            let base_idx = self.history.len();
            let base_pos = self.history[base_idx - 1];
            self.history.resize(base_idx + tree_depth, base_pos);
            for slot in (0..tree_depth).rev() {
                let pnode = self.prev_nodes[exit_idx];
                let mut pos = base_pos;
                if cage_active {
                    for t in 0..piece_count {
                        if !inactive[t] {
                            pos[t] = pnode.rel_positions[t];
                        }
                    }
                } else {
                    pos[piece1_index] = pnode.piece1_ofs;
                    for t in (piece1_index + 1)..piece_count {
                        if !inactive[t] {
                            pos[t] = pnode.rel_positions[t].add(pnode.piece1_ofs);
                        }
                    }
                }
                self.history[base_idx + slot] = pos;
                exit_idx = pnode.from_idx;
            }
            current_pos = exit_pos;

            if exit_piece_1based != 0 {
                out_of_puzzle[exit_piece_1based - 1] = true;
            }
            if escaped_all_from_cage {
                cage_present = false;
            }

            // PopSubMoves when current detached sub-assembly is completely separated.
            if pieces_remaining == 0 {
                if cage_active {
                    cage_present = false;
                }
                for q in 0..piece_count {
                    if sub_move_level[q] != 0 {
                        sub_move_level[q] -= 1;
                        if sub_move_level[q] == 0 {
                            pieces_remaining += 1;
                        }
                    }
                }
                if cage_present && cage_sub_level > 0 {
                    cage_sub_level -= 1;
                }
            }
        }

        // Convert cumulative positions into relative ShiftEntry list.
        let mut shifts = Vec::with_capacity(self.history.len());
        shifts.push(ShiftEntry {
            delta: Int3D::ZERO,
            pieces: Vec::new(),
            camera: None,
        });
        for t in 1..self.history.len() {
            let mut delta = Int3D::ZERO;
            let mut pieces = Vec::new();
            for p in 0..piece_count {
                if self.history[t][p] != self.history[t - 1][p] {
                    delta = self.history[t][p].sub(self.history[t - 1][p]);
                    pieces.push((p + 1) as u8);
                }
            }
            if !pieces.is_empty() {
                shifts.push(ShiftEntry {
                    delta,
                    pieces,
                    camera: None,
                });
            }
        }

        Some(shifts)
    }

    /// Fast initial locked check: returns `true` iff some non-empty 0-closed subset
    /// can slide along `angle` (equivalently, some piece cannot reach the fixed anchor via 0-edges).
    fn has_any_initial_move(&self, angle: i8, piece_count: usize, cage_active: bool) -> bool {
        let axis = (angle.abs() - 1) as usize;
        let all_mask = if piece_count == 64 {
            u64::MAX
        } else {
            (1u64 << piece_count) - 1
        };
        let (mut reaches_zero, mut frontier) = if cage_active {
            let mut blocked = 0u64;
            for u in 0..piece_count {
                let hit = if angle > 0 {
                    self.cage_dist_neg[u][axis]
                } else {
                    self.cage_dist_pos[u][axis]
                };
                if hit == 0 {
                    blocked |= 1u64 << u;
                }
            }
            (blocked, blocked)
        } else {
            (1u64, 1u64)
        };
        while frontier != 0 && reaches_zero != all_mask {
            let target = frontier.trailing_zeros() as usize;
            frontier &= frontier - 1;
            let mut rem = all_mask & !reaches_zero;
            while rem != 0 {
                let u = rem.trailing_zeros() as usize;
                rem &= rem - 1;
                let hit = if angle > 0 {
                    self.dist[target][u][axis]
                } else {
                    self.dist[u][target][axis]
                };
                if hit == 0 {
                    let bit = 1u64 << u;
                    reaches_zero |= bit;
                    frontier |= bit;
                }
            }
        }
        reaches_zero != all_mask
    }

    /// Evaluates one valid non-empty anchor-free 0-closed subset `s_mask` moving in `angle`.
    /// Returns `true` if a 1-piece exit was found (allowing immediate termination of this depth).
    #[allow(clippy::too_many_arguments)]
    fn eval_subset_move(
        &mut self,
        node: &BfsNode,
        s_mask: u64,
        angle: i8,
        axis: usize,
        active_mask: u64,
        active_len: usize,
        piece1_index: usize,
        piece_count: usize,
        inactive: &[bool; MAX_PIECES],
        piece_weights: &[u32; MAX_PIECES],
        cage_active: bool,
        result_max: Int3D,
        stats: &mut PuzzleStats,
        best_exit: &mut Option<FoundExit>,
    ) -> bool {
        if s_mask == node.from_s_mask && (axis as u8) == node.from_axis {
            return false;
        }
        let s_count = s_mask.count_ones() as usize;
        let stay_mask = active_mask & !s_mask;
        let stay_count = active_len - s_count;
        let sum_weight = |mut m: u64| -> u64 {
            let mut w = 0u64;
            while m != 0 {
                let i = m.trailing_zeros() as usize;
                m &= m - 1;
                w += piece_weights[i] as u64;
            }
            w
        };
        let s_weight = sum_weight(s_mask);
        let stay_weight = sum_weight(stay_mask);
        let (move_mask, move_angle, move_count) = if cage_active
            || s_weight < stay_weight
            || (s_weight == stay_weight && s_count <= stay_count)
        {
            (s_mask, angle, s_count)
        } else {
            (stay_mask, -angle, stay_count)
        };

        let need_exit_only = if let Some(be) = best_exit.as_ref() {
            if move_count >= be.move_count {
                return false;
            }
            true
        } else {
            false
        };

        let mut max_move_len: i16 = 127;
        if cage_active {
            let mut sm = s_mask;
            while sm != 0 {
                let u = sm.trailing_zeros() as usize;
                sm &= sm - 1;
                let hit = if angle > 0 {
                    self.cage_dist_neg[u][axis]
                } else {
                    self.cage_dist_pos[u][axis]
                } as i16;
                if hit < max_move_len {
                    max_move_len = hit;
                    if need_exit_only {
                        break;
                    }
                }
            }
        }
        if max_move_len > 0 && stay_mask != 0 && (!need_exit_only || max_move_len == 127) {
            if angle > 0 {
                let mut tm = stay_mask;
                'outer_pos: while tm != 0 {
                    let v = tm.trailing_zeros() as usize;
                    tm &= tm - 1;
                    let row = &self.dist[v];
                    let mut sm = s_mask;
                    while sm != 0 {
                        let u = sm.trailing_zeros() as usize;
                        sm &= sm - 1;
                        let hit = row[u][axis] as i16;
                        if hit < max_move_len {
                            max_move_len = hit;
                            if need_exit_only {
                                break 'outer_pos;
                            }
                        }
                    }
                }
            } else {
                let mut sm = s_mask;
                'outer_neg: while sm != 0 {
                    let u = sm.trailing_zeros() as usize;
                    sm &= sm - 1;
                    let row = &self.dist[u];
                    let mut tm = stay_mask;
                    while tm != 0 {
                        let v = tm.trailing_zeros() as usize;
                        tm &= tm - 1;
                        let hit = row[v][axis] as i16;
                        if hit < max_move_len {
                            max_move_len = hit;
                            if need_exit_only {
                                break 'outer_neg;
                            }
                        }
                    }
                }
            }
        }

        if max_move_len <= 0 {
            return false;
        }

        if max_move_len == 127 {
            let exit_dist = if move_count > 1 {
                match move_angle.abs() {
                    1 => result_max.x * 2,
                    2 => result_max.y * 2,
                    3 => result_max.z * 2,
                    _ => OUT_OF_PUZ_POS,
                }
            } else {
                OUT_OF_PUZ_POS
            };
            let new_pos = apply_move_mask(&node.positions, move_mask, move_angle, exit_dist);
            stats.total_piece_moved += 1;
            *best_exit = Some(FoundExit {
                move_count,
                from_idx: node.from_idx,
                new_pos,
                move_mask,
            });
            return move_count == 1;
        }

        if need_exit_only {
            return false;
        }

        for step in 1..=max_move_len {
            let new_pos = apply_move_mask(&node.positions, move_mask, move_angle, step);
            stats.total_piece_moved += 1;

            let key = Self::make_key(&new_pos, inactive, piece1_index, piece_count, cage_active);
            if !self.visited.insert(key) {
                continue;
            }
            if self.prev_nodes.len() >= MAX_MOVES_PER_PIECE {
                continue;
            }
            let idx = self.prev_nodes.len();
            self.prev_nodes.push(PrevNode {
                from_idx: node.from_idx,
                piece1_ofs: if cage_active {
                    Int3D::ZERO
                } else {
                    new_pos[piece1_index]
                },
                rel_positions: Self::make_rel(
                    &new_pos,
                    inactive,
                    piece1_index,
                    piece_count,
                    cage_active,
                ),
            });
            if self.next_frontier.len() < MAX_MOVES_PER_PIECE {
                self.next_frontier.push(BfsNode {
                    from_idx: idx,
                    positions: new_pos,
                    from_axis: axis as u8,
                    from_s_mask: s_mask,
                });
            }
        }
        false
    }

    /// Recomputes pairwise directional distances for active pieces that moved since the last call,
    /// using precomputed `u32` ray bitmasks (widened to `u64`) for fast gap calculation.
    #[allow(clippy::too_many_arguments)]
    fn update_distance_array(
        &mut self,
        analysis: &AnalysisResult,
        placements: &[PiecePlacement],
        current_pos: &[Int3D; MAX_PIECES],
        out_of_puzzle: &[bool; MAX_PIECES],
        piece_count: usize,
        cage_active: bool,
        stats: &mut PuzzleStats,
    ) {
        stats.total_puzzle_move_check += 1;
        let mut dirty = [false; MAX_PIECES];
        let mut active = [false; MAX_PIECES];
        let mut lo = [Int3D::ZERO; MAX_PIECES];
        let mut hi = [Int3D::ZERO; MAX_PIECES];
        let mut ros: [Option<&RotationOffsets>; MAX_PIECES] = [None; MAX_PIECES];

        for i in 0..piece_count {
            if out_of_puzzle[i] {
                continue;
            }
            if placements[i] != self.cache_pl[i] || current_pos[i] != self.cache_pos[i] {
                dirty[i] = true;
                self.cache_pl[i] = placements[i];
                self.cache_pos[i] = current_pos[i];
            }
            let pos = current_pos[i];
            let Some(ro) = analysis.pieces[i].rotations[placements[i].rotation as usize].as_ref()
            else {
                continue;
            };
            let origin = pos.add(xyz_from_offset(
                analysis.result_max,
                placements[i].offset as usize,
            ));
            lo[i] = origin;
            hi[i] = Int3D::new(
                origin.x + ro.max.x - 1,
                origin.y + ro.max.y - 1,
                origin.z + ro.max.z - 1,
            );
            ros[i] = Some(ro);
            active[i] = true;
        }

        if cage_active {
            if let Some(ref cage_ro) = analysis.cage_ro {
                let cage_lo = Int3D::ZERO;
                let cage_hi = Int3D::new(
                    cage_ro.max.x - 1,
                    cage_ro.max.y - 1,
                    cage_ro.max.z - 1,
                );
                for p in 0..piece_count {
                    if !active[p] || !dirty[p] {
                        continue;
                    }
                    let (d_pos, d_neg) = compute_pair_distances(
                        ros[p].unwrap(),
                        lo[p],
                        hi[p],
                        cage_ro,
                        cage_lo,
                        cage_hi,
                    );
                    self.cage_dist_pos[p] = d_pos;
                    self.cage_dist_neg[p] = d_neg;
                }
            }
        }

        for p1 in 0..piece_count.saturating_sub(1) {
            if !active[p1] {
                continue;
            }
            let (a_lo, a_hi) = (lo[p1], hi[p1]);
            let ro1 = ros[p1].unwrap();
            for p2 in (p1 + 1)..piece_count {
                if !active[p2] || (!dirty[p1] && !dirty[p2]) {
                    continue;
                }
                let (d1, d2) =
                    compute_pair_distances(ro1, a_lo, a_hi, ros[p2].unwrap(), lo[p2], hi[p2]);
                self.dist[p1][p2] = d1;
                self.dist[p2][p1] = d2;
            }
        }
    }
}

/// Compute 3-axis directional free-slide distances between two positioned `RotationOffsets`.
/// Returns `(d1, d2)` where `d1[axis]` is min distance object 1 can slide in `+axis` before
/// hitting object 2, and `d2[axis]` is min distance object 2 can slide in `+axis` before hitting 1.
#[inline]
fn compute_pair_distances(
    ro1: &RotationOffsets,
    a_lo: Int3D,
    a_hi: Int3D,
    ro2: &RotationOffsets,
    b_lo: Int3D,
    b_hi: Int3D,
) -> ([i8; 3], [i8; 3]) {
    let x_ov = !(a_hi.x < b_lo.x || b_hi.x < a_lo.x);
    let y_ov = !(a_hi.y < b_lo.y || b_hi.y < a_lo.y);
    let z_ov = !(a_hi.z < b_lo.z || b_hi.z < a_lo.z);

    let mut out1 = [127i8; 3];
    let mut out2 = [127i8; 3];

    // Z axis (index 2)
    if x_ov && y_ov {
        let (mut d1, mut d2) = (127i8, 127i8);
        let x0 = a_lo.x.max(b_lo.x);
        let x1 = a_hi.x.min(b_hi.x);
        let y0 = a_lo.y.max(b_lo.y);
        let y1 = a_hi.y.min(b_hi.y);
        let base = a_lo.z.min(b_lo.z);
        let span = a_hi.z.max(b_hi.z) - base;
        if span < 64 {
            let sh1 = (a_lo.z - base) as u32;
            let sh2 = (b_lo.z - base) as u32;
            let mx1 = ro1.max.x;
            let mx2 = ro2.max.x;
            'zbit: for y in y0..=y1 {
                let row1 = ((y - a_lo.y) * mx1) as usize;
                let row2 = ((y - b_lo.y) * mx2) as usize;
                for x in x0..=x1 {
                    let m1 = (ro1.ray_masks[2][row1 + (x - a_lo.x) as usize] as u64) << sh1;
                    let m2 = (ro2.ray_masks[2][row2 + (x - b_lo.x) as usize] as u64) << sh2;
                    if m1 == 0 || m2 == 0 {
                        continue;
                    }
                    update_ray_distances(m1, m2, &mut d1, &mut d2);
                    if d1 == 0 && d2 == 0 {
                        break 'zbit;
                    }
                }
            }
        } else {
            scan_axis_fallback(
                ro1,
                a_lo,
                ro2,
                b_lo,
                x0,
                x1,
                y0,
                y1,
                a_lo.z.min(b_lo.z),
                a_hi.z.max(b_hi.z),
                2,
                &mut d1,
                &mut d2,
            );
        }
        out1[2] = d1;
        out2[2] = d2;
    }

    // Y axis (index 1)
    if x_ov && z_ov {
        let (mut d1, mut d2) = (127i8, 127i8);
        let x0 = a_lo.x.max(b_lo.x);
        let x1 = a_hi.x.min(b_hi.x);
        let z0 = a_lo.z.max(b_lo.z);
        let z1 = a_hi.z.min(b_hi.z);
        let base = a_lo.y.min(b_lo.y);
        let span = a_hi.y.max(b_hi.y) - base;
        if span < 64 {
            let sh1 = (a_lo.y - base) as u32;
            let sh2 = (b_lo.y - base) as u32;
            let mx1 = ro1.max.x;
            let mx2 = ro2.max.x;
            'ybit: for z in z0..=z1 {
                let row1 = ((z - a_lo.z) * mx1) as usize;
                let row2 = ((z - b_lo.z) * mx2) as usize;
                for x in x0..=x1 {
                    let m1 = (ro1.ray_masks[1][row1 + (x - a_lo.x) as usize] as u64) << sh1;
                    let m2 = (ro2.ray_masks[1][row2 + (x - b_lo.x) as usize] as u64) << sh2;
                    if m1 == 0 || m2 == 0 {
                        continue;
                    }
                    update_ray_distances(m1, m2, &mut d1, &mut d2);
                    if d1 == 0 && d2 == 0 {
                        break 'ybit;
                    }
                }
            }
        } else {
            scan_axis_fallback(
                ro1,
                a_lo,
                ro2,
                b_lo,
                x0,
                x1,
                z0,
                z1,
                a_lo.y.min(b_lo.y),
                a_hi.y.max(b_hi.y),
                1,
                &mut d1,
                &mut d2,
            );
        }
        out1[1] = d1;
        out2[1] = d2;
    }

    // X axis (index 0)
    if y_ov && z_ov {
        let (mut d1, mut d2) = (127i8, 127i8);
        let y0 = a_lo.y.max(b_lo.y);
        let y1 = a_hi.y.min(b_hi.y);
        let z0 = a_lo.z.max(b_lo.z);
        let z1 = a_hi.z.min(b_hi.z);
        let base = a_lo.x.min(b_lo.x);
        let span = a_hi.x.max(b_hi.x) - base;
        if span < 64 {
            let sh1 = (a_lo.x - base) as u32;
            let sh2 = (b_lo.x - base) as u32;
            let my1 = ro1.max.y;
            let my2 = ro2.max.y;
            'xbit: for z in z0..=z1 {
                let row1 = ((z - a_lo.z) * my1) as usize;
                let row2 = ((z - b_lo.z) * my2) as usize;
                for y in y0..=y1 {
                    let m1 = (ro1.ray_masks[0][row1 + (y - a_lo.y) as usize] as u64) << sh1;
                    let m2 = (ro2.ray_masks[0][row2 + (y - b_lo.y) as usize] as u64) << sh2;
                    if m1 == 0 || m2 == 0 {
                        continue;
                    }
                    update_ray_distances(m1, m2, &mut d1, &mut d2);
                    if d1 == 0 && d2 == 0 {
                        break 'xbit;
                    }
                }
            }
        } else {
            scan_axis_fallback(
                ro1,
                a_lo,
                ro2,
                b_lo,
                y0,
                y1,
                z0,
                z1,
                a_lo.x.min(b_lo.x),
                a_hi.x.max(b_hi.x),
                0,
                &mut d1,
                &mut d2,
            );
        }
        out1[0] = d1;
        out2[0] = d2;
    }

    (out1, out2)
}

/// Update directional minimum free-slide distances along a single bit-packed ray (`u64`).
/// `d1`: min distance piece 1 can move in `+axis` before hitting piece 2.
/// `d2`: min distance piece 2 can move in `+axis` before hitting piece 1.
#[inline]
fn update_ray_distances(m1: u64, m2: u64, d1: &mut i8, d2: &mut i8) {
    if *d1 > 0 && ((m1 << 1) & m2) != 0 {
        *d1 = 0;
    }
    if *d2 > 0 && ((m2 << 1) & m1) != 0 {
        *d2 = 0;
    }
    if *d1 == 0 && *d2 == 0 {
        return;
    }

    let mut c1 = m1;
    let mut c2 = m2;
    let mut last1: i32 = -1;
    let mut last2: i32 = -1;
    while c1 != 0 || c2 != 0 {
        let b1 = if c1 != 0 {
            c1.trailing_zeros() as i32
        } else {
            i32::MAX
        };
        let b2 = if c2 != 0 {
            c2.trailing_zeros() as i32
        } else {
            i32::MAX
        };
        if b1 < b2 {
            last1 = b1;
            if last2 != -1 {
                let gap = (b1 - last2 - 1).clamp(-128, 127) as i8;
                if gap < *d2 {
                    *d2 = gap;
                }
            }
            c1 &= c1 - 1;
        } else {
            last2 = b2;
            if last1 != -1 {
                let gap = (b2 - last1 - 1).clamp(-128, 127) as i8;
                if gap < *d1 {
                    *d1 = gap;
                }
            }
            c2 &= c2 - 1;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_axis_fallback(
    ro1: &RotationOffsets,
    a_lo: Int3D,
    ro2: &RotationOffsets,
    b_lo: Int3D,
    u0: i16,
    u1: i16,
    v0: i16,
    v1: i16,
    w0: i16,
    w1: i16,
    axis: usize,
    d1: &mut i8,
    d2: &mut i8,
) {
    let has = |ro: &RotationOffsets, origin: Int3D, x: i16, y: i16, z: i16| -> bool {
        let lx = x - origin.x;
        let ly = y - origin.y;
        let lz = z - origin.z;
        if lx < 0 || ly < 0 || lz < 0 || lx >= ro.max.x || ly >= ro.max.y || lz >= ro.max.z {
            return false;
        }
        ro.rot_grid.data[offset_for_max(ro.max, Int3D::new(lx, ly, lz))] != 0
    };
    for v in v0..=v1 {
        for u in u0..=u1 {
            let (mut p1, mut p2) = (i16::MAX, i16::MAX);
            for w in w0..=w1 {
                let (x, y, z) = match axis {
                    0 => (w, u, v),
                    1 => (u, w, v),
                    _ => (u, v, w),
                };
                if has(ro1, a_lo, x, y, z) {
                    p1 = w;
                    if p2 != i16::MAX {
                        let gap = (p1 - p2 - 1).clamp(-128, 127) as i8;
                        if gap < *d2 {
                            *d2 = gap;
                        }
                    }
                } else if has(ro2, b_lo, x, y, z) {
                    p2 = w;
                    if p1 != i16::MAX {
                        let gap = (p2 - p1 - 1).clamp(-128, 127) as i8;
                        if gap < *d1 {
                            *d1 = gap;
                        }
                    }
                }
            }
        }
    }
}

#[inline]
fn apply_move_mask(
    positions: &[Int3D; MAX_PIECES],
    move_mask: u64,
    angle: i8,
    dist: i16,
) -> [Int3D; MAX_PIECES] {
    let mut next = *positions;
    let mut m = move_mask;
    while m != 0 {
        let p = m.trailing_zeros() as usize;
        m &= m - 1;
        if dist == OUT_OF_PUZ_POS {
            match angle {
                3 => next[p].z = next[p].z.min(0) - OUT_OF_PUZ_POS,
                2 => next[p].y = next[p].y.min(0) - OUT_OF_PUZ_POS,
                1 => next[p].x = next[p].x.min(0) - OUT_OF_PUZ_POS,
                -1 => next[p].x = next[p].x.max(0) + OUT_OF_PUZ_POS,
                -2 => next[p].y = next[p].y.max(0) + OUT_OF_PUZ_POS,
                -3 => next[p].z = next[p].z.max(0) + OUT_OF_PUZ_POS,
                _ => {}
            }
        } else {
            match angle {
                3 => next[p].z -= dist,
                2 => next[p].y -= dist,
                1 => next[p].x -= dist,
                -1 => next[p].x += dist,
                -2 => next[p].y += dist,
                -3 => next[p].z += dist,
                _ => {}
            }
        }
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Int3D;

    #[test]
    fn outer_limits_rejects_leaf_placement_with_outer_hole() {
        // 3x3x3 cube (27 voxels, 26 on outer shell, 1 interior center at (1,1,1)).
        // Piece 1 fills 25 outer voxels (leaving outer (0,0,0) and center (1,1,1) empty).
        // Piece 2 is a 1x1x1 cube that fits at BOTH (0,0,0) and (1,1,1).
        // With outer_limits = true, only placing Piece 2 at (0,0,0) is valid.
        let max = Int3D::new(3, 3, 3);
        let mut result = VoxelGrid::new(max);
        let mut p1 = VoxelGrid::new(max);
        for z in 0..3 {
            for y in 0..3 {
                for x in 0..3 {
                    result.set(x, y, z, 1);
                    let is_center = x == 1 && y == 1 && z == 1;
                    let is_corner = x == 0 && y == 0 && z == 0;
                    if !is_center && !is_corner {
                        p1.set(x, y, z, 1);
                    }
                }
            }
        }
        let mut p2 = VoxelGrid::new(Int3D::new(1, 1, 1));
        p2.set(0, 0, 0, 2);

        let mut puzzle = Puzzle::new();
        puzzle.pieces = vec![p1, p2];
        puzzle.result = result;
        puzzle.options.disassemble = false;
        puzzle.options.save_solutions = true;
        puzzle.options.allow_doubles = true;

        // Default (!edge_edited) -> outer shell required -> 8 corner orientations, ALL with fully filled outer shell.
        let mut solver = IncrementalSolver::new(&puzzle).expect("init solver");
        assert_eq!(solver.step_budget(10_000), StepStatus::Finished);
        assert_eq!(solver.solutions.len(), 8);
        for sol in &solver.solutions {
            for &off in &solver.analysis.edge_offsets {
                assert_ne!(
                    sol.grid.data[off as usize], 0,
                    "outer shell voxel {off} must be filled when Must contain covers the outer shell"
                );
            }
        }

        // Cleared Must contain -> all 16 placements accepted (8 closed + 8 with an outer hole).
        puzzle.clear_must_contain();
        let mut solver_open = IncrementalSolver::new(&puzzle).expect("init open solver");
        assert_eq!(solver_open.step_budget(10_000), StepStatus::Finished);
        assert_eq!(solver_open.solutions.len(), 16);
        let with_outer_hole = solver_open
            .solutions
            .iter()
            .filter(|sol| {
                solver
                    .analysis
                    .edge_offsets
                    .iter()
                    .any(|&off| sol.grid.data[off as usize] == 0)
            })
            .count();
        assert_eq!(with_outer_hole, 8);
    }

    fn make_dummy_shifts(total_moves: usize) -> Vec<ShiftEntry> {
        let mut shifts = Vec::with_capacity(total_moves + 1);
        shifts.push(ShiftEntry::default());
        for i in 0..total_moves {
            let delta = if i + 1 == total_moves {
                Int3D::new(OUT_OF_PUZ_POS, 0, 0)
            } else {
                Int3D::new(1, 0, 0)
            };
            shifts.push(ShiftEntry {
                delta,
                pieces: vec![1],
                camera: None,
            });
        }
        shifts
    }

    #[test]
    fn collector_keeps_easiest_and_hardest_without_duplication() {
        let opts = SolveOptions {
            allow_doubles: true,
            save_solutions: true,
            ..Default::default()
        };
        let mut collector =
            SolutionCollector::with_limits(opts, 2, Some(SolutionLimits::new(2, 2)));
        let mut stats = PuzzleStats::default();
        let grid = VoxelGrid::new(Int3D::new(1, 1, 1));

        // Fewer than total cap: keep all in sorted order without duplicating.
        for moves in [10, 3, 7] {
            collector.record(grid.clone(), Vec::new(), make_dummy_shifts(moves), &mut stats);
        }
        let counts: Vec<usize> = collector
            .solutions
            .iter()
            .map(|s| s.shifts.len() - 1)
            .collect();
        assert_eq!(counts, vec![3, 7, 10]);

        // Add more solutions across the difficulty range.
        for moves in [15, 1, 8, 20, 2, 12, 6, 18] {
            collector.record(grid.clone(), Vec::new(), make_dummy_shifts(moves), &mut stats);
        }
        assert_eq!(stats.solutions_disassembled, 11);
        let counts: Vec<usize> = collector
            .solutions
            .iter()
            .map(|s| s.shifts.len() - 1)
            .collect();
        assert_eq!(counts, vec![1, 2, 18, 20]);
    }

    #[test]
    fn collector_handles_zero_easiest_zero_hardest_and_both_zero() {
        let opts = SolveOptions {
            allow_doubles: true,
            save_solutions: true,
            ..Default::default()
        };
        let grid = VoxelGrid::new(Int3D::new(1, 1, 1));

        // Hardest only
        let mut hard_only =
            SolutionCollector::with_limits(opts, 2, Some(SolutionLimits::new(0, 3)));
        let mut stats = PuzzleStats::default();
        for moves in [5, 1, 9, 3, 12, 7] {
            hard_only.record(grid.clone(), Vec::new(), make_dummy_shifts(moves), &mut stats);
        }
        let counts: Vec<usize> = hard_only
            .solutions
            .iter()
            .map(|s| s.shifts.len() - 1)
            .collect();
        assert_eq!(counts, vec![7, 9, 12]);

        // Easiest only
        let mut easy_only =
            SolutionCollector::with_limits(opts, 2, Some(SolutionLimits::new(3, 0)));
        let mut stats2 = PuzzleStats::default();
        for moves in [5, 1, 9, 3, 12, 7] {
            easy_only.record(grid.clone(), Vec::new(), make_dummy_shifts(moves), &mut stats2);
        }
        let counts: Vec<usize> = easy_only
            .solutions
            .iter()
            .map(|s| s.shifts.len() - 1)
            .collect();
        assert_eq!(counts, vec![1, 3, 5]);

        // Both zero: counts solutions without storing any
        let mut zero_cap =
            SolutionCollector::with_limits(opts, 2, Some(SolutionLimits::new(0, 0)));
        let mut stats3 = PuzzleStats::default();
        for moves in [5, 1, 9] {
            zero_cap.record(grid.clone(), Vec::new(), make_dummy_shifts(moves), &mut stats3);
        }
        assert_eq!(stats3.solutions_disassembled, 3);
        assert!(zero_cap.solutions.is_empty());
    }

    #[test]
    fn sub_assembly_split_does_not_inchworm_loop_on_locked_group() {
        // 5-piece puzzle (max_pieces_to_move = 2):
        // - Pieces 0, 1, 2 at z=4..6: 3-link interlocked chain (cannot exit in <= 2 pieces).
        // - Pieces 3, 4 at z=0..2: 2-link interlocked pair with 1-voxel free play in +Y.
        // On move 1, {3, 4} splits off in -Z (sub_move_level[0..3] becomes 1).
        // Previously, `piece1_index` stayed frozen on inactive Piece 0, so {3, 4} inchwormed
        // +1 in Y 100 times until hitting the bogus `pos.abs() >= 100` collision cutoff!
        let max = Int3D::new(7, 7, 8);
        let mut pieces: Vec<VoxelGrid> = (0..5).map(|_| VoxelGrid::new(max)).collect();

        fn paint_yz_ring(g: &mut VoxelGrid, val: u8, x: i16, y0: i16, y1: i16, z0: i16, z1: i16) {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    if y == y0 || y == y1 || z == z0 || z == z1 {
                        g.set(x, y, z, val);
                    }
                }
            }
        }
        fn paint_xy_ring(g: &mut VoxelGrid, val: u8, z: i16, x0: i16, x1: i16, y0: i16, y1: i16) {
            for x in x0..=x1 {
                for y in y0..=y1 {
                    if x == x0 || x == x1 || y == y0 || y == y1 {
                        g.set(x, y, z, val);
                    }
                }
            }
        }

        // Locked 3-link chain (pieces 0, 1, 2) at z = 4..=6:
        // Piece 0: YZ ring at x=1, y=2..=4, z=4..=6 (hole at (1,3,5))
        paint_yz_ring(&mut pieces[0], 1, 1, 2, 4, 4, 6);
        // Piece 1: XY ring at z=5, x=1..=5, y=1..=3 (passes through piece 0 at (1,3,5) and piece 2 at (5,3,5))
        paint_xy_ring(&mut pieces[1], 2, 5, 1, 5, 1, 3);
        // Piece 2: YZ ring at x=5, y=2..=4, z=4..=6 (hole at (5,3,5))
        paint_yz_ring(&mut pieces[2], 3, 5, 2, 4, 4, 6);

        // Locked 2-link pair with 1-voxel Y-slack (pieces 3, 4) at z = 0..=2:
        // Piece 3: YZ ring at x=2, y=2..=5, z=0..=2 (2-tall hole at (2,3,1) and (2,4,1))
        paint_yz_ring(&mut pieces[3], 4, 2, 2, 5, 0, 2);
        // Piece 4: XY ring at z=1, x=1..=4, y=0..=3 (passes through (2,3,1), empty gap at (2,1,1) & (2,4,1))
        paint_xy_ring(&mut pieces[4], 5, 1, 1, 4, 0, 3);

        // Build direct analysis shell (placements at offset 0, rot 0) matching generator disassembly.
        let mut analyzed = Vec::with_capacity(5);
        let mut placements = Vec::with_capacity(5);
        for (idx, g) in pieces.iter().enumerate() {
            let ro = RotationOffsets::new(g, max, 0, 0);
            let bc = ro.offsets.len();
            let mut rotations: [Option<RotationOffsets>; 24] = std::array::from_fn(|_| None);
            rotations[0] = Some(ro);
            analyzed.push(crate::analysis::AnalyzedPiece {
                rotations,
                placements: Vec::new(),
                block_count: bc,
                color: (idx + 1) as u8,
                canonical_index: idx,
                group_count: 1,
                disasm_group: 0,
                weight: 1,
            });
            placements.push(PiecePlacement {
                offset: 0,
                rotation: 0,
            });
        }
        let analysis = AnalysisResult {
            pieces: analyzed,
            sorted_indices: (0..5).collect(),
            result_offsets: Vec::new(),
            edge_offsets: Vec::new(),
            cage_ro: None,
            result_colors: None,
            result_symmetry: [false; 24],
            result_max: max,
            empty_room: 0,
        };

        let mut disasm = Disassembler::new();
        let mut stats = PuzzleStats::default();
        let res = disasm.disassemble(&analysis, &placements, 5, &mut stats);
        assert!(
            res.is_none(),
            "locked sub-assembly must not falsely disassemble via inchworm loop"
        );
        assert!(
            stats.total_piece_moved < 100,
            "expected immediate visited-state termination, got {} moves",
            stats.total_piece_moved
        );
    }

    #[test]
    fn simultaneous_non_touching_subset_move_reduces_level() {
        // 4 pieces on a 6x5x5 grid:
        // - Piece 0: fixed anchor frame enclosing the puzzle.
        //   * +Z exit window at (3, 1..=2, 4) for Piece 3 only.
        //   * -Z exit window at (2..=3, 2, 0) for Pieces 1 & 2 (blocked while Piece 3 is present,
        //     and blocked at x=1 so Pieces 1 & 2 cannot exit -Z while shifted to x=1..=2).
        // - Piece 1 at (2..=3, 2, 2) and Piece 2 at (2..=3, 2, 3): two bars that do NOT push each
        //   other along -X (independent SCCs), each able to slide -1 in -X to x=1..=2.
        // - Piece 3 at (3, 1..=2, 1): vertical pin blocked in +Z by BOTH Piece 1 and Piece 2 until
        //   BOTH shift -1 in -X.
        // Without simultaneous subset moves, Piece 1 and Piece 2 must shift separately -> L3.
        // With simultaneous closed-subset moves, {1, 2} shift -1 in -X together on move 1, and
        // Piece 3 exits in +Z on move 2 -> Level 2!
        let max = Int3D::new(6, 5, 5);
        let mut pieces: Vec<VoxelGrid> = (0..4).map(|_| VoxelGrid::new(max)).collect();

        // Fill Piece 0 everywhere on the 6x5x5 shell and interior partitions, then carve cavities.
        for z in 0..5 {
            for y in 0..5 {
                for x in 0..6 {
                    pieces[0].set(x, y, z, 1);
                }
            }
        }
        // Carve horizontal slots for Piece 1 (z=2) and Piece 2 (z=3) at x=1..=3, y=2.
        for x in 1..=3 {
            pieces[0].set(x, 2, 2, 0);
            pieces[0].set(x, 2, 3, 0);
        }
        // Carve vertical +Z channel for Piece 3 at x=3, y=1..=2, z=1..=4.
        for z in 1..=4 {
            pieces[0].set(3, 1, z, 0);
            pieces[0].set(3, 2, z, 0);
        }
        // Carve -Z exit window for Pieces 1 & 2 at x=2..=3, y=2, z=0..=1.
        for x in 2..=3 {
            pieces[0].set(x, 2, 0, 0);
            pieces[0].set(x, 2, 1, 0);
        }

        // Piece 1: bar at (2..=3, 2, 2).
        pieces[1].set(2, 2, 2, 2);
        pieces[1].set(3, 2, 2, 2);

        // Piece 2: bar at (2..=3, 2, 3).
        pieces[2].set(2, 2, 3, 3);
        pieces[2].set(3, 2, 3, 3);

        // Piece 3: vertical pin at (3, 1..=2, 1).
        pieces[3].set(3, 1, 1, 4);
        pieces[3].set(3, 2, 1, 4);

        let mut analyzed = Vec::with_capacity(4);
        let mut placements = Vec::with_capacity(4);
        for (idx, g) in pieces.iter().enumerate() {
            let ro = RotationOffsets::new(g, max, 0, 0);
            let bc = ro.offsets.len();
            let mut rotations: [Option<RotationOffsets>; 24] = std::array::from_fn(|_| None);
            rotations[0] = Some(ro);
            analyzed.push(crate::analysis::AnalyzedPiece {
                rotations,
                placements: Vec::new(),
                block_count: bc,
                color: (idx + 1) as u8,
                canonical_index: idx,
                group_count: 1,
                disasm_group: 0,
                weight: 1,
            });
            placements.push(PiecePlacement {
                offset: 0,
                rotation: 0,
            });
        }
        let analysis = AnalysisResult {
            pieces: analyzed,
            sorted_indices: (0..4).collect(),
            result_offsets: Vec::new(),
            edge_offsets: Vec::new(),
            cage_ro: None,
            result_colors: None,
            result_symmetry: [false; 24],
            result_max: max,
            empty_room: 0,
        };

        let mut disasm = Disassembler::new();
        let mut stats = PuzzleStats::default();
        let shifts = disasm
            .disassemble(&analysis, &placements, 4, &mut stats)
            .expect("puzzle must disassemble");
        let dl = disassembly_level_of_shifts(&shifts, max);
        assert_eq!(
            dl.first_separation, 2,
            "expected L2 via simultaneous move of pieces 2 & 3, got shifts: {:?}",
            shifts
        );
        assert_eq!(shifts[1].delta, Int3D::new(-1, 0, 0));
        assert_eq!(shifts[1].pieces, vec![2, 3]);
        assert_eq!(shifts[2].pieces, vec![4]);
    }

    #[test]
    fn cage_requires_multi_move_exit_even_for_single_piece_and_blocks_sealed_box() {
        // 5x5x3 box: outer shell is an immovable cage, interior (1..=3, 1..=3, 1) is empty except
        // for a single 1x1x1 piece constrained to sit at (1, 1, 1).
        let max = Int3D::new(5, 5, 3);
        let mut cage = VoxelGrid::new(max);
        for z in 0..3 {
            for y in 0..5 {
                for x in 0..5 {
                    let is_interior = z == 1 && (1..=3).contains(&x) && (1..=3).contains(&y);
                    if !is_interior {
                        cage.set(x, y, z, 1);
                    }
                }
            }
        }
        // Only allow the piece to assemble at (1, 1, 1).
        let mut result = VoxelGrid::new(max);
        result.set(1, 1, 1, 1);

        let mut piece = VoxelGrid::new(Int3D::new(1, 1, 1));
        piece.set(0, 0, 0, 1);

        let mut sealed = Puzzle::new();
        sealed.pieces.push(piece.clone());
        sealed.result = result.clone();
        sealed.cage = cage.clone();
        sealed.clear_must_contain();
        sealed.options = SolveOptions {
            disassemble: true,
            allow_doubles: false,
            save_solutions: true,
            scan_for_placement: false,
        };

        let rep_sealed = solve_puzzle(&sealed).expect("sealed cage must analyze");
        assert_eq!(rep_sealed.stats.solutions_assembled, 1);
        assert_eq!(
            rep_sealed.stats.solutions_disassembled, 0,
            "completely sealed cage must not allow disassembly"
        );

        // Open a single exit hole on the +X wall at (4, 3, 1):
        // Piece starts at (1, 1, 1) -> must slide +2 in Y to (1, 3, 1), then exit +X through (4, 3, 1) -> Level 2!
        let mut open_cage = cage;
        open_cage.set(4, 3, 1, 0);
        let mut open_puz = sealed;
        open_puz.cage = open_cage;

        let rep_open = solve_puzzle(&open_puz).expect("open cage must solve");
        assert_eq!(rep_open.stats.solutions_disassembled, 1);
        assert_eq!(rep_open.solutions.len(), 1);
        let dl = disassembly_level_of_shifts(&rep_open.solutions[0].shifts, max);
        assert_eq!(
            dl.first_separation, 2,
            "expected 2-move L-shaped escape out of cage, got shifts: {:?}",
            rep_open.solutions[0].shifts
        );
    }

    #[test]
    fn cage_asymmetry_preserves_valid_orientation_under_rule4() {
        // 3x3x3 cube where the interior "Can contain" is a symmetric 1x3x1 + 3x1x1 cross?
        // Even simpler: 4x3x3 box with a symmetric 2x1x1 interior at (1..=2, 1, 1) and an
        // asymmetric 1x1x1 cage opening ONLY on the +X face (3, 1, 1).
        // Put a 2x1x1 L-bar? Wait: test a 2x2x1 interior square at (1..=2, 1..=2, 1) inside a
        // 4x4x3 cage with a 1-wide slot at (3, 1, 1) and a 1x2x1 bar + 1x1x1 plug:
        // Only when the 1x2x1 bar is oriented along X at y=1 (or parallel) can it slide out!
        let max = Int3D::new(4, 4, 3);
        let mut cage = VoxelGrid::new(max);
        for z in 0..3 {
            for y in 0..4 {
                for x in 0..4 {
                    let interior = z == 1 && (1..=2).contains(&x) && (1..=2).contains(&y);
                    if !interior {
                        cage.set(x, y, z, 1);
                    }
                }
            }
        }
        // Single 1x1x1 exit hole on +X at y=1 -> only X-oriented bar at y=1 can exit!
        cage.set(3, 1, 1, 0);

        let mut result = VoxelGrid::new(max);
        for y in 1..=2 {
            for x in 1..=2 {
                result.set(x, y, 1, 1);
            }
        }

        // Piece 1: 2x1x1 bar; Piece 2: 2x1x1 bar (identical).
        let mut bar = VoxelGrid::new(Int3D::new(2, 1, 1));
        bar.set(0, 0, 0, 1);
        bar.set(1, 0, 0, 1);

        let mut puz = Puzzle::new();
        puz.pieces = vec![bar.clone(), bar];
        puz.result = result;
        puz.cage = cage;
        puz.options = SolveOptions {
            disassemble: true,
            allow_doubles: false,
            save_solutions: true,
            scan_for_placement: false,
        };

        // Without cage-aware Rule 4, the 2x2x1 square's 90-degree symmetry could strip the
        // X-oriented placement and wrongly yield 0 solutions (only the Y-oriented blocked bars).
        let rep = solve_puzzle(&puz).expect("asymmetric cage puzzle must solve");
        assert_eq!(
            rep.stats.solutions_disassembled, 1,
            "expected exactly 1 disassemblable orientation aligned with the +X cage keyhole"
        );
    }

    #[test]
    fn cage_stays_active_for_remaining_piece_after_multi_piece_exit() {
        // 5x5x3 box with a cage that has:
        // - a wide 2-voxel +X exit at (4, 1..=2, 1) where Pieces 1 & 2 (interlocked L-pair or
        //   side-by-side pair) exit together, while
        // - Piece 3 sits at (1, 3, 1) behind an internal cage wall at (2, 3, 1) so after
        //   Pieces 1 & 2 leave, Piece 3 is STILL trapped by the cage unless it navigates around
        //   or is completely blocked when sealed!
        let max = Int3D::new(5, 5, 3);
        let mut cage = VoxelGrid::new(max);
        for z in 0..3 {
            for y in 0..5 {
                for x in 0..5 {
                    let interior = z == 1 && (1..=3).contains(&x) && (1..=3).contains(&y);
                    if !interior {
                        cage.set(x, y, z, 1);
                    }
                }
            }
        }
        // Open +X exit for y=1..=2 at x=4, z=1.
        cage.set(4, 1, 1, 0);
        cage.set(4, 2, 1, 0);
        // Seal Piece 3 in its own sub-cell at (1, 3, 1) with cage walls at (2, 3, 1) and (1, 2, 1).
        cage.set(2, 3, 1, 1);
        cage.set(1, 2, 1, 1);

        let mut g1 = VoxelGrid::new(max);
        g1.set(2, 1, 1, 1);
        g1.set(3, 1, 1, 1);
        let mut g2 = VoxelGrid::new(max);
        g2.set(2, 2, 1, 2);
        g2.set(3, 2, 1, 2);
        let mut g3 = VoxelGrid::new(max);
        g3.set(1, 3, 1, 3);

        let make_analysis = |cg: &VoxelGrid| {
            let mut analyzed = Vec::new();
            let mut placements = Vec::new();
            for (i, g) in [&g1, &g2, &g3].iter().enumerate() {
                let ro = RotationOffsets::new(g, max, 0, 0);
                let bc = ro.offsets.len();
                let mut rotations: [Option<RotationOffsets>; 24] = std::array::from_fn(|_| None);
                rotations[0] = Some(ro);
                analyzed.push(crate::analysis::AnalyzedPiece {
                    rotations,
                    placements: Vec::new(),
                    block_count: bc,
                    color: (i + 1) as u8,
                    canonical_index: i + 1,
                    group_count: 1,
                    disasm_group: 0,
                    weight: 1,
                });
                placements.push(PiecePlacement {
                    offset: 0,
                    rotation: 0,
                });
            }
            (
                AnalysisResult {
                    result_max: max,
                    result_offsets: Vec::new(),
                    edge_offsets: Vec::new(),
                    empty_room: 0,
                    cage_ro: Some(RotationOffsets::new(cg, max, 0, 0)),
                    result_colors: None,
                    pieces: analyzed,
                    sorted_indices: vec![0, 1, 2],
                    result_symmetry: [false; 24],
                },
                placements,
            )
        };

        let mut disasm = Disassembler::new();
        let mut stats = PuzzleStats::default();
        let (a_sealed, pl) = make_analysis(&cage);
        assert!(
            disasm.disassemble(&a_sealed, &pl, 3, &mut stats).is_none(),
            "Piece 3 is sealed inside the cage and must fail disassembly even after Pieces 1 & 2 leave"
        );

        // Now open an escape for Piece 3 through (2, 3, 1) -> Piece 3 can navigate out after 1 & 2 leave!
        let mut open_cage = cage;
        open_cage.set(2, 3, 1, 0);
        let (a_open, pl_open) = make_analysis(&open_cage);
        let shifts = disasm
            .disassemble(&a_open, &pl_open, 3, &mut stats)
            .expect("all 3 pieces must now escape the cage");
        assert!(shifts.len() >= 4);
    }

    #[test]
    fn disassembly_group_allows_locked_pair_to_remain_assembled() {
        let max = Int3D::new(4, 3, 1);
        // Piece 1 & Piece 2 interlock permanently (U-shape around a single tab), Piece 3 is free above.
        let mut p1 = VoxelGrid::new(max);
        p1.set(0, 0, 0, 1);
        p1.set(1, 0, 0, 1);
        p1.set(2, 0, 0, 1);
        p1.set(0, 1, 0, 1);
        p1.set(2, 1, 0, 1);

        let mut p2 = VoxelGrid::new(max);
        p2.set(1, 1, 0, 2);
        // Wrap above and below in Z? Use 3D interlock in (4,3,3) so p1 & p2 truly cannot separate.
        let max3 = Int3D::new(3, 3, 3);
        let mut a = VoxelGrid::new(max3);
        for z in 0..3 {
            a.set(0, 0, z, 1);
            a.set(2, 0, z, 1);
        }
        a.set(1, 0, 0, 1);
        a.set(1, 0, 1, 1);
        a.set(1, 0, 2, 1);
        // Top cap locks p2 in +Y too:
        a.set(0, 1, 1, 1);
        a.set(2, 1, 1, 1);
        a.set(1, 1, 0, 1);
        a.set(1, 1, 2, 1);
        a.set(1, 2, 1, 1);
        let mut b = VoxelGrid::new(max3);
        b.set(1, 1, 1, 2);
        // Free piece 3 sits at (0, 2, 0)
        let mut c = VoxelGrid::new(max3);
        c.set(0, 2, 0, 3);
        let _ = (p1, p2);

        let make = |groups: [u16; 3]| {
            let mut analyzed = Vec::new();
            let mut pls = Vec::new();
            for (i, g) in [&a, &b, &c].iter().enumerate() {
                let ro = RotationOffsets::new(g, max3, 0, 0);
                let bc = ro.offsets.len();
                let mut rotations: [Option<RotationOffsets>; 24] = std::array::from_fn(|_| None);
                rotations[0] = Some(ro);
                analyzed.push(crate::analysis::AnalyzedPiece {
                    rotations,
                    placements: Vec::new(),
                    block_count: bc,
                    color: (i + 1) as u8,
                    canonical_index: i + 1,
                    group_count: 1,
                    disasm_group: groups[i],
                    weight: 1,
                });
                pls.push(PiecePlacement {
                    offset: 0,
                    rotation: 0,
                });
            }
            (
                AnalysisResult {
                    result_max: max3,
                    result_offsets: Vec::new(),
                    edge_offsets: Vec::new(),
                    empty_room: 0,
                    cage_ro: None,
            result_colors: None,
                    pieces: analyzed,
                    sorted_indices: vec![0, 1, 2],
                    result_symmetry: [false; 24],
                },
                pls,
            )
        };

        let mut disasm = Disassembler::new();
        let mut stats = PuzzleStats::default();
        let (a_no_grp, pl) = make([0, 0, 0]);
        assert!(disasm.disassemble(&a_no_grp, &pl, 3, &mut stats).is_none());

        let (a_grp, pl_g) = make([1, 1, 0]);
        let shifts = disasm
            .disassemble(&a_grp, &pl_g, 3, &mut stats)
            .expect("free piece 3 exits and remaining group [1, 1] completes");
        assert_eq!(shifts.len(), 2);
        assert_eq!(shifts[1].pieces, vec![3]);
    }

    #[test]
    fn piece_weight_keeps_heavy_piece_stationary() {
        // Two pieces: piece 1 (heavy, weight 10) at x=0, piece 2 (light, weight 1) at x=1.
        // Piece 2 should move away rather than piece 1 moving.
        let max = Int3D::new(3, 1, 1);
        let mut a = VoxelGrid::new(max);
        a.set(0, 0, 0, 1);
        let mut b = VoxelGrid::new(max);
        b.set(1, 0, 0, 2);

        let mut analyzed = Vec::new();
        let mut pls = Vec::new();
        for (i, (g, w)) in [(&a, 10u32), (&b, 1u32)].iter().enumerate() {
            let ro = RotationOffsets::new(g, max, 0, 0);
            let bc = ro.offsets.len();
            let mut rotations: [Option<RotationOffsets>; 24] = std::array::from_fn(|_| None);
            rotations[0] = Some(ro);
            analyzed.push(crate::analysis::AnalyzedPiece {
                rotations,
                placements: Vec::new(),
                block_count: bc,
                color: (i + 1) as u8,
                canonical_index: i + 1,
                group_count: 1,
                disasm_group: 0,
                weight: *w,
            });
            pls.push(PiecePlacement {
                offset: 0,
                rotation: 0,
            });
        }
        let analysis = AnalysisResult {
            result_max: max,
            result_offsets: Vec::new(),
            edge_offsets: Vec::new(),
            empty_room: 0,
            cage_ro: None,
            result_colors: None,
            pieces: analyzed,
            sorted_indices: vec![0, 1],
            result_symmetry: [false; 24],
        };
        let mut disasm = Disassembler::new();
        let mut stats = PuzzleStats::default();
        let shifts = disasm
            .disassemble(&analysis, &pls, 2, &mut stats)
            .expect("2 pieces separate");
        assert_eq!(shifts.len(), 3);
        assert_eq!(shifts[1].pieces, vec![2], "lighter piece #2 must exit first");
        assert_eq!(shifts[2].pieces, vec![1], "last piece #1 exits last");
    }

    #[test]
    fn color_constraints_enforce_rules_preserve_asymmetry_and_allow_wildcards() {
        // 2x1x1 result: x=0 is Red (1), x=1 is Blue (2).
        let mut puz = Puzzle::new();
        puz.result = VoxelGrid::new(Int3D::new(2, 1, 1));
        puz.result.set(0, 0, 0, 1);
        puz.result.set(1, 0, 0, 1);
        puz.add_constraint_color(crate::types::ConstraintColor::new(220, 40, 40)); // 1 = Red
        puz.add_constraint_color(crate::types::ConstraintColor::new(40, 90, 220)); // 2 = Blue
        puz.result_colors = VoxelGrid::new(Int3D::new(2, 1, 1));
        puz.result_colors.set(0, 0, 0, 1);
        puz.result_colors.set(1, 0, 0, 2);

        // Two 1x1x1 pieces: piece 1 is Red (1), piece 2 is Uncolored wildcard (0).
        let mut p1 = VoxelGrid::new(Int3D::new(1, 1, 1));
        p1.set(0, 0, 0, 1);
        let mut p2 = VoxelGrid::new(Int3D::new(1, 1, 1));
        p2.set(0, 0, 0, 2);
        puz.pieces = vec![p1, p2];

        let mut pc1 = VoxelGrid::new(Int3D::new(1, 1, 1));
        pc1.set(0, 0, 0, 1); // Red
        puz.piece_colors = vec![pc1, VoxelGrid::default()];

        let report = solve_puzzle(&puz).expect("solve colored 2-voxel puzzle");
        assert_eq!(report.solutions.len(), 1);
        let sol = &report.solutions[0];
        assert_eq!(sol.grid.get(0, 0, 0), 1, "Red piece must land on Red result voxel");
        assert_eq!(sol.grid.get(1, 0, 0), 2, "Uncolored wildcard piece lands on Blue voxel");

        // Now restrict piece 2 to Red (1) as well -> impossible since result has a Blue voxel!
        let mut pc2 = VoxelGrid::new(Int3D::new(1, 1, 1));
        pc2.set(0, 0, 0, 1);
        puz.piece_colors[1] = pc2;
        assert!(
            solve_puzzle(&puz).is_err() || solve_puzzle(&puz).unwrap().solutions.is_empty(),
            "two Red pieces must not fit into a Red+Blue result"
        );

        // Now test apply_result_colors_from_solution:
        // Reset piece colors, solve unconstrained -> 1 solution where piece 1 is at x=0 or x=1.
        // Paint result_colors (x=0 -> Red, x=1 -> Blue) and project onto pieces from that solution,
        // then re-solve and verify the exact same solution remains valid!
        let mut puz2 = Puzzle::new();
        puz2.result = VoxelGrid::new(Int3D::new(2, 1, 1));
        puz2.result.set(0, 0, 0, 1);
        puz2.result.set(1, 0, 0, 1);
        puz2.pieces = puz.pieces.clone();
        let unconstrained = solve_puzzle(&puz2).expect("unconstrained solve");
        puz2.solutions = unconstrained.solutions;
        puz2.add_constraint_color(crate::types::ConstraintColor::new(220, 40, 40));
        puz2.add_constraint_color(crate::types::ConstraintColor::new(40, 90, 220));
        puz2.result_colors = VoxelGrid::new(Int3D::new(2, 1, 1));
        puz2.result_colors.set(0, 0, 0, 1);
        puz2.result_colors.set(1, 0, 0, 2);
        assert_eq!(puz2.apply_result_colors_from_solution(0), 2);
        let rescanned = solve_puzzle(&puz2).expect("rescan after applying solution colors");
        assert_eq!(rescanned.solutions.len(), 1);
        assert_eq!(rescanned.solutions[0].grid, puz2.solutions[0].grid);
    }
}
