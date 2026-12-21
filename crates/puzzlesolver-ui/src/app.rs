use eframe::egui::{self, Color32, RichText, Sense, Stroke, StrokeKind, Vec2};
use puzzlesolver_core::{
    analyze_puzzle, AnalysisResult, Int3D, Puzzle, PuzzleSolution, SavedCameraPose, VoxelGrid,
    MAX_PIECES, OUT_OF_PUZ_POS,
};
use puzzlesolver_io::{parse_puz_bytes, serialize_puz_bytes};
use three_d::{vec3, InnerSpace};

use crate::editor_2d::EditorState;
use crate::file_dialog::{FileDialogBridge, FileEvent};
use crate::icons::{
    camera_icon_button, icon_label_button, media_button, mobile_checkbox_row, mobile_checkbox_tile,
    mobile_full_slider, mobile_toggle_button, nav_icon_button, nav_icon_toggle_button,
    nav_tab_button, toolbar_button, toolbar_dropdown_button, AppIcons, MediaIcon, NavIcon,
};
use crate::palette::{contrast_text, piece_color};
use crate::renderer_3d::{
    show_3d_viewport, MaterialMode, OrbitCamera, RenderSceneData, SharedRenderer,
    VoxelRenderOptions,
};
use crate::samples::{SAMPLE_PUZZLES, WOOD_TEXTURES};
use crate::solver_runner::SolverRunner;

