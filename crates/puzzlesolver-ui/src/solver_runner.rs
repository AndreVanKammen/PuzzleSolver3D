use puzzlesolver_core::{
    AnalysisResult, IncrementalSolver, Puzzle, PuzzleSolution, PuzzleStats, SolutionLimits,
    StepStatus,
};

pub struct SolverUpdate {
    pub analysis: Option<AnalysisResult>,
    pub stats: PuzzleStats,
    pub replace_solutions: Option<Vec<PuzzleSolution>>,
    pub finished: bool,
    pub cancelled: bool,
    pub error: Option<String>,
}

#[cfg(not(target_arch = "wasm32"))]
pub struct SolverRunner {
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    rx: std::sync::mpsc::Receiver<SolverUpdate>,
    running: bool,
}

#[cfg(not(target_arch = "wasm32"))]
struct DisasmQueue {
    jobs: std::collections::VecDeque<puzzlesolver_core::AssemblyCandidate>,
    closed: bool,
}

#[cfg(not(target_arch = "wasm32"))]
struct DisasmDone {
    grid: puzzlesolver_core::VoxelGrid,
    placements: Vec<puzzlesolver_core::PiecePlacement>,
    shifts: Option<Vec<puzzlesolver_core::ShiftEntry>>,
    move_check: u64,
    moved: u64,
    disasm_diag: puzzlesolver_core::DisassemblyDiagnostics,
}

