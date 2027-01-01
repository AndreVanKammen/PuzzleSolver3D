use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Vec2};
use puzzlesolver_core::{
    PuzzleSolution, SavedCameraClip, SavedCameraPose, SavedMovieData, SavedOverlayClip,
    SavedStepClip, SavedViewportKey, SavedVisibilityKey, MAX_PIECES,
};
use three_d::{vec3, InnerSpace, Quat, Vec3};

use crate::icons::{media_button, MediaIcon};
use crate::renderer_3d::{quat_from_yaw_pitch, MaterialMode, OrbitCamera, VoxelRenderOptions};

pub const MIN_CLIP_DUR: f32 = 0.15;
const SNAP_EPS: f32 = 0.08;
const TOUCH_EPS: f32 = 0.005;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EaseType {
    Linear,
    EaseIn,
    EaseOut,
    #[default]
    EaseInOut,
    Step,
}

impl EaseType {
    pub const ALL: [EaseType; 5] = [
        EaseType::Linear,
        EaseType::EaseIn,
        EaseType::EaseOut,
        EaseType::EaseInOut,
        EaseType::Step,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EaseType::Linear => "Linear",
            EaseType::EaseIn => "Ease In",
            EaseType::EaseOut => "Ease Out",
            EaseType::EaseInOut => "Ease In/Out",
            EaseType::Step => "Step (Hold)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            EaseType::Linear => "LIN",
            EaseType::EaseIn => "IN",
            EaseType::EaseOut => "OUT",
            EaseType::EaseInOut => "IO",
            EaseType::Step => "STP",
        }
    }

    pub fn to_u8(self) -> u8 {
        match self {
            EaseType::Linear => 0,
            EaseType::EaseIn => 1,
            EaseType::EaseOut => 2,
            EaseType::EaseInOut => 3,
            EaseType::Step => 4,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => EaseType::Linear,
            1 => EaseType::EaseIn,
            2 => EaseType::EaseOut,
            4 => EaseType::Step,
            _ => EaseType::EaseInOut,
        }
    }

    #[inline]
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            EaseType::Linear => t,
            EaseType::EaseIn => t * t,
            EaseType::EaseOut => 1.0 - (1.0 - t) * (1.0 - t),
            EaseType::EaseInOut => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(2) * 0.5
                }
            }
            EaseType::Step => {
                if t >= 1.0 {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }
}

/// A camera tween segment `[start, end]`. Gaps between clips hold the previous clip's `end_pose`.
#[derive(Debug, Clone, Copy)]
pub struct CameraClip {
    pub start: f32,
    pub end: f32,
    pub start_pose: SavedCameraPose,
    pub end_pose: SavedCameraPose,
    pub ease: EaseType,
}

/// A disassembly move segment `[start, end]`. Gaps between clips hold the previous clip's `to_step`.
#[derive(Debug, Clone, Copy)]
pub struct DisassemblyClip {
    pub start: f32,
    pub end: f32,
    pub from_step: f32,
    pub to_step: f32,
    pub ease: EaseType,
}

/// Animated 3D viewport settings keyframe at `time`. Transitions smoothly from the previous key using `ease`.
#[derive(Debug, Clone, Copy)]
pub struct ViewportKey {
    pub time: f32,
    pub ease: EaseType,
    pub exploded: f32,
    pub opacity: f32,
    pub open_amount: f32,
    pub edges_amount: f32,
    pub wood_tint_amount: f32,
    pub texture_amount: f32,
    pub shadow_amount: f32,
    pub checkered_amount: f32,
    pub chamfer_amount: f32,
    pub show_inside_amount: f32,
    pub solid_pieces: bool,
    pub printed_amount: f32,
    pub material: MaterialMode,
}

impl ViewportKey {
    pub fn from_options(time: f32, opts: &VoxelRenderOptions) -> Self {
        Self {
            time,
            ease: EaseType::EaseInOut,
            exploded: opts.exploded,
            opacity: opts.opacity,
            open_amount: opts.open_amount,
            edges_amount: opts.edges_amount,
            wood_tint_amount: opts.wood_tint_amount,
            texture_amount: opts.texture_amount,
            shadow_amount: opts.shadow_amount,
            checkered_amount: opts.checkered_amount,
            chamfer_amount: opts.chamfer_amount,
            show_inside_amount: opts.show_inside_amount,
            solid_pieces: opts.solid_pieces,
            printed_amount: opts.printed_amount,
            material: opts.material,
        }
    }

    pub fn summary_tag(&self) -> String {
        let mut parts = Vec::new();
        if self.exploded > 0.02 {
            parts.push(format!("Exp {:.0}%", self.exploded * 100.0));
        }
        if self.opacity < 0.98 {
            parts.push(format!("Op {:.0}%", self.opacity * 100.0));
        }
        if self.edges_amount > 0.05 {
            parts.push("Edg".to_string());
        }
        if self.open_amount > 0.15 {
            parts.push("Open".to_string());
        }
        if self.texture_amount < 0.98 {
            parts.push(format!("Tex {:.0}%", self.texture_amount * 100.0));
        }
        if self.show_inside_amount > 0.02 {
            parts.push(format!("In {:.0}%", self.show_inside_amount * 100.0));
        }
        if parts.is_empty() {
            "View".to_string()
        } else {
            parts.join(" ")
        }
    }
}

/// Piece/result/cage visibility & "Show All Pieces" grid keyframe at `time`.
#[derive(Debug, Clone, Copy)]
pub struct VisibilityKey {
    pub time: f32,
    /// Smooth fade duration (seconds) when pieces appear or hide. `0.0` = instant cut.
    pub fade_duration: f32,
    pub piece_visible: [bool; MAX_PIECES],
    pub show_result_overlay: bool,
    pub show_cage: bool,
    /// When `true`, renders all puzzle pieces in a synchronized 3D grid showcase.
    pub show_pieces_grid: bool,
}

impl VisibilityKey {
    pub fn from_options(time: f32, opts: &VoxelRenderOptions, show_pieces_grid: bool) -> Self {
        Self {
            time,
            fade_duration: 0.35,
            piece_visible: opts.piece_visible,
            show_result_overlay: opts.show_result_overlay,
            show_cage: opts.show_cage,
            show_pieces_grid,
        }
    }

    pub fn all_visible(time: f32, show_pieces_grid: bool) -> Self {
        Self {
            time,
            fade_duration: if show_pieces_grid { 0.55 } else { 0.35 },
            piece_visible: [true; MAX_PIECES],
            show_result_overlay: false,
            show_cage: true,
            show_pieces_grid,
        }
    }