const MOBILE_BREAKPOINT: f32 = 750.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppMode {
    Pieces,
    Result,
    Solve,
    Play,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SolveSubTab {
    Analyze,
    Solving,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResultEditTarget {
    Result,
    Edge,
}

pub struct PuzzleSolverApp {
    puzzle: Puzzle,
    puzzle_name: String,
    mode: AppMode,
    solve_tab: SolveSubTab,
    result_target: ResultEditTarget,
    selected_piece: usize,
    selected_solution: usize,

    // Playback state (Play mode)
    play_progress: f32,
    is_playing: bool,
    play_ping_pong: bool,
    play_dir: f32,
    play_speed: f32,
    play_pause_timer: f32,
    auto_camera: bool,
    auto_cam_moving: bool,
    auto_cam_settled_step: Option<usize>,

    // Analysis & solver state
    analysis: Option<AnalysisResult>,
    solver_runner: Option<SolverRunner>,
    status_message: String,

    // Dialogs
    show_info_window: bool,
    show_log_window: bool,
    show_about_window: bool,
    show_resize_window: bool,
    resize_draft: [i16; 3],
    info_draft: String,

    // Mobile navigation state
    mobile_design_submode: bool,
    mobile_show_view: bool,

    // UI helpers
    icons: AppIcons,
    editor: EditorState,
    renderer: Option<SharedRenderer>,
    camera: OrbitCamera,
    render_options: VoxelRenderOptions,
    files: FileDialogBridge,
    last_mode_for_cam: AppMode,
    last_cam_grid_max: Int3D,
}

impl PuzzleSolverApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // Prevent buttons and swatches from expanding/shifting on hover.
        cc.egui_ctx.all_styles_mut(|style| {
            style.visuals.widgets.noninteractive.expansion = 0.0;
            style.visuals.widgets.inactive.expansion = 0.0;
            style.visuals.widgets.hovered.expansion = 0.0;
            style.visuals.widgets.active.expansion = 0.0;
            style.visuals.widgets.open.expansion = 0.0;
        });

        let icons = AppIcons::load(&cc.egui_ctx);
        let renderer = cc.gl.as_ref().map(SharedRenderer::new);

        let mut app = Self {
            puzzle: Puzzle::new(),
            puzzle_name: "untitled.puz".to_string(),
            mode: AppMode::Pieces,
            solve_tab: SolveSubTab::Solving,
            result_target: ResultEditTarget::Result,
            selected_piece: 0,
            selected_solution: 0,
            play_progress: 0.0,
            is_playing: false,
            play_ping_pong: true,
            play_dir: 1.0,
            play_speed: 1.4,
            play_pause_timer: 0.0,
            auto_camera: false,
            auto_cam_moving: false,
            auto_cam_settled_step: None,
            analysis: None,
            solver_runner: None,
            status_message: "Ready".to_string(),
            show_info_window: false,
            show_log_window: false,
            show_about_window: false,
            show_resize_window: false,
            resize_draft: [6, 6, 6],
            info_draft: String::new(),
            mobile_design_submode: false,
            mobile_show_view: false,
            icons,
            editor: EditorState::default(),
            renderer,
            camera: OrbitCamera::default(),
            render_options: VoxelRenderOptions::default(),
            files: FileDialogBridge::default(),
            last_mode_for_cam: AppMode::Pieces,
            last_cam_grid_max: Int3D::ZERO,
        };

        // Load Dnorty burr on startup so the 3D viewport immediately showcases a classic puzzle.
        if let Some(sample) = SAMPLE_PUZZLES.iter().find(|s| s.filename == "dnorty.puz") {
            app.load_puz_bytes(sample.filename.to_string(), sample.bytes);
        }
        app
    }

    fn load_puz_bytes(&mut self, name: String, bytes: &[u8]) {
        if let Some(mut runner) = self.solver_runner.take() {
            runner.stop();
        }
        match parse_puz_bytes(bytes) {
            Ok(puz) => {
                let has_solutions = !puz.solutions.is_empty();
                self.puzzle = puz;
                self.puzzle_name = name.clone();
                self.selected_piece = 0;
                self.selected_solution = 0;
                self.play_progress = 0.0;
                self.is_playing = false;
                self.play_pause_timer = 0.0;
                self.render_options.piece_visible = [true; MAX_PIECES];
                self.render_options.exploded = 0.0;
                self.info_draft = self.puzzle.info.join("\n");
                self.analysis = if self.puzzle.solve_analyzed {
                    analyze_puzzle(&self.puzzle).ok()
                } else {
                    None
                };
                self.editor.z_layer = 0;
                self.editor.undo_snapshot = None;
                self.mode = if has_solutions {
                    AppMode::Play
                } else if self.puzzle.solve_analyzed {
                    AppMode::Solve
                } else {
                    AppMode::Pieces
                };
                if !matches!(self.mode, AppMode::Pieces | AppMode::Result) {
                    self.mobile_design_submode = false;
                }
                self.solve_tab = SolveSubTab::Solving;
                if let Some(sol) = self.puzzle.solutions.first() {
                    self.camera.reset_for_grid(&sol.grid);
                } else if self.puzzle.result.max.x > 0 {
                    self.camera.reset_for_grid(&self.puzzle.result);
                }
                let default_dist = self.camera.distance;
                for sol in &mut self.puzzle.solutions {
                    populate_default_cameras(sol, default_dist);
                }
                self.status_message = format!(
                    "Loaded {name} ({} pieces, {} solutions)",
                    self.puzzle.pieces.len(),
                    self.puzzle.solutions.len()
                );
            }
            Err(err) => {
                self.status_message = format!("Error loading {name}: {err}");
            }
        }
    }

    fn new_empty_puzzle(&mut self) {
        if let Some(mut runner) = self.solver_runner.take() {
            runner.stop();
        }
        let mut p = Puzzle::new();
        p.pieces.push(VoxelGrid::new(Int3D::new(6, 6, 6)));
        p.result = VoxelGrid::new(Int3D::new(6, 6, 6));
        self.puzzle = p;
        self.puzzle_name = "untitled.puz".to_string();
        self.selected_piece = 0;
        self.selected_solution = 0;
        self.play_progress = 0.0;
        self.is_playing = false;
        self.analysis = None;
        self.info_draft.clear();
        self.editor.undo_snapshot = None;
        self.editor.z_layer = 0;
        self.mode = AppMode::Pieces;
        self.render_options.piece_visible = [true; MAX_PIECES];
        self.camera.reset_for_grid(&self.puzzle.result);
        self.status_message = "Created new puzzle".to_string();
    }

    fn clear_solutions(&mut self) {
        if let Some(mut runner) = self.solver_runner.take() {
            runner.stop();
        }
        self.puzzle.solutions.clear();
        self.puzzle.solve_analyzed = false;
        self.puzzle.solve_started = false;
        self.puzzle.solve_finished = false;
        self.puzzle.stats = Default::default();
        self.puzzle.solve_log.clear();
        self.puzzle.piece_placements = std::array::from_fn(|_| None);
        self.analysis = None;
        self.selected_solution = 0;
        self.play_progress = 0.0;
        self.is_playing = false;
        self.status_message = "Cleared solver results".to_string();
    }

    fn start_solver(&mut self) {
        self.puzzle.solutions.clear();
        self.puzzle.stats = Default::default();
        self.puzzle.solve_started = true;
        self.puzzle.solve_finished = false;
        self.selected_solution = 0;
        self.play_progress = 0.0;
        self.is_playing = false;

        // Trim pieces and result before solving (matching TrimAllObjects in PuzzSolveFrame.pas).
        for (i, piece) in self.puzzle.pieces.iter_mut().enumerate() {
            if !piece.trim() {
                self.status_message = format!("Piece {} is empty!", i + 1);
                return;
            }
            piece.force_color((i + 1) as u8);
        }
        if !self.puzzle.result.trim() {
            self.status_message = "Result volume is empty!".to_string();
            return;
        }
        self.puzzle.result.force_color(1);

        let runner = SolverRunner::start(self.puzzle.clone());
        self.solver_runner = Some(runner);
        self.status_message = "Solving...".to_string();
    }

    fn poll_background_events(&mut self, ctx: &egui::Context) {
        // File dialogs
        for ev in self.files.poll() {
            match ev {
                FileEvent::Opened { name, bytes } => self.load_puz_bytes(name, &bytes),
                FileEvent::Saved { name } => self.status_message = format!("Saved {name}"),
                FileEvent::Error(msg) => self.status_message = msg,
            }
        }

        // Drag-and-drop .puz files
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for file in dropped {
            let name = file
                .path()
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| file.path().display().to_string());
            #[cfg(not(target_arch = "wasm32"))]
            {
                if let Ok(bytes) = file.bytes() {
                    self.load_puz_bytes(name, &bytes);
                } else if let Ok(bytes) = std::fs::read(file.path()) {
                    self.load_puz_bytes(name, &bytes);
                }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let files_bridge = self.files.clone();
                let ctx_clone = ctx.clone();
                let file_clone = file.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    match file_clone.bytes_async().await {
                        Ok(bytes) => {
                            files_bridge.push_opened(name, bytes);
                        }
                        Err(err) => {
                            files_bridge.push_error(format!("Drop read failed: {err}"));
                        }
                    }
                    ctx_clone.request_repaint();
                });
            }
        }

        // Background solver updates
        let mut solver_done = false;
        if let Some(ref mut runner) = self.solver_runner {
            for upd in runner.poll() {
                if let Some(a) = upd.analysis {
                    self.puzzle.solve_analyzed = true;
                    self.analysis = Some(a);
                }
                self.puzzle.stats = upd.stats;
                if let Some(sols) = upd.replace_solutions {
                    let default_dist = self.camera.distance;
                    self.puzzle.solutions = sols;
                    for sol in &mut self.puzzle.solutions {
                        populate_default_cameras(sol, default_dist);
                    }
                    if !self.puzzle.solutions.is_empty()
                        && self.selected_solution >= self.puzzle.solutions.len()
                    {
                        self.selected_solution = self.puzzle.solutions.len() - 1;
                    }
                }
                if let Some(err) = upd.error {
                    self.status_message = format!("Solver error: {err}");
                    solver_done = true;
                } else if upd.finished {
                    self.puzzle.solutions.sort_by_key(|s| s.shifts.len());
                    if upd.cancelled {
                        self.status_message = format!(
                            "Stopped ({} assembled, {} solutions)",
                            self.puzzle.stats.solutions_assembled,
                            self.puzzle.solutions.len()
                        );
                    } else {
                        self.puzzle.solve_finished = true;
                        self.status_message = format!(
                            "Finished in {} ms: {} assembled, {} solutions",
                            self.puzzle.stats.msecs_elapsed,
                            self.puzzle.stats.solutions_assembled,
                            self.puzzle.solutions.len()
                        );
                    }
                    solver_done = true;
                }
            }
            if runner.is_running() {
                ctx.request_repaint();
            }
        }
        if solver_done {
            self.solver_runner = None;
        }
    }

    fn update_playback(&mut self, ctx: &egui::Context) {
        if !self.is_playing {
            self.play_pause_timer = 0.0;
            return;
        }
        let Some(sol) = self.puzzle.solutions.get(self.selected_solution) else {
            self.is_playing = false;
            self.play_pause_timer = 0.0;
            return;
        };
        if sol.positions.len() <= 1 {
            self.is_playing = false;
            self.play_pause_timer = 0.0;
            return;
        }
        let max_step = (sol.positions.len() - 1) as f32;
        let dt = ctx.input(|i| i.unstable_dt).min(0.05);

        if self.play_pause_timer > 0.0 {
            self.play_pause_timer = (self.play_pause_timer - dt).max(0.0);
            ctx.request_repaint();
            return;
        }

        // Hold assembly/disassembly animation while Auto Cam is still gliding to this step's angle.
        if self.auto_camera && self.auto_cam_moving {
            ctx.request_repaint();
            return;
        }

        let prev_progress = self.play_progress;
        let next_progress = prev_progress + dt * self.play_speed * self.play_dir;

        // When Auto Cam is enabled, clamp cleanly to exact integer step boundaries before advancing
        // into the next move so the piece never drifts slightly before/after the camera glides.
        if self.auto_camera {
            if self.play_dir > 0.0 {
                let next_int = (prev_progress.floor() + 1.0).min(max_step);
                if prev_progress < next_int && next_progress > next_int {
                    self.play_progress = next_int;
                    self.auto_cam_settled_step = None;
                    ctx.request_repaint();
                    return;
                }
            } else {
                let prev_int = (prev_progress.ceil() - 1.0).max(0.0);
                if prev_progress > prev_int && next_progress < prev_int {
                    self.play_progress = prev_int;
                    self.auto_cam_settled_step = None;
                    ctx.request_repaint();
                    return;
                }
            }
        }

        self.play_progress = next_progress;

        if self.play_ping_pong {
            if self.play_progress >= max_step {
                self.play_progress = max_step;
                self.play_dir = -1.0;
            } else if self.play_progress <= 0.0 {
                self.play_progress = 0.0;
                self.play_dir = 1.0;
                // Brief pause showing the completed/assembled puzzle before starting the next loop.
                self.play_pause_timer = 1.2;
            }
        } else if self.play_progress >= max_step {
            self.play_progress = max_step;
            self.is_playing = false;
        } else if self.play_progress <= 0.0 {
            self.play_progress = 0.0;
            self.is_playing = false;
        }
        ctx.request_repaint();
    }

    /// Smoothly transition the camera to the saved (or default automatic) angle for the current move.
    /// Sets `self.auto_cam_moving` so assembly/disassembly pauses while the camera is repositioning.
    fn update_auto_camera(&mut self, ctx: &egui::Context) {
        self.auto_cam_moving = false;
        if !self.auto_camera || !matches!(self.mode, AppMode::Solve | AppMode::Play) {
            self.auto_cam_settled_step = None;
            return;
        }
        let Some(sol) = self.puzzle.solutions.get(self.selected_solution) else {
            self.auto_cam_settled_step = None;
            return;
        };
        if sol.shifts.is_empty() {
            self.auto_cam_settled_step = None;
            return;
        }
        let max_idx = sol.shifts.len().saturating_sub(1);
        let clamped = self.play_progress.clamp(0.0, max_idx as f32);
        let i0 = clamped.floor() as usize;
        let frac = clamped - i0 as f32;
        let move_idx = if self.play_pause_timer > 0.0 {
            0
        } else if self.play_dir < 0.0 && frac <= 0.001 && i0 > 0 {
            i0
        } else if frac <= 0.001 && i0 == max_idx {
            max_idx
        } else {
            (i0 + 1).min(max_idx)
        };

        let pose = sol.shifts[move_idx]
            .camera
            .unwrap_or_else(|| compute_auto_camera_pose(sol, move_idx, self.camera.distance));
        let target_yaw = pose.yaw();
        let target_pitch = pose.pitch();
        let target_dist = pose.distance().clamp(1.5, 120.0);
        let t_arr = pose.target();
        let target_pt = vec3(t_arr[0], t_arr[1], t_arr[2]);

        let dt = ctx.input(|i| i.unstable_dt).min(0.05);
        // Gentle, slower camera glide so viewers can comfortably follow each perspective change.
        let k = 1.0 - (-dt * 2.0).exp();

        let mut dyaw = target_yaw - self.camera.yaw;
        while dyaw > std::f32::consts::PI {
            dyaw -= std::f32::consts::TAU;
        }
        while dyaw < -std::f32::consts::PI {
            dyaw += std::f32::consts::TAU;
        }
        let dpitch = target_pitch - self.camera.pitch;
        let ddist = target_dist - self.camera.distance;
        let dtgt = target_pt - self.camera.target;

        let needs_move = dyaw.abs() > 0.008
            || dpitch.abs() > 0.008
            || ddist.abs() > 0.05
            || dtgt.magnitude2() > 0.0009;

        if self.auto_cam_settled_step != Some(move_idx) {
            if needs_move {
                self.camera.yaw += dyaw * k;
                self.camera.pitch = (self.camera.pitch + dpitch * k).clamp(-1.48, 1.48);
                self.camera.distance = (self.camera.distance + ddist * k).clamp(1.5, 120.0);
                self.camera.target += dtgt * k;
                self.auto_cam_moving = true;
                ctx.request_repaint();
            } else {
                // Snap cleanly on arrival so zero residual drift occurs while the piece slides.
                self.camera.yaw = target_yaw;
                self.camera.pitch = target_pitch.clamp(-1.48, 1.48);
                self.camera.distance = target_dist;
                self.camera.target = target_pt;
                self.auto_cam_settled_step = Some(move_idx);
                self.auto_cam_moving = false;
            }
        }
    }

    fn build_scene(&self) -> RenderSceneData {
        let mut opts = self.render_options.clone();
        opts.highlight_piece = None;
        let mut offsets = [vec3(0.0, 0.0, 0.0); MAX_PIECES];
        let mut opacity = [1.0f32; MAX_PIECES];

        let mut result_overlay: Option<VoxelGrid> = None;
        let grid = match self.mode {
            AppMode::Pieces => {
                opts.piece_visible = [true; MAX_PIECES];
                opts.exploded = 0.0;
                opts.show_result_overlay = false;
                self.puzzle
                    .pieces
                    .get(self.selected_piece)
                    .cloned()
                    .unwrap_or_default()
            }
            AppMode::Result => {
                opts.piece_visible = [true; MAX_PIECES];
                opts.exploded = 0.0;
                opts.show_result_overlay = false;
                match self.result_target {
                    ResultEditTarget::Result => self.puzzle.result.clone(),
                    ResultEditTarget::Edge => {
                        if self.puzzle.edge_edited {
                            self.puzzle.edge.clone()
                        } else {
                            self.puzzle.result.default_edge_grid(false)
                        }
                    }
                }
            }
            AppMode::Solve | AppMode::Play => {
                if let Some(sol) = self.puzzle.solutions.get(self.selected_solution) {
                    if sol.positions.len() >= 2 {
                        let max_idx = sol.positions.len() - 1;
                        let clamped = self.play_progress.clamp(0.0, max_idx as f32);
                        let i0 = clamped.floor() as usize;
                        let i1 = (i0 + 1).min(max_idx);
                        let frac = clamped - i0 as f32;
                        let max_dim = sol
                            .grid
                            .max
                            .x
                            .max(sol.grid.max.y)
                            .max(sol.grid.max.z)
                            .max(2) as f32;
                        let slide_dist = max_dim * 1.9 + 3.5;

                        let is_out_pos = |pos: Int3D| -> bool {
                            let threshold = OUT_OF_PUZ_POS - 1;
                            pos.x.abs() >= threshold
                                || pos.y.abs() >= threshold
                                || pos.z.abs() >= threshold
                        };

                        // Only mark a piece as permanently exited when it leaves alone to
                        // ±OUT_OF_PUZ_POS. Multi-piece sub-assembly splits move by 2× result
                        // size and must stay fully visible while disassembling.
                        let mut removed_a = [false; MAX_PIECES];
                        for s in 1..=i0 {
                            if let (Some(sh), Some(pos_row)) =
                                (sol.shifts.get(s), sol.positions.get(s))
                            {
                                if sh.pieces.len() == 1 {
                                    let p = sh.pieces[0].saturating_sub(1) as usize;
                                    if p < MAX_PIECES && is_out_pos(pos_row[p]) {
                                        removed_a[p] = true;
                                    }
                                }
                            }
                        }
                        let mut removed_b = removed_a;
                        if i1 > i0 {
                            if let (Some(sh), Some(pos_row)) =
                                (sol.shifts.get(i1), sol.positions.get(i1))
                            {
                                if sh.pieces.len() == 1 {
                                    let p = sh.pieces[0].saturating_sub(1) as usize;
                                    if p < MAX_PIECES && is_out_pos(pos_row[p]) {
                                        removed_b[p] = true;
                                    }
                                }
                            }
                        }

                        for p in 0..MAX_PIECES {
                            let a = sol.positions[i0][p];
                            let b = sol.positions[i1][p];
                            let out_a = removed_a[p];
                            let out_b = removed_b[p];

                            if out_a && out_b {
                                // Already exited the puzzle: hide completely.
                                opacity[p] = 0.0;
                                offsets[p] = vec3(a.x as f32, a.y as f32, a.z as f32);
                            } else if !out_a && out_b {
                                // Exiting during this step: slide smoothly further out and fade away late.
                                let dir = vec3(
                                    (b.x - a.x) as f32,
                                    (b.y - a.y) as f32,
                                    (b.z - a.z) as f32,
                                );
                                let len = dir.magnitude();
                                let unit = if len > 0.001 {
                                    dir / len
                                } else {
                                    vec3(0.0, 0.0, 0.0)
                                };
                                offsets[p] =
                                    vec3(a.x as f32, a.y as f32, a.z as f32) + unit * (frac * slide_dist);
                                let f = ((frac - 0.55) / 0.45).clamp(0.0, 1.0);
                                opacity[p] = 1.0 - f * f;
                            } else if out_a && !out_b {
                                // Re-entering during reverse playback: fade in early while sliding back.
                                let dir = vec3(
                                    (a.x - b.x) as f32,
                                    (a.y - b.y) as f32,
                                    (a.z - b.z) as f32,
                                );
                                let len = dir.magnitude();
                                let unit = if len > 0.001 {
                                    dir / len
                                } else {
                                    vec3(0.0, 0.0, 0.0)
                                };
                                let inv = 1.0 - frac;
                                offsets[p] =
                                    vec3(b.x as f32, b.y as f32, b.z as f32) + unit * (inv * slide_dist);
                                let f = ((inv - 0.55) / 0.45).clamp(0.0, 1.0);
                                opacity[p] = 1.0 - f * f;
                            } else {
                                offsets[p] = vec3(
                                    a.x as f32 + (b.x - a.x) as f32 * frac,
                                    a.y as f32 + (b.y - a.y) as f32 * frac,
                                    a.z as f32 + (b.z - a.z) as f32 * frac,
                                );
                                opacity[p] = 1.0;
                            }
                        }
                    }
                    if opts.show_result_overlay {
                        result_overlay = Some(self.puzzle.result.clone());
                    }
                    sol.grid.clone()
                } else {
                    opts.show_result_overlay = false;
                    self.puzzle.result.clone()
                }
            }
        };

        RenderSceneData {
            grid,
            result_overlay,
            piece_offsets: offsets,
            piece_opacity: opacity,
            options: opts,
        }
    }

    fn can_undo_active(&self) -> bool {
        if self.puzzle.solve_analyzed {
            return false;
        }
        let key = match self.mode {
            AppMode::Pieces => {
                if self.selected_piece >= self.puzzle.pieces.len() {
                    return false;
                }
                format!("piece:{}", self.selected_piece)
            }
            AppMode::Result => match self.result_target {
                ResultEditTarget::Result => "result".to_string(),
                ResultEditTarget::Edge => "edge".to_string(),
            },
            _ => return false,
        };
        self.editor.can_undo(&key)
    }

    fn apply_undo_active(&mut self) {
        if self.puzzle.solve_analyzed {
            return;
        }
        match self.mode {
            AppMode::Pieces => {
                let idx = self.selected_piece;
                if let Some(grid) = self.puzzle.pieces.get_mut(idx) {
                    self.editor.apply_undo(&format!("piece:{idx}"), grid);
                }
            }
            AppMode::Result => match self.result_target {
                ResultEditTarget::Result => {
                    self.editor.apply_undo("result", &mut self.puzzle.result);
                }
                ResultEditTarget::Edge => {
                    self.editor.apply_undo("edge", &mut self.puzzle.edge);
                }
            },
            _ => {}
        }
    }

    fn show_top_bars(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::Panel::top("menu_bar").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui.button("New").clicked() {
                        self.new_empty_puzzle();
                        ui.close();
                    }
                    if ui.button("Open .puz…").clicked() {
                        self.files.open_puz(&ctx);
                        ui.close();
                    }
                    if ui.button("Save .puz…").clicked() {
                        let bytes = serialize_puz_bytes(&self.puzzle);
                        self.files
                            .save_puz(&ctx, self.puzzle_name.clone(), bytes);
                        ui.close();
                    }
                    ui.separator();
                    ui.menu_button("Samples", |ui| {
                        for sample in SAMPLE_PUZZLES {
                            if ui.button(sample.name).clicked() {
                                self.load_puz_bytes(sample.filename.to_string(), sample.bytes);
                                ui.close();
                            }
                        }
                    });
                });

                ui.menu_button("Edit", |ui| {
                    let can_undo = self.can_undo_active();
                    if ui
                        .add_enabled(can_undo, egui::Button::new("Undo"))
                        .clicked()
                    {
                        self.apply_undo_active();
                        ui.close();
                    }
                    if ui.button("Puzzle Info…").clicked() {
                        self.info_draft = self.puzzle.info.join("\n");
                        self.show_info_window = true;
                        ui.close();
                    }
                });

                ui.menu_button("View", |ui| {
                    ui.selectable_value(&mut self.mode, AppMode::Pieces, "Pieces");
                    ui.selectable_value(&mut self.mode, AppMode::Result, "Result");
                    ui.selectable_value(&mut self.mode, AppMode::Solve, "Solve");
                    ui.selectable_value(&mut self.mode, AppMode::Play, "Play");
                    ui.separator();
                    if ui.button("Reset Camera").clicked() {
                        let scene = self.build_scene();
                        self.camera.reset_for_grid(&scene.grid);
                        ui.close();
                    }
                    if ui.button("Solve Engine Log…").clicked() {
                        self.show_log_window = true;
                        ui.close();
                    }
                });

                ui.menu_button("Help", |ui| {
                    if ui.button("About PuzzleSolver 3D…").clicked() {
                        self.show_about_window = true;
                        ui.close();
                    }
                });
            });
        });

        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if toolbar_button(ui, self.icons.tb_open.as_ref(), "Open", false, true).clicked() {
                    self.files.open_puz(&ctx);
                }
                if toolbar_button(ui, self.icons.tb_save.as_ref(), "Save", false, true).clicked() {
                    let bytes = serialize_puz_bytes(&self.puzzle);
                    self.files
                        .save_puz(&ctx, self.puzzle_name.clone(), bytes);
                }

                let samples_resp = toolbar_dropdown_button(ui, "Samples");
                egui::Popup::menu(&samples_resp).show(|ui| {
                    for sample in SAMPLE_PUZZLES {
                        if ui.button(sample.name).clicked() {
                            self.load_puz_bytes(sample.filename.to_string(), sample.bytes);
                            ui.close();
                        }
                    }
                });

                ui.separator();

                if toolbar_button(
                    ui,
                    self.icons.tb_pieces.as_ref(),
                    "Pieces",
                    self.mode == AppMode::Pieces,
                    true,
                )
                .clicked()
                {
                    self.mode = AppMode::Pieces;
                }
                if toolbar_button(
                    ui,
                    self.icons.tb_result.as_ref(),
                    "Result",
                    self.mode == AppMode::Result,
                    true,
                )
                .clicked()
                {
                    self.mode = AppMode::Result;
                }
                if toolbar_button(
                    ui,
                    self.icons.tb_solve.as_ref(),
                    "Solve",
                    self.mode == AppMode::Solve,
                    true,
                )
                .clicked()
                {
                    self.mode = AppMode::Solve;
                }
                if toolbar_button(
                    ui,
                    self.icons.tb_play.as_ref(),
                    "Play",
                    self.mode == AppMode::Play,
                    true,
                )
                .clicked()
                {
                    self.mode = AppMode::Play;
                }

                ui.separator();

                let can_undo = self.can_undo_active();
                if toolbar_button(ui, self.icons.tb_undo.as_ref(), "Undo", false, can_undo)
                    .clicked()
                {
                    self.apply_undo_active();
                }
                if toolbar_button(ui, self.icons.tb_info.as_ref(), "Info", false, true).clicked() {
                    self.info_draft = self.puzzle.info.join("\n");
                    self.show_info_window = true;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak(&self.puzzle_name);
                });
            });
        });

        egui::Panel::bottom("status_bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(&self.status_message);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak("Drag .puz file to open  •  LMB: orbit  RMB/Shift: pan  Wheel: zoom  Dbl-click: reset");
                });
            });
        });
    }

    fn show_pieces_panel(&mut self, ui: &mut egui::Ui) {
        let is_mobile = ui.ctx().content_rect().width() < MOBILE_BREAKPOINT;
        let editable = !self.puzzle.solve_analyzed;
        let gap = if is_mobile { 6.0 } else { 5.0 };
        let avail_w = ui.available_width().max(180.0);
        let action_w = ((avail_w - gap * 2.0) / 3.0).floor().max(56.0);
        let action_sz = Vec2::new(action_w, if is_mobile { 38.0 } else { 26.0 });

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if icon_label_button(
                ui,
                self.icons.piece_new.as_ref(),
                "New",
                action_sz,
                editable && self.puzzle.pieces.len() < MAX_PIECES,
            )
            .on_hover_text("Create a new piece")
            .clicked()
            {
                let color = (self.puzzle.pieces.len() + 1) as u8;
                let mut g = VoxelGrid::new(Int3D::new(6, 6, 6));
                g.set(0, 0, 0, color);
                self.puzzle.pieces.push(g);
                self.selected_piece = self.puzzle.pieces.len() - 1;
            }
            if icon_label_button(
                ui,
                self.icons.piece_copy.as_ref(),
                "Copy",
                action_sz,
                editable
                    && !self.puzzle.pieces.is_empty()
                    && self.puzzle.pieces.len() < MAX_PIECES,
            )
            .on_hover_text("Duplicate selected piece")
            .clicked()
            {
                let mut clone = self.puzzle.pieces[self.selected_piece].clone();
                let new_color = (self.puzzle.pieces.len() + 1) as u8;
                clone.force_color(new_color);
                self.puzzle.pieces.push(clone);
                self.selected_piece = self.puzzle.pieces.len() - 1;
            }
            if icon_label_button(
                ui,
                self.icons.piece_delete.as_ref(),
                "Delete",
                action_sz,
                editable && !self.puzzle.pieces.is_empty(),
            )
            .on_hover_text("Delete selected piece")
            .clicked()
            {
                self.puzzle.pieces.remove(self.selected_piece);
                for (i, p) in self.puzzle.pieces.iter_mut().enumerate() {
                    p.force_color((i + 1) as u8);
                }
                if self.selected_piece >= self.puzzle.pieces.len() && self.selected_piece > 0 {
                    self.selected_piece -= 1;
                }
            }
        });

        ui.add_space(4.0);

        // Fixed-size, aligned piece selector grid (never shifts or resizes on hover).
        let cols = 3usize;
        let cell_h = if is_mobile { 36.0 } else { 26.0 };
        let piece_count = self.puzzle.pieces.len();
        egui::ScrollArea::vertical()
            .id_salt("piece_list")
            .max_height(148.0)
            .show(ui, |ui| {
                let grid_w = ui.available_width().max(180.0);
                let cell_w = ((grid_w - gap * (cols - 1) as f32) / cols as f32)
                    .floor()
                    .max(52.0);
                let mut clicked_piece = None;

                for row_start in (0..piece_count).step_by(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        let row_end = (row_start + cols).min(piece_count);
                        for i in row_start..row_end {
                            let piece = &self.puzzle.pieces[i];
                            let color = piece_color((i + 1) as u8);
                            let selected = i == self.selected_piece;
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(cell_w, cell_h), Sense::click());

                            let p = ui.painter();
                            p.rect_filled(rect, 3.0, color);
                            if resp.hovered() && !selected {
                                p.rect_filled(
                                    rect,
                                    3.0,
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                                );
                            }
                            let stroke = if selected {
                                Stroke::new(2.0, Color32::YELLOW)
                            } else if resp.hovered() {
                                Stroke::new(1.5, Color32::from_rgb(225, 230, 240))
                            } else {
                                Stroke::new(1.0, Color32::from_rgba_unmultiplied(0, 0, 0, 140))
                            };
                            p.rect_stroke(rect, 3.0, stroke, StrokeKind::Inside);

                            let fg = contrast_text(color);
                            let font = egui::TextStyle::Button.resolve(ui.style());
                            p.text(
                                egui::Pos2::new(rect.left() + 7.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                format!("#{}", i + 1),
                                font.clone(),
                                fg,
                            );
                            let count_font = egui::FontId::proportional((font.size - 1.5).max(10.0));
                            p.text(
                                egui::Pos2::new(rect.right() - 6.0, rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                format!("({})", piece.count_nonzero()),
                                count_font,
                                fg.linear_multiply(0.88),
                            );

                            if resp.clicked() {
                                clicked_piece = Some(i);
                            }
                        }
                    });
                    ui.add_space(4.0);
                }

                if let Some(idx) = clicked_piece {
                    self.selected_piece = idx;
                }
            });

        ui.separator();

        if let Some(piece) = self.puzzle.pieces.get_mut(self.selected_piece) {
            let color = (self.selected_piece + 1) as u8;
            let key = format!("piece:{}", self.selected_piece);
            self.editor
                .show(ui, &self.icons, piece, color, &key, editable, true);
        } else {
            ui.weak("Click 'New' to add a piece.");
        }
    }

    fn show_result_panel(&mut self, ui: &mut egui::Ui) {
        let is_mobile = ui.ctx().content_rect().width() < MOBILE_BREAKPOINT;
        let editable = !self.puzzle.solve_analyzed;

        if is_mobile {
            let gap = 6.0;
            let bw = ((ui.available_width() - gap) / 2.0).floor().max(80.0);
            let sz = Vec2::new(bw, 38.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                if mobile_toggle_button(
                    ui,
                    "What may be filled",
                    sz,
                    self.result_target == ResultEditTarget::Result,
                    true,
                )
                .clicked()
                {
                    self.result_target = ResultEditTarget::Result;
                }
                if mobile_toggle_button(
                    ui,
                    "What must be filled",
                    sz,
                    self.result_target == ResultEditTarget::Edge,
                    true,
                )
                .clicked()
                {
                    self.result_target = ResultEditTarget::Edge;
                    if !self.puzzle.edge_edited {
                        self.puzzle.edge = self.puzzle.result.default_edge_grid(false);
                    }
                }
            });
        } else {
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut self.result_target,
                    ResultEditTarget::Result,
                    "What may be filled",
                );
                if ui
                    .selectable_value(
                        &mut self.result_target,
                        ResultEditTarget::Edge,
                        "What must be filled",
                    )
                    .clicked()
                    && !self.puzzle.edge_edited
                {
                    self.puzzle.edge = self.puzzle.result.default_edge_grid(false);
                }
            });
        }

        ui.separator();

        match self.result_target {
            ResultEditTarget::Result => {
                self.editor.show(
                    ui,
                    &self.icons,
                    &mut self.puzzle.result,
                    1,
                    "result",
                    editable,
                    true,
                );
            }
            ResultEditTarget::Edge => {
                if self.editor.show(
                    ui,
                    &self.icons,
                    &mut self.puzzle.edge,
                    2,
                    "edge",
                    editable,
                    false,
                ) {
                    self.puzzle.edge_edited = true;
                }
            }
        }
    }

    fn show_solve_panel(&mut self, ui: &mut egui::Ui) {
        let is_mobile = ui.ctx().content_rect().width() < MOBILE_BREAKPOINT;
        if is_mobile {
            let gap = 6.0;
            let bw = ((ui.available_width() - gap) / 2.0).floor().max(80.0);
            let sz = Vec2::new(bw, 38.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                if mobile_toggle_button(
                    ui,
                    "Analyze",
                    sz,
                    self.solve_tab == SolveSubTab::Analyze,
                    true,
                )
                .clicked()
                {
                    self.solve_tab = SolveSubTab::Analyze;
                }
                if mobile_toggle_button(
                    ui,
                    "Solving",
                    sz,
                    self.solve_tab == SolveSubTab::Solving,
                    true,
                )
                .clicked()
                {
                    self.solve_tab = SolveSubTab::Solving;
                }
            });
        } else {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.solve_tab, SolveSubTab::Analyze, "Analyze");
                ui.selectable_value(&mut self.solve_tab, SolveSubTab::Solving, "Solving");
            });
        }
        ui.separator();

        match self.solve_tab {
            SolveSubTab::Analyze => {
                let running = self.solver_runner.as_ref().is_some_and(|r| r.is_running());
                let analyze_clicked = if is_mobile {
                    ui.add_enabled(
                        !running,
                        egui::Button::new("Analyze pieces")
                            .min_size(Vec2::new(ui.available_width(), 40.0)),
                    )
                    .clicked()
                } else {
                    ui.add_enabled(!running, egui::Button::new("Analyze pieces"))
                        .clicked()
                };
                if analyze_clicked {
                    match analyze_puzzle(&self.puzzle) {
                        Ok(res) => {
                            self.puzzle.solve_analyzed = true;
                            self.status_message = format!(
                                "Analysis complete ({} empty room voxels)",
                                res.empty_room
                            );
                            self.analysis = Some(res);
                        }
                        Err(e) => {
                            self.status_message = format!("Analysis error: {e}");
                        }
                    }
                }
                ui.separator();
                if let Some(ref res) = self.analysis {
                    ui.label(format!(
                        "Result voxels: {}  |  Empty room: {}",
                        res.result_offsets.len(),
                        res.empty_room
                    ));
                    egui::Grid::new("analyze_grid")
                        .striped(true)
                        .show(ui, |ui| {
                            ui.strong("Piece");
                            ui.strong("Blocks");
                            ui.strong("Positions");
                            ui.strong("Group");
                            ui.end_row();
                            for p in &res.pieces {
                                let c = piece_color(p.color);
                                ui.colored_label(c, format!("#{}", p.color));
                                ui.label(p.block_count.to_string());
                                ui.label(p.placements.len().to_string());
                                ui.label(format!(
                                    "G{} (×{})",
                                    p.canonical_index, p.group_count
                                ));
                                ui.end_row();
                            }
                        });
                } else {
                    ui.weak("Run Analyze or Start solving to inspect piece placements.");
                }
            }
            SolveSubTab::Solving => {
                let running = self.solver_runner.as_ref().is_some_and(|r| r.is_running());
                if is_mobile {
                    let gap = 6.0;
                    let bw = ((ui.available_width() - gap) / 2.0).floor().max(100.0);
                    let bh = 40.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        if running {
                            if media_button(ui, MediaIcon::Stop, Some("Stop solving"), bw, bh, true)
                                .clicked()
                            {
                                if let Some(ref mut r) = self.solver_runner {
                                    r.stop();
                                }
                            }
                        } else if media_button(
                            ui,
                            MediaIcon::Play,
                            Some("Start solving"),
                            bw,
                            bh,
                            true,
                        )
                        .clicked()
                        {
                            self.start_solver();
                        }

                        if ui
                            .add_enabled(
                                !running
                                    && (self.puzzle.solve_analyzed
                                        || !self.puzzle.solutions.is_empty()),
                                egui::Button::new("Clear solutions").min_size(Vec2::new(bw, bh)),
                            )
                            .clicked()
                        {
                            self.clear_solutions();
                        }
                    });
                } else {
                    ui.horizontal(|ui| {
                        if running {
                            if media_button(ui, MediaIcon::Stop, Some("Stop solving"), 118.0, 26.0, true)
                                .clicked()
                            {
                                if let Some(ref mut r) = self.solver_runner {
                                    r.stop();
                                }
                            }
                        } else if media_button(
                            ui,
                            MediaIcon::Play,
                            Some("Start solving"),
                            118.0,
                            26.0,
                            true,
                        )
                        .clicked()
                        {
                            self.start_solver();
                        }

                        if ui
                            .add_enabled(
                                !running && (self.puzzle.solve_analyzed || !self.puzzle.solutions.is_empty()),
                                egui::Button::new("Clear solutions"),
                            )
                            .clicked()
                        {
                            self.clear_solutions();
                        }
                    });
                }

                ui.separator();
                ui.label(RichText::new("Solve options").strong());
                ui.add_enabled_ui(!running && !self.puzzle.solve_started, |ui| {
                    if is_mobile {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        mobile_checkbox_row(
                            ui,
                            &mut self.puzzle.options.save_solutions,
                            "Save solutions",
                        );
                        mobile_checkbox_row(
                            ui,
                            &mut self.puzzle.options.disassemble,
                            "Solve disassembly",
                        );
                        mobile_checkbox_row(
                            ui,
                            &mut self.puzzle.options.outer_limits,
                            "Outer limits of result must be filled",
                        );
                        mobile_checkbox_row(
                            ui,
                            &mut self.puzzle.options.allow_doubles,
                            "Allow symmetric / mirrored solutions",
                        );
                    } else {
                        ui.checkbox(&mut self.puzzle.options.save_solutions, "Save solutions");
                        ui.checkbox(&mut self.puzzle.options.disassemble, "Solve disassembly");
                        ui.checkbox(
                            &mut self.puzzle.options.outer_limits,
                            "Outer limits of result must be filled",
                        );
                        ui.checkbox(
                            &mut self.puzzle.options.allow_doubles,
                            "Allow symmetric / mirrored solutions",
                        );
                    }
                });

                ui.separator();
                ui.label(RichText::new("Progress & Statistics").strong());
                let prog = (self.puzzle.stats.progress as f32 / 100_000.0).clamp(0.0, 1.0);
                let mut bar = egui::ProgressBar::new(prog)
                    .show_percentage()
                    .animate(running);
                if is_mobile {
                    bar = bar.desired_height(24.0);
                }
                ui.add(bar);
                egui::Grid::new("stats_grid").striped(true).show(ui, |ui| {
                    ui.label("Assemblies (Fitting):");
                    ui.strong(self.puzzle.stats.solutions_assembled.to_string());
                    ui.end_row();
                    ui.label("Solutions (Not locked):");
                    ui.strong(self.puzzle.stats.solutions_disassembled.to_string());
                    ui.end_row();
                    ui.label("Saved solutions:");
                    ui.label(format!(
                        "{} / {} max (fewest moves)",
                        self.puzzle.solutions.len(),
                        puzzlesolver_core::DEFAULT_MAX_SAVED_SOLUTIONS
                    ));
                    ui.end_row();
                    ui.label("Pieces checked:");
                    ui.label(self.puzzle.stats.total_piece_checked.to_string());
                    ui.end_row();
                    ui.label("Pieces placed:");
                    ui.label(self.puzzle.stats.total_piece_fit.to_string());
                    ui.end_row();
                    ui.label("Backtracks:");
                    ui.label(self.puzzle.stats.total_piece_backtrack.to_string());
                    ui.end_row();
                    ui.label("Elapsed:");
                    ui.label(format!("{} ms", self.puzzle.stats.msecs_elapsed));
                    ui.end_row();
                });
            }
        }
    }

    fn show_play_panel(&mut self, ui: &mut egui::Ui) {
        let is_mobile = ui.ctx().content_rect().width() < MOBILE_BREAKPOINT;
        if self.puzzle.solutions.is_empty() {
            ui.weak("No solutions available yet. Switch to Solve → Start solving or open a solved .puz file.");
            return;
        }

        let sol_count = self.puzzle.solutions.len();
        if self.selected_solution >= sol_count {
            self.selected_solution = sol_count - 1;
        }

        if is_mobile {
            if sol_count > 1 {
                let mut idx_1based = self.selected_solution + 1;
                let txt = format!("{idx_1based} / {sol_count}");
                if mobile_full_slider(ui, "Solution", Some(&txt), &mut idx_1based, 1..=sol_count)
                    .changed()
                {
                    self.selected_solution = idx_1based - 1;
                    self.play_progress = 0.0;
                    self.is_playing = false;
                }
            } else {
                ui.label(format!("Solution 1 / {sol_count}"));
            }
        } else {
            ui.horizontal(|ui| {
                ui.label(format!("Solution {} / {}", self.selected_solution + 1, sol_count));
                if sol_count > 1 {
                    let mut idx_1based = self.selected_solution + 1;
                    if ui
                        .add(egui::Slider::new(&mut idx_1based, 1..=sol_count).show_value(false))
                        .changed()
                    {
                        self.selected_solution = idx_1based - 1;
                        self.play_progress = 0.0;
                        self.is_playing = false;
                    }
                }
            });
        }

        let (num_steps, level_str) = {
            let sol = &self.puzzle.solutions[self.selected_solution];
            (sol.positions.len(), sol.shift_level_string())
        };
        if !level_str.is_empty() {
            ui.weak(format!("Shift levels: {level_str}"));
        }

        ui.separator();

        // Step scrubber & playback buttons
        let max_step = num_steps.saturating_sub(1);
        if is_mobile {
            let txt = format!("{:.1} / {}", self.play_progress, max_step);
            if max_step > 0 {
                if mobile_full_slider(
                    ui,
                    "Disassembly step",
                    Some(&txt),
                    &mut self.play_progress,
                    0.0..=(max_step as f32),
                )
                .changed()
                {
                    self.is_playing = false;
                }
            } else {
                ui.label(format!("Disassembly step: {txt}"));
            }
            ui.add_space(4.0);
        } else {
            ui.label(format!(
                "Disassembly step: {:.1} / {}",
                self.play_progress, max_step
            ));
            if max_step > 0 {
                if ui
                    .add(
                        egui::Slider::new(&mut self.play_progress, 0.0..=(max_step as f32))
                            .show_value(false),
                    )
                    .changed()
                {
                    self.is_playing = false;
                }
            }
        }

        // Exactly 5 playback controls in a single row.
        let (gap, small_w, play_w, btn_h) = if is_mobile {
            let g = 6.0;
            let avail = ui.available_width().max(220.0);
            let pw = ((avail - g * 4.0) * 0.30).floor().max(76.0);
            let sw = ((avail - g * 4.0 - pw) / 4.0).floor().max(38.0);
            (g, sw, pw, 42.0)
        } else {
            (4.0, 28.0, 72.0, 24.0)
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if media_button(ui, MediaIcon::First, None, small_w, btn_h, max_step > 0)
                .on_hover_text("Reset to assembled")
                .clicked()
            {
                self.play_progress = 0.0;
                self.is_playing = false;
            }
            if media_button(ui, MediaIcon::Prev, None, small_w, btn_h, max_step > 0)
                .on_hover_text("Previous step")
                .clicked()
            {
                self.play_progress = (self.play_progress.floor() - 1.0).max(0.0);
                self.is_playing = false;
            }
            let (play_icon, play_label) = if self.is_playing {
                (MediaIcon::Pause, "Pause")
            } else {
                (MediaIcon::Play, "Play")
            };
            if media_button(ui, play_icon, Some(play_label), play_w, btn_h, max_step > 0).clicked() {
                self.is_playing = !self.is_playing;
                if self.is_playing && self.play_progress >= max_step as f32 {
                    self.play_progress = 0.0;
                    self.play_dir = 1.0;
                }
            }
            if media_button(ui, MediaIcon::Next, None, small_w, btn_h, max_step > 0)
                .on_hover_text("Next step")
                .clicked()
            {
                self.play_progress = (self.play_progress.floor() + 1.0).min(max_step as f32);
                self.is_playing = false;
            }
            if media_button(ui, MediaIcon::Last, None, small_w, btn_h, max_step > 0)
                .on_hover_text("Jump to end")
                .clicked()
            {
                self.play_progress = max_step as f32;
                self.is_playing = false;
            }
        });

        if is_mobile {
            ui.add_space(6.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            mobile_checkbox_row(ui, &mut self.play_ping_pong, "Loop");
            mobile_checkbox_row(ui, &mut self.auto_camera, "Auto Cam");
            ui.add_space(4.0);
            let spd_txt = format!("{:.1}×", self.play_speed);
            mobile_full_slider(
                ui,
                "Playback speed",
                Some(&spd_txt),
                &mut self.play_speed,
                0.3..=6.0,
            );
        } else {
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.play_ping_pong, "Loop");
                ui.checkbox(&mut self.auto_camera, "Auto Cam")
                    .on_hover_text("Smoothly rotate camera to the best angle for each moving piece");
                ui.label("Speed");
                ui.add(egui::Slider::new(&mut self.play_speed, 0.3..=6.0).show_value(false));
            });
        }

        ui.separator();

        // Piece visibility checkboxes
        ui.horizontal(|ui| {
            ui.label(RichText::new("Pieces").strong());
            if is_mobile {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ui
                        .add_sized([60.0, 34.0], egui::Button::new("None"))
                        .clicked()
                    {
                        self.render_options.piece_visible = [false; MAX_PIECES];
                    }
                    if ui
                        .add_sized([60.0, 34.0], egui::Button::new("All"))
                        .clicked()
                    {
                        self.render_options.piece_visible = [true; MAX_PIECES];
                    }
                });
            } else {
                if ui.small_button("All").clicked() {
                    self.render_options.piece_visible = [true; MAX_PIECES];
                }
                if ui.small_button("None").clicked() {
                    self.render_options.piece_visible = [false; MAX_PIECES];
                }
            }
        });
        if is_mobile {
            let cols = 3usize;
            let gap = 6.0;
            let piece_count = self.puzzle.pieces.len();
            let tile_w = ((ui.available_width() - gap * (cols - 1) as f32) / cols as f32)
                .floor()
                .max(64.0);
            let tile_sz = Vec2::new(tile_w, 36.0);
            ui.add_space(2.0);
            for row_start in (0..piece_count).step_by(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    let row_end = (row_start + cols).min(piece_count);
                    for p in row_start..row_end {
                        let c = piece_color((p + 1) as u8);
                        let label = RichText::new(format!("#{}", p + 1)).color(c).strong();
                        mobile_checkbox_tile(
                            ui,
                            &mut self.render_options.piece_visible[p],
                            label,
                            tile_sz,
                        );
                    }
                });
            }
        } else {
            ui.horizontal_wrapped(|ui| {
                for p in 0..self.puzzle.pieces.len() {
                    let c = piece_color((p + 1) as u8);
                    let label = RichText::new(format!("#{}", p + 1)).color(c).strong();
                    ui.checkbox(&mut self.render_options.piece_visible[p], label);
                }
            });
        }

        // Move sequence list
        ui.separator();
        ui.label(RichText::new("Move sequence").strong());
        let current_step = self.play_progress.round() as usize;
        let mut jump_to = None;
        let mut save_cam_step = None;
        let mut reset_cam_step = None;
        let sol_idx = self.selected_solution;
        let default_dist = {
            let g = &self.puzzle.solutions[sol_idx].grid;
            let m = g.max.x.max(g.max.y).max(g.max.z).max(2) as f32;
            m * 2.3 + 2.0
        };

        let cam_btn_sz = if is_mobile {
            Vec2::new(40.0, 34.0)
        } else {
            Vec2::new(24.0, 20.0)
        };
        let row_min_h = if is_mobile { 38.0 } else { 22.0 };

        let sol = &self.puzzle.solutions[sol_idx];
        for (i, sh) in sol.shifts.iter().enumerate() {
            let text = if i == 0 {
                "0: Assembled".to_string()
            } else {
                let pcs = sh
                    .pieces
                    .iter()
                    .map(|p| format!("#{p}"))
                    .collect::<Vec<_>>()
                    .join(",");
                format!(
                    "{i}: [{pcs}] Δ({},{},{})",
                    sh.delta.x, sh.delta.y, sh.delta.z
                )
            };
            let auto_pose = compute_auto_camera_pose(sol, i, default_dist);
            let is_custom = sh.camera.is_some_and(|c| c != auto_pose);

            ui.horizontal(|ui| {
                ui.set_min_height(row_min_h);
                let gap = 6.0;
                ui.spacing_mut().item_spacing.x = gap;
                let label_w = (ui.available_width() - cam_btn_sz.x - gap).max(60.0);
                let (row_rect, row_resp) =
                    ui.allocate_exact_size(Vec2::new(label_w, row_min_h), Sense::click());
                let selected = i == current_step;
                let p = ui.painter();
                if selected {
                    p.rect_filled(row_rect, 4.0, Color32::from_rgb(24, 108, 152));
                } else if row_resp.hovered() {
                    p.rect_filled(row_rect, 4.0, Color32::from_rgb(44, 49, 59));
                }
                let text_fg = if selected {
                    Color32::WHITE
                } else {
                    Color32::from_rgb(220, 224, 232)
                };
                p.text(
                    egui::Pos2::new(row_rect.left() + 8.0, row_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    text,
                    egui::TextStyle::Button.resolve(ui.style()),
                    text_fg,
                );
                if row_resp.clicked() {
                    jump_to = Some(i as f32);
                }

                let tip = if is_custom {
                    "Custom camera saved — click to overwrite, right-click to reset to default"
                } else {
                    "Save current camera position for this move"
                };
                let cam_resp = camera_icon_button(ui, cam_btn_sz, is_custom).on_hover_text(tip);
                if cam_resp.clicked() {
                    save_cam_step = Some(i);
                } else if cam_resp.secondary_clicked() {
                    reset_cam_step = Some(i);
                }
            });
        }
        if let Some(target) = jump_to {
            self.play_progress = target;
            self.is_playing = false;
            self.auto_cam_settled_step = None;
        }
        if let Some(step) = save_cam_step {
            let pose = SavedCameraPose::from_f32(
                self.camera.yaw,
                self.camera.pitch,
                self.camera.distance,
                [
                    self.camera.target.x,
                    self.camera.target.y,
                    self.camera.target.z,
                ],
            );
            if let Some(sh) = self.puzzle.solutions[sol_idx].shifts.get_mut(step) {
                sh.camera = Some(pose);
                self.auto_cam_settled_step = Some(step);
                self.status_message = format!("Saved camera position for move {step}");
            }
        }
        if let Some(step) = reset_cam_step {
            let pose = compute_auto_camera_pose(
                &self.puzzle.solutions[sol_idx],
                step,
                default_dist,
            );
            if let Some(sh) = self.puzzle.solutions[sol_idx].shifts.get_mut(step) {
                sh.camera = Some(pose);
                self.auto_cam_settled_step = None;
                self.status_message = format!("Reset camera position for move {step} to default");
            }
        }
    }

    fn show_viewport_controls(&mut self, ui: &mut egui::Ui, grid: &VoxelGrid) {
        ui.horizontal_wrapped(|ui| {
            let current_tex_name = match self.render_options.material {
                MaterialMode::SolidColors => "Solid Colors",
                MaterialMode::WoodPerPiece => "Mixed Woods",
                MaterialMode::Wood(i) => WOOD_TEXTURES.get(i).map_or("Solid Colors", |t| t.name),
            };

            egui::ComboBox::from_id_salt("wood_tex_combo")
                .selected_text(format!("Material: {current_tex_name}"))
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut self.render_options.material,
                        MaterialMode::SolidColors,
                        "Solid Colors",
                    );
                    ui.selectable_value(
                        &mut self.render_options.material,
                        MaterialMode::WoodPerPiece,
                        "Mixed Woods (per piece)",
                    );
                    ui.separator();
                    for (i, tex) in WOOD_TEXTURES.iter().enumerate() {
                        ui.selectable_value(
                            &mut self.render_options.material,
                            MaterialMode::Wood(i),
                            tex.name,
                        );
                    }
                });

            if !matches!(self.render_options.material, MaterialMode::SolidColors) {
                ui.label("Tint:");
                ui.add_sized(
                    [68.0, 20.0],
                    egui::Slider::new(&mut self.render_options.wood_tint_amount, 0.0..=1.0)
                        .show_value(false),
                )
                .on_hover_text(format!(
                    "Wood tint: {}%",
                    (self.render_options.wood_tint_amount * 100.0).round() as i32
                ));
            }

            ui.checkbox(&mut self.render_options.show_edges, "Edges");
            ui.checkbox(&mut self.render_options.solid_pieces, "Solid Pieces")
                .on_hover_text(
                    "Merge adjacent blocks of each piece with chamfers and edges only on outer boundaries",
                );
            ui.label("Open:");
            ui.add_sized(
                [64.0, 20.0],
                egui::Slider::new(&mut self.render_options.open_amount, 0.0..=1.0)
                    .show_value(false),
            )
            .on_hover_text(format!(
                "Open / gap: {}%",
                (self.render_options.open_amount * 100.0).round() as i32
            ));
            ui.label("Chamfer:");
            ui.add_sized(
                [64.0, 20.0],
                egui::Slider::new(&mut self.render_options.chamfer_amount, 0.0..=0.16)
                    .show_value(false),
            )
            .on_hover_text(format!(
                "Edge chamfer: {:.3}",
                self.render_options.chamfer_amount
            ));
            ui.checkbox(&mut self.render_options.checkered, "Checkered");
            ui.checkbox(&mut self.render_options.shadows, "Shadows");
            if matches!(self.mode, AppMode::Solve | AppMode::Play)
                && !self.puzzle.solutions.is_empty()
            {
                ui.checkbox(&mut self.render_options.show_result_overlay, "Show Target")
                    .on_hover_text("Show outside raster of the target volume");
            }

            ui.separator();
            ui.label("Explode:");
            ui.add(egui::Slider::new(&mut self.render_options.exploded, 0.0..=3.0).show_value(true));

            if ui.button("Reset View").clicked() {
                self.camera.reset_for_grid(grid);
            }
        });
    }

    fn show_mobile_view_panel(&mut self, ui: &mut egui::Ui, grid: &VoxelGrid) {
        let has_solutions = !self.puzzle.solutions.is_empty();
        let is_solution_mode = matches!(self.mode, AppMode::Solve | AppMode::Play);

        ui.horizontal(|ui| {
            ui.label(RichText::new("View settings").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_sized([104.0, 34.0], egui::Button::new("Reset View"))
                    .clicked()
                {
                    self.camera.reset_for_grid(grid);
                }
            });
        });
        ui.separator();

        // Material dropdown (label on top, full-width selector)
        let current_tex_name = match self.render_options.material {
            MaterialMode::SolidColors => "Solid Colors",
            MaterialMode::WoodPerPiece => "Mixed Woods (per piece)",
            MaterialMode::Wood(i) => WOOD_TEXTURES.get(i).map_or("Solid Colors", |t| t.name),
        };
        ui.label("Material");
        ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = 38.0;
            ui.spacing_mut().button_padding = Vec2::new(12.0, 8.0);
            egui::ComboBox::from_id_salt("mobile_wood_tex_combo")
                .width(ui.available_width())
                .selected_text(current_tex_name)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut self.render_options.material,
                        MaterialMode::SolidColors,
                        "Solid Colors",
                    );
                    ui.selectable_value(
                        &mut self.render_options.material,
                        MaterialMode::WoodPerPiece,
                        "Mixed Woods (per piece)",
                    );
                    ui.separator();
                    for (i, tex) in WOOD_TEXTURES.iter().enumerate() {
                        ui.selectable_value(
                            &mut self.render_options.material,
                            MaterialMode::Wood(i),
                            tex.name,
                        );
                    }
                });
        });

        ui.add_space(6.0);
        if !matches!(self.render_options.material, MaterialMode::SolidColors) {
            let tint_txt = format!(
                "{}%",
                (self.render_options.wood_tint_amount * 100.0).round() as i32
            );
            mobile_full_slider(
                ui,
                "Wood tint",
                Some(&tint_txt),
                &mut self.render_options.wood_tint_amount,
                0.0..=1.0,
            );
        }
        let exp_txt = format!("{:.2}", self.render_options.exploded);
        mobile_full_slider(
            ui,
            "Explode view",
            Some(&exp_txt),
            &mut self.render_options.exploded,
            0.0..=3.0,
        );
        let open_txt = format!(
            "{}%",
            (self.render_options.open_amount * 100.0).round() as i32
        );
        mobile_full_slider(
            ui,
            "Open / gap",
            Some(&open_txt),
            &mut self.render_options.open_amount,
            0.0..=1.0,
        );
        let chamf_txt = format!("{:.3}", self.render_options.chamfer_amount);
        mobile_full_slider(
            ui,
            "Edge chamfer",
            Some(&chamf_txt),
            &mut self.render_options.chamfer_amount,
            0.0..=0.16,
        );

        ui.add_space(6.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        mobile_checkbox_row(ui, &mut self.render_options.show_edges, "Edges");
        mobile_checkbox_row(ui, &mut self.render_options.solid_pieces, "Solid Pieces");
        mobile_checkbox_row(ui, &mut self.render_options.checkered, "Checkered");
        mobile_checkbox_row(ui, &mut self.render_options.shadows, "Shadows");
        if is_solution_mode && has_solutions {
            mobile_checkbox_row(
                ui,
                &mut self.render_options.show_result_overlay,
                "Show Target",
            );
        }
    }

    fn show_mobile_bottom_nav(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::Panel::bottom("mobile_nav")
            .exact_size(54.0)
            .frame(
                egui::Frame::NONE
                    .fill(Color32::from_rgb(28, 31, 38))
                    .inner_margin(egui::Margin::symmetric(5, 5))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(52, 56, 66))),
            )
            .show(ui, |ui| {
                let gap = 5.0;
                let btn_h = 44.0;
                let icon_w = 42.0;
                let avail_w = ui.available_width().max(260.0);

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;

                    if !self.mobile_design_submode {
                        let menu_resp = nav_icon_button(ui, NavIcon::Hamburger, Vec2::new(icon_w, btn_h))
                            .on_hover_text("Menu");
                        egui::Popup::menu(&menu_resp)
                            .align(egui::RectAlign::TOP_START)
                            .show(|ui| {
                                ui.set_min_width(210.0);
                                ui.spacing_mut().interact_size.y = 38.0;
                                ui.spacing_mut().button_padding = Vec2::new(12.0, 8.0);
                                if ui.button("Open .puz…").clicked() {
                                    self.files.open_puz(ctx);
                                    ui.close();
                                }
                                if ui.button("Save .puz…").clicked() {
                                    let bytes = serialize_puz_bytes(&self.puzzle);
                                    self.files
                                        .save_puz(ctx, self.puzzle_name.clone(), bytes);
                                    ui.close();
                                }
                                ui.menu_button("Samples", |ui| {
                                    ui.set_min_width(180.0);
                                    ui.spacing_mut().interact_size.y = 38.0;
                                    ui.spacing_mut().button_padding = Vec2::new(12.0, 8.0);
                                    for sample in SAMPLE_PUZZLES {
                                        if ui.button(sample.name).clicked() {
                                            self.load_puz_bytes(
                                                sample.filename.to_string(),
                                                sample.bytes,
                                            );
                                            self.mobile_show_view = false;
                                            ui.close();
                                        }
                                    }
                                });
                                ui.separator();
                                ui.menu_button("Edit", |ui| {
                                    ui.set_min_width(160.0);
                                    ui.spacing_mut().interact_size.y = 38.0;
                                    ui.spacing_mut().button_padding = Vec2::new(12.0, 8.0);
                                    let can_undo = self.can_undo_active();
                                    if ui
                                        .add_enabled(can_undo, egui::Button::new("Undo"))
                                        .clicked()
                                    {
                                        self.apply_undo_active();
                                        ui.close();
                                    }
                                    let can_resize = !self.puzzle.solve_analyzed
                                        && (self.mode != AppMode::Pieces
                                            || self.selected_piece < self.puzzle.pieces.len());
                                    if ui
                                        .add_enabled(can_resize, egui::Button::new("Resize…"))
                                        .clicked()
                                    {
                                        self.open_resize_dialog();
                                        ui.close();
                                    }
                                    let can_clear = self.puzzle.solve_analyzed
                                        || !self.puzzle.solutions.is_empty();
                                    if ui
                                        .add_enabled(can_clear, egui::Button::new("Clear"))
                                        .clicked()
                                    {
                                        self.clear_solutions();
                                        ui.close();
                                    }
                                });
                                ui.separator();
                                if ui.button("Info…").clicked() {
                                    self.info_draft = self.puzzle.info.join("\n");
                                    self.show_info_window = true;
                                    ui.close();
                                }
                                if ui.button("Solve Log…").clicked() {
                                    self.show_log_window = true;
                                    ui.close();
                                }
                                if ui.button("About…").clicked() {
                                    self.show_about_window = true;
                                    ui.close();
                                }
                            });

                        if nav_icon_toggle_button(
                            ui,
                            NavIcon::Eye,
                            Vec2::new(icon_w, btn_h),
                            self.mobile_show_view,
                        )
                        .on_hover_text("View settings")
                        .clicked()
                        {
                            self.mobile_show_view = !self.mobile_show_view;
                        }

                        let tab_w = ((avail_w - icon_w * 2.0 - gap * 4.0) / 3.0)
                            .floor()
                            .max(56.0);
                        let design_selected = !self.mobile_show_view
                            && matches!(self.mode, AppMode::Pieces | AppMode::Result);
                        if nav_tab_button(
                            ui,
                            self.icons.tb_pieces.as_ref(),
                            "Design",
                            Vec2::new(tab_w, btn_h),
                            design_selected,
                            true,
                        )
                        .clicked()
                        {
                            self.mobile_show_view = false;
                            self.mobile_design_submode = true;
                            if !matches!(self.mode, AppMode::Pieces | AppMode::Result) {
                                self.mode = AppMode::Pieces;
                            }
                        }
                        if nav_tab_button(
                            ui,
                            self.icons.tb_solve.as_ref(),
                            "Solve",
                            Vec2::new(tab_w, btn_h),
                            !self.mobile_show_view && self.mode == AppMode::Solve,
                            true,
                        )
                        .clicked()
                        {
                            self.mobile_show_view = false;
                            self.mode = AppMode::Solve;
                        }
                        if nav_tab_button(
                            ui,
                            self.icons.tb_play.as_ref(),
                            "Play",
                            Vec2::new(tab_w, btn_h),
                            !self.mobile_show_view && self.mode == AppMode::Play,
                            true,
                        )
                        .clicked()
                        {
                            self.mobile_show_view = false;
                            self.mode = AppMode::Play;
                        }
                    } else {
                        if nav_icon_button(ui, NavIcon::Back, Vec2::new(icon_w, btn_h))
                            .on_hover_text("Back")
                            .clicked()
                        {
                            self.mobile_design_submode = false;
                            self.mobile_show_view = false;
                        }

                        if nav_icon_toggle_button(
                            ui,
                            NavIcon::Eye,
                            Vec2::new(icon_w, btn_h),
                            self.mobile_show_view,
                        )
                        .on_hover_text("View settings")
                        .clicked()
                        {
                            self.mobile_show_view = !self.mobile_show_view;
                        }

                        let undo_w = 68.0;
                        let tab_w = ((avail_w - icon_w * 2.0 - undo_w - gap * 4.0) / 2.0)
                            .floor()
                            .max(58.0);
                        if nav_tab_button(
                            ui,
                            self.icons.tb_pieces.as_ref(),
                            "Pieces",
                            Vec2::new(tab_w, btn_h),
                            !self.mobile_show_view && self.mode == AppMode::Pieces,
                            true,
                        )
                        .clicked()
                        {
                            self.mobile_show_view = false;
                            self.mode = AppMode::Pieces;
                        }
                        if nav_tab_button(
                            ui,
                            self.icons.tb_result.as_ref(),
                            "Result",
                            Vec2::new(tab_w, btn_h),
                            !self.mobile_show_view && self.mode == AppMode::Result,
                            true,
                        )
                        .clicked()
                        {
                            self.mobile_show_view = false;
                            self.mode = AppMode::Result;
                        }
                        let can_undo = self.can_undo_active();
                        if nav_tab_button(
                            ui,
                            self.icons.tb_undo.as_ref(),
                            "Undo",
                            Vec2::new(undo_w, btn_h),
                            false,
                            can_undo,
                        )
                        .clicked()
                        {
                            self.apply_undo_active();
                        }
                    }
                });
            });
    }

    fn open_resize_dialog(&mut self) {
        let max = match self.mode {
            AppMode::Pieces => self
                .puzzle
                .pieces
                .get(self.selected_piece)
                .map_or(Int3D::new(6, 6, 6), |g| g.max),
            _ => self.puzzle.result.max,
        };
        self.resize_draft = [max.x.max(1), max.y.max(1), max.z.max(1)];
        self.show_resize_window = true;
    }

    fn show_dialogs(&mut self, ctx: &egui::Context) {
        if self.show_info_window {
            let mut open = self.show_info_window;
            egui::Window::new("Puzzle Info")
                .open(&mut open)
                .default_size([380.0, 220.0])
                .show(ctx, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.info_draft)
                            .desired_width(f32::INFINITY)
                            .desired_rows(8),
                    );
                    if ui.button("Store").clicked() {
                        self.puzzle.info = self
                            .info_draft
                            .lines()
                            .map(ToString::to_string)
                            .collect();
                        self.status_message = "Stored puzzle info".to_string();
                    }
                });
            self.show_info_window = open;
        }

        if self.show_log_window {
            let mut open = self.show_log_window;
            egui::Window::new("Solve Engine Log")
                .open(&mut open)
                .default_size([520.0, 320.0])
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for line in &self.puzzle.solve_log {
                            ui.monospace(line);
                        }
                    });
                });
            self.show_log_window = open;
        }

        if self.show_about_window {
            let mut open = self.show_about_window;
            egui::Window::new("About PuzzleSolver 3D")
                .open(&mut open)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.heading("PuzzleSolver 3D (Rust Edition)");
                    ui.label("Cross-platform rewrite of the original Delphi 5 v0.97 solver.");
                    ui.label("Built with eframe/egui, three-d (OpenGL / WebGL2), and rfd.");
                    ui.separator();
                    ui.weak("Original © 2000 KMN software / A. van Kammen");
                });
            self.show_about_window = open;
        }

        if self.show_resize_window {
            let mut open = self.show_resize_window;
            let mut apply = false;
            let max_d = puzzlesolver_core::MAX_DIM as i16;
            let target_label = if self.mode == AppMode::Pieces {
                format!("Piece #{}", self.selected_piece + 1)
            } else {
                "Result volume".to_string()
            };
            egui::Window::new("Resize Grid")
                .open(&mut open)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label(format!("Target: {target_label}"));
                    egui::Grid::new("resize_dialog_grid")
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("X:");
                            ui.add(egui::DragValue::new(&mut self.resize_draft[0]).range(1..=max_d));
                            ui.label("Y:");
                            ui.add(egui::DragValue::new(&mut self.resize_draft[1]).range(1..=max_d));
                            ui.label("Z:");
                            ui.add(egui::DragValue::new(&mut self.resize_draft[2]).range(1..=max_d));
                            ui.end_row();
                        });
                    ui.add_space(6.0);
                    if ui.button("Apply").clicked() {
                        apply = true;
                    }
                });
            if apply {
                let new_max = Int3D::new(
                    self.resize_draft[0].clamp(1, max_d),
                    self.resize_draft[1].clamp(1, max_d),
                    self.resize_draft[2].clamp(1, max_d),
                );
                if self.mode == AppMode::Pieces {
                    let idx = self.selected_piece;
                    if let Some(piece) = self.puzzle.pieces.get_mut(idx) {
                        self.editor.push_undo(&format!("piece:{idx}"), piece);
                        *piece = piece.resized(new_max);
                        self.editor.z_layer = self.editor.z_layer.min(new_max.z - 1);
                    }
                } else {
                    self.editor.push_undo("result", &self.puzzle.result);
                    self.puzzle.result = self.puzzle.result.resized(new_max);
                    self.editor.z_layer = self.editor.z_layer.min(new_max.z - 1);
                }
                open = false;
            }
            self.show_resize_window = open;
        }
    }
}