#[cfg(not(target_arch = "wasm32"))]
impl SolverRunner {
    pub fn start(puzzle: Puzzle, limits: SolutionLimits, max_threads: usize) -> Self {
        use std::collections::VecDeque;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{mpsc, Arc, Condvar, Mutex};

        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let (tx, rx) = mpsc::channel();

        std::thread::spawn(move || {
            let tx_panic = tx.clone();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let start = std::time::Instant::now();
                let piece_count = puzzle.pieces.len();
                let options = puzzle.options;
                let use_pool = options.disassemble;

                let mut solver =
                    match IncrementalSolver::new_with_cancel(&puzzle, Some(cancel_bg.as_ref())) {
                        Ok(s) => s
                            .with_solution_limits(Some(limits))
                            .with_defer_disassembly(use_pool),
                        Err(puzzlesolver_core::AnalysisError::Cancelled) => {
                            let mut stats = PuzzleStats::default();
                            stats.msecs_elapsed = start.elapsed().as_millis() as u64;
                            let _ = tx.send(SolverUpdate {
                                analysis: None,
                                stats,
                                replace_solutions: None,
                                finished: true,
                                cancelled: true,
                                error: None,
                            });
                            return;
                        }
                        Err(err) => {
                            let _ = tx.send(SolverUpdate {
                                analysis: None,
                                stats: PuzzleStats::default(),
                                replace_solutions: None,
                                finished: true,
                                cancelled: false,
                                error: Some(err.to_string()),
                            });
                            return;
                        }
                    };

                let _ = tx.send(SolverUpdate {
                    analysis: Some(solver.analysis.clone()),
                    stats: solver.stats.clone(),
                    replace_solutions: None,
                    finished: false,
                    cancelled: false,
                    error: None,
                });

                if !use_pool {
                    // Assembly-only fast path (no disassembly thread pool needed).
                    let mut last_send = std::time::Instant::now();
                    loop {
                        if cancel_bg.load(Ordering::Relaxed) {
                            let mut stats = solver.stats.clone();
                            stats.msecs_elapsed = start.elapsed().as_millis() as u64;
                            let _ = tx.send(SolverUpdate {
                                analysis: None,
                                stats,
                                replace_solutions: solver.take_solutions_snapshot(),
                                finished: true,
                                cancelled: true,
                                error: None,
                            });
                            return;
                        }
                        let status = solver.step_budget_cancellable(2048, Some(cancel_bg.as_ref()));
                        let mut stats = solver.stats.clone();
                        stats.msecs_elapsed = start.elapsed().as_millis() as u64;
                        if status == StepStatus::Finished {
                            let _ = tx.send(SolverUpdate {
                                analysis: None,
                                stats,
                                replace_solutions: solver.take_solutions_snapshot(),
                                finished: true,
                                cancelled: false,
                                error: None,
                            });
                            return;
                        } else if last_send.elapsed().as_millis() >= 80 {
                            last_send = std::time::Instant::now();
                            let _ = tx.send(SolverUpdate {
                                analysis: None,
                                stats,
                                replace_solutions: solver.take_solutions_snapshot(),
                                finished: false,
                                cancelled: false,
                                error: None,
                            });
                        }
                    }
                }

                // Parallel disassembly worker pool (leave 1 thread free for UI responsiveness).
                let thread_cap = max_threads.clamp(1, 256);
                let num_workers = std::thread::available_parallelism()
                    .map(|n| n.get().saturating_sub(1).clamp(1, thread_cap))
                    .unwrap_or_else(|_| 4.min(thread_cap));
                let queue_cap = num_workers * 32;

                let analysis_shared = Arc::new(solver.analysis.clone());
                let queue_pair = Arc::new((
                    Mutex::new(DisasmQueue {
                        jobs: VecDeque::with_capacity(queue_cap),
                        closed: false,
                    }),
                    Condvar::new(),
                ));
                let (res_tx, res_rx) = mpsc::channel::<DisasmDone>();

                let mut handles = Vec::with_capacity(num_workers);
                for _ in 0..num_workers {
                    let qp = queue_pair.clone();
                    let analysis_w = analysis_shared.clone();
                    let res_tx_w = res_tx.clone();
                    let cancel_w = cancel_bg.clone();
                    handles.push(std::thread::spawn(move || {
                        let mut worker = puzzlesolver_core::DisassemblyWorker::new();
                        let (lock, cvar) = &*qp;
                        loop {
                            let job = {
                                let mut q = lock.lock().unwrap();
                                while q.jobs.is_empty() && !q.closed && !cancel_w.load(Ordering::Relaxed)
                                {
                                    q = cvar.wait(q).unwrap();
                                }
                                if cancel_w.load(Ordering::Relaxed) {
                                    return;
                                }
                                match q.jobs.pop_front() {
                                    Some(j) => j,
                                    None => return,
                                }
                            };

                            let mut local_stats = PuzzleStats::default();
                            let shifts = worker.disassemble_cancellable(
                                &analysis_w,
                                &job.placements,
                                piece_count,
                                &mut local_stats,
                                Some(cancel_w.as_ref()),
                            );
                            if res_tx_w
                                .send(DisasmDone {
                                    grid: job.grid,
                                    placements: job.placements,
                                    shifts,
                                    move_check: local_stats.total_puzzle_move_check,
                                    moved: local_stats.total_piece_moved,
                                    disasm_diag: local_stats.disasm_diag,
                                })
                                .is_err()
                            {
                                return;
                            }
                        }
                    }));
                }
                drop(res_tx);

                let mut collector = puzzlesolver_core::SolutionCollector::with_limits(
                    options,
                    piece_count,
                    Some(limits),
                )
                .with_constraints(
                    analysis_shared.cage_ro.as_ref().map(|ro| &ro.rot_grid),
                    analysis_shared.result_colors.as_ref(),
                );
                let mut agg_move_check: u64 = 0;
                let mut agg_moved: u64 = 0;
                let mut in_flight: usize = 0;
                let mut assembly_done = false;
                let mut last_send = std::time::Instant::now();
                let mut last_snapshot = std::time::Instant::now();

                let drain_results =
                    |res_rx: &mpsc::Receiver<DisasmDone>,
                     collector: &mut puzzlesolver_core::SolutionCollector,
                     stats: &mut PuzzleStats,
                     agg_move_check: &mut u64,
                     agg_moved: &mut u64,
                     in_flight: &mut usize| {
                        while let Ok(done) = res_rx.try_recv() {
                            *in_flight = in_flight.saturating_sub(1);
                            *agg_move_check += done.move_check;
                            *agg_moved += done.moved;
                            stats.disasm_diag.merge(done.disasm_diag);
                            if let Some(shifts) = done.shifts {
                                collector.record(done.grid, done.placements, shifts, stats);
                            }
                        }
                        stats.total_puzzle_move_check = *agg_move_check;
                        stats.total_piece_moved = *agg_moved;
                    };

                loop {
                    if cancel_bg.load(Ordering::Relaxed) {
                        {
                            let (lock, cvar) = &*queue_pair;
                            let mut q = lock.lock().unwrap();
                            q.jobs.clear();
                            q.closed = true;
                            cvar.notify_all();
                        }
                        for h in handles {
                            let _ = h.join();
                        }
                        drain_results(
                            &res_rx,
                            &mut collector,
                            &mut solver.stats,
                            &mut agg_move_check,
                            &mut agg_moved,
                            &mut in_flight,
                        );
                        let mut stats = solver.stats.clone();
                        stats.msecs_elapsed = start.elapsed().as_millis() as u64;
                        let _ = tx.send(SolverUpdate {
                            analysis: None,
                            stats,
                            replace_solutions: collector.take_snapshot(),
                            finished: true,
                            cancelled: true,
                            error: None,
                        });
                        return;
                    }

                    // Drain completed worker results immediately.
                    drain_results(
                        &res_rx,
                        &mut collector,
                        &mut solver.stats,
                        &mut agg_move_check,
                        &mut agg_moved,
                        &mut in_flight,
                    );

                    // Pump assembly search if queue has headroom (natural backpressure).
                    if !assembly_done {
                        let q_len = queue_pair.0.lock().unwrap().jobs.len();
                        if q_len < queue_cap {
                            let status =
                                solver.step_budget_cancellable(2048, Some(cancel_bg.as_ref()));
                            let pending = solver.drain_pending_assemblies();
                            if !pending.is_empty() {
                                let count = pending.len();
                                let (lock, cvar) = &*queue_pair;
                                let mut q = lock.lock().unwrap();
                                q.jobs.extend(pending);
                                in_flight += count;
                                cvar.notify_all();
                            }
                            if status == StepStatus::Finished {
                                assembly_done = true;
                                let (lock, cvar) = &*queue_pair;
                                let mut q = lock.lock().unwrap();
                                q.closed = true;
                                cvar.notify_all();
                            }
                        } else {
                            // Wait briefly for a worker result to arrive before polling again.
                            if let Ok(done) =
                                res_rx.recv_timeout(std::time::Duration::from_millis(5))
                            {
                                in_flight = in_flight.saturating_sub(1);
                                agg_move_check += done.move_check;
                                agg_moved += done.moved;
                                solver.stats.disasm_diag.merge(done.disasm_diag);
                                if let Some(shifts) = done.shifts {
                                    collector.record(
                                        done.grid,
                                        done.placements,
                                        shifts,
                                        &mut solver.stats,
                                    );
                                }
                                solver.stats.total_puzzle_move_check = agg_move_check;
                                solver.stats.total_piece_moved = agg_moved;
                            }
                        }
                    } else if in_flight == 0 {
                        for h in handles {
                            let _ = h.join();
                        }
                        drain_results(
                            &res_rx,
                            &mut collector,
                            &mut solver.stats,
                            &mut agg_move_check,
                            &mut agg_moved,
                            &mut in_flight,
                        );
                        let mut stats = solver.stats.clone();
                        stats.msecs_elapsed = start.elapsed().as_millis() as u64;
                        let _ = tx.send(SolverUpdate {
                            analysis: None,
                            stats,
                            replace_solutions: collector.take_snapshot(),
                            finished: true,
                            cancelled: false,
                            error: None,
                        });
                        return;
                    } else if let Ok(done) =
                        res_rx.recv_timeout(std::time::Duration::from_millis(10))
                    {
                        in_flight = in_flight.saturating_sub(1);
                        agg_move_check += done.move_check;
                        agg_moved += done.moved;
                        solver.stats.disasm_diag.merge(done.disasm_diag);
                        if let Some(shifts) = done.shifts {
                            collector.record(
                                done.grid,
                                done.placements,
                                shifts,
                                &mut solver.stats,
                            );
                        }
                        solver.stats.total_puzzle_move_check = agg_move_check;
                        solver.stats.total_piece_moved = agg_moved;
                    }

                    if last_send.elapsed().as_millis() >= 60 {
                        last_send = std::time::Instant::now();
                        let replace_solutions = if last_snapshot.elapsed().as_millis() >= 150 {
                            last_snapshot = std::time::Instant::now();
                            collector.take_snapshot()
                        } else {
                            None
                        };
                        let mut stats = solver.stats.clone();
                        stats.msecs_elapsed = start.elapsed().as_millis() as u64;
                        let _ = tx.send(SolverUpdate {
                            analysis: None,
                            stats,
                            replace_solutions,
                            finished: false,
                            cancelled: false,
                            error: None,
                        });
                    }
                }
            }));

