use puzzlesolver_core::{
    checkpoint_fingerprint, coalesce_exact_cover_items, coalesce_first_move_items,
    effective_edge_grid, effective_result_grid, refine_to_unique, solution_rank_u64_by,
    ExactCoverWorkItem, FirstMoveWorkItem, GeneratorCheckpoint, GeneratorCheckpointKind,
    GeneratorOptions, GeneratorSortBy, GeneratorStats, IncrementalGenerator, Puzzle,
    PuzzleSolution, RefineOptions, StepStatus, UniquenessReport, VoxelGrid,
    CHECKPOINT_TOTAL_WEIGHT,
};
#[cfg(not(target_arch = "wasm32"))]
use puzzlesolver_core::{
    analyze_critical_path_cancellable, canonical_move_signature, solution_quality_key_by,
    verify_solution_uniqueness_cancellable, DEFAULT_UNIQUENESS_MAX_STEPS,
};
#[cfg(target_arch = "wasm32")]
use puzzlesolver_core::{analyze_critical_path, verify_solution_uniqueness};

pub struct GeneratorUpdate {
    pub stats: GeneratorStats,
    pub replace_solutions: Option<Vec<PuzzleSolution>>,
    pub checkpoint: Option<GeneratorCheckpoint>,
    pub active_threads: usize,
    pub finished: bool,
    pub cancelled: bool,
    pub error: Option<String>,
}

#[cfg(not(target_arch = "wasm32"))]
pub struct GeneratorRunner {
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    rx: std::sync::mpsc::Receiver<GeneratorUpdate>,
    running: bool,
}

#[cfg(not(target_arch = "wasm32"))]
struct WorkerMsg {
    stats: GeneratorStats,
    solutions: Vec<PuzzleSolution>,
    progress_units: u64,
}

#[cfg(not(target_arch = "wasm32"))]
struct WorkPool<T> {
    queue: std::collections::VecDeque<T>,
    active_workers: usize,
    idle_workers: usize,
    cancelled: bool,
    saved_from_workers: Vec<T>,
}