impl eframe::App for PuzzleSolverApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_background_events(&ctx);
        self.update_auto_camera(&ctx);
        self.update_playback(&ctx);

        let content_rect = ctx.content_rect();
        let is_mobile = content_rect.width() < MOBILE_BREAKPOINT;

        if is_mobile {
            self.show_mobile_bottom_nav(ui, &ctx);

            let scene = self.build_scene();
            if self.mode != self.last_mode_for_cam || scene.grid.max != self.last_cam_grid_max {
                self.camera.reset_for_grid(&scene.grid);
                self.last_mode_for_cam = self.mode;
                self.last_cam_grid_max = scene.grid.max;
            }

            let usable_h = (content_rect.height() - 54.0).max(200.0);
            egui::Panel::bottom("mobile_active_panel")
                .resizable(true)
                .default_size(usable_h * 0.50)
                .size_range((usable_h * 0.25)..=(usable_h * 0.78))
                .frame(
                    egui::Frame::NONE
                        .fill(Color32::from_rgb(24, 26, 32))
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .stroke(Stroke::new(1.0, Color32::from_rgb(48, 52, 62))),
                )
                .show(ui, |ui| {
                    ui.spacing_mut().interact_size.y = 32.0;
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        if self.mobile_show_view {
                            self.show_mobile_view_panel(ui, &scene.grid);
                        } else {
                            match self.mode {
                                AppMode::Pieces => self.show_pieces_panel(ui),
                                AppMode::Result => self.show_result_panel(ui),
                                AppMode::Solve => self.show_solve_panel(ui),
                                AppMode::Play => self.show_play_panel(ui),
                            }
                        }
                        ui.add_space(10.0);
                    });
                });

            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(Color32::from_rgb(20, 22, 28)))
                .show(ui, |ui| {
                    let avail = ui.available_size().max(Vec2::new(64.0, 64.0));
                    if let Some(ref renderer) = self.renderer {
                        if show_3d_viewport(ui, renderer, scene, &mut self.camera, avail) {
                            self.auto_camera = false;
                        }
                    } else {
                        ui.centered_and_justified(|ui| {
                            ui.label("3D OpenGL/WebGL2 context unavailable.");
                        });
                    }
                });
        } else {
            self.show_top_bars(ui);

            egui::Panel::left("left_panel")
                .default_size(320.0)
                .min_size(250.0)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| match self.mode {
                        AppMode::Pieces => self.show_pieces_panel(ui),
                        AppMode::Result => self.show_result_panel(ui),
                        AppMode::Solve => self.show_solve_panel(ui),
                        AppMode::Play => self.show_play_panel(ui),
                    });
                });

            let scene = self.build_scene();
            if self.mode != self.last_mode_for_cam || scene.grid.max != self.last_cam_grid_max {
                self.camera.reset_for_grid(&scene.grid);
                self.last_mode_for_cam = self.mode;
                self.last_cam_grid_max = scene.grid.max;
            }

            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(Color32::from_rgb(20, 22, 28)))
                .show(ui, |ui| {
                    egui::Frame::NONE
                        .fill(Color32::from_rgb(31, 34, 42))
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .stroke(Stroke::new(1.0, Color32::from_rgb(52, 56, 66)))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            self.show_viewport_controls(ui, &scene.grid);
                        });

                    let avail = ui.available_size().max(Vec2::new(64.0, 64.0));
                    if let Some(ref renderer) = self.renderer {
                        if show_3d_viewport(ui, renderer, scene, &mut self.camera, avail) {
                            self.auto_camera = false;
                        }
                    } else {
                        ui.centered_and_justified(|ui| {
                            ui.label("3D OpenGL/WebGL2 context unavailable.");
                        });
                    }
                });
        }

        self.show_dialogs(&ctx);
    }
}