            if let Err(payload) = result {
                let msg = payload
                    .downcast_ref::<&str>()
                    .map(|s| (*s).to_string())
                    .or_else(|| payload.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "unknown panic".to_string());
                let _ = tx_panic.send(SolverUpdate {
                    analysis: None,
                    stats: PuzzleStats::default(),
                    replace_solutions: None,
                    finished: true,
                    cancelled: false,
                    error: Some(format!("Solver thread panicked: {msg}")),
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

    pub fn poll(&mut self) -> Vec<SolverUpdate> {
        let mut updates = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(u) => {
                    if u.finished {
                        self.running = false;
                    }
                    updates.push(u);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if self.running {
                        self.running = false;
                        updates.push(SolverUpdate {
                            analysis: None,
                            stats: PuzzleStats::default(),
                            replace_solutions: None,
                            finished: true,
                            cancelled: false,
                            error: Some("Solver thread disconnected unexpectedly".to_string()),
                        });
                    }
                    break;
                }
            }
        }
        updates
    }
}

#[cfg(target_arch = "wasm32")]
pub struct SolverRunner {
    solver: Option<IncrementalSolver>,
    sent_analysis: bool,
    error: Option<String>,
    cancelled: bool,
    running: bool,
}

#[cfg(target_arch = "wasm32")]
impl SolverRunner {
    pub fn start(puzzle: Puzzle, limits: SolutionLimits, _max_threads: usize) -> Self {
        match IncrementalSolver::new(&puzzle) {
            Ok(solver) => Self {
                solver: Some(solver.with_solution_limits(Some(limits))),
                sent_analysis: false,
                error: None,
                cancelled: false,
                running: true,
            },
            Err(err) => Self {
                solver: None,
                sent_analysis: true,
                error: Some(err.to_string()),
                cancelled: false,
                running: true,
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

    pub fn poll(&mut self) -> Vec<SolverUpdate> {
        if !self.running {
            return Vec::new();
        }
        if let Some(err) = self.error.take() {
            self.running = false;
            return vec![SolverUpdate {
                analysis: None,
                stats: PuzzleStats::default(),
                replace_solutions: None,
                finished: true,
                cancelled: false,
                error: Some(err),
            }];
        }
        let Some(ref mut solver) = self.solver else {
            self.running = false;
            return Vec::new();
        };
        let analysis = if !self.sent_analysis {
            self.sent_analysis = true;
            Some(solver.analysis.clone())
        } else {
            None
        };
        if self.cancelled {
            self.running = false;
            return vec![SolverUpdate {
                analysis,
                stats: solver.stats.clone(),
                replace_solutions: solver.take_solutions_snapshot(),
                finished: true,
                cancelled: true,
                error: None,
            }];
        }
        let status = solver.step_budget(256);
        let finished = status == StepStatus::Finished;
        if finished {
            self.running = false;
        }
        vec![SolverUpdate {
            analysis,
            stats: solver.stats.clone(),
            replace_solutions: solver.take_solutions_snapshot(),
            finished,
            cancelled: false,
            error: None,
        }]
    }
}
