use puzzlesolver_core::{
    GeneratorOptions, GeneratorStats, IncrementalGenerator, Puzzle, PuzzleSolution, StepStatus,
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
impl GeneratorRunner {
    pub fn start(puzzle: Puzzle, options: GeneratorOptions) -> Self {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{mpsc, Arc};

        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let (tx, rx) = mpsc::channel();

        std::thread::spawn(move || {
            let tx_panic = tx.clone();
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let start = std::time::Instant::now();
                let mut gen = match IncrementalGenerator::new(&puzzle, options) {
                    Ok(g) => g,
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

                let mut last_send = std::time::Instant::now();
                let mut last_sol_count = 0usize;
                let mut last_best = (0usize, 0usize);
                loop {
                    if cancel_bg.load(Ordering::Relaxed) {
                        let mut stats = gen.stats.clone();
                        stats.elapsed_ms = start.elapsed().as_millis() as u64;
                        let _ = tx.send(GeneratorUpdate {
                            stats,
                            replace_solutions: Some(gen.solutions.clone()),
                            finished: true,
                            cancelled: true,
                            error: None,
                        });
                        return;
                    }

                    let status = gen.step_budget(2048);
                    let best = (gen.stats.best_level, gen.stats.best_moves);
                    if status == StepStatus::Finished {
                        let mut stats = gen.stats.clone();
                        stats.elapsed_ms = start.elapsed().as_millis() as u64;
                        let _ = tx.send(GeneratorUpdate {
                            stats,
                            replace_solutions: Some(gen.solutions.clone()),
                            finished: true,
                            cancelled: false,
                            error: None,
                        });
                        return;
                    }

                    if last_send.elapsed().as_millis() >= 80
                        || gen.solutions.len() != last_sol_count
                        || best != last_best
                    {
                        let mut stats = gen.stats.clone();
                        stats.elapsed_ms = start.elapsed().as_millis() as u64;
                        last_sol_count = gen.solutions.len();
                        last_best = best;
                        let _ = tx.send(GeneratorUpdate {
                            stats,
                            replace_solutions: Some(gen.solutions.clone()),
                            finished: false,
                            cancelled: false,
                            error: None,
                        });
                        last_send = std::time::Instant::now();
                    }
                }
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
    pub fn start(puzzle: Puzzle, options: GeneratorOptions) -> Self {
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
