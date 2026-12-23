#[cfg(not(target_arch = "wasm32"))]
use puzzlesolver_core::{
    canonical_move_signature, first_piece_shift_level, solution_quality_key,
    DEFAULT_UNIQUENESS_MAX_STEPS,
};
use puzzlesolver_core::{
    analyze_critical_path, effective_edge_grid, effective_result_grid, refine_to_unique,
    verify_solution_uniqueness, GeneratorOptions, GeneratorStats, IncrementalGenerator, Puzzle,
    PuzzleSolution, RefineOptions, StepStatus, UniquenessReport,
};

pub struct GeneratorUpdate {
    pub stats: GeneratorStats,
    pub replace_solutions: Option<Vec<PuzzleSolution>>,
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
#[inline]
fn pack_rank(rank: (usize, usize)) -> u64 {
    ((rank.0 as u64) << 32) | ((rank.1 as u64) & 0xFFFF_FFFF)
}

#[cfg(not(target_arch = "wasm32"))]
#[inline]
fn unpack_rank(v: u64) -> (usize, usize) {
    ((v >> 32) as usize, (v & 0xFFFF_FFFF) as usize)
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
    global_min_rank: &std::sync::atomic::AtomicU64,
) -> bool {
    use std::sync::atomic::Ordering;

    if incoming.is_empty() {
        return false;
    }
    let mut changed = false;
    for sol in incoming {
        let rank = (first_piece_shift_level(&sol), sol.shifts.len());
        // Fast-reject before computing expensive canonical dedup keys!
        if dst.len() >= cap {
            if let Some(last) = dst.last() {
                let last_rank = (first_piece_shift_level(&last.sol), last.sol.shifts.len());
                if rank <= last_rank {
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
                    if solution_quality_key(&sol) > solution_quality_key(&dst[dup_idx].sol) {
                        let mk = if diverse_moves_only && !sol.shifts.is_empty() {
                            Some(canonical_move_signature(&sol.shifts))
                        } else {
                            None
                        };
                        dst.remove(dup_idx);
                        let insert_at = dst.partition_point(|e| {
                            let erank = (first_piece_shift_level(&e.sol), e.sol.shifts.len());
                            erank > rank || (erank == rank && e.sol.grid.data < sol.grid.data)
                        });
                        dst.insert(
                            insert_at,
                            MergedEntry {
                                sol,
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
                    if solution_quality_key(&sol) > solution_quality_key(&dst[dup_idx].sol) {
                        dst.remove(dup_idx);
                        let insert_at = dst.partition_point(|e| {
                            let erank = (first_piece_shift_level(&e.sol), e.sol.shifts.len());
                            erank > rank || (erank == rank && e.sol.grid.data < sol.grid.data)
                        });
                        dst.insert(
                            insert_at,
                            MergedEntry {
                                sol,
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
            let erank = (first_piece_shift_level(&e.sol), e.sol.shifts.len());
            erank > rank || (erank == rank && e.sol.grid.data < sol.grid.data)
        });
        dst.insert(
            insert_at,
            MergedEntry {
                sol,
                piece_key,
                move_key,
            },
        );
        if dst.len() > cap {
            dst.truncate(cap);
        }
        if dst.len() >= cap {
            if let Some(last) = dst.last() {
                let last_rank = (first_piece_shift_level(&last.sol), last.sol.shifts.len());
                let packed = pack_rank(last_rank);
                global_min_rank.fetch_max(packed, Ordering::Relaxed);
            }
        }
        changed = true;
    }
    changed
}

#[cfg(not(target_arch = "wasm32"))]
impl GeneratorRunner {
    pub fn start(puzzle: Puzzle, options: GeneratorOptions, max_threads: usize) -> Self {
        use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
        use std::sync::{mpsc, Arc};
        use std::time::{Duration, Instant};

        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let (tx, rx) = mpsc::channel();

        std::thread::spawn(move || {
            let tx_panic = tx.clone();
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let start = Instant::now();
                let mut probe = match IncrementalGenerator::new(&puzzle, options.clone()) {
                    Ok(g) => g.with_cancel(cancel_bg.clone()),
                    Err(err) => {
                        let _ = tx.send(GeneratorUpdate {
                            stats: GeneratorStats::default(),
                            replace_solutions: None,
                            finished: true,
                            cancelled: false,
                            error: Some(err),
                        });
                        return;
                    }
                };

                let thread_cap = max_threads.clamp(1, 256);
                let num_workers = std::thread::available_parallelism()
                    .map(|n| n.get().saturating_sub(1).clamp(1, thread_cap))
                    .unwrap_or_else(|_| 4.min(thread_cap));

                // Prepare solid first-move slices if active: keep small exact-dedup searches
                // (e.g. classic 6-piece burr 314 / 119,979) on 1 thread for exact cross-orbit
                // counts, and parallelize large solid searches (e.g. 5.5M leaves) across workers!
                let fm_parallel_slices = if probe.uses_first_move_tasks() && num_workers > 1 {
                    let (slices, total_leaves) = probe.prepare_first_move_slices();
                    let keep_single = slices.len() <= 1
                        || (probe.uses_fast_dedup() && options.deduplicate && total_leaves <= 250_000);
                    if keep_single {
                        None
                    } else {
                        Some(slices)
                    }
                } else {
                    None
                };

                // Single-threaded path when max_threads == 1, already finished, or small solid
                // first-move search.
                if probe.is_finished()
                    || num_workers <= 1
                    || (probe.uses_first_move_tasks() && fm_parallel_slices.is_none())
                {
                    let mut last_send = Instant::now();
                    let mut last_sol_count = 0usize;
                    let mut last_best = (0usize, 0usize);
                    loop {
                        if cancel_bg.load(Ordering::Relaxed) {
                            let mut stats = probe.stats.clone();
                            stats.elapsed_ms = start.elapsed().as_millis() as u64;
                            let _ = tx.send(GeneratorUpdate {
                                stats,
                                replace_solutions: Some(probe.solutions.clone()),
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
                            stats.elapsed_ms = start.elapsed().as_millis() as u64;
                            let _ = tx.send(GeneratorUpdate {
                                stats,
                                replace_solutions: Some(probe.solutions.clone()),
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
                            stats.elapsed_ms = start.elapsed().as_millis() as u64;
                            last_sol_count = probe.solutions.len();
                            last_best = best;
                            let _ = tx.send(GeneratorUpdate {
                                stats,
                                replace_solutions: Some(probe.solutions.clone()),
                                finished: false,
                                cancelled: false,
                                error: None,
                            });
                            last_send = Instant::now();
                        }
                    }
                }

                // Multi-threaded parallel execution with bounded backpressure channel and shared
                // atomic global top-N rank cutoff so RAM stays strictly bounded!
                let (w_tx, w_rx) = mpsc::sync_channel::<WorkerMsg>((num_workers * 4).max(16));
                let global_min_rank = Arc::new(AtomicU64::new(0));
                let mut handles = Vec::new();
                let total_progress_units: u64;

                if let Some(slices) = fm_parallel_slices {
                    let slices = Arc::new(slices);
                    let total_slices = slices.len();
                    total_progress_units = total_slices.max(1) as u64;
                    let active_workers = num_workers.min(total_slices.max(1));
                    let next_idx = Arc::new(AtomicUsize::new(0));

                    for _ in 0..active_workers {
                        let mut worker = probe.clone_fresh_worker();
                        let slices_w = slices.clone();
                        let next_w = next_idx.clone();
                        let wtx = w_tx.clone();
                        let cancel_w = cancel_bg.clone();
                        let min_rank_w = global_min_rank.clone();
                        handles.push(std::thread::spawn(move || {
                            let mut last_flush = Instant::now();
                            loop {
                                if cancel_w.load(Ordering::Relaxed) {
                                    return;
                                }
                                let si = next_w.fetch_add(1, Ordering::Relaxed);
                                if si >= slices_w.len() {
                                    return;
                                }
                                let (ti, s0, s1) = slices_w[si];
                                worker.reset_to_first_move_slice(ti, s0, s1);
                                loop {
                                    worker.raise_min_retain_rank(unpack_rank(
                                        min_rank_w.load(Ordering::Relaxed),
                                    ));
                                    if cancel_w.load(Ordering::Relaxed) {
                                        let (stats, solutions) = worker.take_delta_update();
                                        let _ = wtx.send(WorkerMsg {
                                            stats,
                                            solutions,
                                            progress_units: 0,
                                        });
                                        return;
                                    }
                                    let status = worker.step_budget(4096);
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
                                            return;
                                        }
                                        last_flush = Instant::now();
                                    }
                                }
                                let (stats, solutions) = worker.take_delta_update();
                                if wtx
                                    .send(WorkerMsg {
                                        stats,
                                        solutions,
                                        progress_units: 1,
                                    })
                                    .is_err()
                                {
                                    return;
                                }
                                last_flush = Instant::now();
                            }
                        }));
                    }
                } else if probe.is_pattern_hill_climb() {
                    let total_attempts = probe.constructive_max_attempts().max(1);
                    total_progress_units = total_attempts;
                    let base_budget = (total_attempts / num_workers as u64).max(1);
                    let remainder = total_attempts % num_workers as u64;

                    for wi in 0..num_workers {
                        let budget = base_budget + u64::from((wi as u64) < remainder);
                        let seed = options
                            .seed
                            .wrapping_add((wi as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
                        let mut gen = probe
                            .clone_fresh_worker()
                            .with_hill_climb_budget(seed, budget);
                        let wtx = w_tx.clone();
                        let cancel_w = cancel_bg.clone();
                        let min_rank_w = global_min_rank.clone();
                        handles.push(std::thread::spawn(move || {
                            let mut prev_attempts = 0u64;
                            let mut last_flush = Instant::now();
                            loop {
                                gen.raise_min_retain_rank(unpack_rank(
                                    min_rank_w.load(Ordering::Relaxed),
                                ));
                                if cancel_w.load(Ordering::Relaxed) {
                                    let (stats, solutions) = gen.take_delta_update();
                                    let cur = gen.constructive_attempts();
                                    let _ = wtx.send(WorkerMsg {
                                        stats,
                                        solutions,
                                        progress_units: cur.saturating_sub(prev_attempts),
                                    });
                                    return;
                                }
                                let status = gen.step_budget(2048);
                                if status == StepStatus::Finished
                                    || last_flush.elapsed().as_millis() >= 60
                                {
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
                                        return;
                                    }
                                    last_flush = Instant::now();
                                }
                                if status == StepStatus::Finished {
                                    return;
                                }
                            }
                        }));
                    }
                } else if probe.is_constructive() {
                    let total_attempts = probe.constructive_max_attempts().max(1);
                    total_progress_units = total_attempts;
                    let base_budget = (total_attempts / num_workers as u64).max(1);
                    let remainder = total_attempts % num_workers as u64;
                    let puzzle_arc = Arc::new(puzzle);
                    let opts_arc = Arc::new(options.clone());

                    for wi in 0..num_workers {
                        let p = puzzle_arc.clone();
                        let o = opts_arc.clone();
                        let wtx = w_tx.clone();
                        let cancel_w = cancel_bg.clone();
                        let min_rank_w = global_min_rank.clone();
                        let budget = base_budget + u64::from((wi as u64) < remainder);
                        let seed = options
                            .seed
                            .wrapping_add((wi as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
                        handles.push(std::thread::spawn(move || {
                            let Ok(gen) = IncrementalGenerator::new(&p, (*o).clone()) else {
                                return;
                            };
                            let mut gen = gen
                                .with_cancel(cancel_w.clone())
                                .with_constructive_budget(seed, budget);
                            let mut prev_attempts = 0u64;
                            let mut last_flush = Instant::now();
                            loop {
                                gen.raise_min_retain_rank(unpack_rank(
                                    min_rank_w.load(Ordering::Relaxed),
                                ));
                                if cancel_w.load(Ordering::Relaxed) {
                                    let (stats, solutions) = gen.take_delta_update();
                                    let cur = gen.constructive_attempts();
                                    let _ = wtx.send(WorkerMsg {
                                        stats,
                                        solutions,
                                        progress_units: cur.saturating_sub(prev_attempts),
                                    });
                                    return;
                                }
                                let status = gen.step_budget(32);
                                if status == StepStatus::Finished
                                    || last_flush.elapsed().as_millis() >= 60
                                {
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
                                        return;
                                    }
                                    last_flush = Instant::now();
                                }
                                if status == StepStatus::Finished {
                                    return;
                                }
                            }
                        }));
                    }
                } else {
                    let root_count = probe.root_pattern_count();
                    let use_depth1 = probe.supports_depth1_sharding() && root_count <= 256;

                    if use_depth1 {
                        let tasks = Arc::new(probe.depth1_tasks());
                        let total_tasks = tasks.len();
                        total_progress_units = total_tasks.max(1) as u64;
                        let active_workers = num_workers.min(total_tasks.max(1));
                        let next_idx = Arc::new(AtomicUsize::new(0));

                        for _ in 0..active_workers {
                            let mut worker = probe.clone_fresh_worker();
                            let tasks_w = tasks.clone();
                            let next_w = next_idx.clone();
                            let wtx = w_tx.clone();
                            let cancel_w = cancel_bg.clone();
                            let min_rank_w = global_min_rank.clone();
                            handles.push(std::thread::spawn(move || {
                                let mut last_flush = Instant::now();
                                loop {
                                    if cancel_w.load(Ordering::Relaxed) {
                                        return;
                                    }
                                    let ti = next_w.fetch_add(1, Ordering::Relaxed);
                                    if ti >= tasks_w.len() {
                                        return;
                                    }
                                    let (r, c) = tasks_w[ti];
                                    if worker.reset_to_root_child(r, c) {
                                        loop {
                                            worker.raise_min_retain_rank(unpack_rank(
                                                min_rank_w.load(Ordering::Relaxed),
                                            ));
                                            if cancel_w.load(Ordering::Relaxed) {
                                                let (stats, solutions) = worker.take_delta_update();
                                                let _ = wtx.send(WorkerMsg {
                                                    stats,
                                                    solutions,
                                                    progress_units: 0,
                                                });
                                                return;
                                            }
                                            let status = worker.step_budget(4096);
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
                                                    return;
                                                }
                                                last_flush = Instant::now();
                                            }
                                        }
                                    }
                                    let (stats, solutions) = worker.take_delta_update();
                                    if wtx
                                        .send(WorkerMsg {
                                            stats,
                                            solutions,
                                            progress_units: 1,
                                        })
                                        .is_err()
                                    {
                                        return;
                                    }
                                    last_flush = Instant::now();
                                }
                            }));
                        }
                    } else {
                        total_progress_units = root_count.max(1) as u64;
                        let active_workers = num_workers.min(root_count.max(1));
                        let next_idx = Arc::new(AtomicUsize::new(0));

                        for _ in 0..active_workers {
                            let mut worker = probe.clone_fresh_worker();
                            let next_w = next_idx.clone();
                            let wtx = w_tx.clone();
                            let cancel_w = cancel_bg.clone();
                            let min_rank_w = global_min_rank.clone();
                            handles.push(std::thread::spawn(move || {
                                let mut last_flush = Instant::now();
                                loop {
                                    if cancel_w.load(Ordering::Relaxed) {
                                        return;
                                    }
                                    let r = next_w.fetch_add(1, Ordering::Relaxed);
                                    if r >= root_count {
                                        return;
                                    }
                                    worker.reset_to_root_range(r, r + 1);
                                    loop {
                                        worker.raise_min_retain_rank(unpack_rank(
                                            min_rank_w.load(Ordering::Relaxed),
                                        ));
                                        if cancel_w.load(Ordering::Relaxed) {
                                            let (stats, solutions) = worker.take_delta_update();
                                            let _ = wtx.send(WorkerMsg {
                                                stats,
                                                solutions,
                                                progress_units: 0,
                                            });
                                            return;
                                        }
                                        let status = worker.step_budget(4096);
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
                                                return;
                                            }
                                            last_flush = Instant::now();
                                        }
                                    }
                                    let (stats, solutions) = worker.take_delta_update();
                                    if wtx
                                        .send(WorkerMsg {
                                            stats,
                                            solutions,
                                            progress_units: 1,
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
                }
                drop(w_tx);

                let cap = options.max_saved.max(1);
                // Always enforce 48-symmetry piece-set deduplication across workers when
                // `options.deduplicate` is enabled, AND additionally enforce `diverse_moves_only`
                // on top (never replacing piece-set dedup).
                let dedup_piece_sets = options.deduplicate;
                let diverse_moves_only = options.diverse_moves_only;
                let mut agg_stats = GeneratorStats {
                    is_sampled: probe.is_constructive() || probe.is_pattern_hill_climb(),
                    is_hill_climb: probe.is_hill_climb(),
                    ..Default::default()
                };
                let mut agg_solutions: Vec<MergedEntry> = Vec::new();
                let mut completed_units: u64 = 0;
                let mut dirty_solutions = false;
                let mut last_send = Instant::now();

                loop {
                    match w_rx.recv_timeout(Duration::from_millis(60)) {
                        Ok(msg) => {
                            merge_worker_stats(&mut agg_stats, &msg.stats);
                            completed_units += msg.progress_units;
                            if merge_worker_solutions(
                                &mut agg_solutions,
                                msg.solutions,
                                cap,
                                dedup_piece_sets.then_some(&probe),
                                dedup_piece_sets,
                                diverse_moves_only,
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
                                        completed_units += more.progress_units;
                                        if merge_worker_solutions(
                                            &mut agg_solutions,
                                            more.solutions,
                                            cap,
                                            dedup_piece_sets.then_some(&probe),
                                            dedup_piece_sets,
                                            diverse_moves_only,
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
                        agg_stats.elapsed_ms = start.elapsed().as_millis() as u64;
                        let prog = (completed_units as f64 / total_progress_units.max(1) as f64)
                            * 100_000.0;
                        agg_stats.progress = prog.clamp(0.0, 99_999.0) as i32;
                        let replace_solutions = if dirty_solutions {
                            dirty_solutions = false;
                            Some(agg_solutions.iter().map(|e| e.sol.clone()).collect())
                        } else {
                            None
                        };
                        let _ = tx.send(GeneratorUpdate {
                            stats: agg_stats.clone(),
                            replace_solutions,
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
                agg_stats.elapsed_ms = start.elapsed().as_millis() as u64;
                if !was_cancelled {
                    agg_stats.progress = 100_000;
                }
                let _ = tx.send(GeneratorUpdate {
                    stats: agg_stats,
                    replace_solutions: Some(agg_solutions.into_iter().map(|e| e.sol).collect()),
                    finished: true,
                    cancelled: was_cancelled,
                    error: None,
                });
            }));

            if res.is_err() {
                let _ = tx_panic.send(GeneratorUpdate {
                    stats: GeneratorStats::default(),
                    replace_solutions: None,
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
pub struct GeneratorRunner {
    gen: Option<IncrementalGenerator>,
    running: bool,
    pending_error: Option<String>,
    cancelled: bool,
}

#[cfg(target_arch = "wasm32")]
impl GeneratorRunner {
    pub fn start(puzzle: Puzzle, options: GeneratorOptions, _max_threads: usize) -> Self {
        match IncrementalGenerator::new(&puzzle, options) {
            Ok(g) => {
                let finished = g.is_finished();
                Self {
                    gen: Some(g),
                    running: !finished,
                    pending_error: None,
                    cancelled: false,
                }
            }
            Err(err) => Self {
                gen: None,
                running: true,
                pending_error: Some(err),
                cancelled: false,
            },
        }
    }

    pub fn stop(&mut self) {
        self.cancelled = true;
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn poll(&mut self) -> Vec<GeneratorUpdate> {
        if let Some(err) = self.pending_error.take() {
            self.running = false;
            return vec![GeneratorUpdate {
                stats: GeneratorStats::default(),
                replace_solutions: None,
                finished: true,
                cancelled: false,
                error: Some(err),
            }];
        }
        if !self.running {
            return Vec::new();
        }
        let Some(ref mut gen) = self.gen else {
            self.running = false;
            return Vec::new();
        };

        if self.cancelled {
            let stats = gen.stats.clone();
            self.running = false;
            return vec![GeneratorUpdate {
                stats,
                replace_solutions: Some(gen.solutions.clone()),
                finished: true,
                cancelled: true,
                error: None,
            }];
        }

        let status = gen.step_budget(512);
        let stats = gen.stats.clone();
        let finished = status == StepStatus::Finished;
        if finished {
            self.running = false;
        }
        vec![GeneratorUpdate {
            stats,
            replace_solutions: Some(gen.solutions.clone()),
            finished,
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
        outer_limits: bool,
        require_connected: bool,
    ) -> Self {
        use std::sync::atomic::AtomicBool;
        use std::sync::{mpsc, Arc};

        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();

        std::thread::spawn(move || {
            let res_grid = effective_result_grid(&puzzle, &solution);
            let edge_grid = effective_edge_grid(&puzzle, &res_grid);
            let report = verify_solution_uniqueness(
                &solution,
                &res_grid,
                Some(&edge_grid),
                outer_limits,
                false,
                DEFAULT_UNIQUENESS_MAX_STEPS,
            );
            let cp = analyze_critical_path(
                &solution,
                &res_grid,
                &puzzle.placement_volumes,
                require_connected,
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
            let mut last_send = Instant::now();
            let result = refine_to_unique(
                &solution,
                &res_grid,
                Some(&edge_grid),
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
        outer_limits: bool,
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
        outer_limits: bool,
        require_connected: bool,
    ) -> Self {
        Self {
            job: Some(WasmRefineJob::Check {
                puzzle,
                solution,
                target_index,
                outer_limits,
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
                outer_limits,
                require_connected,
            } => {
                let res_grid = effective_result_grid(&puzzle, &solution);
                let edge_grid = effective_edge_grid(&puzzle, &res_grid);
                let report = verify_solution_uniqueness(
                    &solution,
                    &res_grid,
                    Some(&edge_grid),
                    outer_limits,
                    false,
                    150_000,
                );
                let cp = analyze_critical_path(
                    &solution,
                    &res_grid,
                    &puzzle.placement_volumes,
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
                let cancel = std::sync::atomic::AtomicBool::new(false);
                let result = refine_to_unique(
                    &solution,
                    &res_grid,
                    Some(&edge_grid),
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
            outer_limits: true,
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
        let path = std::path::Path::new("../../test-data/AK_design_test_from_scratch.puz");
        if !path.exists() {
            return;
        }
        let bytes = std::fs::read(path).expect("read AK_design_test_from_scratch.puz");
        let puzzle = parse_puz_bytes(&bytes).expect("parse");
        let opts = GeneratorOptions {
            outer_limits: true,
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
            outer_limits: true,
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
            outer_limits: true,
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

        // 1. Generator with inline uniqueness verification + auto-refine from official level >= 2 on max_empty = 1.
        let opts = GeneratorOptions {
            outer_limits: true,
            require_connected: true,
            disassemble_only: true,
            notchable_only: true,
            allow_empty: true,
            max_empty_voxels: 1,
            min_move_level: 2,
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
            outer_limits: true,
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
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let ropts = RefineOptions {
                outer_limits: true,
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
        let path = std::path::Path::new("../../test-data/LovesDozen.puz");
        if !path.exists() {
            return;
        }
        let bytes = std::fs::read(path).expect("read LovesDozen.puz");
        let puzzle = parse_puz_bytes(&bytes).expect("parse LovesDozen.puz");
        let opts = GeneratorOptions {
            search_mode: puzzlesolver_core::GeneratorSearchMode::HillClimb,
            outer_limits: true,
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

        // Verify lucky seed reproducibility on identical config!
        let mut small_opts = opts;
        small_opts.max_sample_attempts = 20_000;
        let (r1_stats, r1_sols, _) = run_once(puzzle.clone(), small_opts.clone(), 4);
        let (r2_stats, r2_sols, _) = run_once(puzzle, small_opts, 4);
        assert_eq!(r1_stats.checked, r2_stats.checked);
        assert_eq!(r1_stats.best_level, r2_stats.best_level);
        assert_eq!(r1_sols.len(), r2_sols.len());
        assert_eq!(r1_sols[0].grid.data, r2_sols[0].grid.data);
    }

    #[test]
    fn simple_burr_deduplicates_rotations_in_exhaustive_and_sampled_modes() {
        let path = std::path::Path::new("../../test-data/simple_burr.puz");
        if !path.exists() {
            return;
        }
        let bytes = std::fs::read(path).expect("read simple_burr.puz");
        let puzzle = parse_puz_bytes(&bytes).expect("parse simple_burr.puz");

        let run_case = |mode: puzzlesolver_core::GeneratorSearchMode, diverse: bool| {
            let opts = GeneratorOptions {
                search_mode: mode,
                outer_limits: true,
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
}
