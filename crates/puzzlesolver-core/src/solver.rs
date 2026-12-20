use std::collections::HashSet;

use crate::analysis::{analyze_puzzle, AnalysisError, AnalysisResult};
use crate::types::{
    is_duplicate_solution, offset_for_max, xyz_from_offset, Int3D, PiecePlacement, Puzzle,
    PuzzleSolution, PuzzleStats, ShiftEntry, SolveOptions, VoxelGrid, MAX_MOVES_PER_PIECE,
    MAX_PIECES, OUT_OF_PUZ_POS,
};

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
    num_words: usize,
    chosen: Vec<usize>,
    stack: Vec<ScanFrame>,
    scan_count: u64,
    pub stats: PuzzleStats,
    pub solutions: Vec<PuzzleSolution>,
    pub newly_found: Vec<PuzzleSolution>,
    finished: bool,
}

impl IncrementalSolver {
    pub fn new(puzzle: &Puzzle) -> Result<Self, AnalysisError> {
        let analysis = analyze_puzzle(puzzle)?;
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
            if puzzle.options.outer_limits {
                for &off in &analysis.edge_offsets {
                    let bit = offset_to_bit[off as usize];
                    pf[bit / 64] &= !(1u64 << (bit % 64));
                }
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
        let mut solver = Self {
            options: puzzle.options,
            piece_count,
            analysis,
            all_placements,
            all_piece_counts,
            solution_bits,
            pre_filler_bits,
            num_words,
            chosen: Vec::with_capacity(piece_count),
            stack: Vec::with_capacity(piece_count + 1),
            scan_count: 0,
            stats: PuzzleStats::default(),
            solutions: Vec::new(),
            newly_found: Vec::new(),
            finished: false,
        };

        if let Some(frame) =
            solver.push_frame(0, initial_piece_mask, &initial_indices, 0, 0)
        {
            solver.stack.push(frame);
        } else {
            solver.stats.total_piece_checked += solver.scan_count;
            solver.scan_count = 0;
            solver.stats.progress = 100_000;
            solver.finished = true;
        }
        Ok(solver)
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn drain_new_solutions(&mut self) -> Vec<PuzzleSolution> {
        std::mem::take(&mut self.newly_found)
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

        let mut filler = vec![0u64; self.num_words];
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
                filler[w] |= info.bits[w];
            }
            piece_set_bits |= 1u64 << info.from_piece_nr;
            next_candidates.push(idx);
        }

        let coverage_ok = (0..self.num_words)
            .all(|w| (self.solution_bits[w] | self.pre_filler_bits[w] | filler[w]) == !0u64);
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
        if self.finished {
            return StepStatus::Finished;
        }

        let mut steps = 0usize;
        while steps < max_steps {
            steps += 1;

            let Some(frame) = self.stack.last_mut() else {
                self.stats.total_piece_checked += self.scan_count;
                self.scan_count = 0;
                self.stats.progress = 100_000;
                self.solutions.sort_by_key(|s| s.shifts.len());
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
                self.chosen.push(cand_idx);
                self.on_solution_found();
                self.chosen.pop();
            } else {
                let bits = &self.all_placements[cand_idx].bits;
                for w in 0..self.num_words {
                    self.solution_bits[w] |= bits[w];
                }
                let rem = self.all_placements[cand_idx].from_piece_nr;
                self.all_piece_counts[rem as usize] -= 1;
                self.chosen.push(cand_idx);
                frame.placed_cand = Some((cand_idx, rem));

                let prev_candidates = self.stack.last().unwrap().candidates.clone();
                if let Some(child) =
                    self.push_frame(depth + 1, piece_mask, &prev_candidates, rem, mo_idx + 1)
                {
                    self.stack.push(child);
                }
            }
        }

        self.update_progress();
        StepStatus::Running
    }