#[cfg(not(target_arch = "wasm32"))]
impl<T> WorkPool<T> {
    fn new(items: Vec<T>) -> Self {
        Self {
            queue: items.into(),
            active_workers: 0,
            idle_workers: 0,
            cancelled: false,
            saved_from_workers: Vec::new(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
enum ActivePoolKind {
    ExactCover(std::sync::Arc<(std::sync::Mutex<WorkPool<ExactCoverWorkItem>>, std::sync::Condvar)>),
    FirstMove(std::sync::Arc<(std::sync::Mutex<WorkPool<FirstMoveWorkItem>>, std::sync::Condvar)>),
    Sampled {
        target_max_attempts: u64,
        next_seed: std::sync::Arc<std::sync::atomic::AtomicU64>,
        elites: std::sync::Arc<std::sync::Mutex<Vec<(usize, usize, usize, Vec<usize>)>>>,
    },
}

#[cfg(not(target_arch = "wasm32"))]
fn merge_worker_stats(dst: &mut GeneratorStats, src: &GeneratorStats) {
    dst.checked += src.checked;
    dst.pruned += src.pruned;
    dst.valid_connected += src.valid_connected;
    dst.valid_disassemblable += src.valid_disassemblable;
    dst.unique_disassemblable += src.unique_disassemblable;
    dst.duplicates_skipped += src.duplicates_skipped;
    dst.uniqueness_checked += src.uniqueness_checked;
    dst.uniqueness_rejected += src.uniqueness_rejected;
    dst.unique_verified += src.unique_verified;
    dst.uniqueness_refined += src.uniqueness_refined;
    if src.best_level > dst.best_level
        || (src.best_level == dst.best_level && src.best_moves > dst.best_moves)
    {
        dst.best_level = src.best_level;
        dst.best_split_pieces = src.best_split_pieces;
        dst.best_moves = src.best_moves;
    } else if src.best_moves > dst.best_moves {
        dst.best_moves = src.best_moves;
    }
    for i in 0..16 {
        dst.level_counts[i] += src.level_counts[i];
    }
    for i in 0..33 {
        dst.hole_counts[i] += src.hole_counts[i];
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct MergedEntry {
    sol: PuzzleSolution,
    rank: u64,
    piece_key: Option<Vec<u8>>,
    move_key: Option<Vec<u8>>,
}

#[cfg(not(target_arch = "wasm32"))]
fn merge_worker_solutions(
    dst: &mut Vec<MergedEntry>,
    incoming: Vec<PuzzleSolution>,
    cap: usize,
    dedup_probe: Option<&IncrementalGenerator>,
    dedup_piece_sets: bool,
    diverse_moves_only: bool,
    sort_by: GeneratorSortBy,
    global_min_rank: &std::sync::atomic::AtomicU64,
) -> bool {
    use std::sync::atomic::Ordering;

    if incoming.is_empty() {
        return false;
    }
    let mut changed = false;
    for sol in incoming {
        let rank = solution_rank_u64_by(&sol, sort_by);
        // Fast-reject before computing expensive canonical dedup keys!
        if dst.len() >= cap {
            if let Some(last) = dst.last() {
                if rank <= last.rank {
                    continue;
                }
            }
        }
        let piece_key = if dedup_piece_sets {
            if let Some(probe) = dedup_probe {
                let pk = probe.piece_set_dedup_key(&sol);
                if let Some(dup_idx) = dst
                    .iter()
                    .position(|e| e.piece_key.as_deref() == Some(pk.as_slice()))
                {
                    if solution_quality_key_by(&sol, sort_by)
                        > solution_quality_key_by(&dst[dup_idx].sol, sort_by)
                    {
                        let mk = if diverse_moves_only && !sol.shifts.is_empty() {
                            Some(canonical_move_signature(&sol.shifts))
                        } else {
                            None
                        };
                        dst.remove(dup_idx);
                        let insert_at = dst.partition_point(|e| {
                            e.rank > rank || (e.rank == rank && e.sol.grid.data < sol.grid.data)
                        });
                        dst.insert(
                            insert_at,
                            MergedEntry {
                                sol,
                                rank,
                                piece_key: Some(pk),
                                move_key: mk,
                            },
                        );
                        changed = true;
                    }
                    continue;
                }
                Some(pk)
            } else {
                None
            }
        } else {
            None
        };

        let move_key = if diverse_moves_only && !sol.shifts.is_empty() {
            let mk = canonical_move_signature(&sol.shifts);
            if !mk.is_empty() {
                if let Some(dup_idx) = dst
                    .iter()
                    .position(|e| e.move_key.as_deref() == Some(mk.as_slice()))
                {
                    if solution_quality_key_by(&sol, sort_by)
                        > solution_quality_key_by(&dst[dup_idx].sol, sort_by)
                    {
                        dst.remove(dup_idx);
                        let insert_at = dst.partition_point(|e| {
                            e.rank > rank || (e.rank == rank && e.sol.grid.data < sol.grid.data)
                        });
                        dst.insert(
                            insert_at,
                            MergedEntry {
                                sol,
                                rank,
                                piece_key,
                                move_key: Some(mk),
                            },
                        );
                        changed = true;
                    }
                    continue;
                }
                Some(mk)
            } else {
                None
            }
        } else {
            None
        };

        let insert_at = dst.partition_point(|e| {
            e.rank > rank || (e.rank == rank && e.sol.grid.data < sol.grid.data)
        });
        dst.insert(
            insert_at,
            MergedEntry {
                sol,
                rank,
                piece_key,
                move_key,
            },
        );
        if dst.len() > cap {
            dst.truncate(cap);
        }
        if dst.len() >= cap {
            if let Some(last) = dst.last() {
                global_min_rank.fetch_max(last.rank, Ordering::Relaxed);
            }
        }
        changed = true;
    }
    changed
}

#[cfg(not(target_arch = "wasm32"))]
fn merge_saved_elites(
    dst: &mut Vec<(usize, usize, usize, Vec<usize>)>,
    incoming: Vec<(usize, usize, usize, Vec<usize>)>,
    sort_by: GeneratorSortBy,
) {
    for cand in incoming {
        if dst.iter().any(|e| e.3 == cand.3) {
            continue;
        }
        dst.push(cand);
    }
    dst.sort_by(|a, b| match sort_by {
        GeneratorSortBy::HighestLevel => {
            (b.0, b.1, std::cmp::Reverse(b.2)).cmp(&(a.0, a.1, std::cmp::Reverse(a.2)))
        }
        GeneratorSortBy::HighestTotalMoves => {
            (b.1, b.0, std::cmp::Reverse(b.2)).cmp(&(a.1, a.0, std::cmp::Reverse(a.2)))
        }
    });
    dst.truncate(24);
}

#[cfg(not(target_arch = "wasm32"))]
impl GeneratorRunner {
    #[cfg(test)]
    pub fn start(puzzle: Puzzle, options: GeneratorOptions, max_threads: usize) -> Self {
        Self::start_inner(puzzle, options, max_threads, None, Vec::new(), None)
    }

    pub fn start_with_seed(
        puzzle: Puzzle,
        options: GeneratorOptions,
        max_threads: usize,
        seed_solution: Option<VoxelGrid>,
        existing_solutions: Vec<PuzzleSolution>,
    ) -> Self {
        Self::start_inner(
            puzzle,
            options,
            max_threads,
            seed_solution,
            existing_solutions,
            None,
        )
    }

    #[cfg(test)]
    pub fn resume(
        puzzle: Puzzle,
        options: GeneratorOptions,
        max_threads: usize,
        prev_stats: GeneratorStats,
        prev_solutions: Vec<PuzzleSolution>,
        checkpoint: GeneratorCheckpoint,
    ) -> Self {
        Self::start_inner(
            puzzle,
            options,
            max_threads,
            None,
            Vec::new(),
            Some((prev_stats, prev_solutions, checkpoint)),
        )
    }

    pub fn resume_with_seed(
        puzzle: Puzzle,
        options: GeneratorOptions,
        max_threads: usize,
        seed_solution: Option<VoxelGrid>,
        prev_stats: GeneratorStats,
        prev_solutions: Vec<PuzzleSolution>,
        checkpoint: GeneratorCheckpoint,
    ) -> Self {
        Self::start_inner(
            puzzle,
            options,
            max_threads,
            seed_solution,
            Vec::new(),
            Some((prev_stats, prev_solutions, checkpoint)),
        )
    }

    fn start_inner(
        puzzle: Puzzle,
        options: GeneratorOptions,
        max_threads: usize,
        seed_solution: Option<VoxelGrid>,
        existing_solutions: Vec<PuzzleSolution>,
        resume_state: Option<(GeneratorStats, Vec<PuzzleSolution>, GeneratorCheckpoint)>,
    ) -> Self {
        use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
        use std::sync::{mpsc, Arc, Condvar, Mutex};
        use std::time::{Duration, Instant};

        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let (tx, rx) = mpsc::channel();

        std::thread::spawn(move || {
            let tx_panic = tx.clone();
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let start = Instant::now();
                let fp = checkpoint_fingerprint(&puzzle, &options);
                let mut probe = match IncrementalGenerator::new_with_seed(
                    &puzzle,
                    options.clone(),
                    seed_solution.as_ref(),
                ) {
                    Ok(g) => g.with_cancel(cancel_bg.clone()),
                    Err(err) => {
                        let _ = tx.send(GeneratorUpdate {
                            stats: GeneratorStats::default(),
                            replace_solutions: None,
                            checkpoint: None,
                            active_threads: 0,
                            finished: true,
                            cancelled: false,
                            error: Some(err),
                        });
                        return;
                    }
                };

                let cap = options.max_saved.max(1);
                let dedup_piece_sets = options.deduplicate;
                let diverse_moves_only = options.diverse_moves_only;
                let sort_by = options.sort_by;
                let global_min_rank = Arc::new(AtomicU64::new(0));

                let mut agg_stats = GeneratorStats {
                    is_sampled: probe.is_constructive() || probe.is_pattern_hill_climb(),
                    is_hill_climb: probe.is_hill_climb(),
                    ..Default::default()
                };
                let mut base_elapsed_ms: u64 = 0;
                let mut agg_solutions: Vec<MergedEntry> = Vec::new();
                let mut resume_cp: Option<GeneratorCheckpoint> = None;

                if let Some((prev_stats, prev_solutions, cp)) = resume_state {
                    if cp.fingerprint == fp {
                        base_elapsed_ms = prev_stats.elapsed_ms;
                        agg_stats = prev_stats;
                        agg_stats.is_sampled =
                            probe.is_constructive() || probe.is_pattern_hill_climb();
                        agg_stats.is_hill_climb = probe.is_hill_climb();
                        let _ = merge_worker_solutions(
                            &mut agg_solutions,
                            prev_solutions,
                            cap,
                            dedup_piece_sets.then_some(&probe),
                            dedup_piece_sets,
                            diverse_moves_only,
                            sort_by,
                            &global_min_rank,
                        );
                        resume_cp = Some(cp);
                    }
                }
                if resume_cp.is_none() && !existing_solutions.is_empty() {
                    let _ = merge_worker_solutions(
                        &mut agg_solutions,
                        existing_solutions,
                        cap,
                        dedup_piece_sets.then_some(&probe),
                        dedup_piece_sets,
                        diverse_moves_only,
                        sort_by,
                        &global_min_rank,
                    );
                }

                let thread_cap = max_threads.clamp(1, 256);
                let num_workers = std::thread::available_parallelism()
                    .map(|n| n.get().saturating_sub(1).clamp(1, thread_cap))
                    .unwrap_or_else(|_| 4.min(thread_cap));

                // Prepare solid first-move slices if active (needed for both parallel and checkpointing).
                let fm_init = if probe.uses_first_move_tasks() {
                    let (items, total_leaves) = probe.initial_first_move_work_items();
                    let keep_single = resume_cp.is_none()
                        && (num_workers <= 1
                            || items.len() <= 1
                            || (probe.uses_fast_dedup()
                                && options.deduplicate
                                && total_leaves <= 250_000));
                    Some((items, keep_single))
                } else {
                    None
                };

                // If probe finished during construction (e.g. 0 overlaps) and no checkpoint is resuming.
                if probe.is_finished() && resume_cp.is_none() {
                    agg_stats.elapsed_ms = base_elapsed_ms + start.elapsed().as_millis() as u64;
                    merge_worker_stats(&mut agg_stats, &probe.stats);
                    let probe_sols = std::mem::take(&mut probe.solutions);
                    let _ = merge_worker_solutions(
                        &mut agg_solutions,
                        probe_sols,
                        cap,
                        dedup_piece_sets.then_some(&probe),
                        dedup_piece_sets,
                        diverse_moves_only,
                        sort_by,
                        &global_min_rank,
                    );
                    agg_stats.progress = 100_000;
                    let _ = tx.send(GeneratorUpdate {
                        stats: agg_stats,
                        replace_solutions: Some(agg_solutions.into_iter().map(|e| e.sol).collect()),
                        checkpoint: None,
                        active_threads: 0,
                        finished: true,
                        cancelled: false,
                        error: None,
                    });
                    return;
                }

                // Single-threaded fast path for small exact-dedup solid runs (preserves exact cross-orbit counts).
                if let Some((_, true)) = fm_init.as_ref() {
                    probe.raise_min_retain_rank(global_min_rank.load(Ordering::Relaxed));
                    let mut last_send = Instant::now();
                    let mut last_sol_count = 0usize;
                    let mut last_best = (0usize, 0usize);
                    loop {
                        if cancel_bg.load(Ordering::Relaxed) {
                            let remaining =
                                coalesce_first_move_items(probe.export_remaining_first_move_work(
                                    CHECKPOINT_TOTAL_WEIGHT / 2,
                                ));
                            let cp = (!remaining.is_empty()).then_some(GeneratorCheckpoint {
                                fingerprint: fp,
                                total_weight: CHECKPOINT_TOTAL_WEIGHT,
                                completed_weight: (probe.stats.progress.max(0) as u64)
                                    .saturating_mul(CHECKPOINT_TOTAL_WEIGHT / 100_000),
                                kind: GeneratorCheckpointKind::FirstMove { items: remaining },
                            });
                            let mut stats = probe.stats.clone();
                            stats.elapsed_ms = base_elapsed_ms + start.elapsed().as_millis() as u64;
                            let _ = tx.send(GeneratorUpdate {
                                stats,
                                replace_solutions: Some(probe.solutions.clone()),
                                checkpoint: cp,
                                active_threads: 0,
                                finished: true,
                                cancelled: true,
                                error: None,
                            });
                            return;
                        }

                        let status = probe.step_budget(2048);
                        let best = (probe.stats.best_level, probe.stats.best_moves);
                        if status == StepStatus::Finished {
                            let mut stats = probe.stats.clone();
                            stats.elapsed_ms = base_elapsed_ms + start.elapsed().as_millis() as u64;
                            let _ = tx.send(GeneratorUpdate {
                                stats,
                                replace_solutions: Some(probe.solutions.clone()),
                                checkpoint: None,
                                active_threads: 0,
                                finished: true,
                                cancelled: false,
                                error: None,
                            });
                            return;
                        }

                        if last_send.elapsed().as_millis() >= 80
                            || probe.solutions.len() != last_sol_count
                            || best != last_best
                        {
                            let mut stats = probe.stats.clone();
                            stats.elapsed_ms = base_elapsed_ms + start.elapsed().as_millis() as u64;
                            last_sol_count = probe.solutions.len();
                            last_best = best;
                            let _ = tx.send(GeneratorUpdate {
                                stats,
                                replace_solutions: Some(probe.solutions.clone()),
                                checkpoint: None,
                                active_threads: 1,
                                finished: false,
                                cancelled: false,
                                error: None,
                            });
                            last_send = Instant::now();
                        }
                    }
                }

                // Multi-threaded dynamic work-stealing execution (also handles 1-thread exact resume!).
                let (w_tx, w_rx) = mpsc::sync_channel::<WorkerMsg>((num_workers * 4).max(16));
                let active_threads_atomic = Arc::new(AtomicUsize::new(0));
                let idle_threads_atomic = Arc::new(AtomicUsize::new(0));
                let mut handles = Vec::new();
                let total_progress_units: u64;
                let mut completed_units: u64 = 0;
                let active_pool: ActivePoolKind;

                if let Some((init_items, _)) = fm_init {
                    let items = match resume_cp.take() {
                        Some(GeneratorCheckpoint {
                            completed_weight,
                            kind: GeneratorCheckpointKind::FirstMove { items },
                            ..
                        }) => {
                            completed_units = completed_weight;
                            items
                        }
                        _ => init_items,
                    };
                    total_progress_units = CHECKPOINT_TOTAL_WEIGHT;
                    let pool = Arc::new((Mutex::new(WorkPool::new(items)), Condvar::new()));
                    active_pool = ActivePoolKind::FirstMove(pool.clone());

                    for _ in 0..num_workers {
                        let cancel_w = cancel_bg.clone();
                        let mut worker = probe.clone_fresh_worker().with_cancel(cancel_w.clone());
                        let pool_w = pool.clone();
                        let wtx = w_tx.clone();
                        let min_rank_w = global_min_rank.clone();
                        let active_w = active_threads_atomic.clone();
                        let idle_w = idle_threads_atomic.clone();
                        handles.push(std::thread::spawn(move || {
                            let mut last_flush = Instant::now();
                            loop {
                                let item = {
                                    let (lock, cvar) = &*pool_w;
                                    let mut guard = lock.lock().unwrap();
                                    loop {
                                        if cancel_w.load(Ordering::Relaxed) || guard.cancelled {
                                            return;
                                        }
                                        if let Some(it) = guard.queue.pop_front() {
                                            guard.active_workers += 1;
                                            active_w.fetch_add(1, Ordering::Relaxed);
                                            break it;
                                        }
                                        if guard.active_workers == 0 {
                                            cvar.notify_all();
                                            return;
                                        }
                                        guard.idle_workers += 1;
                                        idle_w.fetch_add(1, Ordering::Relaxed);
                                        guard = cvar.wait(guard).unwrap();
                                        guard.idle_workers -= 1;
                                        idle_w.fetch_sub(1, Ordering::Relaxed);
                                    }
                                };

                                let mut cur_weight = item.weight;
                                if worker.reset_to_first_move_item(&item) {
                                    loop {
                                        worker.raise_min_retain_rank(
                                            min_rank_w.load(Ordering::Relaxed),
                                        );
                                        if cancel_w.load(Ordering::Relaxed) {
                                            let rem =
                                                worker.export_remaining_first_move_work(cur_weight);
                                            {
                                                let (lock, cvar) = &*pool_w;
                                                let mut guard = lock.lock().unwrap();
                                                guard.saved_from_workers.extend(rem);
                                                guard.active_workers -= 1;
                                                guard.cancelled = true;
                                                active_w.fetch_sub(1, Ordering::Relaxed);
                                                cvar.notify_all();
                                            }
                                            let (stats, solutions) = worker.take_delta_update();
                                            let _ = wtx.send(WorkerMsg {
                                                stats,
                                                solutions,
                                                progress_units: 0,
                                            });
                                            return;
                                        }
                                        if idle_w.load(Ordering::Relaxed) > 0 {
                                            if let Some((stolen, kept)) =
                                                worker.try_split_first_move_work(cur_weight)
                                            {
                                                cur_weight = kept;
                                                let (lock, cvar) = &*pool_w;
                                                let mut guard = lock.lock().unwrap();
                                                guard.queue.push_back(stolen);
                                                cvar.notify_one();
                                            }
                                        }
                                        let status = worker.step_budget(2048);
                                        if status == StepStatus::Finished {
                                            break;
                                        }
                                        if last_flush.elapsed().as_millis() >= 60 {
                                            let (stats, solutions) = worker.take_delta_update();
                                            if wtx
                                                .send(WorkerMsg {
                                                    stats,
                                                    solutions,
                                                    progress_units: 0,
                                                })
                                                .is_err()
                                            {
                                                let (lock, cvar) = &*pool_w;
                                                let mut guard = lock.lock().unwrap();
                                                guard.active_workers -= 1;
                                                active_w.fetch_sub(1, Ordering::Relaxed);
                                                cvar.notify_all();
                                                return;
                                            }
                                            last_flush = Instant::now();
                                        }
                                    }
                                }

                                {
                                    let (lock, cvar) = &*pool_w;
                                    let mut guard = lock.lock().unwrap();
                                    guard.active_workers -= 1;
                                    active_w.fetch_sub(1, Ordering::Relaxed);
                                    if guard.active_workers == 0 && guard.queue.is_empty() {
                                        cvar.notify_all();
                                    }
                                }
                                let (stats, solutions) = worker.take_delta_update();
                                if wtx
                                    .send(WorkerMsg {
                                        stats,
                                        solutions,
                                        progress_units: cur_weight,
                                    })
                                    .is_err()
                                {
                                    return;
                                }
                                last_flush = Instant::now();
                            }
                        }));
                    }
                } else if probe.is_pattern_hill_climb() || probe.is_constructive() {
                    let is_pattern_hc = probe.is_pattern_hill_climb();
                    let (attempts_done_base, saved_seed, saved_elites) = match resume_cp.take() {
                        Some(GeneratorCheckpoint {
                            kind:
                                GeneratorCheckpointKind::Sampled {
                                    attempts_done,
                                    next_seed,
                                    elites,
                                    ..
                                },
                            ..
                        }) => (attempts_done, next_seed, elites),
                        _ => (0, options.seed, Vec::new()),
                    };
                    let target_max = options.max_sample_attempts.max(1);
                    let remaining_total = target_max.saturating_sub(attempts_done_base);
                    total_progress_units = target_max;
                    completed_units = attempts_done_base;

                    let rem_attempts = Arc::new(AtomicU64::new(remaining_total));
                    let next_seed_val = saved_seed
                        .wrapping_add((num_workers as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
                    let seed_counter = Arc::new(AtomicU64::new(next_seed_val));
                    let shared_elites = Arc::new(Mutex::new(saved_elites.clone()));
                    active_pool = ActivePoolKind::Sampled {
                        target_max_attempts: target_max,
                        next_seed: seed_counter.clone(),
                        elites: shared_elites.clone(),
                    };

                    if remaining_total > 0 {
                        let puzzle_arc = (!is_pattern_hc).then(|| Arc::new(puzzle));
                        let opts_arc = (!is_pattern_hc).then(|| Arc::new(options.clone()));
                        let seed_arc = (!is_pattern_hc).then(|| Arc::new(seed_solution));
                        let chunk_size: u64 = if is_pattern_hc { 4_096 } else { 1_024 };

                        for wi in 0..num_workers {
                            let wtx = w_tx.clone();
                            let cancel_w = cancel_bg.clone();
                            let min_rank_w = global_min_rank.clone();
                            let rem_w = rem_attempts.clone();
                            let elites_w = shared_elites.clone();
                            let active_w = active_threads_atomic.clone();
                            let init_elites = saved_elites.clone();
                            let worker_seed = saved_seed
                                .wrapping_add((wi as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
                            let skip_seed_eval = wi > 0 || attempts_done_base > 0;

                            let mut pattern_worker =
                                is_pattern_hc.then(|| probe.clone_fresh_worker());
                            let p_arc = puzzle_arc.clone();
                            let o_arc = opts_arc.clone();
                            let s_arc = seed_arc.clone();

                            handles.push(std::thread::spawn(move || {
                                active_w.fetch_add(1, Ordering::Relaxed);
                                let mut gen = if let Some(mut w) = pattern_worker.take() {
                                    w = w
                                        .with_cancel(cancel_w.clone())
                                        .with_hill_climb_budget(worker_seed, 1);
                                    if !init_elites.is_empty() {
                                        w.seed_hill_climb_elites(&init_elites);
                                    }
                                    if skip_seed_eval {
                                        w.mark_seed_evaluated();
                                    }
                                    w
                                } else {
                                    let p = p_arc.unwrap();
                                    let o = o_arc.unwrap();
                                    let s = s_arc.unwrap();
                                    let Ok(mut g) = IncrementalGenerator::new_with_seed(
                                        &p,
                                        (*o).clone(),
                                        s.as_ref().as_ref(),
                                    ) else {
                                        active_w.fetch_sub(1, Ordering::Relaxed);
                                        return;
                                    };
                                    g = g
                                        .with_cancel(cancel_w.clone())
                                        .with_constructive_budget(worker_seed, 1);
                                    if skip_seed_eval {
                                        g.mark_seed_evaluated();
                                    }
                                    g
                                };

                                let mut last_flush = Instant::now();
                                let mut total_budget_claimed = 0u64;
                                let mut prev_attempts = 0u64;

                                loop {
                                    if cancel_w.load(Ordering::Relaxed) {
                                        break;
                                    }
                                    // Dynamically claim chunks from shared atomic counter so all
                                    // threads stay 100% busy right up to the final attempts!
                                    let claimed = {
                                        let mut cur = rem_w.load(Ordering::Relaxed);
                                        loop {
                                            if cur == 0 {
                                                break 0;
                                            }
                                            let take = cur.min(chunk_size);
                                            match rem_w.compare_exchange_weak(
                                                cur,
                                                cur - take,
                                                Ordering::Relaxed,
                                                Ordering::Relaxed,
                                            ) {
                                                Ok(_) => break take,
                                                Err(actual) => cur = actual,
                                            }
                                        }
                                    };
                                    if claimed == 0 {
                                        break;
                                    }
                                    total_budget_claimed += claimed;
                                    gen.extend_sample_budget(total_budget_claimed);

                                    let step_sz = if is_pattern_hc { 1024 } else { 64 };
                                    loop {
                                        gen.raise_min_retain_rank(
                                            min_rank_w.load(Ordering::Relaxed),
                                        );
                                        if cancel_w.load(Ordering::Relaxed) {
                                            break;
                                        }
                                        let status = gen.step_budget(step_sz);
                                        if last_flush.elapsed().as_millis() >= 60 {
                                            let (stats, solutions) = gen.take_delta_update();
                                            let cur = gen.constructive_attempts();
                                            let delta = cur.saturating_sub(prev_attempts);
                                            prev_attempts = cur;
                                            if wtx
                                                .send(WorkerMsg {
                                                    stats,
                                                    solutions,
                                                    progress_units: delta,
                                                })
                                                .is_err()
                                            {
                                                active_w.fetch_sub(1, Ordering::Relaxed);
                                                return;
                                            }
                                            last_flush = Instant::now();
                                        }
                                        if status == StepStatus::Finished {
                                            break;
                                        }
                                    }
                                }
                                // Final flush on completion or cancellation.
                                let (stats, solutions) = gen.take_delta_update();
                                let cur = gen.constructive_attempts();
                                let delta = cur.saturating_sub(prev_attempts);
                                if stats.checked > 0
                                    || stats.pruned > 0
                                    || !solutions.is_empty()
                                    || delta > 0
                                {
                                    let _ = wtx.send(WorkerMsg {
                                        stats,
                                        solutions,
                                        progress_units: delta,
                                    });
                                }
                                if is_pattern_hc {
                                    let mut eg = elites_w.lock().unwrap();
                                    merge_saved_elites(
                                        &mut eg,
                                        gen.export_hill_climb_elites(),
                                        sort_by,
                                    );
                                }
                                active_w.fetch_sub(1, Ordering::Relaxed);
                            }));
                        }
                    }
                } else {
                    // General exact-cover (`u64` or `multi`) with dynamic DFS subtree splitting,
                    // plus optional `wgpu` GPU compute offload (using Holey First-Move Closure
                    // orbits when available for a ~10-30x smaller search tree!).
                    let gpu_engine: Option<
                        Arc<Mutex<puzzlesolver_core::gpu_gen::GpuExactCoverEngine>>,
                    > = if probe.supports_gpu_exact_cover() {
                        probe
                            .create_gpu_exact_cover_engine()
                            .ok()
                            .map(|g| Arc::new(Mutex::new(g)))
                    } else {
                        None
                    };
                    let items = match resume_cp.take() {
                        Some(GeneratorCheckpoint {
                            completed_weight,
                            kind: GeneratorCheckpointKind::ExactCover { items },
                            ..
                        }) => {
                            completed_units = completed_weight;
                            items
                        }
                        _ if gpu_engine.is_some() && probe.has_gpu_holey_orbits() => {
                            probe.initial_gpu_holey_orbit_work_items()
                        }
                        _ => probe.initial_exact_cover_work_items(),
                    };
                    total_progress_units = CHECKPOINT_TOTAL_WEIGHT;
                    let pool = Arc::new((Mutex::new(WorkPool::new(items)), Condvar::new()));
                    active_pool = ActivePoolKind::ExactCover(pool.clone());
                    agg_stats.using_gpu = gpu_engine.is_some();

                    for _ in 0..num_workers {
                        let cancel_w = cancel_bg.clone();
                        let mut worker = probe.clone_fresh_worker().with_cancel(cancel_w.clone());
                        let pool_w = pool.clone();
                        let gpu_w = gpu_engine.clone();
                        let wtx = w_tx.clone();
                        let min_rank_w = global_min_rank.clone();
                        let active_w = active_threads_atomic.clone();
                        let idle_w = idle_threads_atomic.clone();
                        handles.push(std::thread::spawn(move || {
                            let mut last_flush = Instant::now();
                            let mut gpu_tasks = Vec::with_capacity(2_048);
                            loop {
                                let item = {
                                    let (lock, cvar) = &*pool_w;
                                    let mut guard = lock.lock().unwrap();
                                    loop {
                                        if cancel_w.load(Ordering::Relaxed) || guard.cancelled {
                                            return;
                                        }
                                        if let Some(it) = guard.queue.pop_front() {
                                            guard.active_workers += 1;
                                            active_w.fetch_add(1, Ordering::Relaxed);
                                            break it;
                                        }
                                        if guard.active_workers == 0 {
                                            cvar.notify_all();
                                            return;
                                        }
                                        guard.idle_workers += 1;
                                        idle_w.fetch_add(1, Ordering::Relaxed);
                                        guard = cvar.wait(guard).unwrap();
                                        guard.idle_workers -= 1;
                                        idle_w.fetch_sub(1, Ordering::Relaxed);
                                    }
                                };

                                let mut cur_weight = item.weight;
                                if worker.reset_to_exact_cover_item(&item) {
                                    loop {
                                        worker.raise_min_retain_rank(
                                            min_rank_w.load(Ordering::Relaxed),
                                        );
                                        if cancel_w.load(Ordering::Relaxed) {
                                            let rem = worker
                                                .export_remaining_exact_cover_work(cur_weight);
                                            {
                                                let (lock, cvar) = &*pool_w;
                                                let mut guard = lock.lock().unwrap();
                                                guard.saved_from_workers.extend(rem);
                                                guard.active_workers -= 1;
                                                guard.cancelled = true;
                                                active_w.fetch_sub(1, Ordering::Relaxed);
                                                cvar.notify_all();
                                            }
                                            let (stats, solutions) = worker.take_delta_update();
                                            let _ = wtx.send(WorkerMsg {
                                                stats,
                                                solutions,
                                                progress_units: 0,
                                            });
                                            return;
                                        }
                                        // Dynamic work-stealing: whenever any sibling thread is
                                        // waiting idle, split our shallowest DFS subtree in half
                                        // and wake an idle thread!
                                        if idle_w.load(Ordering::Relaxed) > 0 {
                                            if let Some((stolen, kept)) =
                                                worker.try_split_exact_cover_work(cur_weight)
                                            {
                                                cur_weight = kept;
                                                let (lock, cvar) = &*pool_w;
                                                let mut guard = lock.lock().unwrap();
                                                guard.queue.push_back(stolen);
                                                cvar.notify_one();
                                            }
                                        }
                                        let status = if let Some(ref gpu_arc) = gpu_w {
                                            let pre_batch_rem =
                                                worker.export_remaining_exact_cover_work(cur_weight);
                                            gpu_tasks.clear();
                                            let st = worker.collect_gpu_exact_cover_tasks(
                                                256,
                                                &mut gpu_tasks,
                                            );
                                            if !gpu_tasks.is_empty() {
                                                let batch_res = if cancel_w.load(Ordering::Relaxed)
                                                {
                                                    None
                                                } else {
                                                    let guard = gpu_arc.lock().unwrap();
                                                    if cancel_w.load(Ordering::Relaxed) {
                                                        None
                                                    } else {
                                                        Some(guard.evaluate_batch(&gpu_tasks))
                                                    }
                                                };
                                                let Some(batch_res) = batch_res else {
                                                    // Cancelled before GPU dispatch: save pre-batch work
                                                    // so Resume visits those prefixes with zero loss!
                                                    {
                                                        let (lock, cvar) = &*pool_w;
                                                        let mut guard = lock.lock().unwrap();
                                                        guard
                                                            .saved_from_workers
                                                            .extend(pre_batch_rem);
                                                        guard.active_workers -= 1;
                                                        guard.cancelled = true;
                                                        active_w.fetch_sub(1, Ordering::Relaxed);
                                                        cvar.notify_all();
                                                    }
                                                    let (stats, solutions) =
                                                        worker.take_delta_update();
                                                    let _ = wtx.send(WorkerMsg {
                                                        stats,
                                                        solutions,
                                                        progress_units: 0,
                                                    });
                                                    return;
                                                };
                                                if let Ok(batch) = batch_res {
                                                    worker.apply_gpu_batch_counts(
                                                        batch.checked,
                                                        batch.duplicates_skipped,
                                                        batch.pruned_locked,
                                                    );
                                                    let allow_mid_cancel =
                                                        batch.survivors.len() > 2_048;
                                                    for (si, ch) in
                                                        batch.survivors.iter().enumerate()
                                                    {
                                                        if allow_mid_cancel
                                                            && (si & 63) == 0
                                                            && cancel_w.load(Ordering::Relaxed)
                                                        {
                                                            break;
                                                        }
                                                        worker.raise_min_retain_rank(
                                                            min_rank_w.load(Ordering::Relaxed),
                                                        );
                                                        worker.evaluate_gpu_survivor(ch);
                                                        if last_flush.elapsed().as_millis() >= 60 {
                                                            let (stats, solutions) =
                                                                worker.take_delta_update();
                                                            if wtx
                                                                .send(WorkerMsg {
                                                                    stats,
                                                                    solutions,
                                                                    progress_units: 0,
                                                                })
                                                                .is_err()
                                                            {
                                                                let (lock, cvar) = &*pool_w;
                                                                let mut guard =
                                                                    lock.lock().unwrap();
                                                                guard.active_workers -= 1;
                                                                active_w
                                                                    .fetch_sub(1, Ordering::Relaxed);
                                                                cvar.notify_all();
                                                                return;
                                                            }
                                                            last_flush = Instant::now();
                                                        }
                                                    }
                                                }
                                            }
                                            st
                                        } else {
                                            worker.step_budget(2048)
                                        };
                                        if status == StepStatus::Finished {
                                            break;
                                        }
                                        if last_flush.elapsed().as_millis() >= 60 {
                                            let (stats, solutions) = worker.take_delta_update();
                                            if wtx
                                                .send(WorkerMsg {
                                                    stats,
                                                    solutions,
                                                    progress_units: 0,
                                                })
                                                .is_err()
                                            {
                                                let (lock, cvar) = &*pool_w;
                                                let mut guard = lock.lock().unwrap();
                                                guard.active_workers -= 1;
                                                active_w.fetch_sub(1, Ordering::Relaxed);
                                                cvar.notify_all();
                                                return;
                                            }
                                            last_flush = Instant::now();
                                        }
                                    }
                                }

                                {
                                    let (lock, cvar) = &*pool_w;
                                    let mut guard = lock.lock().unwrap();
                                    guard.active_workers -= 1;
                                    active_w.fetch_sub(1, Ordering::Relaxed);
                                    if guard.active_workers == 0 && guard.queue.is_empty() {
                                        cvar.notify_all();
                                    }
                                }
                                let (stats, solutions) = worker.take_delta_update();
                                if wtx
                                    .send(WorkerMsg {
                                        stats,
                                        solutions,
                                        progress_units: cur_weight,
                                    })
                                    .is_err()
                                {
                                    return;
                                }
                                last_flush = Instant::now();
                            }
                        }));
                    }
                }
                drop(w_tx);

                let mut dirty_solutions = false;
                let mut last_send = Instant::now();

                loop {
                    // Wake any idle workers immediately if cancel was signaled from UI thread.
                    if cancel_bg.load(Ordering::Relaxed) {
                        match &active_pool {
                            ActivePoolKind::ExactCover(p) => {
                                let (lock, cvar) = &**p;
                                let mut g = lock.lock().unwrap();
                                g.cancelled = true;
                                cvar.notify_all();
                            }
                            ActivePoolKind::FirstMove(p) => {
                                let (lock, cvar) = &**p;
                                let mut g = lock.lock().unwrap();
                                g.cancelled = true;
                                cvar.notify_all();
                            }
                            ActivePoolKind::Sampled { .. } => {}
                        }
                    }

                    match w_rx.recv_timeout(Duration::from_millis(60)) {
                        Ok(msg) => {
                            merge_worker_stats(&mut agg_stats, &msg.stats);
                            completed_units = completed_units.saturating_add(msg.progress_units);
                            if merge_worker_solutions(
                                &mut agg_solutions,
                                msg.solutions,
                                cap,
                                dedup_piece_sets.then_some(&probe),
                                dedup_piece_sets,
                                diverse_moves_only,
                                sort_by,
                                &global_min_rank,
                            ) {
                                dirty_solutions = true;
                            }
                            let mut drained = 0usize;
                            while drained < 64 && last_send.elapsed().as_millis() < 80 {
                                match w_rx.try_recv() {
                                    Ok(more) => {
                                        drained += 1;
                                        merge_worker_stats(&mut agg_stats, &more.stats);
                                        completed_units =
                                            completed_units.saturating_add(more.progress_units);
                                        if merge_worker_solutions(
                                            &mut agg_solutions,
                                            more.solutions,
                                            cap,
                                            dedup_piece_sets.then_some(&probe),
                                            dedup_piece_sets,
                                            diverse_moves_only,
                                            sort_by,
                                            &global_min_rank,
                                        ) {
                                            dirty_solutions = true;
                                        }
                                    }
                                    Err(_) => break,
                                }
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }

                    if last_send.elapsed().as_millis() >= 80 || dirty_solutions {
                        agg_stats.elapsed_ms = base_elapsed_ms + start.elapsed().as_millis() as u64;
                        let frac = (completed_units as f64 / total_progress_units.max(1) as f64)
                            .clamp(0.0, 1.0);
                        let prog = frac * 100_000.0;
                        agg_stats.progress = prog.clamp(0.0, 99_999.0) as i32;
                        let ppb = (frac * 100_000_000_000.0).clamp(0.0, 99_999_999_999.0) as u64;
                        agg_stats.progress_ppb =
                            if ppb == 0 && (agg_stats.checked > 0 || agg_stats.pruned > 0) {
                                1
                            } else {
                                ppb
                            };
                        let replace_solutions = if dirty_solutions {
                            dirty_solutions = false;
                            Some(agg_solutions.iter().map(|e| e.sol.clone()).collect())
                        } else {
                            None
                        };
                        let _ = tx.send(GeneratorUpdate {
                            stats: agg_stats.clone(),
                            replace_solutions,
                            checkpoint: None,
                            active_threads: active_threads_atomic.load(Ordering::Relaxed),
                            finished: false,
                            cancelled: false,
                            error: None,
                        });
                        last_send = Instant::now();
                    }
                }

                for h in handles {
                    let _ = h.join();
                }
                let was_cancelled = cancel_bg.load(Ordering::Relaxed);
                agg_stats.elapsed_ms = base_elapsed_ms + start.elapsed().as_millis() as u64;

                // Build resumable checkpoint when cancelled (or for Sampled/HillClimb so the user
                // can raise `max_sample_attempts` and continue with saved elites!).
                let checkpoint = match active_pool {
                    ActivePoolKind::ExactCover(p) => {
                        if was_cancelled {
                            let (lock, _) = &*p;
                            let mut guard = lock.lock().unwrap();
                            let mut rem: Vec<ExactCoverWorkItem> =
                                guard.queue.drain(..).collect();
                            rem.append(&mut guard.saved_from_workers);
                            let items = coalesce_exact_cover_items(rem);
                            (!items.is_empty()).then_some(GeneratorCheckpoint {
                                fingerprint: fp,
                                total_weight: CHECKPOINT_TOTAL_WEIGHT,
                                completed_weight: completed_units.min(CHECKPOINT_TOTAL_WEIGHT),
                                kind: GeneratorCheckpointKind::ExactCover { items },
                            })
                        } else {
                            None
                        }
                    }
                    ActivePoolKind::FirstMove(p) => {
                        if was_cancelled {
                            let (lock, _) = &*p;
                            let mut guard = lock.lock().unwrap();
                            let mut rem: Vec<FirstMoveWorkItem> =
                                guard.queue.drain(..).collect();
                            rem.append(&mut guard.saved_from_workers);
                            let items = coalesce_first_move_items(rem);
                            (!items.is_empty()).then_some(GeneratorCheckpoint {
                                fingerprint: fp,
                                total_weight: CHECKPOINT_TOTAL_WEIGHT,
                                completed_weight: completed_units.min(CHECKPOINT_TOTAL_WEIGHT),
                                kind: GeneratorCheckpointKind::FirstMove { items },
                            })
                        } else {
                            None
                        }
                    }
                    ActivePoolKind::Sampled {
                        target_max_attempts,
                        next_seed,
                        elites,
                    } => {
                        let done = completed_units;
                        if was_cancelled || done < target_max_attempts {
                            let saved_elites = elites.lock().unwrap().clone();
                            Some(GeneratorCheckpoint {
                                fingerprint: fp,
                                total_weight: target_max_attempts,
                                completed_weight: done.min(target_max_attempts),
                                kind: GeneratorCheckpointKind::Sampled {
                                    attempts_done: done,
                                    max_attempts: target_max_attempts,
                                    next_seed: next_seed.load(Ordering::Relaxed),
                                    elites: saved_elites,
                                },
                            })
                        } else {
                            None
                        }
                    }
                };

                if !was_cancelled {
                    agg_stats.progress = 100_000;
                    agg_stats.progress_ppb = 100_000_000_000;
                } else {
                    let frac = (completed_units as f64 / total_progress_units.max(1) as f64)
                        .clamp(0.0, 1.0);
                    let prog = frac * 100_000.0;
                    agg_stats.progress = prog.clamp(0.0, 99_999.0) as i32;
                    let ppb = (frac * 100_000_000_000.0).clamp(0.0, 99_999_999_999.0) as u64;
                    agg_stats.progress_ppb =
                        if ppb == 0 && (agg_stats.checked > 0 || agg_stats.pruned > 0) {
                            1
                        } else {
                            ppb
                        };
                }
                let _ = tx.send(GeneratorUpdate {
                    stats: agg_stats,
                    replace_solutions: Some(agg_solutions.into_iter().map(|e| e.sol).collect()),
                    checkpoint,
                    active_threads: 0,
                    finished: true,
                    cancelled: was_cancelled,
                    error: None,
                });
            }));

            if res.is_err() {
                let _ = tx_panic.send(GeneratorUpdate {
                    stats: GeneratorStats::default(),
                    replace_solutions: None,
                    checkpoint: None,
                    active_threads: 0,
                    finished: true,
                    cancelled: false,
                    error: Some("Generator thread encountered an internal error.".to_string()),
                });
            }
        });

        Self {
            cancel,
            rx,
            running: true,
        }
    }

    pub fn stop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn is_stopping(&self) -> bool {
        self.running && self.cancel.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn poll(&mut self) -> Vec<GeneratorUpdate> {
        let mut out = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(upd) => {
                    if upd.finished {
                        self.running = false;
                    }
                    out.push(upd);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if self.running {
                        self.running = false;
                        out.push(GeneratorUpdate {
                            stats: GeneratorStats::default(),
                            replace_solutions: None,
                            checkpoint: None,
                            active_threads: 0,
                            finished: true,
                            cancelled: false,
                            error: Some("Generator stopped unexpectedly.".to_string()),
                        });
                    }
                    break;
                }
            }
        }
        out
    }
}

#[cfg(target_arch = "wasm32")]
enum WasmQueue {
    None,
    ExactCover {
        items: std::collections::VecDeque<ExactCoverWorkItem>,
        cur_weight: u64,
    },
    FirstMove {
        items: std::collections::VecDeque<FirstMoveWorkItem>,
        cur_weight: u64,
    },
    Sampled {
        attempts_done_base: u64,
        target_max: u64,
        next_seed: u64,
    },
}

#[cfg(target_arch = "wasm32")]
pub struct GeneratorRunner {
    gen: Option<IncrementalGenerator>,
    fingerprint: u64,
    queue: WasmQueue,
    total_weight: u64,
    completed_weight: u64,
    agg_stats: GeneratorStats,
    agg_solutions: Vec<PuzzleSolution>,
    cap: usize,
    sort_by: GeneratorSortBy,
    running: bool,
    pending_error: Option<String>,
    cancelled: bool,
}

#[cfg(target_arch = "wasm32")]
impl GeneratorRunner {
    pub fn start_with_seed(
        puzzle: Puzzle,
        options: GeneratorOptions,
        _max_threads: usize,
        seed_solution: Option<VoxelGrid>,
        existing_solutions: Vec<PuzzleSolution>,
    ) -> Self {
        Self::start_inner(puzzle, options, seed_solution, existing_solutions, None)
    }

    pub fn resume_with_seed(
        puzzle: Puzzle,
        options: GeneratorOptions,
        _max_threads: usize,
        seed_solution: Option<VoxelGrid>,
        prev_stats: GeneratorStats,
        prev_solutions: Vec<PuzzleSolution>,
        checkpoint: GeneratorCheckpoint,
    ) -> Self {
        Self::start_inner(
            puzzle,
            options,
            seed_solution,
            Vec::new(),
            Some((prev_stats, prev_solutions, checkpoint)),
        )
    }

    fn start_inner(
        puzzle: Puzzle,
        options: GeneratorOptions,
        seed_solution: Option<VoxelGrid>,
        existing_solutions: Vec<PuzzleSolution>,
        resume_state: Option<(GeneratorStats, Vec<PuzzleSolution>, GeneratorCheckpoint)>,
    ) -> Self {
        let fp = checkpoint_fingerprint(&puzzle, &options);
        let cap = options.max_saved.max(1);
        match IncrementalGenerator::new_with_seed(&puzzle, options.clone(), seed_solution.as_ref()) {
            Ok(mut g) => {
                let mut agg_stats = GeneratorStats {
                    is_sampled: g.is_constructive() || g.is_pattern_hill_climb(),
                    is_hill_climb: g.is_hill_climb(),
                    ..Default::default()
                };
                let mut agg_solutions = Vec::new();
                let mut total_weight = CHECKPOINT_TOTAL_WEIGHT;
                let mut completed_weight = 0u64;
                let mut queue = WasmQueue::None;

                if let Some((prev_stats, prev_solutions, cp)) = resume_state {
                    if cp.fingerprint == fp {
                        agg_stats = prev_stats;
                        agg_solutions = prev_solutions;
                        total_weight = cp.total_weight.max(1);
                        completed_weight = cp.completed_weight;
                        match cp.kind {
                            GeneratorCheckpointKind::ExactCover { items } => {
                                let mut q: std::collections::VecDeque<_> = items.into();
                                let mut cur_weight = 0;
                                while let Some(it) = q.pop_front() {
                                    if g.reset_to_exact_cover_item(&it) {
                                        cur_weight = it.weight;
                                        break;
                                    }
                                    completed_weight = completed_weight.saturating_add(it.weight);
                                }
                                queue = WasmQueue::ExactCover {
                                    items: q,
                                    cur_weight,
                                };
                            }
                            GeneratorCheckpointKind::FirstMove { items } => {
                                let _ = g.prepare_first_move_slices();
                                let mut q: std::collections::VecDeque<_> = items.into();
                                let mut cur_weight = 0;
                                while let Some(it) = q.pop_front() {
                                    if g.reset_to_first_move_item(&it) {
                                        cur_weight = it.weight;
                                        break;
                                    }
                                    completed_weight = completed_weight.saturating_add(it.weight);
                                }
                                queue = WasmQueue::FirstMove {
                                    items: q,
                                    cur_weight,
                                };
                            }
                            GeneratorCheckpointKind::Sampled {
                                attempts_done,
                                next_seed,
                                elites,
                                ..
                            } => {
                                let target_max = options.max_sample_attempts.max(1);
                                let rem = target_max.saturating_sub(attempts_done);
                                total_weight = target_max;
                                completed_weight = attempts_done;
                                if g.is_pattern_hill_climb() {
                                    g = g.with_hill_climb_budget(next_seed, rem.max(1));
                                    g.seed_hill_climb_elites(&elites);
                                    if attempts_done > 0 {
                                        g.mark_seed_evaluated();
                                    }
                                } else if g.is_constructive() {
                                    g = g.with_constructive_budget(next_seed, rem.max(1));
                                    if attempts_done > 0 {
                                        g.mark_seed_evaluated();
                                    }
                                }
                                if rem == 0 {
                                    g.extend_sample_budget(0);
                                }
                                queue = WasmQueue::Sampled {
                                    attempts_done_base: attempts_done,
                                    target_max,
                                    next_seed: next_seed.wrapping_add(0x9e37_79b9_7f4a_7c15),
                                };
                            }
                        }
                    }
                } else if g.is_pattern_hill_climb() || g.is_constructive() {
                    let target_max = options.max_sample_attempts.max(1);
                    total_weight = target_max;
                    queue = WasmQueue::Sampled {
                        attempts_done_base: 0,
                        target_max,
                        next_seed: options.seed.wrapping_add(0x9e37_79b9_7f4a_7c15),
                    };
                } else if g.uses_first_move_tasks() {
                    let (items, _) = g.initial_first_move_work_items();
                    let mut q: std::collections::VecDeque<_> = items.into();
                    let mut cur_weight = 0;
                    while let Some(it) = q.pop_front() {
                        if g.reset_to_first_move_item(&it) {
                            cur_weight = it.weight;
                            break;
                        }
                        completed_weight = completed_weight.saturating_add(it.weight);
                    }
                    queue = WasmQueue::FirstMove {
                        items: q,
                        cur_weight,
                    };
                } else if !g.is_finished() {
                    let items = g.initial_exact_cover_work_items();
                    let mut q: std::collections::VecDeque<_> = items.into();
                    let mut cur_weight = 0;
                    while let Some(it) = q.pop_front() {
                        if g.reset_to_exact_cover_item(&it) {
                            cur_weight = it.weight;
                            break;
                        }
                        completed_weight = completed_weight.saturating_add(it.weight);
                    }
                    queue = WasmQueue::ExactCover {
                        items: q,
                        cur_weight,
                    };
                }

                if agg_solutions.is_empty() && !existing_solutions.is_empty() {
                    agg_solutions = existing_solutions;
                    agg_solutions.sort_by(|a, b| {
                        let ra = solution_rank_u64_by(a, options.sort_by);
                        let rb = solution_rank_u64_by(b, options.sort_by);
                        rb.cmp(&ra).then_with(|| a.grid.data.cmp(&b.grid.data))
                    });
                    agg_solutions.truncate(cap);
                }
                if agg_solutions.len() >= cap {
                    if let Some(last) = agg_solutions.last() {
                        g.raise_min_retain_rank(solution_rank_u64_by(last, options.sort_by));
                    }
                }
                let finished = g.is_finished()
                    && match &queue {
                        WasmQueue::ExactCover { items, .. } => items.is_empty(),
                        WasmQueue::FirstMove { items, .. } => items.is_empty(),
                        _ => true,
                    };
                Self {
                    gen: Some(g),
                    fingerprint: fp,
                    queue,
                    total_weight,
                    completed_weight,
                    agg_stats,
                    agg_solutions,
                    cap,
                    sort_by: options.sort_by,
                    running: !finished,
                    pending_error: None,
                    cancelled: false,
                }
            }
            Err(err) => Self {
                gen: None,
                fingerprint: fp,
                queue: WasmQueue::None,
                total_weight: 1,
                completed_weight: 0,
                agg_stats: GeneratorStats::default(),
                agg_solutions: Vec::new(),
                cap,
                sort_by: options.sort_by,
                running: true,
                pending_error: Some(err),
                cancelled: false,
            },
        }
    }

    pub fn stop(&mut self) {
        self.cancelled = true;
    }

    pub fn is_stopping(&self) -> bool {
        self.running && self.cancelled
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    fn merge_delta_wasm(&mut self, delta: GeneratorStats, sols: Vec<PuzzleSolution>) {
        self.agg_stats.checked += delta.checked;
        self.agg_stats.pruned += delta.pruned;
        self.agg_stats.valid_connected += delta.valid_connected;
        self.agg_stats.valid_disassemblable += delta.valid_disassemblable;
        self.agg_stats.unique_disassemblable += delta.unique_disassemblable;
        self.agg_stats.duplicates_skipped += delta.duplicates_skipped;
        self.agg_stats.uniqueness_checked += delta.uniqueness_checked;
        self.agg_stats.uniqueness_rejected += delta.uniqueness_rejected;
        self.agg_stats.unique_verified += delta.unique_verified;
        self.agg_stats.uniqueness_refined += delta.uniqueness_refined;
        if delta.best_level > self.agg_stats.best_level
            || (delta.best_level == self.agg_stats.best_level
                && delta.best_moves > self.agg_stats.best_moves)
        {
            self.agg_stats.best_level = delta.best_level;
            self.agg_stats.best_split_pieces = delta.best_split_pieces;
            self.agg_stats.best_moves = delta.best_moves;
        } else if delta.best_moves > self.agg_stats.best_moves {
            self.agg_stats.best_moves = delta.best_moves;
        }
        for i in 0..16 {
            self.agg_stats.level_counts[i] += delta.level_counts[i];
        }
        for i in 0..33 {
            self.agg_stats.hole_counts[i] += delta.hole_counts[i];
        }
        if !sols.is_empty() {
            let sort_by = self.sort_by;
            for s in sols {
                let rank = solution_rank_u64_by(&s, sort_by);
                let pos = self.agg_solutions.partition_point(|e| {
                    let er = solution_rank_u64_by(e, sort_by);
                    er > rank || (er == rank && e.grid.data < s.grid.data)
                });
                self.agg_solutions.insert(pos, s);
            }
            if self.agg_solutions.len() > self.cap {
                self.agg_solutions.truncate(self.cap);
            }
            if self.agg_solutions.len() >= self.cap {
                if let (Some(g), Some(last)) = (self.gen.as_mut(), self.agg_solutions.last()) {
                    g.raise_min_retain_rank(solution_rank_u64_by(last, sort_by));
                }
            }
        }
    }

    pub fn poll(&mut self) -> Vec<GeneratorUpdate> {
        if let Some(err) = self.pending_error.take() {
            self.running = false;
            return vec![GeneratorUpdate {
                stats: GeneratorStats::default(),
                replace_solutions: None,
                checkpoint: None,
                active_threads: 0,
                finished: true,
                cancelled: false,
                error: Some(err),
            }];
        }
        if !self.running {
            return Vec::new();
        }
        if self.gen.is_none() {
            self.running = false;
            return Vec::new();
        }

        if self.cancelled {
            let (delta, sols) = self.gen.as_mut().unwrap().take_delta_update();
            self.merge_delta_wasm(delta, sols);
            let gen = self.gen.as_ref().unwrap();
            let cp = match &mut self.queue {
                WasmQueue::ExactCover { items, cur_weight } => {
                    let mut rem: Vec<_> = items.drain(..).collect();
                    rem.extend(gen.export_remaining_exact_cover_work(*cur_weight));
                    let coalesced = coalesce_exact_cover_items(rem);
                    (!coalesced.is_empty()).then_some(GeneratorCheckpoint {
                        fingerprint: self.fingerprint,
                        total_weight: self.total_weight,
                        completed_weight: self.completed_weight.min(self.total_weight),
                        kind: GeneratorCheckpointKind::ExactCover { items: coalesced },
                    })
                }
                WasmQueue::FirstMove { items, cur_weight } => {
                    let mut rem: Vec<_> = items.drain(..).collect();
                    rem.extend(gen.export_remaining_first_move_work(*cur_weight));
                    let coalesced = coalesce_first_move_items(rem);
                    (!coalesced.is_empty()).then_some(GeneratorCheckpoint {
                        fingerprint: self.fingerprint,
                        total_weight: self.total_weight,
                        completed_weight: self.completed_weight.min(self.total_weight),
                        kind: GeneratorCheckpointKind::FirstMove { items: coalesced },
                    })
                }
                WasmQueue::Sampled {
                    attempts_done_base,
                    target_max,
                    next_seed,
                } => {
                    let done = attempts_done_base.saturating_add(gen.constructive_attempts());
                    Some(GeneratorCheckpoint {
                        fingerprint: self.fingerprint,
                        total_weight: *target_max,
                        completed_weight: done.min(*target_max),
                        kind: GeneratorCheckpointKind::Sampled {
                            attempts_done: done,
                            max_attempts: *target_max,
                            next_seed: *next_seed,
                            elites: gen.export_hill_climb_elites(),
                        },
                    })
                }
                WasmQueue::None => None,
            };
            self.running = false;
            return vec![GeneratorUpdate {
                stats: self.agg_stats.clone(),
                replace_solutions: Some(self.agg_solutions.clone()),
                checkpoint: cp,
                active_threads: 0,
                finished: true,
                cancelled: true,
                error: None,
            }];
        }

        let status = self.gen.as_mut().unwrap().step_budget(512);
        let (delta, sols) = self.gen.as_mut().unwrap().take_delta_update();
        self.merge_delta_wasm(delta, sols);

        let mut all_finished = status == StepStatus::Finished;
        if all_finished {
            match &mut self.queue {
                WasmQueue::ExactCover { items, cur_weight } => {
                    self.completed_weight = self.completed_weight.saturating_add(*cur_weight);
                    *cur_weight = 0;
                    let g = self.gen.as_mut().unwrap();
                    while let Some(it) = items.pop_front() {
                        if g.reset_to_exact_cover_item(&it) {
                            *cur_weight = it.weight;
                            all_finished = false;
                            break;
                        }
                        self.completed_weight = self.completed_weight.saturating_add(it.weight);
                    }
                }
                WasmQueue::FirstMove { items, cur_weight } => {
                    self.completed_weight = self.completed_weight.saturating_add(*cur_weight);
                    *cur_weight = 0;
                    let g = self.gen.as_mut().unwrap();
                    while let Some(it) = items.pop_front() {
                        if g.reset_to_first_move_item(&it) {
                            *cur_weight = it.weight;
                            all_finished = false;
                            break;
                        }
                        self.completed_weight = self.completed_weight.saturating_add(it.weight);
                    }
                }
                WasmQueue::Sampled {
                    attempts_done_base, ..
                } => {
                    self.completed_weight = attempts_done_base
                        .saturating_add(self.gen.as_ref().unwrap().constructive_attempts());
                }
                WasmQueue::None => {}
            }
        } else if let WasmQueue::Sampled {
            attempts_done_base, ..
        } = &self.queue
        {
            self.completed_weight = attempts_done_base
                .saturating_add(self.gen.as_ref().unwrap().constructive_attempts());
        }

        if all_finished {
            self.agg_stats.progress = 100_000;
            self.running = false;
        } else {
            let prog = (self.completed_weight as f64 / self.total_weight.max(1) as f64) * 100_000.0;
            self.agg_stats.progress = prog.clamp(0.0, 99_999.0) as i32;
        }
        vec![GeneratorUpdate {
            stats: self.agg_stats.clone(),
            replace_solutions: Some(self.agg_solutions.clone()),
            checkpoint: None,
            active_threads: usize::from(!all_finished),
            finished: all_finished,
            cancelled: false,
            error: None,
        }]
    }
}

/// Progress or completion message emitted by `RefineRunner` (Check unique / Make unique).
pub struct RefineUpdate {
    /// Index in `gen_solutions` that triggered this check/refinement.
    pub target_index: usize,
    pub message: String,
    pub report: Option<UniquenessReport>,
    pub refined_solution: Option<PuzzleSolution>,
    pub improved: bool,
    pub finished: bool,
}

#[cfg(not(target_arch = "wasm32"))]
pub struct RefineRunner {
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    rx: std::sync::mpsc::Receiver<RefineUpdate>,
    running: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl RefineRunner {
    pub fn start_check(
        puzzle: Puzzle,
        solution: PuzzleSolution,
        target_index: usize,
        require_connected: bool,
    ) -> Self {
        use std::sync::atomic::AtomicBool;
        use std::sync::{mpsc, Arc};

        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let (tx, rx) = mpsc::channel();

        std::thread::spawn(move || {
            let res_grid = effective_result_grid(&puzzle, &solution);
            let edge_grid = effective_edge_grid(&puzzle, &res_grid);
            let cage_grid = puzzle.aligned_cage(res_grid.max);
            let report = verify_solution_uniqueness_cancellable(
                &solution,
                &res_grid,
                Some(&edge_grid),
                cage_grid.as_ref(),
                false,
                DEFAULT_UNIQUENESS_MAX_STEPS,
                Some(&cancel_bg),
            );
            let cp = analyze_critical_path_cancellable(
                &solution,
                &res_grid,
                &puzzle.placement_volumes,
                cage_grid.as_ref(),
                require_connected,
                Some(&cancel_bg),
            );
            let msg = if report.is_unique_assembly {
                format!(
                    "Unique assembly! L{} ({} moves, 1 disassemblable assembly; {} critical voxels).",
                    report.target_level,
                    solution.shifts.len().saturating_sub(1),
                    cp.critical_count
                )
            } else if report.has_no_easier_solution {
                format!(
                    "No easier solutions! L{} ({} assemblies, min L{}; {} critical voxels).",
                    report.target_level,
                    report.disassemblable_count,
                    report.min_level.unwrap_or(0),
                    cp.critical_count
                )
            } else if report.disassemblable_count == 0 {
                "Solver found 0 disassemblable assemblies for this target shape.".to_string()
            } else {
                format!(
                    "Not unique: {} disassemblable assembl{} ({} easier, min L{}; {} critical / {} editable voxels). Click 'Make unique' to search small fixes.",
                    report.disassemblable_count,
                    if report.disassemblable_count == 1 { "y" } else { "ies" },
                    report.easier_count,
                    report.min_level.unwrap_or(0),
                    cp.critical_count,
                    cp.non_critical_count,
                )
            };
            let _ = tx.send(RefineUpdate {
                target_index,
                message: msg,
                report: Some(report),
                refined_solution: None,
                improved: false,
                finished: true,
            });
        });

        Self {
            cancel,
            rx,
            running: true,
        }
    }

    pub fn start_refine(
        puzzle: Puzzle,
        solution: PuzzleSolution,
        target_index: usize,
        options: RefineOptions,
    ) -> Self {
        use std::sync::atomic::AtomicBool;
        use std::sync::{mpsc, Arc};
        use std::time::Instant;

        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let (tx, rx) = mpsc::channel();

        std::thread::spawn(move || {
            let res_grid = effective_result_grid(&puzzle, &solution);
            let edge_grid = effective_edge_grid(&puzzle, &res_grid);
            let cage_grid = puzzle.aligned_cage(res_grid.max);
            let mut last_send = Instant::now();
            let result = refine_to_unique(
                &solution,
                &res_grid,
                Some(&edge_grid),
                cage_grid.as_ref(),
                &puzzle.placement_volumes,
                &options,
                &cancel_bg,
                |prog| {
                    if last_send.elapsed().as_millis() >= 80 || prog.depth == 0 {
                        let _ = tx.send(RefineUpdate {
                            target_index,
                            message: prog.message,
                            report: None,
                            refined_solution: None,
                            improved: false,
                            finished: false,
                        });
                        last_send = Instant::now();
                    }
                },
            );
            let _ = tx.send(RefineUpdate {
                target_index,
                message: result.summary,
                report: Some(result.original_report),
                refined_solution: result.refined_solution,
                improved: result.improved,
                finished: true,
            });
        });

        Self {
            cancel,
            rx,
            running: true,
        }
    }

    pub fn stop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn is_stopping(&self) -> bool {
        self.running && self.cancel.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn poll(&mut self) -> Vec<RefineUpdate> {
        let mut out = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(upd) => {
                    if upd.finished {
                        self.running = false;
                    }
                    out.push(upd);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.running = false;
                    break;
                }
            }
        }
        out
    }
}

#[cfg(target_arch = "wasm32")]
enum WasmRefineJob {
    Check {
        puzzle: Puzzle,
        solution: PuzzleSolution,
        target_index: usize,
        require_connected: bool,
    },
    Refine {
        puzzle: Puzzle,
        solution: PuzzleSolution,
        target_index: usize,
        options: RefineOptions,
    },
}

#[cfg(target_arch = "wasm32")]
pub struct RefineRunner {
    job: Option<WasmRefineJob>,
    running: bool,
}

#[cfg(target_arch = "wasm32")]
impl RefineRunner {
    pub fn start_check(
        puzzle: Puzzle,
        solution: PuzzleSolution,
        target_index: usize,
        require_connected: bool,
    ) -> Self {
        Self {
            job: Some(WasmRefineJob::Check {
                puzzle,
                solution,
                target_index,
                require_connected,
            }),
            running: true,
        }
    }

    pub fn start_refine(
        puzzle: Puzzle,
        solution: PuzzleSolution,
        target_index: usize,
        mut options: RefineOptions,
    ) -> Self {
        options.max_candidates_per_depth = options.max_candidates_per_depth.min(24);
        options.max_solver_steps = options.max_solver_steps.min(100_000);
        Self {
            job: Some(WasmRefineJob::Refine {
                puzzle,
                solution,
                target_index,
                options,
            }),
            running: true,
        }
    }

    pub fn stop(&mut self) {
        self.job = None;
        self.running = false;
    }

    pub fn is_stopping(&self) -> bool {
        false
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn poll(&mut self) -> Vec<RefineUpdate> {
        let Some(job) = self.job.take() else {
            self.running = false;
            return Vec::new();
        };
        self.running = false;
        match job {
            WasmRefineJob::Check {
                puzzle,
                solution,
                target_index,
                require_connected,
            } => {
                let res_grid = effective_result_grid(&puzzle, &solution);
                let edge_grid = effective_edge_grid(&puzzle, &res_grid);
                let cage_grid = puzzle.aligned_cage(res_grid.max);
                let report = verify_solution_uniqueness(
                    &solution,
                    &res_grid,
                    Some(&edge_grid),
                    cage_grid.as_ref(),
                    false,
                    150_000,
                );
                let cp = analyze_critical_path(
                    &solution,
                    &res_grid,
                    &puzzle.placement_volumes,
                    cage_grid.as_ref(),
                    require_connected,
                );
                let msg = if report.is_unique_assembly {
                    format!(
                        "Unique assembly! L{} ({} moves; {} critical voxels).",
                        report.target_level,
                        solution.shifts.len().saturating_sub(1),
                        cp.critical_count
                    )
                } else if report.has_no_easier_solution {
                    format!(
                        "No easier solutions! L{} ({} assemblies, min L{}).",
                        report.target_level,
                        report.disassemblable_count,
                        report.min_level.unwrap_or(0)
                    )
                } else {
                    format!(
                        "Not unique: {} assemblies ({} easier, min L{}; {} critical voxels).",
                        report.disassemblable_count,
                        report.easier_count,
                        report.min_level.unwrap_or(0),
                        cp.critical_count
                    )
                };
                vec![RefineUpdate {
                    target_index,
                    message: msg,
                    report: Some(report),
                    refined_solution: None,
                    improved: false,
                    finished: true,
                }]
            }
            WasmRefineJob::Refine {
                puzzle,
                solution,
                target_index,
                options,
            } => {
                let res_grid = effective_result_grid(&puzzle, &solution);
                let edge_grid = effective_edge_grid(&puzzle, &res_grid);
                let cage_grid = puzzle.aligned_cage(res_grid.max);
                let cancel = std::sync::atomic::AtomicBool::new(false);
                let result = refine_to_unique(
                    &solution,
                    &res_grid,
                    Some(&edge_grid),
                    cage_grid.as_ref(),
                    &puzzle.placement_volumes,
                    &options,
                    &cancel,
                    |_| {},
                );
                vec![RefineUpdate {
                    target_index,
                    message: result.summary,
                    report: Some(result.original_report),
                    refined_solution: result.refined_solution,
                    improved: result.improved,
                    finished: true,
                }]
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::samples::SAMPLE_PUZZLES;
    use puzzlesolver_io::parse_puz_bytes;

    fn classic_6_piece_burr_with_placements() -> Puzzle {
        let sample = SAMPLE_PUZZLES
            .iter()
            .find(|s| s.filename == "dnorty.puz")
            .expect("dnorty sample");
        let mut puzzle = parse_puz_bytes(sample.bytes).expect("parse dnorty");
        if puzzle.placement_volumes.is_empty() {
            if !puzzle.solutions.is_empty() {
                puzzle.placement_volumes = puzzle.generate_placements_from_solution(0, true);
            } else {
                puzzle.placement_volumes =
                    puzzlesolver_core::generate_placements_from_pieces(&puzzle)
                        .expect("generate classic 6-piece burr placements");
            }
        }
        puzzle
    }

    #[test]
    fn parallel_generator_runner_matches_exact_holey_notchable_count() {
        let puzzle = classic_6_piece_burr_with_placements();

        let opts = GeneratorOptions {
            require_connected: true,
            disassemble_only: true,
            notchable_only: true,
            allow_empty: true,
            max_empty_voxels: 1,
            min_move_level: 1,
            max_saved: 20,
            deduplicate: true,
            randomized: false,
            ..Default::default()
        };

        let mut runner = GeneratorRunner::start(puzzle, opts, 8);
        let mut final_stats = GeneratorStats::default();
        let mut final_sols = Vec::new();
        while runner.is_running() {
            for upd in runner.poll() {
                assert!(upd.error.is_none(), "unexpected error: {:?}", upd.error);
                final_stats = upd.stats;
                if let Some(s) = upd.replace_solutions {
                    final_sols = s;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        // Exact Bill Cutler holey notchable (max_empty = 1) counts from docs/generator.md
        // Official first-separation level for max_empty=1 notchable is L2 (previously L3 counted post-split moves).
        assert_eq!(final_stats.checked, 14_482);
        assert_eq!(final_stats.unique_disassemblable, 3_056);
        assert_eq!(final_stats.best_level, 2);
        assert_eq!(final_sols.len(), 20);
    }

    #[test]
    fn parallel_generator_runner_streams_bounded_memory_on_ak_design() {
        let path = std::path::Path::new("../../test-data/local/AK_design_test_from_scratch.puz");
        if !path.exists() {
            return;
        }
        let bytes = std::fs::read(path).expect("read AK_design_test_from_scratch.puz");
        let puzzle = parse_puz_bytes(&bytes).expect("parse");
        let opts = GeneratorOptions {
            require_connected: true,
            disassemble_only: true,
            notchable_only: true,
            max_notchable_combinations: 262_144,
            allow_empty: true,
            max_empty_voxels: 32,
            deduplicate: true,
            randomized: true,
            min_move_level: 1,
            max_saved: 100,
            ..Default::default()
        };

        let mut runner = GeneratorRunner::start(puzzle, opts, 32);
        let mut updates = 0usize;
        let mut last_checked = 0u64;
        let mut last_disasm = 0u64;
        let mut best_level = 0usize;
        let mut saved_len = 0usize;
        for _ in 0..15 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            for upd in runner.poll() {
                assert!(upd.error.is_none(), "unexpected error: {:?}", upd.error);
                updates += 1;
                last_checked = upd.stats.checked;
                last_disasm = upd.stats.valid_disassemblable;
                best_level = upd.stats.best_level;
                if let Some(s) = upd.replace_solutions {
                    saved_len = s.len();
                }
            }
        }
        runner.stop();
        // Drain cancellation completion cleanly.
        let stop_deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while runner.is_running() && std::time::Instant::now() < stop_deadline {
            let _ = runner.poll();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            !runner.is_running(),
            "expected parallel generator to stop promptly"
        );
        eprintln!(
            "AK_design_test_from_scratch (32-thread cap, 1.5s): updates={updates}, checked={last_checked}, disasm={last_disasm}, best=L{best_level}, saved={saved_len}"
        );
        assert!(updates >= 5, "expected steady live UI updates, got {updates}");
        assert!(last_checked > 10_000, "expected rapid parallel throughput");
        assert!(saved_len == 100, "expected top-100 buffer filled cleanly");
    }

    #[test]
    fn parallel_first_move_tasks_runs_general_solid_6_piece_burr() {
        let puzzle = classic_6_piece_burr_with_placements();

        let opts = GeneratorOptions {
            require_connected: true,
            disassemble_only: true,
            notchable_only: false,
            allow_empty: false,
            deduplicate: false,
            randomized: false,
            min_move_level: 1,
            max_saved: 50,
            ..Default::default()
        };

        let t0 = std::time::Instant::now();
        let mut runner = GeneratorRunner::start(puzzle, opts, 8);
        let mut final_stats = GeneratorStats::default();
        let mut final_sols = Vec::new();
        while runner.is_running() {
            for upd in runner.poll() {
                assert!(upd.error.is_none(), "unexpected error: {:?}", upd.error);
                final_stats = upd.stats;
                if let Some(s) = upd.replace_solutions {
                    final_sols = s;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let elapsed_ms = t0.elapsed().as_millis();
        eprintln!(
            "dnorty general solid (parallel first_move_tasks, 8-thread cap): checked={}, disasm={}, best=L{} ({}m), saved={}, elapsed={} ms",
            final_stats.checked,
            final_stats.valid_disassemblable,
            final_stats.best_level,
            final_stats.best_moves,
            final_sols.len(),
            elapsed_ms,
        );
        assert!(!final_stats.is_sampled);
        assert_eq!(final_stats.checked, 189_703);
        // Official first-separation level for any solid 6-piece burr is L1 (with multi-piece split on move 1, max 9 moves).
        assert_eq!(final_stats.best_level, 1);
        assert_eq!(final_stats.best_moves, 9);
        assert_eq!(final_sols.len(), 50);
    }

    #[test]
    fn sampled_mode_respects_max_sample_attempts_and_reports_is_sampled() {
        let path = std::path::Path::new("../../test-data/dd_generate.puz");
        if !path.exists() {
            return;
        }
        let bytes = std::fs::read(path).expect("read dd_generate.puz");
        let puzzle = parse_puz_bytes(&bytes).expect("parse dd_generate.puz");
        let opts = GeneratorOptions {
            require_connected: true,
            disassemble_only: true,
            notchable_only: false,
            max_non_notchable_voxels: 32,
            allow_empty: false,
            deduplicate: true,
            min_move_level: 1,
            max_saved: 20,
            max_sample_attempts: 600,
            ..Default::default()
        };

        let mut runner = GeneratorRunner::start(puzzle, opts, 4);
        let mut final_stats = GeneratorStats::default();
        while runner.is_running() {
            for upd in runner.poll() {
                assert!(upd.error.is_none(), "unexpected error: {:?}", upd.error);
                final_stats = upd.stats;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(final_stats.is_sampled, "expected constructive sampled mode");
        assert!(
            final_stats.checked + final_stats.pruned <= 600,
            "attempts should stay within configured max_sample_attempts"
        );
    }

    #[test]
    fn uniqueness_filter_and_critical_path_refinement_work_on_6_piece_burr() {
        let puzzle = classic_6_piece_burr_with_placements();

        // 1. Generator with inline uniqueness verification + auto-refine from official level >= 2 on max_empty = 1
        // (with min_move_level = 1 to also verify puzzles below verify_unique_min_level are ignored!).
        let opts = GeneratorOptions {
            require_connected: true,
            disassemble_only: true,
            notchable_only: true,
            allow_empty: true,
            max_empty_voxels: 1,
            min_move_level: 1,
            max_saved: 10,
            verify_unique: true,
            verify_unique_min_level: 2,
            reject_easier_solutions: true,
            auto_refine_unique: true,
            deduplicate: true,
            randomized: false,
            ..Default::default()
        };

        let mut runner = GeneratorRunner::start(puzzle.clone(), opts, 8);
        let mut final_stats = GeneratorStats::default();
        let mut verified_sols = Vec::new();
        while runner.is_running() {
            for upd in runner.poll() {
                assert!(upd.error.is_none(), "unexpected error: {:?}", upd.error);
                final_stats = upd.stats;
                if let Some(s) = upd.replace_solutions {
                    verified_sols = s;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        eprintln!(
            "dnorty max_empty=1 verify_unique+auto_refine>=L3: checked={}, unique_ok={}, refined={}, rejected={}, saved={}",
            final_stats.uniqueness_checked,
            final_stats.unique_verified,
            final_stats.uniqueness_refined,
            final_stats.uniqueness_rejected,
            verified_sols.len(),
        );
        assert!(final_stats.uniqueness_checked > 0);
        assert!(!verified_sols.is_empty());
        for sol in &verified_sols {
            let u = sol.uniqueness.expect("verified solution must carry UniquenessReport");
            assert!(
                u.has_no_easier_solution,
                "rejected easier solutions should not be retained: {u:?}"
            );
        }

        // 2. Find a holey L3+ assembly that HAS easier solutions and run critical-path refinement!
        let opts_unfiltered = GeneratorOptions {
            require_connected: true,
            disassemble_only: true,
            notchable_only: true,
            allow_empty: true,
            max_empty_voxels: 2,
            min_move_level: 3,
            max_saved: 20,
            verify_unique: true,
            verify_unique_min_level: 3,
            reject_easier_solutions: false,
            deduplicate: true,
            randomized: false,
            ..Default::default()
        };
        let mut runner2 = GeneratorRunner::start(puzzle.clone(), opts_unfiltered, 8);
        let mut sols2 = Vec::new();
        while runner2.is_running() {
            for upd in runner2.poll() {
                assert!(upd.error.is_none());
                if let Some(s) = upd.replace_solutions {
                    sols2 = s;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if let Some(non_unique) = sols2
            .iter()
            .find(|s| s.uniqueness.is_some_and(|u| u.easier_count > 0))
        {
            let res_grid = effective_result_grid(&puzzle, non_unique);
            let edge_grid = effective_edge_grid(&puzzle, &res_grid);
            let cage_grid = puzzle.aligned_cage(res_grid.max);
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let ropts = RefineOptions {
                require_connected: true,
                notchable_only: false,
                allow_empty: true,
                max_empty_voxels: 4,
                max_edits: 2,
                require_strictly_unique: true,
                max_candidates_per_depth: 64,
                ..Default::default()
            };
            let result = refine_to_unique(
                non_unique,
                &res_grid,
                Some(&edge_grid),
                cage_grid.as_ref(),
                &puzzle.placement_volumes,
                &ropts,
                &cancel,
                |_| {},
            );
            eprintln!("Refine test on L4+ burr: {}", result.summary);
            assert!(result.critical_path.critical_count > 0);
            assert!(result.candidates_tested > 0 || result.improved);
        }
    }

    #[test]
    fn hill_climb_reaches_high_levels_fast_and_seed_is_reproducible_on_loves_dozen() {
        let path = std::path::Path::new("../../test-data/local/LovesDozen.puz");
        if !path.exists() {
            return;
        }
        let bytes = std::fs::read(path).expect("read LovesDozen.puz");
        let puzzle = parse_puz_bytes(&bytes).expect("parse LovesDozen.puz");
        let opts = GeneratorOptions {
            search_mode: puzzlesolver_core::GeneratorSearchMode::HillClimb,
            require_connected: true,
            disassemble_only: true,
            notchable_only: false,
            max_non_notchable_voxels: 16,
            allow_empty: true,
            max_empty_voxels: 32,
            deduplicate: true,
            randomized: true,
            seed: 42_777,
            min_move_level: 1,
            max_saved: 20,
            max_sample_attempts: 400_000,
            ..Default::default()
        };

        let run_once = |puz: Puzzle, o: GeneratorOptions, threads: usize| {
            let t0 = std::time::Instant::now();
            let mut runner = GeneratorRunner::start(puz, o, threads);
            let mut final_stats = GeneratorStats::default();
            let mut final_sols = Vec::new();
            while runner.is_running() {
                for upd in runner.poll() {
                    assert!(upd.error.is_none(), "unexpected error: {:?}", upd.error);
                    final_stats = upd.stats;
                    if let Some(s) = upd.replace_solutions {
                        final_sols = s;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            (final_stats, final_sols, t0.elapsed().as_millis())
        };

        let (stats1, sols1, ms1) = run_once(puzzle.clone(), opts.clone(), 8);
        eprintln!(
            "LovesDozen HillClimb (400k attempts, 8 threads, seed=42777): checked={}, disasm={}, best=L{}{} ({}m), elapsed={} ms",
            stats1.checked,
            stats1.valid_disassemblable,
            stats1.best_level,
            if stats1.best_split_pieces > 1 {
                format!(".{}", stats1.best_split_pieces)
            } else {
                String::new()
            },
            stats1.best_moves,
            ms1,
        );
        assert!(stats1.is_hill_climb);
        assert!(
            stats1.best_level >= 8,
            "expected HillClimb on LovesDozen to quickly reach L8+, got L{}",
            stats1.best_level
        );
        // Verify zero duplicate piece sets across parallel Hill-climb workers!
        let probe_dedup =
            IncrementalGenerator::new(&puzzle, opts.clone()).expect("probe for dedup check");
        let mut seen_piece_sets = std::collections::HashSet::new();
        for s in &sols1 {
            assert!(
                seen_piece_sets.insert(probe_dedup.solution_dedup_key(s)),
                "parallel Hill-climb returned duplicate puzzle in top-N!"
            );
        }

        // Verify diverse_moves_only keeps at most one puzzle per canonical move sequence!
        let mut div_opts = opts.clone();
        div_opts.diverse_moves_only = true;
        div_opts.max_sample_attempts = 40_000;
        let (_div_stats, div_sols, _) = run_once(puzzle.clone(), div_opts, 4);
        assert!(!div_sols.is_empty());
        let mut seen_moves = std::collections::HashSet::new();
        for s in &div_sols {
            assert!(
                seen_moves.insert(puzzlesolver_core::canonical_move_signature(&s.shifts)),
                "diverse_moves_only returned two puzzles with identical canonical moves!"
            );
        }

        // Verify lucky seed reproducibility on identical config (single-threaded avoids dynamic chunk-steal jitter).
        let mut small_opts = opts;
        small_opts.max_sample_attempts = 20_000;
        let (r1_stats, r1_sols, _) = run_once(puzzle.clone(), small_opts.clone(), 1);
        let (r2_stats, r2_sols, _) = run_once(puzzle, small_opts, 1);
        assert_eq!(r1_stats.checked, r2_stats.checked);
        assert_eq!(r1_stats.best_level, r2_stats.best_level);
        assert_eq!(r1_sols.len(), r2_sols.len());
        assert_eq!(r1_sols[0].grid.data, r2_sols[0].grid.data);
    }

    #[test]
    fn simple_burr_deduplicates_rotations_in_exhaustive_and_sampled_modes() {
        let path = std::path::Path::new("../../test-data/local/simple_burr.puz");
        if !path.exists() {
            return;
        }
        let bytes = std::fs::read(path).expect("read simple_burr.puz");
        let puzzle = parse_puz_bytes(&bytes).expect("parse simple_burr.puz");

        let run_case = |mode: puzzlesolver_core::GeneratorSearchMode, diverse: bool| {
            let opts = GeneratorOptions {
                search_mode: mode,
                require_connected: true,
                disassemble_only: true,
                notchable_only: false,
                allow_empty: true,
                max_empty_voxels: 32,
                deduplicate: true,
                diverse_moves_only: diverse,
                max_saved: 100,
                max_sample_attempts: 50_000,
                seed: 12345,
                ..Default::default()
            };
            let probe = IncrementalGenerator::new(&puzzle, opts.clone()).expect("probe");
            let mut runner = GeneratorRunner::start(puzzle.clone(), opts, 8);
            let mut sols = Vec::new();
            while runner.is_running() {
                for upd in runner.poll() {
                    assert!(upd.error.is_none(), "unexpected error: {:?}", upd.error);
                    if let Some(s) = upd.replace_solutions {
                        sols = s;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            // Verify zero duplicate piece sets (48 symmetries) across all saved results!
            let mut seen_p = std::collections::HashSet::new();
            for s in &sols {
                assert!(
                    seen_p.insert(probe.piece_set_dedup_key(s)),
                    "mode={mode:?} diverse={diverse}: duplicate piece set in results!"
                );
            }
            if diverse {
                let mut seen_m = std::collections::HashSet::new();
                for s in &sols {
                    assert!(
                        seen_m.insert(puzzlesolver_core::canonical_move_signature(&s.shifts)),
                        "mode={mode:?} diverse={diverse}: duplicate move sequence in results!"
                    );
                }
            }
            sols
        };

        let exh_all = run_case(puzzlesolver_core::GeneratorSearchMode::Exhaustive, false);
        let exh_div = run_case(puzzlesolver_core::GeneratorSearchMode::Exhaustive, true);
        let smp_all = run_case(puzzlesolver_core::GeneratorSearchMode::Sampled, false);
        let smp_div = run_case(puzzlesolver_core::GeneratorSearchMode::Sampled, true);
        eprintln!(
            "simple_burr.puz saved counts: Exhaustive(all)={}, Exhaustive(diverse)={}, Sampled(all)={}, Sampled(diverse)={}",
            exh_all.len(),
            exh_div.len(),
            smp_all.len(),
            smp_div.len()
        );
        // All L2 (4m) solutions on simple_burr.puz share one canonical move sequence -> diverse must keep 1!
        assert_eq!(exh_div.len(), 1, "expected 1 diverse move solution in Exhaustive");
        assert_eq!(smp_div.len(), 1, "expected 1 diverse move solution in Sampled");
    }

    #[test]
    fn pause_save_puz_and_resume_preserves_exact_exhaustive_count() {
        use puzzlesolver_io::serialize_puz_bytes;

        let mut puzzle = classic_6_piece_burr_with_placements();
        let opts = GeneratorOptions {
            search_mode: puzzlesolver_core::GeneratorSearchMode::Exhaustive,
            require_connected: true,
            disassemble_only: true,
            notchable_only: true,
            allow_empty: true,
            max_empty_voxels: 2,
            min_move_level: 1,
            max_saved: 50,
            deduplicate: true,
            randomized: false,
            ..Default::default()
        };

        // 1. Start parallel run and stop mid-way once some progress is made.
        let mut runner = GeneratorRunner::start(puzzle.clone(), opts.clone(), 8);
        let mut paused_stats = GeneratorStats::default();
        let mut paused_sols = Vec::new();
        let mut paused_cp: Option<GeneratorCheckpoint> = None;
        let mut stopped = false;

        while runner.is_running() {
            for upd in runner.poll() {
                assert!(upd.error.is_none(), "unexpected error: {:?}", upd.error);
                paused_stats = upd.stats;
                if let Some(s) = upd.replace_solutions {
                    paused_sols = s;
                }
                if upd.finished {
                    paused_cp = upd.checkpoint;
                }
                if !stopped && paused_stats.checked >= 5_000 {
                    runner.stop();
                    stopped = true;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }

        // If the 8-thread machine finished max_empty=2 before 5k pause check, test max_empty=3 instead.
        if paused_cp.is_none() {
            // Confirm exact count even if it finished without pausing!
            assert_eq!(paused_stats.unique_disassemblable, 17_925);
            assert_eq!(paused_stats.checked, 88_562);
            return;
        }

        let cp = paused_cp.expect("expected resumable checkpoint on stop");
        assert!(
            paused_stats.checked < 88_562,
            "expected partial run before stop, got {}",
            paused_stats.checked
        );

        // 2. Round-trip the paused puzzle + GENSTATE + GENSTATS + GENERATED through .puz bytes!
        puzzle.generator_options = Some(opts.clone());
        puzzle.generator_stats = Some(paused_stats.clone());
        puzzle.generator_state = Some(cp);
        puzzle.generated_solutions = paused_sols;
        let saved_bytes = serialize_puz_bytes(&puzzle);
        let reloaded = parse_puz_bytes(&saved_bytes).expect("reparse saved paused .puz");
        let reloaded_cp = reloaded
            .generator_state
            .clone()
            .expect("expected GENSTATE after reload");
        let reloaded_stats = reloaded
            .generator_stats
            .clone()
            .expect("expected GENSTATS after reload");
        let reloaded_opts = reloaded
            .generator_options
            .clone()
            .expect("expected GENOPTIONS after reload");
        let reloaded_sols = reloaded.generated_solutions.clone();

        // 3. Resume from the reloaded .puz checkpoint to completion!
        let mut resumed = GeneratorRunner::resume(
            reloaded,
            reloaded_opts,
            8,
            reloaded_stats,
            reloaded_sols,
            reloaded_cp,
        );
        let mut final_stats = GeneratorStats::default();
        let mut final_cp = None;
        let mut final_sols = Vec::new();
        while resumed.is_running() {
            for upd in resumed.poll() {
                assert!(upd.error.is_none(), "unexpected error: {:?}", upd.error);
                final_stats = upd.stats;
                if let Some(s) = upd.replace_solutions {
                    final_sols = s;
                }
                if upd.finished {
                    final_cp = upd.checkpoint;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        eprintln!(
            "Pause->Save->Reload->Resume holey max_empty=2: paused_checked={}, final_checked={}, unique_disasm={}, saved={}",
            paused_stats.checked,
            final_stats.checked,
            final_stats.unique_disassemblable,
            final_sols.len()
        );
        assert!(final_cp.is_none(), "completed exhaustive run should clear checkpoint");
        if !final_stats.using_gpu {
            assert_eq!(
                final_stats.checked, 23_191,
                "resumed exhaustive search must visit the exact same total leaves without loss or duplication"
            );
        }
        assert_eq!(
            final_stats.unique_disassemblable, 17_925,
            "resumed exhaustive search must produce exact Bill Cutler holey max_empty=2 count (17,925)"
        );
        assert_eq!(final_stats.progress, 100_000);
        // Verify saved top-50 are sorted cleanly by (level, moves, fewest faces).
        for w in final_sols.windows(2) {
            assert!(
                puzzlesolver_core::solution_rank_u64(&w[0])
                    >= puzzlesolver_core::solution_rank_u64(&w[1]),
                "retained solutions must stay sorted by rank (level, moves, fewest faces)"
            );
        }
    }

    #[test]
    fn constructive_adaptive_fill_finds_high_level_puzzles_on_ak_2026_12_24_888428_2() {
        let path = std::path::Path::new("../../test-data/local/AK_2026_12_24_888428_2.puz");
        if !path.exists() {
            return;
        }
        let bytes = std::fs::read(path).expect("read AK_2026_12_24_888428_2.puz");
        let puzzle = parse_puz_bytes(&bytes).expect("parse AK_2026_12_24_888428_2.puz");
        let mut opts = puzzle.generator_options.clone().unwrap_or_default();
        opts.max_sample_attempts = 100_000;
        let mut runner = GeneratorRunner::start(puzzle, opts, 8);
        let mut stats = GeneratorStats::default();
        let mut sols = Vec::new();
        while runner.is_running() {
            for upd in runner.poll() {
                assert!(upd.error.is_none(), "unexpected error: {:?}", upd.error);
                stats = upd.stats;
                if let Some(s) = upd.replace_solutions {
                    sols = s;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        eprintln!(
            "AK_2026_12_24_888428_2 (max_empty=32, 100k): checked={}, disasm={}, saved={}, best=L{}.{} ({}m), elapsed={}ms",
            stats.checked,
            stats.valid_disassemblable,
            sols.len(),
            stats.best_level,
            stats.best_split_pieces,
            stats.best_moves,
            stats.elapsed_ms
        );
        assert!(
            stats.valid_disassemblable > 100,
            "expected adaptive disassembly-preserving fill to find many disassemblable seeds, got {}",
            stats.valid_disassemblable
        );
        assert!(
            !sols.is_empty() && stats.best_level >= 4,
            "expected high-level saved puzzles (best L{}, saved {})",
            stats.best_level,
            sols.len()
        );
    }

    #[test]
    fn excaliburr_test_stops_promptly_under_heavy_uniqueness_and_refine() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../test-data/local/excaliburr_test.puz");
        if !path.exists() {
            return;
        }
        let bytes = std::fs::read(path).expect("read excaliburr_test.puz");
        let puzzle = parse_puz_bytes(&bytes).expect("parse excaliburr_test.puz");
        let opts = puzzle.generator_options.clone().unwrap_or_default();
        let mut runner = GeneratorRunner::start(puzzle, opts, 16);
        let run_start = std::time::Instant::now();
        let mut stats = GeneratorStats::default();
        let mut active_threads = 0usize;
        while runner.is_running() && run_start.elapsed().as_millis() < 2_500 {
            for upd in runner.poll() {
                assert!(upd.error.is_none(), "unexpected error: {:?}", upd.error);
                stats = upd.stats;
                active_threads = upd.active_threads;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }

        let stop_start = std::time::Instant::now();
        runner.stop();
        assert!(runner.is_stopping() || !runner.is_running());
        let mut cancelled = false;
        while runner.is_running() {
            for upd in runner.poll() {
                assert!(upd.error.is_none(), "unexpected error: {:?}", upd.error);
                stats = upd.stats;
                if upd.finished {
                    cancelled = upd.cancelled;
                }
            }
            if stop_start.elapsed().as_secs() >= 5 {
                panic!(
                    "GeneratorRunner::stop() timed out after 5s on excaliburr_test.puz (checked={}, ucheck={})",
                    stats.checked, stats.uniqueness_checked
                );
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let stop_ms = stop_start.elapsed().as_millis();
        eprintln!(
            "excaliburr_test.puz (2.5s run, {}t): checked={}, disasm={}, ucheck={}, best=L{} ({}m), stop_latency={}ms, cancelled={}",
            active_threads,
            stats.checked,
            stats.valid_disassemblable,
            stats.uniqueness_checked,
            stats.best_level,
            stats.best_moves,
            stop_ms,
            cancelled
        );
        assert!(
            stop_ms < 1_000,
            "Stop took {stop_ms} ms on excaliburr_test.puz (expected < 1000 ms)"
        );
    }
}