/// Compute the default best viewing camera pose for a given step in a solution.
fn compute_auto_camera_pose(
    sol: &PuzzleSolution,
    move_idx: usize,
    default_distance: f32,
) -> SavedCameraPose {
    let shift = match sol.shifts.get(move_idx) {
        Some(s) => s,
        None => return SavedCameraPose::from_f32(0.65, 0.45, default_distance, [0.0, 0.0, 0.0]),
    };
    if move_idx == 0 || shift.delta == Int3D::ZERO || shift.pieces.is_empty() {
        return SavedCameraPose::from_f32(0.65, 0.45, default_distance, [0.0, 0.0, 0.0]);
    }

    let d = vec3(
        shift.delta.x as f32,
        -shift.delta.y as f32,
        -shift.delta.z as f32,
    )
    .normalize();

    let half_x = (sol.grid.max.x as f32 - 1.0) * 0.5;
    let half_y = (sol.grid.max.y as f32 - 1.0) * 0.5;
    let half_z = (sol.grid.max.z as f32 - 1.0) * 0.5;
    let prev_pos = sol.positions.get(move_idx.saturating_sub(1));
    let mut sum_local = vec3(0.0, 0.0, 0.0);
    let mut sum_world = vec3(0.0, 0.0, 0.0);
    let mut cnt = 0usize;
    for z in 0..sol.grid.max.z {
        for y in 0..sol.grid.max.y {
            for x in 0..sol.grid.max.x {
                let v = sol.grid.get(x, y, z);
                if v > 0 && shift.pieces.contains(&v) {
                    let local = vec3(
                        x as f32 - half_x,
                        -(y as f32 - half_y),
                        -(z as f32 - half_z),
                    );
                    let anim = prev_pos
                        .and_then(|row| row.get((v - 1) as usize))
                        .map_or(vec3(0.0, 0.0, 0.0), |o| vec3(o.x as f32, -o.y as f32, -o.z as f32));
                    sum_local += local;
                    sum_world += local + anim;
                    cnt += 1;
                }
            }
        }
    }
    let (c_local, c_world) = if cnt > 0 {
        (sum_local / cnt as f32, sum_world / cnt as f32)
    } else {
        (vec3(0.0, 0.0, 0.0), vec3(0.0, 0.0, 0.0))
    };
    let c_perp = c_local - d * c_local.dot(d);
    let side = if c_perp.magnitude2() > 0.25 {
        c_perp.normalize()
    } else {
        let s = d.cross(vec3(0.0, 1.0, 0.0));
        if s.magnitude2() > 0.01 {
            s.normalize()
        } else {
            vec3(1.0, 0.0, 0.0)
        }
    };

    let view_dir = (side * 0.68 + d * 0.36 + vec3(0.0, 0.44, 0.0)).normalize();
    let pitch = view_dir.y.clamp(-0.92, 0.92).asin().clamp(-1.05, 1.05);
    let yaw = view_dir.x.atan2(view_dir.z);
    SavedCameraPose::from_f32(
        yaw,
        pitch,
        default_distance,
        [c_world.x, c_world.y, c_world.z],
    )
}

/// Fill any unset shift camera poses with the default automatic camera positions.
fn populate_default_cameras(sol: &mut PuzzleSolution, default_distance: f32) {
    let count = sol.shifts.len();
    for i in 0..count {
        if sol.shifts[i].camera.is_none() {
            let pose = compute_auto_camera_pose(sol, i, default_distance);
            sol.shifts[i].camera = Some(pose);
        }
    }
}