    fn on_solution_found(&mut self) {
        self.stats.solutions_assembled += 1;

        let (sol_grid, placements) = self.build_viewable_assembly();

        let shifts = if self.options.disassemble {
            let mut disasm = Disassembler::new(&self.analysis);
            let Some(shifts) =
                disasm.disassemble(&placements, self.piece_count, &mut self.stats)
            else {
                return;
            };
            shifts
        } else {
            Vec::new()
        };

        if !self.options.save_solutions {
            self.stats.solutions_disassembled += 1;
            return;
        }

        if self.options.allow_doubles || !is_duplicate_solution(&self.solutions, &sol_grid) {
            self.stats.solutions_disassembled += 1;
            let sol = PuzzleSolution::new(sol_grid, placements, shifts);
            self.newly_found.push(sol.clone());
            self.solutions.push(sol);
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
    let mut disasm = Disassembler::new(analysis);
    disasm.disassemble(placements, piece_count, &mut stats)
}

#[derive(Clone)]
struct BfsNode {
    from_idx: usize,
    positions: Vec<Int3D>,
    angle: i8,
    from_pieces: [bool; MAX_PIECES],
}

struct PrevNode {
    from_idx: usize,
    piece1_ofs: Int3D,
    /// Relative positions for pieces `piece1_index + 1 .. piece_count` (0 for removed pieces).
    rel_positions: Vec<Int3D>,
}

struct Disassembler<'a> {
    analysis: &'a AnalysisResult,
    /// `dist[p1][p2][axis]` (`axis` in `0..3` for X, Y, Z):
    /// `0` = direct contact (moving `p1` toward `+axis` pushes `p2`),
    /// `>0` = free slide gap before collision,
    /// `127` = no collision along that axis.
    dist: [[[i8; 3]; MAX_PIECES]; MAX_PIECES],
    cache_pos: [Int3D; MAX_PIECES],
    cache_pl: [PiecePlacement; MAX_PIECES],
}

impl<'a> Disassembler<'a> {
    fn new(analysis: &'a AnalysisResult) -> Self {
        Self {
            analysis,
            dist: [[[127; 3]; MAX_PIECES]; MAX_PIECES],
            cache_pos: [Int3D::new(i16::MIN, i16::MIN, i16::MIN); MAX_PIECES],
            cache_pl: [PiecePlacement {
                offset: u16::MAX,
                rotation: 255,
            }; MAX_PIECES],
        }
    }

    fn reset_cache(&mut self) {
        self.cache_pos = [Int3D::new(i16::MIN, i16::MIN, i16::MIN); MAX_PIECES];
        self.cache_pl = [PiecePlacement {
            offset: u16::MAX,
            rotation: 255,
        }; MAX_PIECES];
    }

