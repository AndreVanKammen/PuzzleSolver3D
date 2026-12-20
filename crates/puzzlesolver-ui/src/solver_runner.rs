use puzzlesolver_core::{
    AnalysisResult, IncrementalSolver, Puzzle, PuzzleSolution, PuzzleStats, StepStatus,
};

pub struct SolverUpdate {
    pub analysis: Option<AnalysisResult>,
    pub stats: PuzzleStats,
    pub new_solutions: Vec<PuzzleSolution>,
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
impl SolverRunner {
    pub fn start(puzzle: Puzzle) -> Self {
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let (tx, rx) = std::sync::mpsc::channel();

        std::thread::spawn(move || {
            let tx_panic = tx.clone();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let start = std::time::Instant::now();
                let mut solver = match IncrementalSolver::new(&puzzle) {
                    Ok(s) => s,
                    Err(err) => {
                        let _ = tx.send(SolverUpdate {
                            analysis: None,
                            stats: PuzzleStats::default(),
                            new_solutions: Vec::new(),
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
                    new_solutions: Vec::new(),
                    finished: false,
                    cancelled: false,
                    error: None,
                });

                loop {
                    if cancel_bg.load(std::sync::atomic::Ordering::Relaxed) {
                        let mut stats = solver.stats.clone();
                        stats.msecs_elapsed = start.elapsed().as_millis() as u64;
                        let _ = tx.send(SolverUpdate {
                            analysis: None,
                            stats,
                            new_solutions: solver.drain_new_solutions(),
                            finished: true,
                            cancelled: true,
                            error: None,
                        });
                        return;
                    }

                    let status = solver.step_budget(2048);
                    let mut stats = solver.stats.clone();
                    stats.msecs_elapsed = start.elapsed().as_millis() as u64;
                    let new_solutions = solver.drain_new_solutions();

                    if status == StepStatus::Finished {
                        let _ = tx.send(SolverUpdate {
                            analysis: None,
                            stats,
                            new_solutions,
                            finished: true,
                            cancelled: false,
                            error: None,
                        });
                        return;
                    } else {
                        let _ = tx.send(SolverUpdate {
                            analysis: None,
                            stats,
                            new_solutions,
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
                    new_solutions: Vec::new(),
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
                            new_solutions: Vec::new(),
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
    pub fn start(puzzle: Puzzle) -> Self {
        match IncrementalSolver::new(&puzzle) {
            Ok(solver) => Self {
                solver: Some(solver),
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
                new_solutions: Vec::new(),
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
                new_solutions: solver.drain_new_solutions(),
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
            new_solutions: solver.drain_new_solutions(),
            finished,
            cancelled: false,
            error: None,
        }]
    }
}