    pub fn summary_tag(&self, piece_count: usize) -> String {
        if self.show_pieces_grid {
            return "All Pieces".to_string();
        }
        let n = piece_count.min(MAX_PIECES);
        let hidden = (0..n).filter(|&i| !self.piece_visible[i]).count();
        if hidden == 0 && !self.show_result_overlay {
            "All".to_string()
        } else if hidden == n && self.show_result_overlay {
            "Result only".to_string()
        } else if hidden > 0 {
            format!("-{hidden} pcs")
        } else {
            "+Result".to_string()
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct EvaluatedVisibility {
    pub piece_alpha: [f32; MAX_PIECES],
    pub piece_visible: [bool; MAX_PIECES],
    pub show_result_overlay: bool,
    pub show_cage: bool,
    pub cage_alpha: f32,
    pub show_pieces_grid: bool,
    /// `0.0` = pure solution view, `1.0` = pure All Pieces grid, `0..1` = crossfade.
    pub pieces_grid_alpha: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverlayPosition {
    TopLeft,
    TopCenter,
    TopRight,
    Center,
    #[default]
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl OverlayPosition {
    pub const ALL: [OverlayPosition; 7] = [
        OverlayPosition::TopLeft,
        OverlayPosition::TopCenter,
        OverlayPosition::TopRight,
        OverlayPosition::Center,
        OverlayPosition::BottomLeft,
        OverlayPosition::BottomCenter,
        OverlayPosition::BottomRight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            OverlayPosition::TopLeft => "Top Left",
            OverlayPosition::TopCenter => "Top Center",
            OverlayPosition::TopRight => "Top Right",
            OverlayPosition::Center => "Center",
            OverlayPosition::BottomLeft => "Bottom Left",
            OverlayPosition::BottomCenter => "Bottom Center",
            OverlayPosition::BottomRight => "Bottom Right",
        }
    }

    pub fn to_u8(self) -> u8 {
        match self {
            OverlayPosition::TopLeft => 0,
            OverlayPosition::TopCenter => 1,
            OverlayPosition::TopRight => 2,
            OverlayPosition::Center => 3,
            OverlayPosition::BottomLeft => 4,
            OverlayPosition::BottomCenter => 5,
            OverlayPosition::BottomRight => 6,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => OverlayPosition::TopLeft,
            1 => OverlayPosition::TopCenter,
            2 => OverlayPosition::TopRight,
            3 => OverlayPosition::Center,
            5 => OverlayPosition::BottomCenter,
            6 => OverlayPosition::BottomRight,
            _ => OverlayPosition::BottomLeft,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverlayFont {
    #[default]
    Sans,
    Monospace,
}

impl OverlayFont {
    pub const ALL: [OverlayFont; 2] = [OverlayFont::Sans, OverlayFont::Monospace];

    pub fn label(self) -> &'static str {
        match self {
            OverlayFont::Sans => "Sans (Proportional)",
            OverlayFont::Monospace => "Monospace",
        }
    }

    pub fn to_family(self) -> egui::FontFamily {
        match self {
            OverlayFont::Sans => egui::FontFamily::Proportional,
            OverlayFont::Monospace => egui::FontFamily::Monospace,
        }
    }

    pub fn to_u8(self) -> u8 {
        match self {
            OverlayFont::Sans => 0,
            OverlayFont::Monospace => 1,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => OverlayFont::Monospace,
            _ => OverlayFont::Sans,
        }
    }
}

/// Information/title overlay clip `[start, end]` with fade-in/out and font customization.
#[derive(Debug, Clone)]
pub struct OverlayClip {
    pub start: f32,
    pub end: f32,
    pub fade_in: f32,
    pub fade_out: f32,
    pub title: String,
    pub subtitle: String,
    pub body: String,
    pub position: OverlayPosition,
    pub font_size: f32,
    pub font_family: OverlayFont,
    pub text_color: [u8; 4],
    pub bg_color: [u8; 4],
    pub show_backdrop: bool,
}

impl OverlayClip {
    pub fn from_puzzle_info(
        start: f32,
        end: f32,
        fade_in: f32,
        fade_out: f32,
        info: &PuzzleInfoSummary,
        spoiler_free: bool,
        position: OverlayPosition,
        font_size: f32,
    ) -> Self {
        let mut sub_parts = vec![
            format!("{} pieces", info.piece_count),
            format!("{}×{}×{}", info.dims.0, info.dims.1, info.dims.2),
        ];
        if !info.level_str.is_empty() {
            sub_parts.push(format!("Level {}", info.level_str));
        }
        if !spoiler_free && info.move_count > 0 {
            sub_parts.push(format!("{} moves", info.move_count));
        }
        if info.has_cage {
            sub_parts.push("Caged".to_string());
        }
        Self {
            start,
            end,
            fade_in,
            fade_out,
            title: info.title.clone(),
            subtitle: sub_parts.join("  •  "),
            body: if spoiler_free {
                "Spoiler-free showcase".to_string()
            } else {
                String::new()
            },
            position,
            font_size,
            font_family: OverlayFont::Sans,
            text_color: [248, 250, 255, 255],
            bg_color: [16, 20, 28, 175],
            show_backdrop: true,
        }
    }

    pub fn alpha_at(&self, time: f32) -> f32 {
        if time < self.start || time > self.end {
            return 0.0;
        }
        let dur = (self.end - self.start).max(1e-4);
        let fi = self.fade_in.clamp(0.0, dur * 0.5);
        let fo = self.fade_out.clamp(0.0, dur * 0.5);
        let a_in = if fi > 1e-4 && time < self.start + fi {
            EaseType::EaseOut.apply((time - self.start) / fi)
        } else {
            1.0
        };
        let a_out = if fo > 1e-4 && time > self.end - fo {
            EaseType::EaseIn.apply((self.end - time) / fo)
        } else {
            1.0
        };
        (a_in * a_out).clamp(0.0, 1.0)
    }
}

/// Optional live move/step counter badge shown during disassembly playback.
#[derive(Debug, Clone, Copy)]
pub struct StepBadgeSettings {
    pub enabled: bool,
    pub position: OverlayPosition,
    pub font_family: OverlayFont,
    pub font_size: f32,
    pub text_color: [u8; 4],
    pub bg_color: [u8; 4],
    pub show_backdrop: bool,
}

impl Default for StepBadgeSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            position: OverlayPosition::TopRight,
            font_family: OverlayFont::Monospace,
            font_size: 18.0,
            text_color: [242, 246, 255, 255],
            bg_color: [16, 20, 28, 165],
            show_backdrop: true,
        }
    }
}

/// Summary of the current puzzle used to auto-fill info overlays during Rebuild.
#[derive(Debug, Clone)]
pub struct PuzzleInfoSummary {
    pub title: String,
    pub piece_count: usize,
    pub dims: (i16, i16, i16),
    pub level_str: String,
    pub move_count: usize,
    pub has_cage: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RebuildPreset {
    #[default]
    FullShowcase,
    SpoilerFree,
    DisassemblyOnly,
    AssemblyReverse,
    DisassembleAndReassemble,
}

impl RebuildPreset {
    pub const ALL: [RebuildPreset; 5] = [
        RebuildPreset::FullShowcase,
        RebuildPreset::SpoilerFree,
        RebuildPreset::DisassemblyOnly,
        RebuildPreset::AssemblyReverse,
        RebuildPreset::DisassembleAndReassemble,
    ];

    pub fn label(self) -> &'static str {
        match self {
            RebuildPreset::FullShowcase => "Full Showcase (Intro + Solution)",
            RebuildPreset::SpoilerFree => "Spoiler-Free Showcase (No Solution)",
            RebuildPreset::DisassemblyOnly => "Disassembly Only",
            RebuildPreset::AssemblyReverse => "Assembly (Reverse)",
            RebuildPreset::DisassembleAndReassemble => "Disassemble & Reassemble Loop",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            RebuildPreset::FullShowcase => {
                "Introduces the puzzle and its pieces, then smoothly animates the full disassembly."
            }
            RebuildPreset::SpoilerFree => {
                "Showcases the assembled puzzle and individual pieces without revealing any solution moves."
            }
            RebuildPreset::DisassemblyOnly => {
                "Jumps straight into the disassembly steps with smooth camera framing."
            }
            RebuildPreset::AssemblyReverse => {
                "Starts disassembled and smoothly brings the pieces together into the solved puzzle."
            }
            RebuildPreset::DisassembleAndReassemble => {
                "Disassembles the puzzle, pauses briefly, then reassembles it for a seamless loop."
            }
        }
    }

    pub fn has_solution_moves(self) -> bool {
        !matches!(self, RebuildPreset::SpoilerFree)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AutoCamStyle {
    #[default]
    SmartInterlock,
    KeepCurrent,
    GentleOrbit,
}

impl AutoCamStyle {
    pub const ALL: [AutoCamStyle; 3] = [
        AutoCamStyle::SmartInterlock,
        AutoCamStyle::KeepCurrent,
        AutoCamStyle::GentleOrbit,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AutoCamStyle::SmartInterlock => "Smart Interlock Focus",
            AutoCamStyle::KeepCurrent => "Keep Current Angle",
            AutoCamStyle::GentleOrbit => "Gentle Continuous Orbit",
        }
    }
}

#[derive(Debug, Clone)]
pub struct RebuildMovieOptions {
    pub preset: RebuildPreset,
    pub include_info_overlay: bool,
    pub info_duration: f32,
    pub info_fade_out: f32,
    pub include_pieces_intro: bool,
    pub pieces_intro_duration: f32,
    pub pieces_intro_turntable: bool,
    pub include_assembled_turntable: bool,
    pub assembled_turntable_duration: f32,
    pub include_explode_peek: bool,
    pub cam_duration: f32,
    pub move_duration: f32,
    /// Overlap of piece move into the end of the camera ease-out (`0.0..=0.75`).
    pub cam_move_overlap: f32,
    pub cam_style: AutoCamStyle,
    pub show_step_badge: bool,
    pub overlay_position: OverlayPosition,
    pub overlay_font_size: f32,
    /// When rebuilding over an existing movie, keep its overlays, viewport/visibility keys,
    /// badge styling, custom background, loop/speed, and aspect guide.
    pub preserve_existing: bool,
}

impl Default for RebuildMovieOptions {
    fn default() -> Self {
        Self {
            preset: RebuildPreset::FullShowcase,
            include_info_overlay: true,
            info_duration: 3.5,
            info_fade_out: 0.8,
            include_pieces_intro: true,
            pieces_intro_duration: 3.6,
            pieces_intro_turntable: true,
            include_assembled_turntable: true,
            assembled_turntable_duration: 3.2,
            include_explode_peek: false,
            cam_duration: 0.85,
            move_duration: 1.0,
            cam_move_overlap: 0.28,
            cam_style: AutoCamStyle::SmartInterlock,
            show_step_badge: true,
            overlay_position: OverlayPosition::BottomLeft,
            overlay_font_size: 30.0,
            preserve_existing: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovieSelection {
    CameraStart(usize),
    CameraEnd(usize),
    CameraBody(usize),
    StepStart(usize),
    StepEnd(usize),
    StepBody(usize),
    ViewportKey(usize),
    VisibilityKey(usize),
    OverlayStart(usize),
    OverlayEnd(usize),
    OverlayBody(usize),
}

impl MovieSelection {
    pub fn is_camera_point(self) -> Option<(usize, bool)> {
        match self {
            MovieSelection::CameraStart(i) => Some((i, true)),
            MovieSelection::CameraEnd(i) => Some((i, false)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct DragState {
    sel: MovieSelection,
    grab_time: f32,
    orig_start: f32,
    orig_end: f32,
    joined_seam: bool,
}

#[derive(Default)]
pub struct TimelineActions {
    pub open_export: bool,
    pub open_rebuild: bool,
    pub camera_edited: bool,
    pub add_view_key: bool,
    pub add_vis_key: bool,
    pub add_overlay: bool,
}

#[derive(Clone)]
pub struct MovieTimeline {
    pub source_solution_idx: Option<usize>,
    /// Independent snapshot of the solution used by this movie timeline, so playing with
    /// generations or re-solving never destroys the movie.
    pub source_solution: Option<PuzzleSolution>,
    pub duration: f32,
    pub playhead: f32,
    pub is_playing: bool,
    pub looping: bool,
    pub speed: f32,
    pub camera_clips: Vec<CameraClip>,
    pub step_clips: Vec<DisassemblyClip>,
    pub viewport_keys: Vec<ViewportKey>,
    pub visibility_keys: Vec<VisibilityKey>,
    pub overlay_clips: Vec<OverlayClip>,
    pub step_badge: StepBadgeSettings,
    pub show_aspect_guide: bool,
    pub custom_bg: Option<[u8; 3]>,
    pub selected: Option<MovieSelection>,
    pub multi_cam: Vec<usize>,
    pub multi_step: Vec<usize>,
    /// Optional `[start, end]` time range selected by dragging on the timeline ruler header.
    pub time_range: Option<(f32, f32)>,
    ruler_dragging: bool,
    ruler_anchor: f32,
    pan_dragging: bool,
    pan_anchor_x: f32,
    pan_orig_scroll_x: f32,
    stretch_dragging: bool,
    stretch_orig_range: (f32, f32),
    stretch_orig_dur: f32,
    stretch_orig_cam: Vec<(f32, f32)>,
    stretch_orig_step: Vec<(f32, f32)>,
    stretch_orig_view: Vec<f32>,
    stretch_orig_vis: Vec<f32>,
    stretch_orig_ov: Vec<(f32, f32)>,
    drag: Option<DragState>,
    scrubbing: bool,
    pub zoom: f32,
    pub scroll_x: f32,
}

impl Default for MovieTimeline {
    fn default() -> Self {
        Self {
            source_solution_idx: None,
            source_solution: None,
            duration: 4.0,
            playhead: 0.0,
            is_playing: false,
            looping: true,
            speed: 1.0,
            camera_clips: Vec::new(),
            step_clips: Vec::new(),
            viewport_keys: Vec::new(),
            visibility_keys: Vec::new(),
            overlay_clips: Vec::new(),
            step_badge: StepBadgeSettings::default(),
            show_aspect_guide: false,
            custom_bg: None,
            selected: None,
            multi_cam: Vec::new(),
            multi_step: Vec::new(),
            time_range: None,
            ruler_dragging: false,
            ruler_anchor: 0.0,
            pan_dragging: false,
            pan_anchor_x: 0.0,
            pan_orig_scroll_x: 0.0,
            stretch_dragging: false,
            stretch_orig_range: (0.0, 0.0),
            stretch_orig_dur: 0.0,
            stretch_orig_cam: Vec::new(),
            stretch_orig_step: Vec::new(),
            stretch_orig_view: Vec::new(),
            stretch_orig_vis: Vec::new(),
            stretch_orig_ov: Vec::new(),
            drag: None,
            scrubbing: false,
            zoom: 1.0,
            scroll_x: 0.0,
        }
    }
}

impl MovieTimeline {
    pub fn is_empty(&self) -> bool {
        self.camera_clips.is_empty()
            && self.step_clips.is_empty()
            && self.viewport_keys.is_empty()
            && self.visibility_keys.is_empty()
            && self.overlay_clips.is_empty()
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
            || self.ruler_dragging
            || self.scrubbing
            || self.pan_dragging
            || self.stretch_dragging
    }

    pub fn clear(&mut self) {
        self.source_solution_idx = None;
        self.source_solution = None;
        self.camera_clips.clear();
        self.step_clips.clear();
        self.viewport_keys.clear();
        self.visibility_keys.clear();
        self.overlay_clips.clear();
        self.selected = None;
        self.multi_cam.clear();
        self.multi_step.clear();
        self.time_range = None;
        self.ruler_dragging = false;
        self.pan_dragging = false;
        self.stretch_dragging = false;
        self.drag = None;
        self.scrubbing = false;
        self.playhead = 0.0;
        self.is_playing = false;
        self.duration = 4.0;
    }

    pub fn to_saved_data(&self) -> SavedMovieData {
        let mat_to_tag = |m: MaterialMode| -> u8 {
            match m {
                MaterialMode::SolidColors => 0,
                MaterialMode::WoodPerPiece => 1,
                MaterialMode::RestrictionColors => 255,
                MaterialMode::Wood(i) => (2 + i).min(254) as u8,
            }
        };
        SavedMovieData {
            duration_ms: (self.duration.max(0.1) * 1000.0).round() as u32,
            looping: self.looping,
            speed_pct: (self.speed.clamp(0.1, 8.0) * 100.0).round() as u32,
            camera_clips: self
                .camera_clips
                .iter()
                .map(|c| SavedCameraClip {
                    start_ms: (c.start.max(0.0) * 1000.0).round() as u32,
                    end_ms: (c.end.max(0.0) * 1000.0).round() as u32,
                    ease: c.ease.to_u8(),
                    start_pose: c.start_pose,
                    end_pose: c.end_pose,
                })
                .collect(),
            step_clips: self
                .step_clips
                .iter()
                .map(|c| SavedStepClip {
                    start_ms: (c.start.max(0.0) * 1000.0).round() as u32,
                    end_ms: (c.end.max(0.0) * 1000.0).round() as u32,
                    ease: c.ease.to_u8(),
                    from_step_milli: (c.from_step * 1000.0).round() as i32,
                    to_step_milli: (c.to_step * 1000.0).round() as i32,
                })
                .collect(),
            viewport_keys: self
                .viewport_keys
                .iter()
                .map(|k| SavedViewportKey {
                    time_ms: (k.time.max(0.0) * 1000.0).round() as u32,
                    ease: k.ease.to_u8(),
                    exploded_milli: (k.exploded.clamp(0.0, 1.0) * 1000.0).round() as u16,
                    opacity_milli: (k.opacity.clamp(0.0, 1.0) * 1000.0).round() as u16,
                    open_milli: (k.open_amount.clamp(0.0, 1.0) * 1000.0).round() as u16,
                    edges_milli: (k.edges_amount.clamp(0.0, 1.0) * 1000.0).round() as u16,
                    wood_tint_milli: (k.wood_tint_amount.clamp(0.0, 1.0) * 1000.0).round() as u16,
                    texture_milli: (k.texture_amount.clamp(0.0, 1.0) * 1000.0).round() as u16,
                    shadow_milli: (k.shadow_amount.clamp(0.0, 2.0) * 1000.0).round() as u16,
                    checkered_milli: (k.checkered_amount.clamp(0.0, 1.0) * 1000.0).round() as u16,
                    chamfer_milli: (k.chamfer_amount.clamp(0.0, 1.0) * 1000.0).round() as u16,
                    show_inside_milli: (k.show_inside_amount.clamp(0.0, 1.0) * 1000.0).round() as u16,
                    solid_pieces: k.solid_pieces,
                    material_tag: mat_to_tag(k.material),
                })
                .collect(),
            visibility_keys: self
                .visibility_keys
                .iter()
                .map(|k| {
                    let mut mask = 0u32;
                    for p in 0..MAX_PIECES.min(32) {
                        if k.piece_visible[p] {
                            mask |= 1u32 << p;
                        }
                    }
                    SavedVisibilityKey {
                        time_ms: (k.time.max(0.0) * 1000.0).round() as u32,
                        fade_ms: (k.fade_duration.max(0.0) * 1000.0).round() as u32,
                        piece_visible_mask: mask,
                        show_result_overlay: k.show_result_overlay,
                        show_cage: k.show_cage,
                        show_pieces_grid: k.show_pieces_grid,
                    }
                })
                .collect(),
            overlay_clips: self
                .overlay_clips
                .iter()
                .map(|c| SavedOverlayClip {
                    start_ms: (c.start.max(0.0) * 1000.0).round() as u32,
                    end_ms: (c.end.max(0.0) * 1000.0).round() as u32,
                    fade_in_ms: (c.fade_in.max(0.0) * 1000.0).round() as u32,
                    fade_out_ms: (c.fade_out.max(0.0) * 1000.0).round() as u32,
                    position: c.position.to_u8(),
                    font_family: c.font_family.to_u8(),
                    font_size_milli: (c.font_size.clamp(8.0, 200.0) * 1000.0).round() as u32,
                    text_color: c.text_color,
                    bg_color: c.bg_color,
                    show_backdrop: c.show_backdrop,
                    title: c.title.clone(),
                    subtitle: c.subtitle.clone(),
                    body: c.body.clone(),
                })
                .collect(),
            step_badge_enabled: self.step_badge.enabled,
            step_badge_pos: self.step_badge.position.to_u8(),
            step_badge_font: self.step_badge.font_family.to_u8(),
            step_badge_size_milli: (self.step_badge.font_size.clamp(10.0, 80.0) * 1000.0).round()
                as u32,
            step_badge_text_color: self.step_badge.text_color,
            step_badge_bg_color: self.step_badge.bg_color,
            step_badge_show_backdrop: self.step_badge.show_backdrop,
            show_aspect_guide: self.show_aspect_guide,
            custom_bg: self.custom_bg,
            source_solution: self.source_solution.as_ref().map(|s| {
                let mut clean = s.clone();
                clean.movie = None;
                Box::new(clean)
            }),
        }
    }

    pub fn load_from_saved(&mut self, sol_idx: usize, data: &SavedMovieData) {
        let tag_to_mat = |tag: u8| -> MaterialMode {
            match tag {
                0 => MaterialMode::SolidColors,
                1 => MaterialMode::WoodPerPiece,
                255 => MaterialMode::RestrictionColors,
                n => MaterialMode::Wood((n - 2) as usize),
            }
        };
        self.source_solution_idx = Some(sol_idx);
        self.duration = (data.duration_ms as f32 / 1000.0).max(1.0);
        self.looping = data.looping;
        self.speed = (data.speed_pct as f32 / 100.0).clamp(0.25, 4.0);
        self.camera_clips = data
            .camera_clips
            .iter()
            .map(|c| CameraClip {
                start: c.start_ms as f32 / 1000.0,
                end: c.end_ms as f32 / 1000.0,
                start_pose: c.start_pose,
                end_pose: c.end_pose,
                ease: EaseType::from_u8(c.ease),
            })
            .collect();
        self.step_clips = data
            .step_clips
            .iter()
            .map(|c| DisassemblyClip {
                start: c.start_ms as f32 / 1000.0,
                end: c.end_ms as f32 / 1000.0,
                from_step: c.from_step_milli as f32 / 1000.0,
                to_step: c.to_step_milli as f32 / 1000.0,
                ease: EaseType::from_u8(c.ease),
            })
            .collect();
        self.viewport_keys = data
            .viewport_keys
            .iter()
            .map(|k| ViewportKey {
                time: k.time_ms as f32 / 1000.0,
                ease: EaseType::from_u8(k.ease),
                exploded: (k.exploded_milli as f32 / 1000.0).clamp(0.0, 1.0),
                opacity: (k.opacity_milli as f32 / 1000.0).clamp(0.0, 1.0),
                open_amount: (k.open_milli as f32 / 1000.0).clamp(0.0, 1.0),
                edges_amount: (k.edges_milli as f32 / 1000.0).clamp(0.0, 1.0),
                wood_tint_amount: (k.wood_tint_milli as f32 / 1000.0).clamp(0.0, 1.0),
                texture_amount: (k.texture_milli as f32 / 1000.0).clamp(0.0, 1.0),
                shadow_amount: (k.shadow_milli as f32 / 1000.0).clamp(0.0, 1.35),
                checkered_amount: (k.checkered_milli as f32 / 1000.0).clamp(0.0, 1.0),
                chamfer_amount: (k.chamfer_milli as f32 / 1000.0).clamp(0.0, 0.16),
                show_inside_amount: (k.show_inside_milli as f32 / 1000.0).clamp(0.0, 1.0),
                solid_pieces: k.solid_pieces,
                printed_amount: 0.0,
                material: tag_to_mat(k.material_tag),
            })
            .collect();
        self.visibility_keys = data
            .visibility_keys
            .iter()
            .map(|k| {
                let mut vis = [false; MAX_PIECES];
                for p in 0..MAX_PIECES.min(32) {
                    vis[p] = (k.piece_visible_mask & (1u32 << p)) != 0;
                }
                VisibilityKey {
                    time: k.time_ms as f32 / 1000.0,
                    fade_duration: (k.fade_ms as f32 / 1000.0).clamp(0.0, 5.0),
                    piece_visible: vis,
                    show_result_overlay: k.show_result_overlay,
                    show_cage: k.show_cage,
                    show_pieces_grid: k.show_pieces_grid,
                }
            })
            .collect();
        self.overlay_clips = data
            .overlay_clips
            .iter()
            .map(|c| OverlayClip {
                start: c.start_ms as f32 / 1000.0,
                end: c.end_ms as f32 / 1000.0,
                fade_in: c.fade_in_ms as f32 / 1000.0,
                fade_out: c.fade_out_ms as f32 / 1000.0,
                title: c.title.clone(),
                subtitle: c.subtitle.clone(),
                body: c.body.clone(),
                position: OverlayPosition::from_u8(c.position),
                font_family: OverlayFont::from_u8(c.font_family),
                font_size: (c.font_size_milli as f32 / 1000.0).clamp(10.0, 120.0),
                text_color: c.text_color,
                bg_color: c.bg_color,
                show_backdrop: c.show_backdrop,
            })
            .collect();
        self.step_badge = StepBadgeSettings {
            enabled: data.step_badge_enabled,
            position: OverlayPosition::from_u8(data.step_badge_pos),
            font_family: OverlayFont::from_u8(data.step_badge_font),
            font_size: (data.step_badge_size_milli as f32 / 1000.0).clamp(10.0, 80.0),
            text_color: data.step_badge_text_color,
            bg_color: data.step_badge_bg_color,
            show_backdrop: data.step_badge_show_backdrop,
        };
        self.show_aspect_guide = data.show_aspect_guide;
        self.custom_bg = data.custom_bg;
        if let Some(ref sol) = data.source_solution {
            let mut clean = (**sol).clone();
            clean.movie = None;
            self.source_solution = Some(clean);
        } else {
            self.source_solution = None;
        }
        self.selected = None;
        self.multi_cam.clear();
        self.multi_step.clear();
        self.time_range = None;
        self.ruler_dragging = false;
        self.pan_dragging = false;
        self.stretch_dragging = false;
        self.drag = None;
        self.scrubbing = false;
        self.playhead = 0.0;
        self.is_playing = false;
    }

    /// Trim the movie duration to the current playhead position, removing or clamping any later clips/keys.
    pub fn crop_to_playhead(&mut self) {
        let new_dur = self.playhead.clamp(0.5, self.duration);
        if (self.duration - new_dur).abs() < 0.01 {
            return;
        }
        let saved_first_cam = self.camera_clips.first().copied();
        self.camera_clips.retain_mut(|c| {
            if c.start >= new_dur - TOUCH_EPS {
                return false;
            }
            if c.end > new_dur {
                c.end = new_dur;
            }
            (c.end - c.start) >= MIN_CLIP_DUR * 0.5
        });
        if self.camera_clips.is_empty() {
            if let Some(mut first) = saved_first_cam {
                first.start = 0.0;
                first.end = new_dur.min(1.0);
                self.camera_clips.push(first);
            }
        }
        self.step_clips.retain_mut(|c| {
            if c.start >= new_dur - TOUCH_EPS {
                return false;
            }
            if c.end > new_dur {
                c.end = new_dur;
            }
            (c.end - c.start) >= MIN_CLIP_DUR * 0.5
        });
        self.overlay_clips.retain_mut(|c| {
            if c.start >= new_dur - TOUCH_EPS {
                return false;
            }
            if c.end > new_dur {
                c.end = new_dur;
            }
            (c.end - c.start) >= MIN_CLIP_DUR * 0.5
        });
        self.viewport_keys.retain(|k| k.time <= new_dur + TOUCH_EPS);
        self.visibility_keys.retain(|k| k.time <= new_dur + TOUCH_EPS);
        self.duration = new_dur;
        self.playhead = self.playhead.min(new_dur);
        self.time_range = None;
        self.selected = None;
        self.multi_cam.clear();
        self.multi_step.clear();
    }

    /// Insert `amount` seconds at time `at`, shifting all later clips/keys forward and extending spanning clips.
    pub fn insert_time(&mut self, at: f32, amount: f32) {
        let amount = amount.max(0.0);
        if amount < 0.01 {
            return;
        }
        let at = at.clamp(0.0, self.duration);
        self.duration = (self.duration + amount).min(300.0);
        for c in &mut self.camera_clips {
            if c.start >= at - TOUCH_EPS {
                c.start += amount;
                c.end += amount;
            } else if c.end > at + TOUCH_EPS {
                c.end += amount;
            }
        }
        for c in &mut self.step_clips {
            if c.start >= at - TOUCH_EPS {
                c.start += amount;
                c.end += amount;
            } else if c.end > at + TOUCH_EPS {
                c.end += amount;
            }
        }
        for c in &mut self.overlay_clips {
            if c.start >= at - TOUCH_EPS {
                c.start += amount;
                c.end += amount;
            } else if c.end > at + TOUCH_EPS {
                c.end += amount;
            }
        }
        for k in &mut self.viewport_keys {
            if k.time >= at - TOUCH_EPS {
                k.time += amount;
            }
        }
        for k in &mut self.visibility_keys {
            if k.time >= at - TOUCH_EPS {
                k.time += amount;
            }
        }
        if self.playhead >= at {
            self.playhead = (self.playhead + amount).min(self.duration);
        }
        self.time_range = None;
        self.selected = None;
    }

    /// Ripple-delete the time range `[start, end]`, removing/trimming items inside it and shifting later items earlier.
    pub fn delete_time_range(&mut self, start: f32, end: f32) {
        let (r0, r1) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        let r0 = r0.clamp(0.0, self.duration);
        let r1 = r1.clamp(0.0, self.duration);
        let delta = r1 - r0;
        if delta < 0.02 {
            return;
        }
        let new_dur = (self.duration - delta).max(1.0);

        let ripple_range = |s: &mut f32, e: &mut f32| -> bool {
            if *e <= r0 {
                return true;
            }
            if *s >= r1 {
                *s -= delta;
                *e -= delta;
                return true;
            }
            if *s >= r0 && *e <= r1 {
                return false;
            }
            if *s < r0 && *e > r1 {
                *e -= delta;
                return (*e - *s) >= MIN_CLIP_DUR * 0.5;
            }
            if *s < r0 {
                *e = r0;
                return (*e - *s) >= MIN_CLIP_DUR * 0.5;
            }
            *s = r0;
            *e -= delta;
            (*e - *s) >= MIN_CLIP_DUR * 0.5
        };

        let saved_first_cam = self.camera_clips.first().copied();
        self.camera_clips
            .retain_mut(|c| ripple_range(&mut c.start, &mut c.end));
        if self.camera_clips.is_empty() {
            if let Some(mut first) = saved_first_cam {
                first.start = 0.0;
                first.end = new_dur.min(1.0);
                self.camera_clips.push(first);
            }
        }
        self.step_clips
            .retain_mut(|c| ripple_range(&mut c.start, &mut c.end));
        self.overlay_clips
            .retain_mut(|c| ripple_range(&mut c.start, &mut c.end));

        self.viewport_keys.retain_mut(|k| {
            if k.time > r0 + TOUCH_EPS && k.time < r1 - TOUCH_EPS {
                return false;
            }
            if k.time >= r1 - TOUCH_EPS {
                k.time = (k.time - delta).max(0.0);
            }
            true
        });
        self.visibility_keys.retain_mut(|k| {
            if k.time > r0 + TOUCH_EPS && k.time < r1 - TOUCH_EPS {
                return false;
            }
            if k.time >= r1 - TOUCH_EPS {
                k.time = (k.time - delta).max(0.0);
            }
            true
        });

        self.duration = new_dur;
        if self.playhead > r1 {
            self.playhead = (self.playhead - delta).clamp(0.0, self.duration);
        } else if self.playhead > r0 {
            self.playhead = r0.min(self.duration);
        }
        self.time_range = None;
        self.selected = None;
        self.multi_cam.clear();
        self.multi_step.clear();
    }

    pub fn multi_select_count(&self) -> usize {
        self.multi_cam.len() + self.multi_step.len()
    }

    /// Append a smooth 360° orbit around `base_pose` split into 4 quarter-turn clips
    /// so quaternion slerp always orbits cleanly in one direction.
    fn append_turntable(&mut self, start_t: f32, dur: f32, base_pose: SavedCameraPose) -> f32 {
        let segs = 4usize;
        let seg_dur = (dur / segs as f32).max(MIN_CLIP_DUR);
        let mut t = start_t;
        let y0 = base_pose.yaw();
        let p = base_pose.pitch();
        let d = base_pose.distance();
        let tgt = base_pose.target();
        for k in 0..segs {
            let a0 = y0 + (k as f32 / segs as f32) * std::f32::consts::TAU;
            let a1 = y0 + ((k + 1) as f32 / segs as f32) * std::f32::consts::TAU;
            let ease = if k == 0 {
                EaseType::EaseIn
            } else if k + 1 == segs {
                EaseType::EaseOut
            } else {
                EaseType::Linear
            };
            self.camera_clips.push(CameraClip {
                start: t,
                end: t + seg_dur,
                start_pose: SavedCameraPose::from_f32(a0, p, d, tgt),
                end_pose: SavedCameraPose::from_f32(a1, p, d, tgt),
                ease,
            });
            t += seg_dur;
        }
        t
    }

    /// Build a complete multi-track movie timeline from a solution and `RebuildMovieOptions`.
    #[allow(clippy::too_many_arguments)]
    pub fn rebuild_with_options<F>(
        &mut self,
        sol_idx: usize,
        sol: &PuzzleSolution,
        default_distance: f32,
        current_cam: &OrbitCamera,
        base_opts: &VoxelRenderOptions,
        info: &PuzzleInfoSummary,
        opts: &RebuildMovieOptions,
        compute_pose: F,
    ) where
        F: Fn(&PuzzleSolution, usize, f32, Option<SavedCameraPose>) -> SavedCameraPose,
    {
        let preserved = if opts.preserve_existing && !self.is_empty() {
            Some((
                self.looping,
                self.speed,
                self.show_aspect_guide,
                self.custom_bg,
                self.step_badge.clone(),
                self.overlay_clips.clone(),
                self.viewport_keys.clone(),
                self.visibility_keys.clone(),
            ))
        } else {
            None
        };
        let keep_old_overlays = preserved
            .as_ref()
            .is_some_and(|p| !p.5.is_empty());

        self.camera_clips.clear();
        self.step_clips.clear();
        self.viewport_keys.clear();
        self.visibility_keys.clear();
        self.overlay_clips.clear();
        self.source_solution_idx = Some(sol_idx);
        let mut sol_snapshot = sol.clone();
        sol_snapshot.movie = None;
        self.source_solution = Some(sol_snapshot);
        self.selected = None;
        self.multi_cam.clear();
        self.multi_step.clear();
        self.drag = None;
        self.scrubbing = false;
        self.playhead = 0.0;
        self.is_playing = false;

        let spoiler_free = opts.preset == RebuildPreset::SpoilerFree;
        self.step_badge.enabled = !spoiler_free && opts.show_step_badge;

        let max_step = sol.positions.len().saturating_sub(1);
        let hero_pose = match opts.cam_style {
            AutoCamStyle::KeepCurrent => orbit_camera_to_saved_pose(current_cam),
            _ => compute_pose(sol, 0, default_distance, None),
        };
        let mut prev_pose = hero_pose;
        let mut t = 0.0_f32;

        // 1. Optional info overlay intro (skip when preserving existing overlays)
        if opts.include_info_overlay && !keep_old_overlays {
            let dur = opts.info_duration.clamp(1.0, 20.0);
            let fo = opts.info_fade_out.clamp(0.0, dur * 0.5);
            self.overlay_clips.push(OverlayClip::from_puzzle_info(
                0.0,
                dur,
                0.4_f32.min(dur * 0.25),
                fo,
                info,
                spoiler_free,
                opts.overlay_position,
                opts.overlay_font_size,
            ));
        }

        // Helper for initial viewport keyframe
        let mut base_view = ViewportKey::from_options(0.0, base_opts);
        base_view.exploded = 0.0;
        base_view.opacity = 1.0;

        let show_intro = matches!(
            opts.preset,
            RebuildPreset::FullShowcase | RebuildPreset::SpoilerFree
        );

        // 2. For Spoiler-Free, lead with the assembled puzzle turntable, then show all pieces.
        //    For Full Showcase, optionally show all pieces first, then assembled puzzle turntable.
        if show_intro && opts.preset == RebuildPreset::SpoilerFree {
            self.visibility_keys
                .push(VisibilityKey::all_visible(0.0, false));
            if opts.include_assembled_turntable {
                let d = opts.assembled_turntable_duration.clamp(1.2, 20.0);
                t = self.append_turntable(t, d, hero_pose);
            } else {
                self.camera_clips.push(CameraClip {
                    start: 0.0,
                    end: 2.0,
                    start_pose: hero_pose,
                    end_pose: hero_pose,
                    ease: EaseType::EaseInOut,
                });
                t = 2.0;
            }
            if opts.include_pieces_intro {
                let d = opts.pieces_intro_duration.clamp(1.2, 20.0);
                self.visibility_keys
                    .push(VisibilityKey::all_visible(t, true));
                if opts.pieces_intro_turntable {
                    t = self.append_turntable(t, d, hero_pose);
                } else {
                    self.camera_clips.push(CameraClip {
                        start: t,
                        end: t + d,
                        start_pose: hero_pose,
                        end_pose: hero_pose,
                        ease: EaseType::EaseInOut,
                    });
                    t += d;
                }
                // Return to assembled hero pose at the end for clean looping
                self.visibility_keys
                    .push(VisibilityKey::all_visible(t, false));
                t += 0.5;
            }
            self.duration = t.max(opts.info_duration).max(2.0);
            Self::restore_preserved_movie_parts(self, preserved, opts);
            return;
        }

        if show_intro && opts.include_pieces_intro {
            let d = opts.pieces_intro_duration.clamp(1.2, 20.0);
            self.visibility_keys
                .push(VisibilityKey::all_visible(0.0, true));
            if opts.pieces_intro_turntable {
                t = self.append_turntable(t, d, hero_pose);
            } else {
                self.camera_clips.push(CameraClip {
                    start: t,
                    end: t + d,
                    start_pose: hero_pose,
                    end_pose: hero_pose,
                    ease: EaseType::EaseInOut,
                });
                t += d;
            }
            self.visibility_keys
                .push(VisibilityKey::all_visible(t, false));
            t += 0.35;
        }

        if show_intro && opts.include_assembled_turntable {
            let d = opts.assembled_turntable_duration.clamp(1.2, 20.0);
            let turn_start = t;
            t = self.append_turntable(t, d, hero_pose);
            prev_pose = hero_pose;
            if opts.include_explode_peek {
                self.viewport_keys.push(ViewportKey {
                    time: turn_start,
                    ..base_view
                });
                self.viewport_keys.push(ViewportKey {
                    time: turn_start + d * 0.45,
                    exploded: 0.38,
                    ..base_view
                });
                self.viewport_keys.push(ViewportKey {
                    time: turn_start + d * 0.92,
                    exploded: 0.0,
                    ..base_view
                });
            }
            t += 0.25;
        }

        if max_step == 0 {
            if self.camera_clips.is_empty() {
                self.camera_clips.push(CameraClip {
                    start: 0.0,
                    end: 1.5,
                    start_pose: prev_pose,
                    end_pose: prev_pose,
                    ease: EaseType::EaseInOut,
                });
                t = 1.5;
            }
            self.duration = (t + 0.5).max(2.0);
            Self::restore_preserved_movie_parts(self, preserved, opts);
            return;
        }

        // Precompute coherent poses for steps 1..=max_step
        let mut step_poses = Vec::with_capacity(max_step + 1);
        step_poses.push(hero_pose);
        let mut chain_pose = hero_pose;
        for s in 1..=max_step {
            let p = match opts.cam_style {
                AutoCamStyle::KeepCurrent => hero_pose,
                AutoCamStyle::GentleOrbit => {
                    let yaw = hero_pose.yaw() + (s as f32 / max_step as f32) * std::f32::consts::TAU * 0.75;
                    SavedCameraPose::from_f32(
                        yaw,
                        hero_pose.pitch(),
                        hero_pose.distance(),
                        hero_pose.target(),
                    )
                }
                AutoCamStyle::SmartInterlock => {
                    compute_pose(sol, s, default_distance, Some(chain_pose))
                }
            };
            step_poses.push(p);
            chain_pose = p;
        }

        let cam_seg = opts.cam_duration.clamp(0.2, 4.0);
        let move_seg = opts.move_duration.clamp(0.2, 4.0);
        let overlap_frac = opts.cam_move_overlap.clamp(0.0, 1.0);

        let mut push_move_pair = |from_s: usize, to_s: usize, target_pose: SavedCameraPose, t_cur: &mut f32, prev_p: &mut SavedCameraPose| {
            let ang_diff = pose_angular_distance(prev_p, &target_pose);
            let needs_cam = ang_diff > 0.10 || pose_target_dist(prev_p, &target_pose) > 0.25;

            if needs_cam {
                // Scale camera duration slightly for small vs. medium turns so velocity feels uniform.
                let seg_len = (cam_seg * (0.55 + 0.45 * (ang_diff / 1.1).min(1.0))).max(MIN_CLIP_DUR);
                let t_cam_end = *t_cur + seg_len;
                self.camera_clips.push(CameraClip {
                    start: *t_cur,
                    end: t_cam_end,
                    start_pose: *prev_p,
                    end_pose: target_pose,
                    ease: EaseType::EaseInOut,
                });
                // Overlap piece move start with the camera glide (0% = sequential, 100% = simultaneous).
                let overlap = seg_len * overlap_frac;
                let move_start = (t_cam_end - overlap).max(*t_cur);
                let move_end = move_start + move_seg;
                self.step_clips.push(DisassemblyClip {
                    start: move_start,
                    end: move_end,
                    from_step: from_s as f32,
                    to_step: to_s as f32,
                    ease: EaseType::EaseInOut,
                });
                *prev_p = target_pose;
                *t_cur = move_end.max(t_cam_end);
            } else {
                // Camera is already well-aligned for this move — slide piece cleanly with a short breath!
                let move_start = *t_cur + 0.08;
                let move_end = move_start + move_seg;
                self.step_clips.push(DisassemblyClip {
                    start: move_start,
                    end: move_end,
                    from_step: from_s as f32,
                    to_step: to_s as f32,
                    ease: EaseType::EaseInOut,
                });
                *t_cur = move_end;
            }
        };

        match opts.preset {
            RebuildPreset::AssemblyReverse => {
                // Start at disassembled state and play steps backward to 0.
                prev_pose = step_poses[max_step];
                for s in (1..=max_step).rev() {
                    push_move_pair(s, s - 1, step_poses[s], &mut t, &mut prev_pose);
                }
                // Return smoothly to hero pose at the end
                let t_end = t + cam_seg;
                self.camera_clips.push(CameraClip {
                    start: t,
                    end: t_end,
                    start_pose: prev_pose,
                    end_pose: hero_pose,
                    ease: EaseType::EaseInOut,
                });
                t = t_end;
            }
            RebuildPreset::DisassembleAndReassemble => {
                for s in 1..=max_step {
                    push_move_pair(s - 1, s, step_poses[s], &mut t, &mut prev_pose);
                }
                t += 0.9; // Pause disassembled
                for s in (1..=max_step).rev() {
                    push_move_pair(s, s - 1, step_poses[s], &mut t, &mut prev_pose);
                }
                let t_end = t + cam_seg;
                self.camera_clips.push(CameraClip {
                    start: t,
                    end: t_end,
                    start_pose: prev_pose,
                    end_pose: hero_pose,
                    ease: EaseType::EaseInOut,
                });
                t = t_end;
            }
            _ => {
                // FullShowcase or DisassemblyOnly
                for s in 1..=max_step {
                    push_move_pair(s - 1, s, step_poses[s], &mut t, &mut prev_pose);
                }
            }
        }

        if self.camera_clips.is_empty() {
            self.camera_clips.push(CameraClip {
                start: 0.0,
                end: t.max(1.0),
                start_pose: hero_pose,
                end_pose: hero_pose,
                ease: EaseType::EaseInOut,
            });
        }

        self.duration = (t + 0.75).max(opts.info_duration).max(2.0);
        Self::restore_preserved_movie_parts(self, preserved, opts);
    }

    #[allow(clippy::type_complexity)]
    fn restore_preserved_movie_parts(
        &mut self,
        preserved: Option<(
            bool,
            f32,
            bool,
            Option<[u8; 3]>,
            StepBadgeSettings,
            Vec<OverlayClip>,
            Vec<ViewportKey>,
            Vec<VisibilityKey>,
        )>,
        opts: &RebuildMovieOptions,
    ) {
        let Some((
            looping,
            speed,
            show_aspect_guide,
            custom_bg,
            mut badge,
            overlays,
            mut view_keys,
            mut vis_keys,
        )) = preserved
        else {
            return;
        };
        let spoiler_free = opts.preset == RebuildPreset::SpoilerFree;
        self.looping = looping;
        self.speed = speed;
        self.show_aspect_guide = show_aspect_guide;
        self.custom_bg = custom_bg;
        badge.enabled = !spoiler_free && opts.show_step_badge;
        self.step_badge = badge;

        if !overlays.is_empty() {
            let max_ov_end = overlays.iter().map(|o| o.end).fold(0.0_f32, f32::max);
            if max_ov_end > self.duration {
                self.duration = max_ov_end;
            }
            self.overlay_clips = overlays;
        }
        if !view_keys.is_empty() {
            for k in &mut view_keys {
                k.time = k.time.clamp(0.0, self.duration);
            }
            view_keys.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
            self.viewport_keys = view_keys;
        }
        if !vis_keys.is_empty() {
            let allow_grid = spoiler_free
                || (opts.preset == RebuildPreset::FullShowcase && opts.include_pieces_intro);
            for k in &mut vis_keys {
                k.time = k.time.clamp(0.0, self.duration);
                if !allow_grid {
                    k.show_pieces_grid = false;
                }
            }
            vis_keys.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
            self.visibility_keys = vis_keys;
        }
    }

    /// Advance the playhead by `dt` seconds when playing. Returns `true` if a repaint is needed.
    pub fn tick(&mut self, dt: f32) -> bool {
        if !self.is_playing || self.duration <= 0.0 {
            return false;
        }
        let next = self.playhead + dt * self.speed.clamp(0.1, 8.0);
        if next >= self.duration {
            if self.looping {
                self.playhead = next % self.duration;
            } else {
                self.playhead = self.duration;
                self.is_playing = false;
            }
        } else if next <= 0.0 {
            self.playhead = 0.0;
            self.is_playing = false;
        } else {
            self.playhead = next;
        }
        true
    }

    /// Evaluate the interpolated disassembly step at `time`. Holds value during gaps.
    pub fn evaluate_step(&self, time: f32) -> f32 {
        if self.step_clips.is_empty() {
            return 0.0;
        }
        if time <= self.step_clips[0].start {
            return self.step_clips[0].from_step;
        }
        for clip in &self.step_clips {
            if time < clip.start {
                break;
            }
            if time <= clip.end {
                let span = (clip.end - clip.start).max(1e-5);
                let u = clip.ease.apply(((time - clip.start) / span).clamp(0.0, 1.0));
                return clip.from_step + (clip.to_step - clip.from_step) * u;
            }
        }
        let mut hold = self.step_clips[0].from_step;
        for clip in &self.step_clips {
            if time >= clip.end {
                hold = clip.to_step;
            } else {
                break;
            }
        }
        hold
    }

    /// Evaluate the interpolated camera pose `(orientation, distance, target)` at `time`.
    pub fn evaluate_camera(&self, time: f32) -> Option<(Quat, f32, Vec3)> {
        if self.camera_clips.is_empty() {
            return None;
        }
        let to_qdt = |p: &SavedCameraPose| -> (Quat, f32, Vec3) {
            let q = quat_from_yaw_pitch(p.yaw(), p.pitch().clamp(-1.48, 1.48));
            let d = p.distance().clamp(1.5, 120.0);
            let t = p.target();
            (q, d, vec3(t[0], t[1], t[2]))
        };
        if time <= self.camera_clips[0].start {
            return Some(to_qdt(&self.camera_clips[0].start_pose));
        }
        for clip in &self.camera_clips {
            if time < clip.start {
                break;
            }
            if time <= clip.end {
                let span = (clip.end - clip.start).max(1e-5);
                let u = clip.ease.apply(((time - clip.start) / span).clamp(0.0, 1.0));
                let (qa, da, ta) = to_qdt(&clip.start_pose);
                let (qb, db, tb) = to_qdt(&clip.end_pose);
                let dot = qa.s * qb.s + qa.v.x * qb.v.x + qa.v.y * qb.v.y + qa.v.z * qb.v.z;
                let qb_aligned = if dot < 0.0 { -qb } else { qb };
                let q = qa.slerp(qb_aligned, u).normalize();
                let d = (da + (db - da) * u).clamp(1.5, 120.0);
                let t = ta + (tb - ta) * u;
                return Some((q, d, t));
            }
        }
        let mut hold = self.camera_clips[0].start_pose;
        for clip in &self.camera_clips {
            if time >= clip.end {
                hold = clip.end_pose;
            } else {
                break;
            }
        }
        Some(to_qdt(&hold))
    }

    /// Evaluate animated 3D viewport render options at `time`, falling back to `base` if no keys exist.
    pub fn evaluate_viewport(&self, time: f32, base: &VoxelRenderOptions) -> VoxelRenderOptions {
        let mut out = base.clone();
        if self.viewport_keys.is_empty() {
            return out;
        }
        let apply_key = |o: &mut VoxelRenderOptions, k: &ViewportKey| {
            o.exploded = k.exploded;
            o.opacity = k.opacity;
            o.open_amount = k.open_amount;
            o.edges_amount = k.edges_amount;
            o.wood_tint_amount = k.wood_tint_amount;
            o.texture_amount = k.texture_amount;
            o.shadow_amount = k.shadow_amount;
            o.checkered_amount = k.checkered_amount;
            o.chamfer_amount = k.chamfer_amount;
            o.show_inside_amount = k.show_inside_amount;
            o.solid_pieces = k.solid_pieces;
            o.printed_amount = k.printed_amount;
            o.material = k.material;
        };
        if time <= self.viewport_keys[0].time {
            apply_key(&mut out, &self.viewport_keys[0]);
            return out;
        }
        for w in self.viewport_keys.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            if time <= b.time {
                let span = (b.time - a.time).max(1e-5);
                let u = b.ease.apply(((time - a.time) / span).clamp(0.0, 1.0));
                out.exploded = a.exploded + (b.exploded - a.exploded) * u;
                out.opacity = a.opacity + (b.opacity - a.opacity) * u;
                out.open_amount = a.open_amount + (b.open_amount - a.open_amount) * u;
                out.edges_amount = a.edges_amount + (b.edges_amount - a.edges_amount) * u;
                out.wood_tint_amount =
                    a.wood_tint_amount + (b.wood_tint_amount - a.wood_tint_amount) * u;
                out.texture_amount =
                    a.texture_amount + (b.texture_amount - a.texture_amount) * u;
                out.shadow_amount =
                    a.shadow_amount + (b.shadow_amount - a.shadow_amount) * u;
                out.checkered_amount =
                    a.checkered_amount + (b.checkered_amount - a.checkered_amount) * u;
                out.chamfer_amount = a.chamfer_amount + (b.chamfer_amount - a.chamfer_amount) * u;
                out.show_inside_amount =
                    a.show_inside_amount + (b.show_inside_amount - a.show_inside_amount) * u;
                out.printed_amount =
                    a.printed_amount + (b.printed_amount - a.printed_amount) * u;
                if u >= 0.5 {
                    out.solid_pieces = b.solid_pieces;
                    out.material = b.material;
                } else {
                    out.solid_pieces = a.solid_pieces;
                    out.material = a.material;
                }
                return out;
            }
        }
        apply_key(&mut out, self.viewport_keys.last().unwrap());
        out
    }

    /// Evaluate piece/result/cage visibility and "All Pieces Grid" state at `time`.
    pub fn evaluate_visibility(
        &self,
        time: f32,
        base: &VoxelRenderOptions,
    ) -> EvaluatedVisibility {
        if self.visibility_keys.is_empty() {
            return EvaluatedVisibility {
                piece_alpha: [1.0; MAX_PIECES],
                piece_visible: base.piece_visible,
                show_result_overlay: base.show_result_overlay,
                show_cage: base.show_cage,
                cage_alpha: if base.show_cage { 1.0 } else { 0.0 },
                show_pieces_grid: false,
                pieces_grid_alpha: 0.0,
            };
        }
        let mut active_idx = 0usize;
        for (i, k) in self.visibility_keys.iter().enumerate() {
            if k.time <= time {
                active_idx = i;
            } else {
                break;
            }
        }
        let cur = &self.visibility_keys[active_idx];
        let mut piece_alpha = [1.0f32; MAX_PIECES];
        let mut piece_visible = cur.piece_visible;
        let mut cage_alpha = if cur.show_cage { 1.0 } else { 0.0 };
        let mut show_cage = cur.show_cage;

        if active_idx > 0 && cur.fade_duration > 1e-4 && time < cur.time + cur.fade_duration {
            let prev = &self.visibility_keys[active_idx - 1];
            let u = EaseType::EaseInOut
                .apply(((time - cur.time) / cur.fade_duration).clamp(0.0, 1.0));
            for p in 0..MAX_PIECES {
                let a0 = if prev.piece_visible[p] { 1.0 } else { 0.0 };
                let a1 = if cur.piece_visible[p] { 1.0 } else { 0.0 };
                let a = a0 + (a1 - a0) * u;
                piece_alpha[p] = a;
                piece_visible[p] = a > 0.01;
            }
            let c0 = if prev.show_cage { 1.0 } else { 0.0 };
            let c1 = if cur.show_cage { 1.0 } else { 0.0 };
            cage_alpha = c0 + (c1 - c0) * u;
            show_cage = cage_alpha > 0.01;
        } else {
            for p in 0..MAX_PIECES {
                piece_alpha[p] = if cur.piece_visible[p] { 1.0 } else { 0.0 };
            }
        }

        // Crossfade between All Pieces 3D grid and the Solution view:
        // When transitioning from `show_pieces_grid = true` to `false`, use the All Pieces key's
        // `fade_duration` as the crossfade fade-out time into the solution view.
        let mut pieces_grid_alpha = if cur.show_pieces_grid { 1.0 } else { 0.0 };
        if active_idx > 0 {
            let prev = &self.visibility_keys[active_idx - 1];
            if prev.show_pieces_grid && !cur.show_pieces_grid && prev.fade_duration > 1e-4 {
                if time < cur.time + prev.fade_duration {
                    let u = EaseType::EaseInOut
                        .apply(((time - cur.time) / prev.fade_duration).clamp(0.0, 1.0));
                    pieces_grid_alpha = 1.0 - u;
                }
            } else if !prev.show_pieces_grid && cur.show_pieces_grid && cur.fade_duration > 1e-4 {
                if time < cur.time + cur.fade_duration {
                    let u = EaseType::EaseInOut
                        .apply(((time - cur.time) / cur.fade_duration).clamp(0.0, 1.0));
                    pieces_grid_alpha = u;
                }
            }
        }

        EvaluatedVisibility {
            piece_alpha,
            piece_visible,
            show_result_overlay: cur.show_result_overlay,
            show_cage,
            cage_alpha,
            show_pieces_grid: pieces_grid_alpha > 0.01,
            pieces_grid_alpha,
        }
    }

    pub fn update_selected_camera_from_view(&mut self, cam: &OrbitCamera) -> bool {
        if let Some((i, is_start)) = self.selected.and_then(MovieSelection::is_camera_point) {
            if i < self.camera_clips.len() {
                let pose = orbit_camera_to_saved_pose(cam);
                if is_start {
                    let t = self.camera_clips[i].start;
                    self.camera_clips[i].start_pose = pose;
                    if i > 0 && (self.camera_clips[i - 1].end - t).abs() <= TOUCH_EPS {
                        self.camera_clips[i - 1].end_pose = pose;
                    }
                } else {
                    let t = self.camera_clips[i].end;
                    self.camera_clips[i].end_pose = pose;
                    if i + 1 < self.camera_clips.len()
                        && (self.camera_clips[i + 1].start - t).abs() <= TOUCH_EPS
                    {
                        self.camera_clips[i + 1].start_pose = pose;
                    }
                }
                return true;
            }
        }
        false
    }

    pub fn add_camera_point_at(&mut self, time: f32, cam: &OrbitCamera) {
        let time = time.clamp(0.0, self.duration.max(MIN_CLIP_DUR));
        let cur_pose = orbit_camera_to_saved_pose(cam);

        if let Some(i) = self
            .camera_clips
            .iter()
            .position(|c| time > c.start + MIN_CLIP_DUR && time < c.end - MIN_CLIP_DUR)
        {
            let orig = self.camera_clips[i];
            self.camera_clips[i] = CameraClip {
                start: orig.start,
                end: time,
                start_pose: orig.start_pose,
                end_pose: cur_pose,
                ease: orig.ease,
            };
            self.camera_clips.insert(
                i + 1,
                CameraClip {
                    start: time,
                    end: orig.end,
                    start_pose: cur_pose,
                    end_pose: orig.end_pose,
                    ease: orig.ease,
                },
            );
            self.multi_cam.clear();
            self.multi_step.clear();
            self.selected = Some(MovieSelection::CameraStart(i + 1));
            self.playhead = time;
            return;
        }
        self.add_camera_clip_at(time, cam);
    }

    pub fn add_camera_clip_at(&mut self, time: f32, cam: &OrbitCamera) {
        let time = time.clamp(0.0, self.duration.max(MIN_CLIP_DUR));
        let cur_pose = orbit_camera_to_saved_pose(cam);

        let idx = self.camera_clips.partition_point(|c| c.start <= time);
        if idx > 0 && time <= self.camera_clips[idx - 1].end {
            let prev = &mut self.camera_clips[idx - 1];
            if time - prev.start <= prev.end - time {
                prev.start_pose = cur_pose;
                self.selected = Some(MovieSelection::CameraStart(idx - 1));
            } else {
                prev.end_pose = cur_pose;
                self.selected = Some(MovieSelection::CameraEnd(idx - 1));
            }
            return;
        }

        let gap_start = if idx > 0 {
            self.camera_clips[idx - 1].end
        } else {
            0.0
        };
        let gap_end = if idx < self.camera_clips.len() {
            self.camera_clips[idx].start
        } else {
            self.duration
        };
        if gap_end - gap_start < MIN_CLIP_DUR {
            return;
        }
        let default_len = 0.8_f32.min(gap_end - gap_start);
        let start = time.clamp(gap_start, gap_end - default_len);
        let end = (start + default_len).min(gap_end);
        let start_pose = if idx > 0 {
            self.camera_clips[idx - 1].end_pose
        } else {
            cur_pose
        };
        self.camera_clips.insert(
            idx,
            CameraClip {
                start,
                end,
                start_pose,
                end_pose: cur_pose,
                ease: EaseType::EaseInOut,
            },
        );
        self.selected = Some(MovieSelection::CameraEnd(idx));
        self.playhead = end;
    }

    pub fn add_viewport_key_at(&mut self, time: f32, opts: &VoxelRenderOptions) {
        let time = time.clamp(0.0, self.duration);
        let idx = self.viewport_keys.partition_point(|k| k.time <= time);
        let mut key = if idx > 0 {
            self.viewport_keys[idx - 1]
        } else {
            ViewportKey::from_options(time, opts)
        };
        key.time = time;
        self.viewport_keys.insert(idx, key);
        self.multi_cam.clear();
        self.multi_step.clear();
        self.selected = Some(MovieSelection::ViewportKey(idx));
        self.playhead = time;
    }

    pub fn add_visibility_key_at(
        &mut self,
        time: f32,
        opts: &VoxelRenderOptions,
        show_pieces_grid: bool,
    ) {
        let time = time.clamp(0.0, self.duration);
        let idx = self.visibility_keys.partition_point(|k| k.time <= time);
        let mut key = if idx > 0 {
            self.visibility_keys[idx - 1]
        } else {
            VisibilityKey::from_options(time, opts, show_pieces_grid)
        };
        key.time = time;
        self.visibility_keys.insert(idx, key);
        self.multi_cam.clear();
        self.multi_step.clear();
        self.selected = Some(MovieSelection::VisibilityKey(idx));
        self.playhead = time;
    }

    pub fn add_overlay_clip_at(&mut self, time: f32, info: &PuzzleInfoSummary) {
        let start = time.clamp(0.0, (self.duration - MIN_CLIP_DUR).max(0.0));
        let idx = self.overlay_clips.partition_point(|c| c.start <= start);
        let clip = if idx > 0 {
            let prev = &self.overlay_clips[idx - 1];
            let dur = (prev.end - prev.start).max(MIN_CLIP_DUR);
            let end = (start + dur).min(self.duration).max(start + MIN_CLIP_DUR);
            let mut c = prev.clone();
            c.start = start;
            c.end = end;
            c
        } else {
            let end = (start + 3.0).min(self.duration).max(start + MIN_CLIP_DUR);
            OverlayClip::from_puzzle_info(
                start,
                end,
                0.35,
                0.7,
                info,
                false,
                OverlayPosition::BottomLeft,
                30.0,
            )
        };
        self.overlay_clips.insert(idx, clip);
        self.multi_cam.clear();
        self.multi_step.clear();
        self.selected = Some(MovieSelection::OverlayBody(idx));
        self.playhead = start;
    }

    pub fn sort_viewport_keys(&mut self) {
        self.viewport_keys
            .sort_by(|a, b| a.time.total_cmp(&b.time));
    }

    pub fn sort_visibility_keys(&mut self) {
        self.visibility_keys
            .sort_by(|a, b| a.time.total_cmp(&b.time));
    }

    pub fn clamp_overlay_clip(&mut self, i: usize) {
        if let Some(c) = self.overlay_clips.get_mut(i) {
            c.start = c.start.clamp(0.0, (self.duration - MIN_CLIP_DUR).max(0.0));
            c.end = c.end.clamp(c.start + MIN_CLIP_DUR, self.duration.max(MIN_CLIP_DUR));
        }
    }

    pub fn delete_selected(&mut self) -> bool {
        if !self.multi_cam.is_empty() || !self.multi_step.is_empty() {
            let mut deleted = false;
            let mut cam_idxs = self.multi_cam.clone();
            cam_idxs.sort_unstable();
            cam_idxs.dedup();
            for i in cam_idxs.into_iter().rev() {
                if self.camera_clips.len() > 1 && i < self.camera_clips.len() {
                    self.camera_clips.remove(i);
                    deleted = true;
                }
            }
            let mut step_idxs = self.multi_step.clone();
            step_idxs.sort_unstable();
            step_idxs.dedup();
            for i in step_idxs.into_iter().rev() {
                if i < self.step_clips.len() {
                    self.step_clips.remove(i);
                    deleted = true;
                }
            }
            self.multi_cam.clear();
            self.multi_step.clear();
            self.selected = None;
            return deleted;
        }
        match self.selected {
            Some(
                MovieSelection::CameraStart(i)
                | MovieSelection::CameraEnd(i)
                | MovieSelection::CameraBody(i),
            ) if self.camera_clips.len() > 1 && i < self.camera_clips.len() => {
                self.camera_clips.remove(i);
                self.selected = None;
                true
            }
            Some(
                MovieSelection::StepStart(i)
                | MovieSelection::StepEnd(i)
                | MovieSelection::StepBody(i),
            ) if i < self.step_clips.len() => {
                self.step_clips.remove(i);
                self.selected = None;
                true
            }
            Some(MovieSelection::ViewportKey(i)) if i < self.viewport_keys.len() => {
                self.viewport_keys.remove(i);
                self.selected = None;
                true
            }
            Some(MovieSelection::VisibilityKey(i)) if i < self.visibility_keys.len() => {
                self.visibility_keys.remove(i);
                self.selected = None;
                true
            }
            Some(
                MovieSelection::OverlayStart(i)
                | MovieSelection::OverlayEnd(i)
                | MovieSelection::OverlayBody(i),
            ) if i < self.overlay_clips.len() => {
                self.overlay_clips.remove(i);
                self.selected = None;
                true
            }
            _ => false,
        }
    }

    pub fn delete_camera_clip(&mut self, i: usize) -> bool {
        if self.camera_clips.len() > 1 && i < self.camera_clips.len() {
            self.camera_clips.remove(i);
            self.selected = None;
            true
        } else {
            false
        }
    }

    pub fn delete_step_clip(&mut self, i: usize) -> bool {
        if i < self.step_clips.len() {
            self.step_clips.remove(i);
            self.selected = None;
            true
        } else {
            false
        }
    }

    pub fn clamp_camera_clip(&mut self, i: usize) {
        if i >= self.camera_clips.len() {
            return;
        }
        let (min_s, max_e) = self.camera_clip_bounds(i);
        let c = &mut self.camera_clips[i];
        c.start = c.start.clamp(min_s, (max_e - MIN_CLIP_DUR).max(min_s));
        c.end = c.end.clamp(c.start + MIN_CLIP_DUR.min(max_e - c.start), max_e);
    }

    pub fn clamp_step_clip(&mut self, i: usize) {
        if i >= self.step_clips.len() {
            return;
        }
        let (min_s, max_e) = self.step_clip_bounds(i);
        let c = &mut self.step_clips[i];
        c.start = c.start.clamp(min_s, (max_e - MIN_CLIP_DUR).max(min_s));
        c.end = c.end.clamp(c.start + MIN_CLIP_DUR.min(max_e - c.start), max_e);
    }

    pub fn camera_clip_bounds(&self, i: usize) -> (f32, f32) {
        let min_s = if i > 0 {
            self.camera_clips[i - 1].end
        } else {
            0.0
        };
        let max_e = if i + 1 < self.camera_clips.len() {
            self.camera_clips[i + 1].start
        } else {
            self.duration
        };
        (min_s, max_e)
    }

    pub fn step_clip_bounds(&self, i: usize) -> (f32, f32) {
        let min_s = if i > 0 {
            self.step_clips[i - 1].end
        } else {
            0.0
        };
        let max_e = if i + 1 < self.step_clips.len() {
            self.step_clips[i + 1].start
        } else {
            self.duration
        };
        (min_s, max_e)
    }

    pub fn jump_to_prev_key(&mut self) {
        let eps = 0.005;
        let mut best: Option<f32> = None;
        let mut consider = |t: f32| {
            if t < self.playhead - eps {
                best = Some(best.map_or(t, |b| b.max(t)));
            }
        };
        for c in &self.camera_clips {
            consider(c.start);
            consider(c.end);
        }
        for c in &self.step_clips {
            consider(c.start);
            consider(c.end);
        }
        for k in &self.viewport_keys {
            consider(k.time);
        }
        for k in &self.visibility_keys {
            consider(k.time);
        }
        for c in &self.overlay_clips {
            consider(c.start);
            consider(c.end);
        }
        self.playhead = best.unwrap_or(0.0);
        self.is_playing = false;
        self.selected = None;
    }

    pub fn jump_to_next_key(&mut self) {
        let eps = 0.005;
        let mut best: Option<f32> = None;
        let mut consider = |t: f32| {
            if t > self.playhead + eps {
                best = Some(best.map_or(t, |b| b.min(t)));
            }
        };
        for c in &self.camera_clips {
            consider(c.start);
            consider(c.end);
        }
        for c in &self.step_clips {
            consider(c.start);
            consider(c.end);
        }
        for k in &self.viewport_keys {
            consider(k.time);
        }
        for k in &self.visibility_keys {
            consider(k.time);
        }
        for c in &self.overlay_clips {
            consider(c.start);
            consider(c.end);
        }
        self.playhead = best.unwrap_or(self.duration);
        self.is_playing = false;
        self.selected = None;
    }

    pub fn apply_camera_to(&self, cam: &mut OrbitCamera) {
        if let Some((orient, dist, tgt)) = self.evaluate_camera(self.playhead) {
            cam.orientation = orient;
            cam.distance = dist;
            cam.target = tgt;
            cam.pivot = None;
        }
    }

    /// Draw the bottom multi-track timeline editor panel contents.
    pub fn show_timeline_ui(
        &mut self,
        ui: &mut egui::Ui,
        cam: &OrbitCamera,
        has_solution: bool,
        piece_count: usize,
    ) -> TimelineActions {
        let mut actions = TimelineActions::default();

        // Top mini toolbar
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let bh = 24.0;
            if media_button(ui, MediaIcon::First, None, 24.0, bh, has_solution)
                .on_hover_text("Jump to start")
                .clicked()
            {
                self.playhead = 0.0;
                self.is_playing = false;
                self.selected = None;
            }
            if media_button(ui, MediaIcon::Prev, None, 24.0, bh, has_solution)
                .on_hover_text("Previous keyframe")
                .clicked()
            {
                self.jump_to_prev_key();
            }
            let (icon, tip) = if self.is_playing {
                (MediaIcon::Pause, "Pause (Space)")
            } else {
                (MediaIcon::Play, "Play movie (Space)")
            };
            if media_button(ui, icon, None, 34.0, bh, has_solution)
                .on_hover_text(tip)
                .clicked()
            {
                self.is_playing = !self.is_playing;
                self.selected = None;
                if self.is_playing && self.playhead >= self.duration - 0.01 {
                    self.playhead = 0.0;
                }
            }
            if media_button(ui, MediaIcon::Next, None, 24.0, bh, has_solution)
                .on_hover_text("Next keyframe")
                .clicked()
            {
                self.jump_to_next_key();
            }
            if media_button(ui, MediaIcon::Last, None, 24.0, bh, has_solution)
                .on_hover_text("Jump to end")
                .clicked()
            {
                self.playhead = self.duration;
                self.is_playing = false;
                self.selected = None;
            }

            ui.separator();
            ui.label(
                RichText::new(format!(
                    "{} / {}",
                    format_timecode(self.playhead),
                    format_timecode(self.duration)
                ))
                .monospace()
                .strong(),
            );

            ui.separator();
            if ui
                .add_enabled(has_solution, egui::Button::new("+ Cam"))
                .on_hover_text("Add a camera keyframe at the playhead")
                .clicked()
            {
                self.add_camera_point_at(self.playhead, cam);
                actions.camera_edited = true;
            }
            if ui
                .add_enabled(has_solution, egui::Button::new("+ View"))
                .on_hover_text("Snapshot current 3D viewport settings (explode, opacity, edges, material) at the playhead")
                .clicked()
            {
                actions.add_view_key = true;
            }
            if ui
                .add_enabled(has_solution, egui::Button::new("+ Vis"))
                .on_hover_text("Add a visibility keyframe (hide pieces/result or show all pieces grid) at the playhead")
                .clicked()
            {
                actions.add_vis_key = true;
            }
            if ui
                .add_enabled(has_solution, egui::Button::new("+ Text"))
                .on_hover_text("Add a puzzle title/info overlay clip at the playhead")
                .clicked()
            {
                actions.add_overlay = true;
            }

            if let Some((r0, r1)) = self.time_range {
                let span = (r1 - r0).max(0.0);
                if span >= 0.04 {
                    ui.separator();
                    let pal_tb = crate::theme::UiPalette::from_ui(ui);
                    ui.colored_label(
                        pal_tb.accent_border,
                        RichText::new(format!("{r0:.2}s–{r1:.2}s")).monospace(),
                    );
                    if ui
                        .button(format!("+ Insert {span:.2}s"))
                        .on_hover_text("Insert this much time at the start of the selection, shifting later clips forward")
                        .clicked()
                    {
                        self.insert_time(r0, span);
                    }
                    if ui
                        .button(format!("Delete {span:.2}s"))
                        .on_hover_text("Ripple-delete the selected time range and shift later clips earlier")
                        .clicked()
                    {
                        self.delete_time_range(r0, r1);
                    }
                    if ui
                        .button("×")
                        .on_hover_text("Clear time range selection")
                        .clicked()
                    {
                        self.time_range = None;
                    }
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(has_solution, egui::Button::new("Export…"))
                    .on_hover_text("Export movie to MP4, WebM, GIF, or PNG sequence")
                    .clicked()
                {
                    actions.open_export = true;
                }
                if ui
                    .add_enabled(has_solution, egui::Button::new("Rebuild…"))
                    .on_hover_text("Rebuild timeline with showcase presets, intro options, or spoiler-free mode")
                    .clicked()
                {
                    actions.open_rebuild = true;
                }
                ui.separator();
                ui.add_sized(
                    [68.0, 18.0],
                    egui::Slider::new(&mut self.zoom, 1.0..=12.0).show_value(false),
                )
                .on_hover_text(format!(
                    "Timeline zoom: {:.1}× (scroll wheel over timeline to zoom, Shift+scroll to pan)",
                    self.zoom
                ));
                ui.weak("Zoom");
            });
        });

        ui.add_space(4.0);

        if !has_solution {
            ui.centered_and_justified(|ui| {
                ui.weak("No solution available yet. Solve a puzzle or open a solved .puz file to build a movie timeline.");
            });
            return actions;
        }

        // 5-track geometry
        let label_w = 96.0;
        let ruler_h = 22.0;
        let cam_h = 32.0;
        let step_h = 32.0;
        let view_h = 28.0;
        let vis_h = 28.0;
        let ov_h = 28.0;
        let gap = 3.0;
        let total_h = ruler_h + cam_h + step_h + view_h + vis_h + ov_h + gap * 4.0 + 4.0;
        let full_w = ui.available_width().max(260.0);
        let timeline_vis_w = (full_w - label_w - 1.0).max(120.0);
        let content_w = (timeline_vis_w * self.zoom.max(1.0)).max(timeline_vis_w);
        let pad_x = 12.0;
        let usable_w = (content_w - pad_x * 2.0).max(40.0);

        let pal = crate::theme::UiPalette::from_ui(ui);
        let (outer_rect, _) = ui.allocate_exact_size(Vec2::new(full_w, total_h), Sense::hover());
        let p = ui.painter_at(outer_rect);

        p.rect_filled(outer_rect, 4.0, pal.timeline_bg);
        p.rect_stroke(
            outer_rect,
            4.0,
            Stroke::new(1.0, pal.timeline_border),
            StrokeKind::Inside,
        );

        let max_scroll = (content_w - timeline_vis_w).max(0.0);
        self.scroll_x = self.scroll_x.clamp(0.0, max_scroll);
        let scroll_x = self.scroll_x;

        let track_area = Rect::from_min_max(
            Pos2::new(outer_rect.left() + label_w, outer_rect.top()),
            outer_rect.max,
        );
        let ruler_rect = Rect::from_min_max(
            Pos2::new(track_area.left(), outer_rect.top()),
            Pos2::new(track_area.right(), outer_rect.top() + ruler_h),
        );
        let cam_rect = Rect::from_min_max(
            Pos2::new(track_area.left(), ruler_rect.bottom()),
            Pos2::new(track_area.right(), ruler_rect.bottom() + cam_h),
        );
        let step_rect = Rect::from_min_max(
            Pos2::new(track_area.left(), cam_rect.bottom() + gap),
            Pos2::new(track_area.right(), cam_rect.bottom() + gap + step_h),
        );
        let view_rect = Rect::from_min_max(
            Pos2::new(track_area.left(), step_rect.bottom() + gap),
            Pos2::new(track_area.right(), step_rect.bottom() + gap + view_h),
        );
        let vis_rect = Rect::from_min_max(
            Pos2::new(track_area.left(), view_rect.bottom() + gap),
            Pos2::new(track_area.right(), view_rect.bottom() + gap + vis_h),
        );
        let ov_rect = Rect::from_min_max(
            Pos2::new(track_area.left(), vis_rect.bottom() + gap),
            Pos2::new(track_area.right(), vis_rect.bottom() + gap + ov_h),
        );

        // Draw track header labels
        let font = egui::FontId::proportional(11.5);
        let small_font = egui::FontId::proportional(9.5);
        let headers = [
            (cam_rect, "Camera", pal.cam_accent),
            (step_rect, "Disassembly", pal.step_accent),
            (view_rect, "Viewport", pal.view_accent),
            (vis_rect, "Visibility", pal.vis_accent),
            (ov_rect, "Overlay", pal.overlay_accent),
        ];
        for (tr, name, accent) in headers {
            let hdr = Rect::from_min_max(
                Pos2::new(outer_rect.left(), tr.top()),
                Pos2::new(outer_rect.left() + label_w, tr.bottom()),
            );
            p.rect_filled(hdr, 0.0, pal.timeline_hdr_bg);
            p.rect_filled(
                Rect::from_min_max(hdr.min, Pos2::new(hdr.left() + 4.0, hdr.bottom())),
                0.0,
                accent,
            );
            p.text(
                Pos2::new(hdr.left() + 10.0, hdr.center().y),
                egui::Align2::LEFT_CENTER,
                name,
                font.clone(),
                pal.timeline_label,
            );
        }
        p.line_segment(
            [
                Pos2::new(track_area.left(), outer_rect.top()),
                Pos2::new(track_area.left(), outer_rect.bottom()),
            ],
            Stroke::new(1.0, pal.timeline_border),
        );

        let tp = ui.painter_at(track_area);
        tp.rect_filled(ruler_rect, 0.0, pal.timeline_ruler_bg);
        for tr in [cam_rect, step_rect, view_rect, vis_rect, ov_rect] {
            tp.rect_filled(tr, 0.0, pal.timeline_track_bg);
        }

        let dur = self.duration.max(0.5);
        let time_to_x = |t: f32| -> f32 {
            track_area.left() + pad_x + (t / dur) * usable_w - scroll_x
        };
        let x_to_time = |x: f32| -> f32 {
            let rel = (x - track_area.left() - pad_x + scroll_x) / usable_w;
            (rel * dur).clamp(0.0, dur)
        };

        // Ruler ticks & vertical grid lines
        let px_per_sec = usable_w / dur;
        let major_step = if px_per_sec >= 120.0 {
            0.5
        } else if px_per_sec >= 55.0 {
            1.0
        } else if px_per_sec >= 25.0 {
            2.0
        } else if px_per_sec >= 10.0 {
            5.0
        } else {
            10.0
        };
        let minor_step = major_step * 0.5;
        let mut t_tick = 0.0_f32;
        while t_tick <= dur + 0.001 {
            let x = time_to_x(t_tick);
            if x >= track_area.left() - 20.0 && x <= track_area.right() + 20.0 {
                tp.line_segment(
                    [
                        Pos2::new(x, ruler_rect.top() + 9.0),
                        Pos2::new(x, ruler_rect.bottom()),
                    ],
                    Stroke::new(1.0, pal.timeline_tick_major),
                );
                tp.line_segment(
                    [
                        Pos2::new(x, ruler_rect.bottom()),
                        Pos2::new(x, ov_rect.bottom()),
                    ],
                    Stroke::new(1.0, pal.timeline_grid_line),
                );
                tp.text(
                    Pos2::new(x + 3.0, ruler_rect.top() + 2.0),
                    egui::Align2::LEFT_TOP,
                    if major_step < 1.0 {
                        format!("{t_tick:.1}s")
                    } else {
                        format!("{t_tick:.0}s")
                    },
                    small_font.clone(),
                    pal.timeline_ruler_text,
                );
            }
            let mx = time_to_x(t_tick + minor_step);
            if t_tick + minor_step < dur && mx >= track_area.left() && mx <= track_area.right() {
                tp.line_segment(
                    [
                        Pos2::new(mx, ruler_rect.top() + 15.0),
                        Pos2::new(mx, ruler_rect.bottom()),
                    ],
                    Stroke::new(1.0, pal.timeline_tick_minor),
                );
            }
            t_tick += major_step;
        }

        // Interaction over timeline
        let resp = ui.interact(
            track_area,
            ui.scope_id().with("movie_timeline_interact"),
            Sense::click_and_drag(),
        );
        if resp.hovered() {
            let (sd, shift) = ui.input(|i| (i.smooth_scroll_delta, i.modifiers.shift));
            if sd.x.abs() > 0.1 && max_scroll > 0.0 {
                self.scroll_x = (self.scroll_x - sd.x).clamp(0.0, max_scroll);
            } else if shift && sd.y.abs() > 0.1 && max_scroll > 0.0 {
                self.scroll_x = (self.scroll_x - sd.y).clamp(0.0, max_scroll);
            } else if sd.y.abs() > 0.1 {
                let old_zoom = self.zoom.max(1.0);
                let factor = 1.12_f32.powf(sd.y / 30.0);
                let new_zoom = (old_zoom * factor).clamp(1.0, 12.0);
                if (new_zoom - old_zoom).abs() > 1e-4 {
                    let anchor_x = ui
                        .input(|i| i.pointer.hover_pos())
                        .map_or(track_area.center().x, |p| p.x);
                    let anchor_t = x_to_time(anchor_x);
                    self.zoom = new_zoom;
                    let new_content_w = (timeline_vis_w * new_zoom).max(timeline_vis_w);
                    let new_usable_w = (new_content_w - pad_x * 2.0).max(40.0);
                    let new_max_scroll = (new_content_w - timeline_vis_w).max(0.0);
                    let rel_px = anchor_x - track_area.left() - pad_x;
                    self.scroll_x = ((anchor_t / dur) * new_usable_w - rel_px)
                        .clamp(0.0, new_max_scroll);
                }
            }
        }

        let ptr = ui.input(|i| i.pointer.interact_pos());
        let hit_test = |pos: Pos2, tl: &MovieTimeline| -> Option<MovieSelection> {
            let r = 8.0;
            for (i, c) in tl.camera_clips.iter().enumerate() {
                if pos.distance(Pos2::new(time_to_x(c.start), cam_rect.center().y)) <= r {
                    return Some(MovieSelection::CameraStart(i));
                }
                if pos.distance(Pos2::new(time_to_x(c.end), cam_rect.center().y)) <= r {
                    return Some(MovieSelection::CameraEnd(i));
                }
            }
            for (i, c) in tl.step_clips.iter().enumerate() {
                if pos.distance(Pos2::new(time_to_x(c.start), step_rect.center().y)) <= r {
                    return Some(MovieSelection::StepStart(i));
                }
                if pos.distance(Pos2::new(time_to_x(c.end), step_rect.center().y)) <= r {
                    return Some(MovieSelection::StepEnd(i));
                }
            }
            for (i, k) in tl.viewport_keys.iter().enumerate() {
                if pos.distance(Pos2::new(time_to_x(k.time), view_rect.center().y)) <= r {
                    return Some(MovieSelection::ViewportKey(i));
                }
            }
            for (i, k) in tl.visibility_keys.iter().enumerate() {
                if pos.distance(Pos2::new(time_to_x(k.time), vis_rect.center().y)) <= r {
                    return Some(MovieSelection::VisibilityKey(i));
                }
            }
            for (i, c) in tl.overlay_clips.iter().enumerate() {
                if pos.distance(Pos2::new(time_to_x(c.start), ov_rect.center().y)) <= r {
                    return Some(MovieSelection::OverlayStart(i));
                }
                if pos.distance(Pos2::new(time_to_x(c.end), ov_rect.center().y)) <= r {
                    return Some(MovieSelection::OverlayEnd(i));
                }
            }
            // Clip bodies
            for (i, c) in tl.camera_clips.iter().enumerate() {
                let bar = Rect::from_min_max(
                    Pos2::new(time_to_x(c.start), cam_rect.top() + 5.0),
                    Pos2::new(time_to_x(c.end), cam_rect.bottom() - 5.0),
                );
                if bar.contains(pos) {
                    return Some(MovieSelection::CameraBody(i));
                }
            }
            for (i, c) in tl.step_clips.iter().enumerate() {
                let bar = Rect::from_min_max(
                    Pos2::new(time_to_x(c.start), step_rect.top() + 5.0),
                    Pos2::new(time_to_x(c.end), step_rect.bottom() - 5.0),
                );
                if bar.contains(pos) {
                    return Some(MovieSelection::StepBody(i));
                }
            }
            for (i, c) in tl.overlay_clips.iter().enumerate() {
                let bar = Rect::from_min_max(
                    Pos2::new(time_to_x(c.start), ov_rect.top() + 4.0),
                    Pos2::new(time_to_x(c.end), ov_rect.bottom() - 4.0),
                );
                if bar.contains(pos) {
                    return Some(MovieSelection::OverlayBody(i));
                }
            }
            None
        };

        // Double-click: delete diamond or add new clip/key on empty track
        if resp.double_clicked() {
            if let Some(pos) = ptr {
                match hit_test(pos, self) {
                    Some(MovieSelection::CameraStart(i) | MovieSelection::CameraEnd(i)) => {
                        self.delete_camera_clip(i);
                    }
                    Some(MovieSelection::StepStart(i) | MovieSelection::StepEnd(i)) => {
                        self.delete_step_clip(i);
                    }
                    Some(MovieSelection::ViewportKey(i)) if i < self.viewport_keys.len() => {
                        self.viewport_keys.remove(i);
                        self.selected = None;
                    }
                    Some(MovieSelection::VisibilityKey(i)) if i < self.visibility_keys.len() => {
                        self.visibility_keys.remove(i);
                        self.selected = None;
                    }
                    Some(MovieSelection::OverlayStart(i) | MovieSelection::OverlayEnd(i))
                        if i < self.overlay_clips.len() =>
                    {
                        self.overlay_clips.remove(i);
                        self.selected = None;
                    }
                    None if cam_rect.contains(pos) => {
                        self.add_camera_clip_at(x_to_time(pos.x), cam);
                        actions.camera_edited = true;
                    }
                    None if view_rect.contains(pos) => {
                        self.playhead = x_to_time(pos.x);
                        actions.add_view_key = true;
                    }
                    None if vis_rect.contains(pos) => {
                        self.playhead = x_to_time(pos.x);
                        actions.add_vis_key = true;
                    }
                    None if ov_rect.contains(pos) => {
                        self.playhead = x_to_time(pos.x);
                        actions.add_overlay = true;
                    }
                    _ => {}
                }
            }
        } else {
        let primary_pressed = ui.input(|i| i.pointer.primary_pressed());
        let (mod_shift, mod_ctrl_cmd) =
            ui.input(|i| (i.modifiers.shift, i.modifiers.command || i.modifiers.ctrl));
        let additive = mod_shift || mod_ctrl_cmd;

        if additive && primary_pressed && resp.is_pointer_button_down_on() {
            if let Some(pos) = ptr {
                if let Some(sel) = hit_test(pos, self) {
                    // Promote the existing single selection into multi_* on the first additive click.
                    if self.multi_cam.is_empty() && self.multi_step.is_empty() {
                        match self.selected {
                            Some(
                                MovieSelection::CameraStart(pi)
                                | MovieSelection::CameraEnd(pi)
                                | MovieSelection::CameraBody(pi),
                            ) if pi < self.camera_clips.len() => self.multi_cam.push(pi),
                            Some(
                                MovieSelection::StepStart(pi)
                                | MovieSelection::StepEnd(pi)
                                | MovieSelection::StepBody(pi),
                            ) if pi < self.step_clips.len() => self.multi_step.push(pi),
                            _ => {}
                        }
                    }
                    let prev_cam = match self.selected {
                        Some(
                            MovieSelection::CameraStart(pi)
                            | MovieSelection::CameraEnd(pi)
                            | MovieSelection::CameraBody(pi),
                        ) => Some(pi),
                        _ => None,
                    };
                    let prev_step = match self.selected {
                        Some(
                            MovieSelection::StepStart(pi)
                            | MovieSelection::StepEnd(pi)
                            | MovieSelection::StepBody(pi),
                        ) => Some(pi),
                        _ => None,
                    };
                    match sel {
                        MovieSelection::CameraStart(i)
                        | MovieSelection::CameraEnd(i)
                        | MovieSelection::CameraBody(i) => {
                            if mod_shift && !mod_ctrl_cmd {
                                if let Some(anchor) = prev_cam {
                                    let (lo, hi) = if anchor <= i { (anchor, i) } else { (i, anchor) };
                                    for idx in lo..=hi {
                                        if !self.multi_cam.contains(&idx) {
                                            self.multi_cam.push(idx);
                                        }
                                    }
                                } else if !self.multi_cam.contains(&i) {
                                    self.multi_cam.push(i);
                                }
                            } else if let Some(p) = self.multi_cam.iter().position(|&x| x == i) {
                                self.multi_cam.remove(p);
                            } else {
                                self.multi_cam.push(i);
                            }
                        }
                        MovieSelection::StepStart(i)
                        | MovieSelection::StepEnd(i)
                        | MovieSelection::StepBody(i) => {
                            if mod_shift && !mod_ctrl_cmd {
                                if let Some(anchor) = prev_step {
                                    let (lo, hi) = if anchor <= i { (anchor, i) } else { (i, anchor) };
                                    for idx in lo..=hi {
                                        if !self.multi_step.contains(&idx) {
                                            self.multi_step.push(idx);
                                        }
                                    }
                                } else if !self.multi_step.contains(&i) {
                                    self.multi_step.push(i);
                                }
                            } else if let Some(p) = self.multi_step.iter().position(|&x| x == i) {
                                self.multi_step.remove(p);
                            } else {
                                self.multi_step.push(i);
                            }
                        }
                        _ => {}
                    }
                    self.selected = Some(sel);
                    self.is_playing = false;
                }
            }
        } else if !additive && (resp.drag_started() || resp.clicked()) {
            if let Some(pos) = ptr {
                let stretch_rect = self.time_range.and_then(|(r0, r1)| {
                    if (r1 - r0) >= 0.04 {
                        let rx1 = time_to_x(r1);
                        let hw = 22.0;
                        let hh = ruler_rect.height().min(18.0);
                        Some(Rect::from_min_max(
                            Pos2::new(rx1 - hw, ruler_rect.top()),
                            Pos2::new(rx1, ruler_rect.top() + hh),
                        ))
                    } else {
                        None
                    }
                });
                if stretch_rect.is_some_and(|sr| sr.contains(pos)) && resp.drag_started() {
                    if let Some((r0, r1)) = self.time_range {
                        self.stretch_dragging = true;
                        self.stretch_orig_range = (r0, r1);
                        self.stretch_orig_dur = self.duration;
                        self.stretch_orig_cam =
                            self.camera_clips.iter().map(|c| (c.start, c.end)).collect();
                        self.stretch_orig_step =
                            self.step_clips.iter().map(|c| (c.start, c.end)).collect();
                        self.stretch_orig_view =
                            self.viewport_keys.iter().map(|k| k.time).collect();
                        self.stretch_orig_vis =
                            self.visibility_keys.iter().map(|k| k.time).collect();
                        self.stretch_orig_ov =
                            self.overlay_clips.iter().map(|c| (c.start, c.end)).collect();
                        self.is_playing = false;
                    }
                } else if let Some(sel) = hit_test(pos, self) {
                    {
                        self.multi_cam.clear();
                        self.multi_step.clear();
                        self.selected = Some(sel);
                        self.is_playing = false;
                        let (orig_start, orig_end) = match sel {
                            MovieSelection::CameraStart(i)
                            | MovieSelection::CameraEnd(i)
                            | MovieSelection::CameraBody(i) => {
                                (self.camera_clips[i].start, self.camera_clips[i].end)
                            }
                            MovieSelection::StepStart(i)
                            | MovieSelection::StepEnd(i)
                            | MovieSelection::StepBody(i) => {
                                (self.step_clips[i].start, self.step_clips[i].end)
                            }
                            MovieSelection::ViewportKey(i) => {
                                let t = self.viewport_keys[i].time;
                                (t, t)
                            }
                            MovieSelection::VisibilityKey(i) => {
                                let t = self.visibility_keys[i].time;
                                (t, t)
                            }
                            MovieSelection::OverlayStart(i)
                            | MovieSelection::OverlayEnd(i)
                            | MovieSelection::OverlayBody(i) => {
                                (self.overlay_clips[i].start, self.overlay_clips[i].end)
                            }
                        };
                        match sel {
                            MovieSelection::CameraStart(_)
                            | MovieSelection::StepStart(_)
                            | MovieSelection::ViewportKey(_)
                            | MovieSelection::VisibilityKey(_)
                            | MovieSelection::OverlayStart(_) => {
                                self.playhead = orig_start;
                            }
                            MovieSelection::CameraEnd(_)
                            | MovieSelection::StepEnd(_)
                            | MovieSelection::OverlayEnd(_) => {
                                self.playhead = orig_end;
                            }
                            _ => {}
                        }
                        if resp.drag_started() {
                            let joined_seam = match sel {
                                MovieSelection::CameraStart(i) => {
                                    i > 0
                                        && (self.camera_clips[i - 1].end
                                            - self.camera_clips[i].start)
                                            .abs()
                                            <= TOUCH_EPS
                                }
                                MovieSelection::CameraEnd(i) => {
                                    i + 1 < self.camera_clips.len()
                                        && (self.camera_clips[i].end
                                            - self.camera_clips[i + 1].start)
                                            .abs()
                                            <= TOUCH_EPS
                                }
                                _ => false,
                            };
                            self.drag = Some(DragState {
                                sel,
                                grab_time: x_to_time(pos.x),
                                orig_start,
                                orig_end,
                                joined_seam,
                            });
                        }
                    }
                } else {
                    // Dragging on the ruler header selects a time range (to insert/delete/stretch time);
                    // dragging on the playhead scrubs it; dragging on empty track space pans sideways.
                    let on_playhead = (pos.x - time_to_x(self.playhead)).abs() <= 10.0;
                    let t_click = x_to_time(pos.x);
                    if ruler_rect.contains(pos) && !on_playhead {
                        self.selected = None;
                        self.multi_cam.clear();
                        self.multi_step.clear();
                        self.playhead = t_click;
                        self.is_playing = false;
                        if resp.drag_started() {
                            self.ruler_dragging = true;
                            self.ruler_anchor = t_click;
                            self.time_range = Some((t_click, t_click));
                        } else {
                            self.time_range = None;
                        }
                    } else if on_playhead {
                        self.selected = None;
                        self.multi_cam.clear();
                        self.multi_step.clear();
                        self.playhead = t_click;
                        self.is_playing = false;
                        if resp.drag_started() {
                            self.scrubbing = true;
                        }
                    } else if resp.drag_started() {
                        self.pan_dragging = true;
                        self.pan_anchor_x = pos.x;
                        self.pan_orig_scroll_x = self.scroll_x;
                    } else if resp.clicked() {
                        self.selected = None;
                        self.multi_cam.clear();
                        self.multi_step.clear();
                        self.time_range = None;
                    }
                }
            }
        }
        }

        if resp.dragged() {
            if let Some(pos) = ptr {
                let nt = x_to_time(pos.x);
                if let Some(d) = self.drag {
                    match d.sel {
                        MovieSelection::CameraStart(i) if i < self.camera_clips.len() => {
                            if d.joined_seam && i > 0 {
                                let lo = self.camera_clips[i - 1].start + MIN_CLIP_DUR;
                                let hi = (self.camera_clips[i].end - MIN_CLIP_DUR).max(lo);
                                let new_t = nt.clamp(lo, hi);
                                self.camera_clips[i - 1].end = new_t;
                                self.camera_clips[i].start = new_t;
                                self.playhead = new_t;
                            } else {
                                let (min_s, _) = self.camera_clip_bounds(i);
                                let end_t = self.camera_clips[i].end;
                                let mut new_s = nt.clamp(min_s, (end_t - MIN_CLIP_DUR).max(min_s));
                                if i > 0
                                    && (new_s - self.camera_clips[i - 1].end).abs() <= SNAP_EPS
                                {
                                    new_s = self.camera_clips[i - 1].end;
                                    let shared = self.camera_clips[i - 1].end_pose;
                                    self.camera_clips[i].start_pose = shared;
                                }
                                self.camera_clips[i].start = new_s;
                                self.playhead = new_s;
                            }
                        }
                        MovieSelection::CameraEnd(i) if i < self.camera_clips.len() => {
                            if d.joined_seam && i + 1 < self.camera_clips.len() {
                                let lo = self.camera_clips[i].start + MIN_CLIP_DUR;
                                let hi = (self.camera_clips[i + 1].end - MIN_CLIP_DUR).max(lo);
                                let new_t = nt.clamp(lo, hi);
                                self.camera_clips[i].end = new_t;
                                self.camera_clips[i + 1].start = new_t;
                                self.playhead = new_t;
                            } else {
                                let (_, max_e) = self.camera_clip_bounds(i);
                                let start_t = self.camera_clips[i].start;
                                let mut new_e =
                                    nt.clamp((start_t + MIN_CLIP_DUR).min(max_e), max_e);
                                if i + 1 < self.camera_clips.len()
                                    && (new_e - self.camera_clips[i + 1].start).abs() <= SNAP_EPS
                                {
                                    new_e = self.camera_clips[i + 1].start;
                                    let shared = self.camera_clips[i].end_pose;
                                    self.camera_clips[i + 1].start_pose = shared;
                                }
                                self.camera_clips[i].end = new_e;
                                self.playhead = new_e;
                            }
                        }
                        MovieSelection::CameraBody(i) if i < self.camera_clips.len() => {
                            let (min_s, max_e) = self.camera_clip_bounds(i);
                            let len = (d.orig_end - d.orig_start).max(MIN_CLIP_DUR);
                            let delta = nt - d.grab_time;
                            let new_s =
                                (d.orig_start + delta).clamp(min_s, (max_e - len).max(min_s));
                            self.camera_clips[i].start = new_s;
                            self.camera_clips[i].end = (new_s + len).min(max_e);
                        }
                        MovieSelection::StepStart(i) if i < self.step_clips.len() => {
                            let (min_s, _) = self.step_clip_bounds(i);
                            let c = &mut self.step_clips[i];
                            c.start = nt.clamp(min_s, (c.end - MIN_CLIP_DUR).max(min_s));
                            self.playhead = c.start;
                        }
                        MovieSelection::StepEnd(i) if i < self.step_clips.len() => {
                            let (_, max_e) = self.step_clip_bounds(i);
                            let c = &mut self.step_clips[i];
                            c.end = nt.clamp((c.start + MIN_CLIP_DUR).min(max_e), max_e);
                            self.playhead = c.end;
                        }
                        MovieSelection::StepBody(i) if i < self.step_clips.len() => {
                            let (min_s, max_e) = self.step_clip_bounds(i);
                            let len = (d.orig_end - d.orig_start).max(MIN_CLIP_DUR);
                            let delta = nt - d.grab_time;
                            let new_s =
                                (d.orig_start + delta).clamp(min_s, (max_e - len).max(min_s));
                            self.step_clips[i].start = new_s;
                            self.step_clips[i].end = (new_s + len).min(max_e);
                        }
                        MovieSelection::ViewportKey(i) if i < self.viewport_keys.len() => {
                            self.viewport_keys[i].time = nt;
                            self.playhead = nt;
                        }
                        MovieSelection::VisibilityKey(i) if i < self.visibility_keys.len() => {
                            self.visibility_keys[i].time = nt;
                            self.playhead = nt;
                        }
                        MovieSelection::OverlayStart(i) if i < self.overlay_clips.len() => {
                            let end_t = self.overlay_clips[i].end;
                            let new_s = nt.clamp(0.0, (end_t - MIN_CLIP_DUR).max(0.0));
                            self.overlay_clips[i].start = new_s;
                            self.playhead = new_s;
                        }
                        MovieSelection::OverlayEnd(i) if i < self.overlay_clips.len() => {
                            let start_t = self.overlay_clips[i].start;
                            let new_e = nt.clamp(start_t + MIN_CLIP_DUR, self.duration);
                            self.overlay_clips[i].end = new_e;
                            self.playhead = new_e;
                        }
                        MovieSelection::OverlayBody(i) if i < self.overlay_clips.len() => {
                            let len = (d.orig_end - d.orig_start).max(MIN_CLIP_DUR);
                            let delta = nt - d.grab_time;
                            let new_s =
                                (d.orig_start + delta).clamp(0.0, (self.duration - len).max(0.0));
                            self.overlay_clips[i].start = new_s;
                            self.overlay_clips[i].end = (new_s + len).min(self.duration);
                        }
                        _ => {}
                    }
                } else if self.stretch_dragging {
                    let (r0, r1) = self.stretch_orig_range;
                    let orig_span = (r1 - r0).max(0.05);
                    let raw_t = ((pos.x - track_area.left() - pad_x + scroll_x) / usable_w)
                        * self.stretch_orig_dur.max(0.5);
                    let new_r1 = raw_t.max(r0 + 0.05);
                    let new_span = new_r1 - r0;
                    let delta = new_r1 - r1;
                    let map_t = |t: f32| -> f32 {
                        if t <= r0 {
                            t
                        } else if t >= r1 {
                            t + delta
                        } else {
                            r0 + (t - r0) * (new_span / orig_span)
                        }
                    };
                    for (c, &(os, oe)) in self.camera_clips.iter_mut().zip(&self.stretch_orig_cam) {
                        c.start = map_t(os);
                        c.end = map_t(oe).max(c.start + 0.02);
                    }
                    for (c, &(os, oe)) in self.step_clips.iter_mut().zip(&self.stretch_orig_step) {
                        c.start = map_t(os);
                        c.end = map_t(oe).max(c.start + 0.02);
                    }
                    for (k, &ot) in self.viewport_keys.iter_mut().zip(&self.stretch_orig_view) {
                        k.time = map_t(ot);
                    }
                    for (k, &ot) in self.visibility_keys.iter_mut().zip(&self.stretch_orig_vis) {
                        k.time = map_t(ot);
                    }
                    for (c, &(os, oe)) in self.overlay_clips.iter_mut().zip(&self.stretch_orig_ov) {
                        c.start = map_t(os);
                        c.end = map_t(oe).max(c.start + 0.02);
                    }
                    self.time_range = Some((r0, new_r1));
                    self.duration = (self.stretch_orig_dur + delta).max(new_r1).max(1.0);
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                } else if self.pan_dragging {
                    let dx = pos.x - self.pan_anchor_x;
                    self.scroll_x = (self.pan_orig_scroll_x - dx).clamp(0.0, max_scroll);
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                } else if self.ruler_dragging {
                    let a = self.ruler_anchor;
                    let (r0, r1) = if a <= nt { (a, nt) } else { (nt, a) };
                    self.time_range = Some((r0, r1));
                    self.playhead = nt;
                } else if self.scrubbing {
                    self.selected = None;
                    self.playhead = nt;
                }
            }
        }

        if resp.drag_stopped() {
            if let Some(d) = self.drag.take() {
                match d.sel {
                    MovieSelection::ViewportKey(_) => self.sort_viewport_keys(),
                    MovieSelection::VisibilityKey(_) => self.sort_visibility_keys(),
                    _ => {}
                }
            }
            if self.ruler_dragging {
                self.ruler_dragging = false;
                if let Some((r0, r1)) = self.time_range {
                    if (r1 - r0) < 0.05 {
                        self.time_range = None;
                    }
                }
            }
            self.scrubbing = false;
            self.pan_dragging = false;
            self.stretch_dragging = false;
        }

        // Draw selected time range highlight across ruler & all 5 tracks
        if let Some((r0, r1)) = self.time_range {
            if (r1 - r0) >= 0.04 {
                let rx0 = time_to_x(r0);
                let rx1 = time_to_x(r1);
                let ruler_sel = Rect::from_min_max(
                    Pos2::new(rx0, ruler_rect.top()),
                    Pos2::new(rx1, ruler_rect.bottom()),
                );
                let tracks_sel = Rect::from_min_max(
                    Pos2::new(rx0, ruler_rect.bottom()),
                    Pos2::new(rx1, ov_rect.bottom()),
                );
                tp.rect_filled(
                    ruler_sel,
                    0.0,
                    Color32::from_rgba_unmultiplied(
                        pal.accent_bg.r(),
                        pal.accent_bg.g(),
                        pal.accent_bg.b(),
                        160,
                    ),
                );
                tp.rect_filled(
                    tracks_sel,
                    0.0,
                    Color32::from_rgba_unmultiplied(
                        pal.accent_bg.r(),
                        pal.accent_bg.g(),
                        pal.accent_bg.b(),
                        42,
                    ),
                );
                tp.line_segment(
                    [Pos2::new(rx0, ruler_rect.top()), Pos2::new(rx0, ov_rect.bottom())],
                    Stroke::new(1.5, pal.accent_border),
                );
                tp.line_segment(
                    [Pos2::new(rx1, ruler_rect.top()), Pos2::new(rx1, ov_rect.bottom())],
                    Stroke::new(1.5, pal.accent_border),
                );
                if ruler_sel.width() >= 36.0 {
                    tp.text(
                        ruler_sel.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("{:.2}s", r1 - r0),
                        small_font.clone(),
                        pal.accent_fg,
                    );
                }
                // Small `<>` stretch/contract handle at the top-right corner of the selection.
                let hw = 22.0;
                let hh = ruler_rect.height().min(18.0);
                let stretch_rect = Rect::from_min_max(
                    Pos2::new(rx1 - hw, ruler_rect.top()),
                    Pos2::new(rx1, ruler_rect.top() + hh),
                );
                let hovered = self.stretch_dragging
                    || ptr.is_some_and(|pt| stretch_rect.contains(pt));
                let h_fill = if hovered {
                    pal.accent_border
                } else {
                    pal.accent_bg
                };
                tp.rect_filled(stretch_rect, 2.0, h_fill);
                tp.rect_stroke(
                    stretch_rect,
                    2.0,
                    Stroke::new(1.0, pal.accent_fg),
                    egui::StrokeKind::Inside,
                );
                tp.text(
                    stretch_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "<>",
                    small_font.clone(),
                    pal.accent_fg,
                );
                if hovered && !self.drag.is_some() && !self.pan_dragging {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                }
            }
        }

        // 1. Draw Camera clips
        let cam_color = pal.cam_accent;
        for (i, c) in self.camera_clips.iter().enumerate() {
            let x0 = time_to_x(c.start);
            let x1 = time_to_x(c.end);
            let body_sel = self.selected == Some(MovieSelection::CameraBody(i))
                || self.multi_cam.contains(&i);
            let s_sel = self.selected == Some(MovieSelection::CameraStart(i));
            let e_sel = self.selected == Some(MovieSelection::CameraEnd(i));
            let seg = Rect::from_min_max(
                Pos2::new(x0, cam_rect.top() + 6.0),
                Pos2::new(x1, cam_rect.bottom() - 6.0),
            );
            tp.rect_filled(
                seg,
                3.0,
                Color32::from_rgba_unmultiplied(
                    cam_color.r(),
                    cam_color.g(),
                    cam_color.b(),
                    if body_sel { 96 } else { 52 },
                ),
            );
            tp.rect_stroke(
                seg,
                3.0,
                if body_sel {
                    Stroke::new(2.0, pal.timeline_selection_stroke)
                } else {
                    Stroke::new(
                        1.0,
                        Color32::from_rgba_unmultiplied(
                            cam_color.r(),
                            cam_color.g(),
                            cam_color.b(),
                            145,
                        ),
                    )
                },
                StrokeKind::Inside,
            );
            if seg.width() >= 26.0 {
                tp.text(
                    seg.center(),
                    egui::Align2::CENTER_CENTER,
                    c.ease.short_label(),
                    small_font.clone(),
                    pal.timeline_cam_text,
                );
            }
            let joined_prev =
                i > 0 && (self.camera_clips[i - 1].end - c.start).abs() <= TOUCH_EPS;
            let joined_next = i + 1 < self.camera_clips.len()
                && (c.end - self.camera_clips[i + 1].start).abs() <= TOUCH_EPS;
            let prev_end_sel =
                joined_prev && self.selected == Some(MovieSelection::CameraEnd(i - 1));
            let s_merged_sel = s_sel || prev_end_sel;
            draw_diamond(
                &tp,
                Pos2::new(x0, cam_rect.center().y),
                if s_merged_sel { 6.8 } else { 5.2 },
                cam_color,
                s_merged_sel,
                pal.timeline_selection_stroke,
            );
            if !joined_next {
                draw_diamond(
                    &tp,
                    Pos2::new(x1, cam_rect.center().y),
                    if e_sel { 6.8 } else { 5.2 },
                    cam_color,
                    e_sel,
                    pal.timeline_selection_stroke,
                );
            }
        }

        // 2. Draw Disassembly clips
        let step_color = pal.step_accent;
        for (i, c) in self.step_clips.iter().enumerate() {
            let x0 = time_to_x(c.start);
            let x1 = time_to_x(c.end);
            let body_sel = self.selected == Some(MovieSelection::StepBody(i))
                || self.multi_step.contains(&i);
            let s_sel = self.selected == Some(MovieSelection::StepStart(i));
            let e_sel = self.selected == Some(MovieSelection::StepEnd(i));
            let seg = Rect::from_min_max(
                Pos2::new(x0, step_rect.top() + 6.0),
                Pos2::new(x1, step_rect.bottom() - 6.0),
            );
            tp.rect_filled(
                seg,
                3.0,
                Color32::from_rgba_unmultiplied(
                    step_color.r(),
                    step_color.g(),
                    step_color.b(),
                    if body_sel { 108 } else { 62 },
                ),
            );
            tp.rect_stroke(
                seg,
                3.0,
                if body_sel {
                    Stroke::new(2.0, pal.timeline_selection_stroke)
                } else {
                    Stroke::new(
                        1.0,
                        Color32::from_rgba_unmultiplied(
                            step_color.r(),
                            step_color.g(),
                            step_color.b(),
                            165,
                        ),
                    )
                },
                StrokeKind::Inside,
            );
            if seg.width() >= 32.0 {
                tp.text(
                    seg.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{:.0}->{:.0}", c.from_step, c.to_step),
                    small_font.clone(),
                    pal.timeline_step_text,
                );
            }
            draw_diamond(
                &tp,
                Pos2::new(x0, step_rect.center().y),
                if s_sel { 6.8 } else { 5.2 },
                step_color,
                s_sel,
                pal.timeline_selection_stroke,
            );
            draw_diamond(
                &tp,
                Pos2::new(x1, step_rect.center().y),
                if e_sel { 6.8 } else { 5.2 },
                step_color,
                e_sel,
                pal.timeline_selection_stroke,
            );
        }

        // 3. Draw Viewport keyframes & connecting spans
        let view_color = pal.view_accent;
        for w in self.viewport_keys.windows(2) {
            let x0 = time_to_x(w[0].time);
            let x1 = time_to_x(w[1].time);
            let bar = Rect::from_min_max(
                Pos2::new(x0, view_rect.top() + 8.0),
                Pos2::new(x1, view_rect.bottom() - 8.0),
            );
            tp.rect_filled(
                bar,
                2.0,
                Color32::from_rgba_unmultiplied(
                    view_color.r(),
                    view_color.g(),
                    view_color.b(),
                    45,
                ),
            );
        }
        for (i, k) in self.viewport_keys.iter().enumerate() {
            let x = time_to_x(k.time);
            let sel = self.selected == Some(MovieSelection::ViewportKey(i));
            draw_diamond(
                &tp,
                Pos2::new(x, view_rect.center().y),
                if sel { 6.8 } else { 5.2 },
                view_color,
                sel,
                pal.timeline_selection_stroke,
            );
            tp.text(
                Pos2::new(x + 8.0, view_rect.center().y),
                egui::Align2::LEFT_CENTER,
                k.summary_tag(),
                small_font.clone(),
                pal.timeline_view_text,
            );
        }

        // 4. Draw Visibility keyframes & spans
        let vis_color = pal.vis_accent;
        for (i, k) in self.visibility_keys.iter().enumerate() {
            let x0 = time_to_x(k.time);
            let x1 = if i + 1 < self.visibility_keys.len() {
                time_to_x(self.visibility_keys[i + 1].time)
            } else {
                time_to_x(self.duration)
            };
            let span = Rect::from_min_max(
                Pos2::new(x0, vis_rect.top() + 6.0),
                Pos2::new(x1, vis_rect.bottom() - 6.0),
            );
            let alpha = if k.show_pieces_grid { 72 } else { 32 };
            tp.rect_filled(
                span,
                2.0,
                Color32::from_rgba_unmultiplied(vis_color.r(), vis_color.g(), vis_color.b(), alpha),
            );
            if span.width() >= 40.0 {
                tp.text(
                    Pos2::new(x0 + 9.0, vis_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    k.summary_tag(piece_count),
                    small_font.clone(),
                    pal.timeline_vis_text,
                );
            }
            let sel = self.selected == Some(MovieSelection::VisibilityKey(i));
            draw_diamond(
                &tp,
                Pos2::new(x0, vis_rect.center().y),
                if sel { 6.8 } else { 5.2 },
                vis_color,
                sel,
                pal.timeline_selection_stroke,
            );
        }

        // 5. Draw Overlay clips (with subtle fade-in/out indicator ramps)
        let ov_color = pal.overlay_accent;
        for (i, c) in self.overlay_clips.iter().enumerate() {
            let x0 = time_to_x(c.start);
            let x1 = time_to_x(c.end);
            let body_sel = self.selected == Some(MovieSelection::OverlayBody(i));
            let s_sel = self.selected == Some(MovieSelection::OverlayStart(i));
            let e_sel = self.selected == Some(MovieSelection::OverlayEnd(i));
            let seg = Rect::from_min_max(
                Pos2::new(x0, ov_rect.top() + 5.0),
                Pos2::new(x1, ov_rect.bottom() - 5.0),
            );
            tp.rect_filled(
                seg,
                3.0,
                Color32::from_rgba_unmultiplied(
                    ov_color.r(),
                    ov_color.g(),
                    ov_color.b(),
                    if body_sel { 105 } else { 58 },
                ),
            );
            tp.rect_stroke(
                seg,
                3.0,
                if body_sel {
                    Stroke::new(2.0, pal.timeline_selection_stroke)
                } else {
                    Stroke::new(
                        1.0,
                        Color32::from_rgba_unmultiplied(
                            ov_color.r(),
                            ov_color.g(),
                            ov_color.b(),
                            165,
                        ),
                    )
                },
                StrokeKind::Inside,
            );
            // Fade-out visual diagonal line inside clip
            if c.fade_out > 0.05 && seg.width() > 12.0 {
                let fx = time_to_x((c.end - c.fade_out).max(c.start));
                tp.line_segment(
                    [Pos2::new(fx, seg.top() + 1.0), Pos2::new(x1, seg.bottom() - 1.0)],
                    Stroke::new(1.0, pal.timeline_overlay_text),
                );
            }
            if seg.width() >= 36.0 {
                let lbl = if c.title.is_empty() {
                    "Text".to_string()
                } else {
                    c.title.chars().take(18).collect()
                };
                tp.text(
                    seg.center(),
                    egui::Align2::CENTER_CENTER,
                    lbl,
                    small_font.clone(),
                    pal.timeline_overlay_text,
                );
            }
            draw_diamond(
                &tp,
                Pos2::new(x0, ov_rect.center().y),
                if s_sel { 6.5 } else { 4.8 },
                ov_color,
                s_sel,
                pal.timeline_selection_stroke,
            );
            draw_diamond(
                &tp,
                Pos2::new(x1, ov_rect.center().y),
                if e_sel { 6.5 } else { 4.8 },
                ov_color,
                e_sel,
                pal.timeline_selection_stroke,
            );
        }

        // Playhead line + cap across all 5 tracks
        let px = time_to_x(self.playhead);
        let ph_col = Color32::from_rgb(245, 82, 82);
        tp.line_segment(
            [Pos2::new(px, ruler_rect.top()), Pos2::new(px, ov_rect.bottom())],
            Stroke::new(2.0, ph_col),
        );
        tp.add(Shape::convex_polygon(
            vec![
                Pos2::new(px - 6.0, ruler_rect.top()),
                Pos2::new(px + 6.0, ruler_rect.top()),
                Pos2::new(px + 6.0, ruler_rect.top() + 7.0),
                Pos2::new(px, ruler_rect.top() + 13.0),
                Pos2::new(px - 6.0, ruler_rect.top() + 7.0),
            ],
            ph_col,
            Stroke::NONE,
        ));

        actions
    }
}

fn pose_angular_distance(a: &SavedCameraPose, b: &SavedCameraPose) -> f32 {
    let qa = quat_from_yaw_pitch(a.yaw(), a.pitch().clamp(-1.48, 1.48));
    let qb = quat_from_yaw_pitch(b.yaw(), b.pitch().clamp(-1.48, 1.48));
    let dot = (qa.s * qb.s + qa.v.x * qb.v.x + qa.v.y * qb.v.y + qa.v.z * qb.v.z)
        .abs()
        .clamp(0.0, 1.0);
    2.0 * dot.acos()
}

fn pose_target_dist(a: &SavedCameraPose, b: &SavedCameraPose) -> f32 {
    let ta = a.target();
    let tb = b.target();
    vec3(ta[0] - tb[0], ta[1] - tb[1], ta[2] - tb[2]).magnitude()
}

fn draw_diamond(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    color: Color32,
    selected: bool,
    selection_stroke: Color32,
) {
    let pts = vec![
        Pos2::new(center.x, center.y - r),
        Pos2::new(center.x + r, center.y),
        Pos2::new(center.x, center.y + r),
        Pos2::new(center.x - r, center.y),
    ];
    let stroke = if selected {
        Stroke::new(2.0, selection_stroke)
    } else {
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(0, 0, 0, 180))
    };
    painter.add(Shape::convex_polygon(pts, color, stroke));
}

pub fn draw_easing_preview(ui: &mut egui::Ui, ease: EaseType, size: Vec2) {
    let pal = crate::theme::UiPalette::from_ui(ui);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 3.0, pal.timeline_bg);
    p.rect_stroke(
        rect,
        3.0,
        Stroke::new(1.0, pal.timeline_border),
        StrokeKind::Inside,
    );
    let inner = rect.shrink(5.0);
    let samples = 24usize;
    let pts: Vec<Pos2> = (0..=samples)
        .map(|i| {
            let t = i as f32 / samples as f32;
            let y = ease.apply(t);
            Pos2::new(
                inner.left() + t * inner.width(),
                inner.bottom() - y * inner.height(),
            )
        })
        .collect();
    p.add(Shape::line(pts, Stroke::new(2.0, pal.timeline_curve)));
}

pub fn format_timecode(secs: f32) -> String {
    let secs = secs.max(0.0);
    let mins = (secs / 60.0).floor() as u32;
    let rem = secs - mins as f32 * 60.0;
    format!("{mins:02}:{rem:05.2}")
}

pub fn orbit_camera_to_saved_pose(cam: &OrbitCamera) -> SavedCameraPose {
    let (yaw, pitch) = cam.yaw_pitch();
    SavedCameraPose::from_f32(
        yaw,
        pitch.clamp(-1.48, 1.48),
        cam.distance.clamp(1.5, 120.0),
        [cam.target.x, cam.target.y, cam.target.z],
    )
}

/// Paint active movie overlays (and optional live step badge) directly over the live 3D viewport.
#[allow(clippy::too_many_arguments)]
pub fn paint_movie_overlays_egui(
    ui: &egui::Ui,
    viewport_rect: Rect,
    movie: &MovieTimeline,
    cur_step: f32,
    max_step: usize,
    hide_step_badge: bool,
) {
    let p = ui.painter_at(viewport_rect);
    let scale = (viewport_rect.height() / 720.0).clamp(0.55, 2.0);
    let margin = (24.0 * scale).round();

    let selected_ov = match movie.selected {
        Some(
            MovieSelection::OverlayStart(i)
            | MovieSelection::OverlayEnd(i)
            | MovieSelection::OverlayBody(i),
        ) => Some(i),
        _ => None,
    };

    for (idx, clip) in movie.overlay_clips.iter().enumerate() {
        let mut a = clip.alpha_at(movie.playhead);
        // When paused and editing a selected overlay while standing on its start/end edge,
        // keep a live preview visible even though fade-in/out starts at alpha 0.
        if !movie.is_playing
            && selected_ov == Some(idx)
            && movie.playhead >= clip.start - 0.02
            && movie.playhead <= clip.end + 0.02
        {
            a = a.max(0.95);
        }
        if a <= 0.005 {
            continue;
        }
        paint_single_overlay_egui(ui, &p, viewport_rect, clip, a, scale, margin);
    }

    if movie.step_badge.enabled && !hide_step_badge && max_step > 0 {
        let step_num = cur_step.round() as usize;
        let badge_text = if step_num == 0 {
            "Assembled".to_string()
        } else {
            format!("Move {step_num} / {max_step}")
        };
        let badge = OverlayClip {
            start: 0.0,
            end: movie.duration,
            fade_in: 0.0,
            fade_out: 0.0,
            title: badge_text,
            subtitle: String::new(),
            body: String::new(),
            position: movie.step_badge.position,
            font_size: movie.step_badge.font_size,
            font_family: movie.step_badge.font_family,
            text_color: movie.step_badge.text_color,
            bg_color: movie.step_badge.bg_color,
            show_backdrop: movie.step_badge.show_backdrop,
        };
        paint_single_overlay_egui(ui, &p, viewport_rect, &badge, 1.0, scale, margin);
    }
}

fn paint_single_overlay_egui(
    ui: &egui::Ui,
    painter: &egui::Painter,
    viewport_rect: Rect,
    clip: &OverlayClip,
    alpha: f32,
    scale: f32,
    margin: f32,
) {
    let title_sz = (clip.font_size * scale).clamp(10.0, 120.0);
    let sub_sz = (title_sz * 0.54).max(10.0);
    let body_sz = (title_sz * 0.46).max(9.5);
    let family = clip.font_family.to_family();

    let tc = Color32::from_rgba_unmultiplied(
        clip.text_color[0],
        clip.text_color[1],
        clip.text_color[2],
        ((clip.text_color[3] as f32) * alpha).round() as u8,
    );
    let sub_c = Color32::from_rgba_unmultiplied(
        clip.text_color[0],
        clip.text_color[1],
        clip.text_color[2],
        ((clip.text_color[3] as f32) * 0.82 * alpha).round() as u8,
    );
    let shadow_c = Color32::from_rgba_unmultiplied(0, 0, 0, (145.0 * alpha).round() as u8);

    let max_w = (viewport_rect.width() - margin * 2.0).max(100.0);
    // Use `Color32::PLACEHOLDER` so `painter.galley(..., color)` applies both shadow and text colors cleanly.
    let title_g = if !clip.title.is_empty() {
        Some(ui.fonts_mut(|f| {
            f.layout(
                clip.title.clone(),
                egui::FontId::new(title_sz, family.clone()),
                Color32::PLACEHOLDER,
                max_w,
            )
        }))
    } else {
        None
    };
    let sub_g = if !clip.subtitle.is_empty() {
        Some(ui.fonts_mut(|f| {
            f.layout(
                clip.subtitle.clone(),
                egui::FontId::new(sub_sz, family.clone()),
                Color32::PLACEHOLDER,
                max_w,
            )
        }))
    } else {
        None
    };
    let body_g = if !clip.body.is_empty() {
        Some(ui.fonts_mut(|f| {
            f.layout(
                clip.body.clone(),
                egui::FontId::new(body_sz, family.clone()),
                Color32::PLACEHOLDER,
                max_w,
            )
        }))
    } else {
        None
    };

    let pad_x = (14.0 * scale).round();
    let pad_y = (10.0 * scale).round();
    let line_gap = (4.0 * scale).round();

    let mut content_w = 0.0_f32;
    let mut content_h = 0.0_f32;
    let mut count = 0usize;
    for g in [&title_g, &sub_g, &body_g].into_iter().flatten() {
        content_w = content_w.max(g.size().x);
        if count > 0 {
            content_h += line_gap;
        }
        content_h += g.size().y;
        count += 1;
    }
    if count == 0 {
        return;
    }

    let box_sz = Vec2::new(content_w + pad_x * 2.0, content_h + pad_y * 2.0);
    let box_min = overlay_box_origin(viewport_rect, box_sz, clip.position, margin);
    let box_rect = Rect::from_min_size(box_min, box_sz);

    if clip.show_backdrop && clip.bg_color[3] > 0 {
        let bg = Color32::from_rgba_unmultiplied(
            clip.bg_color[0],
            clip.bg_color[1],
            clip.bg_color[2],
            ((clip.bg_color[3] as f32) * alpha).round() as u8,
        );
        painter.rect_filled(box_rect, (8.0 * scale).round(), bg);
    }

    let centered = matches!(
        clip.position,
        OverlayPosition::TopCenter | OverlayPosition::Center | OverlayPosition::BottomCenter
    );
    let mut y = box_rect.top() + pad_y;
    for (idx, g) in [&title_g, &sub_g, &body_g].into_iter().enumerate() {
        if let Some(gal) = g {
            let x = if centered {
                box_rect.center().x - gal.size().x * 0.5
            } else {
                box_rect.left() + pad_x
            };
            let col = if idx == 0 { tc } else { sub_c };
            let sh_off = (1.0 * scale).max(1.0);
            painter.galley(Pos2::new(x + sh_off, y + sh_off), gal.clone(), shadow_c);
            painter.galley(Pos2::new(x, y), gal.clone(), col);
            y += gal.size().y + line_gap;
        }
    }
}

fn overlay_box_origin(
    viewport_rect: Rect,
    box_sz: Vec2,
    pos: OverlayPosition,
    margin: f32,
) -> Pos2 {
    let x = match pos {
        OverlayPosition::TopLeft | OverlayPosition::BottomLeft => viewport_rect.left() + margin,
        OverlayPosition::TopCenter | OverlayPosition::Center | OverlayPosition::BottomCenter => {
            viewport_rect.center().x - box_sz.x * 0.5
        }
        OverlayPosition::TopRight | OverlayPosition::BottomRight => {
            viewport_rect.right() - margin - box_sz.x
        }
    };
    let y = match pos {
        OverlayPosition::TopLeft | OverlayPosition::TopCenter | OverlayPosition::TopRight => {
            viewport_rect.top() + margin
        }
        OverlayPosition::Center => viewport_rect.center().y - box_sz.y * 0.5,
        OverlayPosition::BottomLeft
        | OverlayPosition::BottomCenter
        | OverlayPosition::BottomRight => viewport_rect.bottom() - margin - box_sz.y,
    };
    Pos2::new(x, y)
}

/// Composite active overlays (and optional live step badge) directly into an exported RGBA frame.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments)]
pub fn composite_movie_overlays_rgba(
    ctx: &egui::Context,
    rgba: &mut [u8],
    width: u32,
    height: u32,
    movie: &MovieTimeline,
    cur_step: f32,
    max_step: usize,
    hide_step_badge: bool,
) {
    let mut active: Vec<(OverlayClip, f32)> = Vec::new();
    for c in &movie.overlay_clips {
        let a = c.alpha_at(movie.playhead);
        if a > 0.005 {
            active.push((c.clone(), a));
        }
    }
    if movie.step_badge.enabled && !hide_step_badge && max_step > 0 {
        let step_num = cur_step.round() as usize;
        let badge_text = if step_num == 0 {
            "Assembled".to_string()
        } else {
            format!("Move {step_num} / {max_step}")
        };
        active.push((
            OverlayClip {
                start: 0.0,
                end: movie.duration,
                fade_in: 0.0,
                fade_out: 0.0,
                title: badge_text,
                subtitle: String::new(),
                body: String::new(),
                position: movie.step_badge.position,
                font_size: movie.step_badge.font_size,
                font_family: movie.step_badge.font_family,
                text_color: movie.step_badge.text_color,
                bg_color: movie.step_badge.bg_color,
                show_backdrop: movie.step_badge.show_backdrop,
            },
            1.0,
        ));
    }
    if active.is_empty() {
        return;
    }

    let vp = Rect::from_min_size(Pos2::ZERO, Vec2::new(width as f32, height as f32));
    let scale = (height as f32 / 720.0).clamp(0.5, 4.0);
    let margin = (24.0 * scale).round();

    ctx.fonts_mut(|fonts| {
        for (clip, alpha) in &active {
            let title_sz = (clip.font_size * scale).clamp(10.0, 220.0);
            let sub_sz = (title_sz * 0.54).max(10.0);
            let body_sz = (title_sz * 0.46).max(9.5);
            let family = clip.font_family.to_family();
            let max_w = (width as f32 - margin * 2.0).max(100.0);

            let mut galleys = Vec::new();
            if !clip.title.is_empty() {
                let g = fonts.layout(
                    clip.title.clone(),
                    egui::FontId::new(title_sz, family.clone()),
                    Color32::WHITE,
                    max_w,
                );
                galleys.push((g, 1.0_f32));
            }
            if !clip.subtitle.is_empty() {
                let g = fonts.layout(
                    clip.subtitle.clone(),
                    egui::FontId::new(sub_sz, family.clone()),
                    Color32::WHITE,
                    max_w,
                );
                galleys.push((g, 0.82_f32));
            }
            if !clip.body.is_empty() {
                let g = fonts.layout(
                    clip.body.clone(),
                    egui::FontId::new(body_sz, family.clone()),
                    Color32::WHITE,
                    max_w,
                );
                galleys.push((g, 0.82_f32));
            }
            if galleys.is_empty() {
                continue;
            }

            let pad_x = (14.0 * scale).round();
            let pad_y = (10.0 * scale).round();
            let line_gap = (4.0 * scale).round();
            let mut content_w = 0.0_f32;
            let mut content_h = 0.0_f32;
            for (idx, (g, _)) in galleys.iter().enumerate() {
                content_w = content_w.max(g.size().x);
                if idx > 0 {
                    content_h += line_gap;
                }
                content_h += g.size().y;
            }
            let box_sz = Vec2::new(content_w + pad_x * 2.0, content_h + pad_y * 2.0);
            let box_min = overlay_box_origin(vp, box_sz, clip.position, margin);
            let box_rect = Rect::from_min_size(box_min, box_sz);

            if clip.show_backdrop && clip.bg_color[3] > 0 {
                let bg = [
                    clip.bg_color[0],
                    clip.bg_color[1],
                    clip.bg_color[2],
                    ((clip.bg_color[3] as f32) * alpha).round() as u8,
                ];
                blend_rounded_rect_rgba(rgba, width, height, box_rect, (8.0 * scale).round(), bg);
            }

            let atlas = fonts.image();
            let atlas_w = atlas.resolution()[0];
            let atlas_h = atlas.resolution()[1];
            let atlas_pixels = atlas.pixels();
            let centered = matches!(
                clip.position,
                OverlayPosition::TopCenter
                    | OverlayPosition::Center
                    | OverlayPosition::BottomCenter
            );
            let mut y = box_rect.top() + pad_y;
            let shadow_col = [0u8, 0, 0, (170.0 * alpha).round() as u8];
            for (g, sub_mul) in &galleys {
                let x = if centered {
                    box_rect.center().x - g.size().x * 0.5
                } else {
                    box_rect.left() + pad_x
                };
                let text_col = [
                    clip.text_color[0],
                    clip.text_color[1],
                    clip.text_color[2],
                    ((clip.text_color[3] as f32) * sub_mul * alpha).round() as u8,
                ];
                blit_galley_rgba(
                    rgba,
                    width,
                    height,
                    atlas_pixels,
                    atlas_w,
                    atlas_h,
                    g,
                    x + 1.5 * scale,
                    y + 1.5 * scale,
                    shadow_col,
                );
                blit_galley_rgba(
                    rgba,
                    width,
                    height,
                    atlas_pixels,
                    atlas_w,
                    atlas_h,
                    g,
                    x,
                    y,
                    text_col,
                );
                y += g.size().y + line_gap;
            }
        }
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn blend_pixel(rgba: &mut [u8], idx: usize, sr: u8, sg: u8, sb: u8, sa: u8) {
    if sa == 0 || idx + 3 >= rgba.len() {
        return;
    }
    let a = sa as f32 / 255.0;
    let inv = 1.0 - a;
    rgba[idx] = (sr as f32 * a + rgba[idx] as f32 * inv).round() as u8;
    rgba[idx + 1] = (sg as f32 * a + rgba[idx + 1] as f32 * inv).round() as u8;
    rgba[idx + 2] = (sb as f32 * a + rgba[idx + 2] as f32 * inv).round() as u8;
    rgba[idx + 3] = 255;
}

#[cfg(not(target_arch = "wasm32"))]
fn blend_rounded_rect_rgba(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    rect: Rect,
    radius: f32,
    color: [u8; 4],
) {
    let x0 = (rect.left().floor() as i32).max(0) as u32;
    let y0 = (rect.top().floor() as i32).max(0) as u32;
    let x1 = (rect.right().ceil() as i32).clamp(0, width as i32) as u32;
    let y1 = (rect.bottom().ceil() as i32).clamp(0, height as i32) as u32;
    let r = radius.min(rect.width() * 0.5).min(rect.height() * 0.5);
    for py in y0..y1 {
        let fy = py as f32 + 0.5;
        let dy = if fy < rect.top() + r {
            rect.top() + r - fy
        } else if fy > rect.bottom() - r {
            fy - (rect.bottom() - r)
        } else {
            0.0
        };
        for px in x0..x1 {
            let fx = px as f32 + 0.5;
            let dx = if fx < rect.left() + r {
                rect.left() + r - fx
            } else if fx > rect.right() - r {
                fx - (rect.right() - r)
            } else {
                0.0
            };
            if dx > 0.0 && dy > 0.0 && dx * dx + dy * dy > r * r {
                continue;
            }
            let idx = ((py * width + px) * 4) as usize;
            blend_pixel(rgba, idx, color[0], color[1], color[2], color[3]);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments)]
fn blit_galley_rgba(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    atlas: &[Color32],
    atlas_w: usize,
    atlas_h: usize,
    galley: &egui::Galley,
    origin_x: f32,
    origin_y: f32,
    color: [u8; 4],
) {
    let ppp = galley.pixels_per_point.max(1e-3);
    for row in &galley.rows {
        let rx = origin_x + row.pos.x;
        let ry = origin_y + row.pos.y;
        for g in &row.glyphs {
            let uv = g.uv_rect;
            if uv.size.x <= 0.0 || uv.size.y <= 0.0 {
                continue;
            }
            let gx = rx + g.pos.x + uv.offset.x;
            let gy = ry + g.pos.y + uv.offset.y;
            let gw = uv.size.x;
            let gh = uv.size.y;
            let dst_x0 = (gx.floor() as i32).max(0) as u32;
            let dst_y0 = (gy.floor() as i32).max(0) as u32;
            let dst_x1 = ((gx + gw).ceil() as i32).clamp(0, width as i32) as u32;
            let dst_y1 = ((gy + gh).ceil() as i32).clamp(0, height as i32) as u32;
            let u_min = uv.min[0] as f32;
            let v_min = uv.min[1] as f32;
            let u_span = (uv.max[0] as f32 - u_min).max(0.0);
            let v_span = (uv.max[1] as f32 - v_min).max(0.0);
            let _ = ppp;
            for py in dst_y0..dst_y1 {
                let tv = ((py as f32 + 0.5 - gy) / gh).clamp(0.0, 1.0);
                let ay = ((v_min + tv * v_span) as usize).min(atlas_h.saturating_sub(1));
                for px in dst_x0..dst_x1 {
                    let tu = ((px as f32 + 0.5 - gx) / gw).clamp(0.0, 1.0);
                    let ax = ((u_min + tu * u_span) as usize).min(atlas_w.saturating_sub(1));
                    let cov = atlas[ay * atlas_w + ax].a();
                    if cov == 0 {
                        continue;
                    }
                    let eff_a = ((cov as u32 * color[3] as u32) / 255) as u8;
                    let idx = ((py * width + px) * 4) as usize;
                    blend_pixel(rgba, idx, color[0], color[1], color[2], eff_a);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ease_curves_endpoints_and_monotonicity() {
        for ease in EaseType::ALL {
            assert!((ease.apply(0.0) - 0.0).abs() < 1e-6);
            assert!((ease.apply(1.0) - 1.0).abs() < 1e-6);
        }
        assert!((EaseType::Linear.apply(0.5) - 0.5).abs() < 1e-6);
        assert!(EaseType::EaseIn.apply(0.5) < 0.5);
        assert!(EaseType::EaseOut.apply(0.5) > 0.5);
        assert!((EaseType::EaseInOut.apply(0.5) - 0.5).abs() < 1e-6);
        assert_eq!(EaseType::Step.apply(0.99), 0.0);
    }

    #[test]
    fn step_clips_hold_value_in_gaps_and_clamp_strictly() {
        let mut tl = MovieTimeline::default();
        tl.duration = 10.0;
        tl.step_clips = vec![
            DisassemblyClip {
                start: 1.0,
                end: 3.0,
                from_step: 0.0,
                to_step: 2.0,
                ease: EaseType::Linear,
            },
            DisassemblyClip {
                start: 5.0,
                end: 7.0,
                from_step: 2.0,
                to_step: 4.0,
                ease: EaseType::EaseIn,
            },
        ];
        assert!((tl.evaluate_step(0.0) - 0.0).abs() < 1e-5);
        assert!((tl.evaluate_step(2.0) - 1.0).abs() < 1e-5);
        assert!((tl.evaluate_step(4.0) - 2.0).abs() < 1e-5);
        assert!((tl.evaluate_step(6.0) - 2.5).abs() < 1e-5);
        assert!((tl.evaluate_step(9.0) - 4.0).abs() < 1e-5);
        tl.step_clips[0].end = 6.0;
        tl.clamp_step_clip(0);
        assert!((tl.step_clips[0].end - 5.0).abs() < 1e-5);
    }

    #[test]
    fn overlay_fade_in_and_out() {
        let ov = OverlayClip {
            start: 1.0,
            end: 5.0,
            fade_in: 1.0,
            fade_out: 1.0,
            title: "Test".into(),
            subtitle: String::new(),
            body: String::new(),
            position: OverlayPosition::BottomLeft,
            font_size: 28.0,
            font_family: OverlayFont::Sans,
            text_color: [255, 255, 255, 255],
            bg_color: [0, 0, 0, 160],
            show_backdrop: true,
        };
        assert_eq!(ov.alpha_at(0.5), 0.0);
        assert!(ov.alpha_at(1.5) > 0.5);
        assert!((ov.alpha_at(3.0) - 1.0).abs() < 1e-5);
        assert!(ov.alpha_at(4.5) > 0.0 && ov.alpha_at(4.5) < 0.5);
        assert_eq!(ov.alpha_at(5.5), 0.0);
    }

    #[test]
    fn insert_and_delete_time_range_ripples_all_tracks() {
        let mut tl = MovieTimeline {
            duration: 10.0,
            step_clips: vec![DisassemblyClip {
                start: 2.0,
                end: 4.0,
                from_step: 0.0,
                to_step: 1.0,
                ease: EaseType::Linear,
            }],
            viewport_keys: vec![ViewportKey::from_options(3.0, &VoxelRenderOptions::default())],
            visibility_keys: vec![VisibilityKey::all_visible(5.0, false)],
            ..Default::default()
        };
        tl.insert_time(2.0, 1.5);
        assert!((tl.duration - 11.5).abs() < 1e-4);
        assert!((tl.step_clips[0].start - 3.5).abs() < 1e-4);
        assert!((tl.step_clips[0].end - 5.5).abs() < 1e-4);
        assert!((tl.viewport_keys[0].time - 4.5).abs() < 1e-4);
        assert!((tl.visibility_keys[0].time - 6.5).abs() < 1e-4);

        tl.delete_time_range(2.0, 3.5);
        assert!((tl.duration - 10.0).abs() < 1e-4);
        assert!((tl.step_clips[0].start - 2.0).abs() < 1e-4);
        assert!((tl.viewport_keys[0].time - 3.0).abs() < 1e-4);
        assert!((tl.visibility_keys[0].time - 5.0).abs() < 1e-4);
    }
}