    fn disassemble(
        &mut self,
        placements: &[PiecePlacement],
        piece_count: usize,
        stats: &mut PuzzleStats,
    ) -> Option<Vec<ShiftEntry>> {
        self.reset_cache();
        let mut out_of_puzzle = vec![false; piece_count];
        let mut sub_move_level = vec![0u8; piece_count];
        let mut pieces_remaining = piece_count;
        let mut current_pos = vec![Int3D::ZERO; piece_count];
        let mut history: Vec<Vec<Int3D>> = vec![current_pos.clone()];

        while pieces_remaining > 0 {
            let piece1_index = out_of_puzzle.iter().position(|&out| !out)?;
            let max_pieces_to_move = (pieces_remaining / 2).max(1);

            let mut prev_nodes: Vec<PrevNode> = Vec::new();
            let mut visited: HashSet<Vec<[i16; 3]>> = HashSet::new();
            let mut cur_frontier: Vec<BfsNode> = Vec::new();
            let mut next_frontier: Vec<BfsNode> = Vec::new();

            let make_key = |pos: &[Int3D], out: &[bool]| -> Vec<[i16; 3]> {
                let anchor = pos[piece1_index];
                let mut key = Vec::with_capacity(piece_count - piece1_index - 1);
                for t in (piece1_index + 1)..piece_count {
                    if !out[t] {
                        let d = pos[t].sub(anchor);
                        key.push([d.x, d.y, d.z]);
                    } else {
                        key.push([0, 0, 0]);
                    }
                }
                key
            };

            let make_rel = |pos: &[Int3D], out: &[bool]| -> Vec<Int3D> {
                let anchor = pos[piece1_index];
                let mut rel = vec![Int3D::ZERO; piece_count];
                for t in (piece1_index + 1)..piece_count {
                    if !out[t] {
                        rel[t] = pos[t].sub(anchor);
                    }
                }
                rel
            };

            // Seed BFS with current state.
            let seed_key = make_key(&current_pos, &out_of_puzzle);
            visited.insert(seed_key);
            prev_nodes.push(PrevNode {
                from_idx: usize::MAX,
                piece1_ofs: current_pos[piece1_index],
                rel_positions: make_rel(&current_pos, &out_of_puzzle),
            });
            next_frontier.push(BfsNode {
                from_idx: 0,
                positions: current_pos.clone(),
                angle: 0,
                from_pieces: [false; MAX_PIECES],
            });

            let mut found_exit: Option<(usize, usize, Vec<Int3D>)> = None; // (prev_idx, exit_piece_1based_or_0, new_pos)
            let mut tree_depth = 0usize;

            while !next_frontier.is_empty() && found_exit.is_none() {
                tree_depth += 1;
                std::mem::swap(&mut cur_frontier, &mut next_frontier);
                next_frontier.clear();

                'expand: for node in &cur_frontier {
                    self.update_distance_array(placements, &node.positions, piece_count, stats);

                    for angle in [-3i8, -2, -1, 1, 2, 3] {
                        for piece_nr in 0..piece_count {
                            if out_of_puzzle[piece_nr] || sub_move_level[piece_nr] != 0 {
                                continue;
                            }
                            // Immediate back-and-forth / repeat axis pruning.
                            if node.from_pieces[piece_nr]
                                && (node.angle == -angle || node.angle == angle)
                            {
                                continue;
                            }

                            let mut move_piece = [false; MAX_PIECES];
                            let mut max_move_len: i16 = OUT_OF_PUZ_POS;
                            let mut move_count = 0usize;
                            self.collect_move_group(
                                piece_nr,
                                angle,
                                piece_count,
                                max_pieces_to_move,
                                &out_of_puzzle,
                                &mut move_piece,
                                &mut move_count,
                                &mut max_move_len,
                            );

                            if move_count > max_pieces_to_move {
                                continue;
                            }

                            if max_move_len == OUT_OF_PUZ_POS {
                                let exit_dist = if move_count > 1 {
                                    match angle.abs() {
                                        1 => self.analysis.result_max.x * 2,
                                        2 => self.analysis.result_max.y * 2,
                                        3 => self.analysis.result_max.z * 2,
                                        _ => OUT_OF_PUZ_POS,
                                    }
                                } else {
                                    OUT_OF_PUZ_POS
                                };
                                let new_pos =
                                    apply_move(&node.positions, &move_piece, angle, exit_dist, piece_count);
                                stats.total_piece_moved += 1;

                                // Exit moves are the BFS goal: do not suppress them via `visited`
                                // (e.g. when only `piece1_index` remains, its relative key is all zeros).
                                let idx = prev_nodes.len();
                                prev_nodes.push(PrevNode {
                                    from_idx: node.from_idx,
                                    piece1_ofs: new_pos[piece1_index],
                                    rel_positions: make_rel(&new_pos, &out_of_puzzle),
                                });
                                if move_count > 1 {
                                    // Push stationary remaining pieces onto SubMoveLevel.
                                    for q in 0..piece_count {
                                        if !move_piece[q] && !out_of_puzzle[q] {
                                            if sub_move_level[q] == 0 {
                                                pieces_remaining -= 1;
                                            }
                                            sub_move_level[q] += 1;
                                        }
                                    }
                                    found_exit = Some((idx, 0, new_pos));
                                } else {
                                    pieces_remaining -= 1;
                                    found_exit = Some((idx, piece_nr + 1, new_pos));
                                }
                                break 'expand;
                            } else {
                                for step in 1..=max_move_len {
                                    let new_pos =
                                        apply_move(&node.positions, &move_piece, angle, step, piece_count);
                                    stats.total_piece_moved += 1;

                                    let key = make_key(&new_pos, &out_of_puzzle);
                                    if !visited.insert(key) {
                                        continue;
                                    }
                                    if prev_nodes.len() >= MAX_MOVES_PER_PIECE {
                                        continue;
                                    }
                                    let idx = prev_nodes.len();
                                    prev_nodes.push(PrevNode {
                                        from_idx: node.from_idx,
                                        piece1_ofs: new_pos[piece1_index],
                                        rel_positions: make_rel(&new_pos, &out_of_puzzle),
                                    });
                                    if next_frontier.len() < MAX_MOVES_PER_PIECE {
                                        next_frontier.push(BfsNode {
                                            from_idx: idx,
                                            positions: new_pos,
                                            angle,
                                            from_pieces: move_piece,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }

            let Some((mut exit_idx, exit_piece_1based, exit_pos)) = found_exit else {
                return None;
            };

            // Reconstruct wave path in reverse.
            let mut wave: Vec<Vec<Int3D>> = vec![Vec::new(); tree_depth];
            let base_pos = history.last().cloned().unwrap_or_else(|| vec![Int3D::ZERO; piece_count]);
            for slot in (0..tree_depth).rev() {
                let pnode = &prev_nodes[exit_idx];
                let mut pos = base_pos.clone();
                pos[piece1_index] = pnode.piece1_ofs;
                for t in (piece1_index + 1)..piece_count {
                    if !out_of_puzzle[t] {
                        pos[t] = pnode.rel_positions[t].add(pnode.piece1_ofs);
                    }
                }
                wave[slot] = pos;
                exit_idx = pnode.from_idx;
            }
            history.extend(wave);
            current_pos = exit_pos;

            if exit_piece_1based != 0 {
                out_of_puzzle[exit_piece_1based - 1] = true;
            }

            // PopSubMoves when current detached sub-assembly is completely separated.
            if pieces_remaining == 0 {
                for q in 0..piece_count {
                    if sub_move_level[q] != 0 {
                        sub_move_level[q] -= 1;
                        if sub_move_level[q] == 0 {
                            pieces_remaining += 1;
                        }
                    }
                }
            }
        }

        // Convert cumulative positions into relative ShiftEntry list.
        let mut shifts = Vec::with_capacity(history.len());
        shifts.push(ShiftEntry {
            delta: Int3D::ZERO,
            pieces: Vec::new(),
        });
        for t in 1..history.len() {
            let mut delta = Int3D::ZERO;
            let mut pieces = Vec::new();
            for p in 0..piece_count {
                if history[t][p] != history[t - 1][p] {
                    delta = history[t][p].sub(history[t - 1][p]);
                    pieces.push((p + 1) as u8);
                }
            }
            if !pieces.is_empty() {
                shifts.push(ShiftEntry { delta, pieces });
            }
        }

        Some(shifts)
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_move_group(
        &self,
        piece_nr: usize,
        angle: i8,
        piece_count: usize,
        max_pieces_to_move: usize,
        out_of_puzzle: &[bool],
        move_piece: &mut [bool; MAX_PIECES],
        move_count: &mut usize,
        max_move_len: &mut i16,
    ) {
        *move_count += 1;
        if *move_count > max_pieces_to_move {
            return;
        }
        move_piece[piece_nr] = true;
        let axis = (angle.abs() - 1) as usize;

        for other in 0..piece_count {
            if move_piece[other] || out_of_puzzle[other] {
                continue;
            }
            let hit = if angle > 0 {
                self.dist[other][piece_nr][axis]
            } else {
                self.dist[piece_nr][other][axis]
            };
            if hit == 0 {
                self.collect_move_group(
                    other,
                    angle,
                    piece_count,
                    max_pieces_to_move,
                    out_of_puzzle,
                    move_piece,
                    move_count,
                    max_move_len,
                );
                if *move_count > max_pieces_to_move {
                    return;
                }
            } else if hit > 0 && (hit as i16) < *max_move_len {
                *max_move_len = hit as i16;
            }
        }
    }

    /// Recomputes pairwise directional distances for pieces that moved since the last call.
    /// Fixes the legacy Delphi copy-paste bug where Y and X axes used `min_to.z - min_from.z - 1`
    /// for their `SmallestVal` early-exit threshold.
    fn update_distance_array(
        &mut self,
        placements: &[PiecePlacement],
        current_pos: &[Int3D],
        piece_count: usize,
        stats: &mut PuzzleStats,
    ) {
        stats.total_puzzle_move_check += 1;
        let mut dirty = [false; MAX_PIECES];
        for i in 0..piece_count {
            if placements[i] != self.cache_pl[i] || current_pos[i] != self.cache_pos[i] {
                dirty[i] = true;
                self.cache_pl[i] = placements[i];
                self.cache_pos[i] = current_pos[i];
            }
        }

        let bounds = |p: usize| -> Option<(Int3D, Int3D)> {
            let pos = current_pos[p];
            if pos.x.abs() >= 100 || pos.y.abs() >= 100 || pos.z.abs() >= 100 {
                return None;
            }
            let ro = self.analysis.pieces[p].rotations[placements[p].rotation as usize]
                .as_ref()?;
            let origin = pos.add(xyz_from_offset(
                self.analysis.result_max,
                placements[p].offset as usize,
            ));
            let hi = Int3D::new(
                origin.x + ro.max.x - 1,
                origin.y + ro.max.y - 1,
                origin.z + ro.max.z - 1,
            );
            Some((origin, hi))
        };

        let has_block = |p: usize, origin: Int3D, x: i16, y: i16, z: i16| -> bool {
            let lx = x - origin.x;
            let ly = y - origin.y;
            let lz = z - origin.z;
            if lx < 0 || ly < 0 || lz < 0 {
                return false;
            }
            let ro = self.analysis.pieces[p].rotations[placements[p].rotation as usize]
                .as_ref()
                .unwrap();
            if lx >= ro.max.x || ly >= ro.max.y || lz >= ro.max.z {
                return false;
            }
            ro.rot_grid.data[offset_for_max(ro.max, Int3D::new(lx, ly, lz))] != 0
        };

        for p1 in 0..piece_count.saturating_sub(1) {
            let Some((a_lo, a_hi)) = bounds(p1) else {
                continue;
            };
            for p2 in (p1 + 1)..piece_count {
                if !dirty[p1] && !dirty[p2] {
                    continue;
                }
                let Some((b_lo, b_hi)) = bounds(p2) else {
                    continue;
                };

                let (x_ov, x_min_f, x_min_t, x_max_f, x_max_t) =
                    overlap_ranges(a_lo.x, a_hi.x, b_lo.x, b_hi.x);
                let (y_ov, y_min_f, y_min_t, y_max_f, y_max_t) =
                    overlap_ranges(a_lo.y, a_hi.y, b_lo.y, b_hi.y);
                let (z_ov, z_min_f, z_min_t, z_max_f, z_max_t) =
                    overlap_ranges(a_lo.z, a_hi.z, b_lo.z, b_hi.z);

                // Z axis (index 2)
                let (mut d1, mut d2) = (127i8, 127i8);
                if x_ov && y_ov {
                    let mut reached = 0;
                    'zloop: for x in x_min_f..=x_min_t {
                        for y in y_min_f..=y_min_t {
                            let (mut z1, mut z2) = (i16::MAX, i16::MAX);
                            let target = if z_ov { 0 } else { z_min_t - z_min_f - 1 };
                            let scan_range = |z: i16,
                                              z1: &mut i16,
                                              z2: &mut i16,
                                              d1: &mut i8,
                                              d2: &mut i8,
                                              reached: &mut i32| {
                                if has_block(p1, a_lo, x, y, z) {
                                    *z1 = z;
                                    if *z2 != i16::MAX {
                                        let gap = (*z1 - *z2 - 1).clamp(-128, 127) as i8;
                                        if gap < *d2 {
                                            if gap as i16 == target {
                                                *reached += 1;
                                            }
                                            *d2 = gap;
                                        }
                                    }
                                } else if has_block(p2, b_lo, x, y, z) {
                                    *z2 = z;
                                    if *z1 != i16::MAX {
                                        let gap = (*z2 - *z1 - 1).clamp(-128, 127) as i8;
                                        if gap < *d1 {
                                            if gap as i16 == target {
                                                *reached += 1;
                                            }
                                            *d1 = gap;
                                        }
                                    }
                                }
                            };
                            if z_ov {
                                for z in z_max_f..=z_max_t {
                                    scan_range(z, &mut z1, &mut z2, &mut d1, &mut d2, &mut reached);
                                }
                                if reached >= 2 {
                                    break 'zloop;
                                }
                            } else {
                                for z in z_max_f..=z_min_f {
                                    scan_range(z, &mut z1, &mut z2, &mut d1, &mut d2, &mut reached);
                                }
                                for z in z_min_t..=z_max_t {
                                    scan_range(z, &mut z1, &mut z2, &mut d1, &mut d2, &mut reached);
                                }
                                if reached >= 1 {
                                    break 'zloop;
                                }
                            }
                        }
                    }
                }
                self.dist[p1][p2][2] = d1;
                self.dist[p2][p1][2] = d2;

                // Y axis (index 1) — FIXED target uses y_min_t - y_min_f - 1
                let (mut d1, mut d2) = (127i8, 127i8);
                if x_ov && z_ov {
                    let mut reached = 0;
                    'yloop: for x in x_min_f..=x_min_t {
                        for z in z_min_f..=z_min_t {
                            let (mut y1, mut y2) = (i16::MAX, i16::MAX);
                            let target = if y_ov { 0 } else { y_min_t - y_min_f - 1 };
                            let scan_range = |y: i16,
                                              y1: &mut i16,
                                              y2: &mut i16,
                                              d1: &mut i8,
                                              d2: &mut i8,
                                              reached: &mut i32| {
                                if has_block(p1, a_lo, x, y, z) {
                                    *y1 = y;
                                    if *y2 != i16::MAX {
                                        let gap = (*y1 - *y2 - 1).clamp(-128, 127) as i8;
                                        if gap < *d2 {
                                            if gap as i16 == target {
                                                *reached += 1;
                                            }
                                            *d2 = gap;
                                        }
                                    }
                                } else if has_block(p2, b_lo, x, y, z) {
                                    *y2 = y;
                                    if *y1 != i16::MAX {
                                        let gap = (*y2 - *y1 - 1).clamp(-128, 127) as i8;
                                        if gap < *d1 {
                                            if gap as i16 == target {
                                                *reached += 1;
                                            }
                                            *d1 = gap;
                                        }
                                    }
                                }
                            };
                            if y_ov {
                                for y in y_max_f..=y_max_t {
                                    scan_range(y, &mut y1, &mut y2, &mut d1, &mut d2, &mut reached);
                                }
                                if reached >= 2 {
                                    break 'yloop;
                                }
                            } else {
                                for y in y_max_f..=y_min_f {
                                    scan_range(y, &mut y1, &mut y2, &mut d1, &mut d2, &mut reached);
                                }
                                for y in y_min_t..=y_max_t {
                                    scan_range(y, &mut y1, &mut y2, &mut d1, &mut d2, &mut reached);
                                }
                                if reached >= 1 {
                                    break 'yloop;
                                }
                            }
                        }
                    }
                }
                self.dist[p1][p2][1] = d1;
                self.dist[p2][p1][1] = d2;

                // X axis (index 0) — FIXED target uses x_min_t - x_min_f - 1
                let (mut d1, mut d2) = (127i8, 127i8);
                if y_ov && z_ov {
                    let mut reached = 0;
                    'xloop: for z in z_min_f..=z_min_t {
                        for y in y_min_f..=y_min_t {
                            let (mut x1, mut x2) = (i16::MAX, i16::MAX);
                            let target = if x_ov { 0 } else { x_min_t - x_min_f - 1 };
                            let scan_range = |x: i16,
                                              x1: &mut i16,
                                              x2: &mut i16,
                                              d1: &mut i8,
                                              d2: &mut i8,
                                              reached: &mut i32| {
                                if has_block(p1, a_lo, x, y, z) {
                                    *x1 = x;
                                    if *x2 != i16::MAX {
                                        let gap = (*x1 - *x2 - 1).clamp(-128, 127) as i8;
                                        if gap < *d2 {
                                            if gap as i16 == target {
                                                *reached += 1;
                                            }
                                            *d2 = gap;
                                        }
                                    }
                                } else if has_block(p2, b_lo, x, y, z) {
                                    *x2 = x;
                                    if *x1 != i16::MAX {
                                        let gap = (*x2 - *x1 - 1).clamp(-128, 127) as i8;
                                        if gap < *d1 {
                                            if gap as i16 == target {
                                                *reached += 1;
                                            }
                                            *d1 = gap;
                                        }
                                    }
                                }
                            };
                            if x_ov {
                                for x in x_max_f..=x_max_t {
                                    scan_range(x, &mut x1, &mut x2, &mut d1, &mut d2, &mut reached);
                                }
                                if reached >= 2 {
                                    break 'xloop;
                                }
                            } else {
                                for x in x_max_f..=x_min_f {
                                    scan_range(x, &mut x1, &mut x2, &mut d1, &mut d2, &mut reached);
                                }
                                for x in x_min_t..=x_max_t {
                                    scan_range(x, &mut x1, &mut x2, &mut d1, &mut d2, &mut reached);
                                }
                                if reached >= 1 {
                                    break 'xloop;
                                }
                            }
                        }
                    }
                }
                self.dist[p1][p2][0] = d1;
                self.dist[p2][p1][0] = d2;
            }
        }
    }
}

#[inline]
fn overlap_ranges(i1: i16, i2: i16, i3: i16, i4: i16) -> (bool, i16, i16, i16, i16) {
    let overlap = !(i2 < i3 || i4 < i1);
    if overlap {
        let (min_f, max_f) = if i3 > i1 { (i3, i1) } else { (i1, i3) };
        let (min_t, max_t) = if i2 < i4 { (i2, i4) } else { (i4, i2) };
        (true, min_f, min_t, max_f, max_t)
    } else if i2 > i3 {
        (false, i4, i1, i3, i2)
    } else {
        (false, i2, i3, i1, i4)
    }
}

fn apply_move(
    positions: &[Int3D],
    move_piece: &[bool; MAX_PIECES],
    angle: i8,
    dist: i16,
    piece_count: usize,
) -> Vec<Int3D> {
    let mut next = positions.to_vec();
    for p in 0..piece_count {
        if !move_piece[p] {
            continue;
        }
        if dist == OUT_OF_PUZ_POS {
            match angle {
                3 => next[p].z = -OUT_OF_PUZ_POS,
                2 => next[p].y = -OUT_OF_PUZ_POS,
                1 => next[p].x = -OUT_OF_PUZ_POS,
                -1 => next[p].x = OUT_OF_PUZ_POS,
                -2 => next[p].y = OUT_OF_PUZ_POS,
                -3 => next[p].z = OUT_OF_PUZ_POS,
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
