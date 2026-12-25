use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Vec2};
use puzzlesolver_core::{
    PuzzleSolution, SavedCameraClip, SavedCameraPose, SavedMovieData, SavedStepClip,
};
use three_d::{vec3, InnerSpace, Quat, Vec3};

use crate::icons::{media_button, MediaIcon};
use crate::renderer_3d::{quat_from_yaw_pitch, OrbitCamera};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovieSelection {
    CameraStart(usize),
    CameraEnd(usize),
    CameraBody(usize),
    StepStart(usize),
    StepEnd(usize),
    StepBody(usize),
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

pub struct TimelineActions {
    pub open_export: bool,
    pub camera_edited: bool,
}

pub struct MovieTimeline {
    pub source_solution_idx: Option<usize>,
    pub duration: f32,
    pub playhead: f32,
    pub is_playing: bool,
    pub looping: bool,
    pub speed: f32,
    pub camera_clips: Vec<CameraClip>,
    pub step_clips: Vec<DisassemblyClip>,
    pub selected: Option<MovieSelection>,
    pub multi_cam: Vec<usize>,
    pub multi_step: Vec<usize>,
    drag: Option<DragState>,
    scrubbing: bool,
    pub zoom: f32,
    pub scroll_x: f32,
}

impl Default for MovieTimeline {
    fn default() -> Self {
        Self {
            source_solution_idx: None,
            duration: 4.0,
            playhead: 0.0,
            is_playing: false,
            looping: true,
            speed: 1.0,
            camera_clips: Vec::new(),
            step_clips: Vec::new(),
            selected: None,
            multi_cam: Vec::new(),
            multi_step: Vec::new(),
            drag: None,
            scrubbing: false,
            zoom: 1.0,
            scroll_x: 0.0,
        }
    }
}

impl MovieTimeline {
    pub fn is_empty(&self) -> bool {
        self.camera_clips.is_empty() && self.step_clips.is_empty()
    }

    pub fn clear(&mut self) {
        self.source_solution_idx = None;
        self.camera_clips.clear();
        self.step_clips.clear();
        self.selected = None;
        self.multi_cam.clear();
        self.multi_step.clear();
        self.drag = None;
        self.scrubbing = false;
        self.playhead = 0.0;
        self.is_playing = false;
        self.duration = 4.0;
    }

    pub fn to_saved_data(&self) -> SavedMovieData {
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
        }
    }

    pub fn load_from_saved(&mut self, sol_idx: usize, data: &SavedMovieData) {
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
        self.selected = None;
        self.multi_cam.clear();
        self.multi_step.clear();
        self.drag = None;
        self.scrubbing = false;
        self.playhead = 0.0;
        self.is_playing = false;
    }

    pub fn multi_select_count(&self) -> usize {
        self.multi_cam.len() + self.multi_step.len()
    }

    /// Populate non-overlapping camera and disassembly clips automatically from a solution.
    /// Leaves a clean gap on the camera track during each piece slide, and a clean gap on the
    /// disassembly track during each camera glide.
    pub fn populate_from_solution<F>(
        &mut self,
        sol_idx: usize,
        sol: &PuzzleSolution,
        default_distance: f32,
        compute_pose: F,
    ) where
        F: Fn(&PuzzleSolution, usize, f32) -> SavedCameraPose,
    {
        self.camera_clips.clear();
        self.step_clips.clear();
        self.source_solution_idx = Some(sol_idx);
        self.selected = None;
        self.multi_cam.clear();
        self.multi_step.clear();
        self.drag = None;
        self.scrubbing = false;
        self.playhead = 0.0;
        self.is_playing = false;

        let max_step = sol.positions.len().saturating_sub(1);
        let mut prev_pose = sol
            .shifts
            .first()
            .and_then(|s| s.camera)
            .unwrap_or_else(|| compute_pose(sol, 0, default_distance));

        let cam_seg = 0.85_f32;
        let move_seg = 1.0_f32;
        let mut t = 0.0_f32;

        if max_step == 0 {
            self.camera_clips.push(CameraClip {
                start: 0.0,
                end: 1.0,
                start_pose: prev_pose,
                end_pose: prev_pose,
                ease: EaseType::EaseInOut,
            });
            self.duration = 2.0;
            return;
        }

        for s in 1..=max_step {
            let next_pose = sol
                .shifts
                .get(s)
                .and_then(|sh| sh.camera)
                .unwrap_or_else(|| compute_pose(sol, s, default_distance));
            let t_cam = t + cam_seg;
            self.camera_clips.push(CameraClip {
                start: t,
                end: t_cam,
                start_pose: prev_pose,
                end_pose: next_pose,
                ease: EaseType::EaseInOut,
            });
            let t_end = t_cam + move_seg;
            self.step_clips.push(DisassemblyClip {
                start: t_cam,
                end: t_end,
                from_step: (s - 1) as f32,
                to_step: s as f32,
                ease: EaseType::EaseInOut,
            });
            prev_pose = next_pose;
            t = t_end;
        }

        self.duration = (t + 0.75).max(2.0);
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
        // In a gap after a clip or past the last clip: hold the preceding clip's `to_step`.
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
    /// Holds still during gaps between camera clips.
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
        // In a gap after a clip or past the last clip: hold the preceding clip's `end_pose`.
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

    /// Save the live 3D camera into the currently selected camera keyframe point (if any).
    /// When the selected point shares a seam with an adjacent clip, both clips receive the same pose.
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

    /// Add a single camera keyframe point at `time`:
    /// - If `time` is strictly inside a camera clip, splits it into two joined clips sharing the pose.
    /// - If `time` is in a gap, inserts a single joined segment to `time` ending at the current view.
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

        // In a gap or near an existing point: reuse `add_camera_clip_at`.
        self.add_camera_clip_at(time, cam);
    }

    /// Add a camera clip inside the gap containing `time` (or update the selected camera point).
    pub fn add_camera_clip_at(&mut self, time: f32, cam: &OrbitCamera) {
        let time = time.clamp(0.0, self.duration.max(MIN_CLIP_DUR));
        let cur_pose = orbit_camera_to_saved_pose(cam);

        // Find the insertion index where `clip.start > time`.
        let idx = self.camera_clips.partition_point(|c| c.start <= time);
        // Check if `time` lands inside the previous clip.
        if idx > 0 && time <= self.camera_clips[idx - 1].end {
            // Split isn't requested — update the closer endpoint of this clip and select it.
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
                if self.step_clips.len() > 1 && i < self.step_clips.len() {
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
            ) if self.step_clips.len() > 1 && i < self.step_clips.len() => {
                self.step_clips.remove(i);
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
        if self.step_clips.len() > 1 && i < self.step_clips.len() {
            self.step_clips.remove(i);
            self.selected = None;
            true
        } else {
            false
        }
    }

    /// Strictly clamp `camera_clips[i]` bounds against its neighbors without shifting other clips.
    pub fn clamp_camera_clip(&mut self, i: usize) {
        if i >= self.camera_clips.len() {
            return;
        }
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
        let c = &mut self.camera_clips[i];
        c.start = c.start.clamp(min_s, (max_e - MIN_CLIP_DUR).max(min_s));
        c.end = c.end.clamp(c.start + MIN_CLIP_DUR.min(max_e - c.start), max_e);
    }

    /// Strictly clamp `step_clips[i]` bounds against its neighbors without shifting other clips.
    pub fn clamp_step_clip(&mut self, i: usize) {
        if i >= self.step_clips.len() {
            return;
        }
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
        for c in &self.camera_clips {
            for t in [c.start, c.end] {
                if t < self.playhead - eps {
                    best = Some(best.map_or(t, |b| b.max(t)));
                }
            }
        }
        for c in &self.step_clips {
            for t in [c.start, c.end] {
                if t < self.playhead - eps {
                    best = Some(best.map_or(t, |b| b.max(t)));
                }
            }
        }
        self.playhead = best.unwrap_or(0.0);
        self.is_playing = false;
        self.selected = None;
    }

    pub fn jump_to_next_key(&mut self) {
        let eps = 0.005;
        let mut best: Option<f32> = None;
        for c in &self.camera_clips {
            for t in [c.start, c.end] {
                if t > self.playhead + eps {
                    best = Some(best.map_or(t, |b| b.min(t)));
                }
            }
        }
        for c in &self.step_clips {
            for t in [c.start, c.end] {
                if t > self.playhead + eps {
                    best = Some(best.map_or(t, |b| b.min(t)));
                }
            }
        }
        self.playhead = best.unwrap_or(self.duration);
        self.is_playing = false;
        self.selected = None;
    }

    /// Apply current timeline camera pose to `cam` if any camera clip exists.
    pub fn apply_camera_to(&self, cam: &mut OrbitCamera) {
        if let Some((orient, dist, tgt)) = self.evaluate_camera(self.playhead) {
            cam.orientation = orient;
            cam.distance = dist;
            cam.target = tgt;
            cam.pivot = None;
        }
    }

    /// Draw the bottom timeline editor panel contents.
    pub fn show_timeline_ui(
        &mut self,
        ui: &mut egui::Ui,
        cam: &OrbitCamera,
        has_solution: bool,
    ) -> TimelineActions {
        let mut actions = TimelineActions {
            open_export: false,
            camera_edited: false,
        };

        // Top mini toolbar (no Rebuild or + Step Key)
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let bh = 24.0;
            if media_button(ui, MediaIcon::First, None, 26.0, bh, has_solution)
                .on_hover_text("Jump to start")
                .clicked()
            {
                self.playhead = 0.0;
                self.is_playing = false;
                self.selected = None;
            }
            if media_button(ui, MediaIcon::Prev, None, 26.0, bh, has_solution)
                .on_hover_text("Previous keyframe")
                .clicked()
            {
                self.jump_to_prev_key();
            }
            let (icon, tip) = if self.is_playing {
                (MediaIcon::Pause, "Pause")
            } else {
                (MediaIcon::Play, "Play movie")
            };
            if media_button(ui, icon, None, 38.0, bh, has_solution)
                .on_hover_text(tip)
                .clicked()
            {
                self.is_playing = !self.is_playing;
                self.selected = None;
                if self.is_playing && self.playhead >= self.duration - 0.01 {
                    self.playhead = 0.0;
                }
            }
            if media_button(ui, MediaIcon::Next, None, 26.0, bh, has_solution)
                .on_hover_text("Next keyframe")
                .clicked()
            {
                self.jump_to_next_key();
            }
            if media_button(ui, MediaIcon::Last, None, 26.0, bh, has_solution)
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
                .add_enabled(has_solution, egui::Button::new("+ Cam Key"))
                .on_hover_text(
                    "Add a single camera point at the playhead (splits the clip under the playhead)",
                )
                .clicked()
            {
                self.add_camera_point_at(self.playhead, cam);
                actions.camera_edited = true;
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(has_solution, egui::Button::new("Export…"))
                    .on_hover_text("Export movie to MP4, WebM, GIF, or PNG sequence")
                    .clicked()
                {
                    actions.open_export = true;
                }
                ui.separator();
                ui.add_sized(
                    [72.0, 18.0],
                    egui::Slider::new(&mut self.zoom, 1.0..=5.0).show_value(false),
                )
                .on_hover_text(format!("Timeline zoom: {:.1}×", self.zoom));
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

        // Track geometry
        let label_w = 104.0;
        let ruler_h = 24.0;
        let track_h = 42.0;
        let track_gap = 4.0;
        let total_h = ruler_h + track_h * 2.0 + track_gap + 6.0;
        let full_w = ui.available_width().max(260.0);
        let timeline_vis_w = (full_w - label_w - 1.0).max(120.0);
        let content_w = (timeline_vis_w * self.zoom.max(1.0)).max(timeline_vis_w);
        let pad_x = 12.0;
        let usable_w = (content_w - pad_x * 2.0).max(40.0);

        let pal = crate::theme::UiPalette::from_ui(ui);
        let (outer_rect, _) = ui.allocate_exact_size(Vec2::new(full_w, total_h), Sense::hover());
        let p = ui.painter_at(outer_rect);

        // Background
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
        let cam_track_rect = Rect::from_min_max(
            Pos2::new(track_area.left(), ruler_rect.bottom()),
            Pos2::new(track_area.right(), ruler_rect.bottom() + track_h),
        );
        let step_track_rect = Rect::from_min_max(
            Pos2::new(track_area.left(), cam_track_rect.bottom() + track_gap),
            Pos2::new(
                track_area.right(),
                cam_track_rect.bottom() + track_gap + track_h,
            ),
        );

        // Track header cells (left column)
        let cam_hdr = Rect::from_min_max(
            Pos2::new(outer_rect.left(), cam_track_rect.top()),
            Pos2::new(outer_rect.left() + label_w, cam_track_rect.bottom()),
        );
        let step_hdr = Rect::from_min_max(
            Pos2::new(outer_rect.left(), step_track_rect.top()),
            Pos2::new(outer_rect.left() + label_w, step_track_rect.bottom()),
        );
        let cam_color = pal.cam_accent;
        let step_color = pal.step_accent;

        p.rect_filled(cam_hdr, 0.0, pal.timeline_hdr_bg);
        p.rect_filled(step_hdr, 0.0, pal.timeline_hdr_bg);
        p.rect_filled(
            Rect::from_min_max(cam_hdr.min, Pos2::new(cam_hdr.left() + 4.0, cam_hdr.bottom())),
            0.0,
            cam_color,
        );
        p.rect_filled(
            Rect::from_min_max(
                step_hdr.min,
                Pos2::new(step_hdr.left() + 4.0, step_hdr.bottom()),
            ),
            0.0,
            step_color,
        );
        let font = egui::FontId::proportional(12.5);
        let small_font = egui::FontId::proportional(10.0);
        p.text(
            Pos2::new(cam_hdr.left() + 12.0, cam_hdr.center().y),
            egui::Align2::LEFT_CENTER,
            "Camera",
            font.clone(),
            pal.timeline_label,
        );
        p.text(
            Pos2::new(step_hdr.left() + 12.0, step_hdr.center().y),
            egui::Align2::LEFT_CENTER,
            "Disassembly",
            font,
            pal.timeline_label,
        );
        p.line_segment(
            [
                Pos2::new(track_area.left(), outer_rect.top()),
                Pos2::new(track_area.left(), outer_rect.bottom()),
            ],
            Stroke::new(1.0, pal.timeline_border),
        );

        let tp = ui.painter_at(track_area);
        tp.rect_filled(ruler_rect, 0.0, pal.timeline_ruler_bg);
        tp.rect_filled(cam_track_rect, 0.0, pal.timeline_track_bg);
        tp.rect_filled(step_track_rect, 0.0, pal.timeline_track_bg);

        let dur = self.duration.max(0.5);
        let time_to_x = |t: f32| -> f32 {
            track_area.left() + pad_x + (t / dur) * usable_w - scroll_x
        };
        let x_to_time = |x: f32| -> f32 {
            let rel = (x - track_area.left() - pad_x + scroll_x) / usable_w;
            (rel * dur).clamp(0.0, dur)
        };

        // Ruler ticks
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
                        Pos2::new(x, ruler_rect.top() + 10.0),
                        Pos2::new(x, ruler_rect.bottom()),
                    ],
                    Stroke::new(1.0, pal.timeline_tick_major),
                );
                tp.line_segment(
                    [
                        Pos2::new(x, ruler_rect.bottom()),
                        Pos2::new(x, step_track_rect.bottom()),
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
                        Pos2::new(mx, ruler_rect.top() + 17.0),
                        Pos2::new(mx, ruler_rect.bottom()),
                    ],
                    Stroke::new(1.0, pal.timeline_tick_minor),
                );
            }
            t_tick += major_step;
        }

        // Interaction over the timeline area
        let resp = ui.interact(
            track_area,
            ui.scope_id().with("movie_timeline_interact"),
            Sense::click_and_drag(),
        );
        if resp.hovered() && max_scroll > 0.0 {
            let sd = ui.input(|i| i.smooth_scroll_delta);
            if sd.x.abs() > 0.1 {
                self.scroll_x = (self.scroll_x - sd.x).clamp(0.0, max_scroll);
            } else if ui.input(|i| i.modifiers.shift) && sd.y.abs() > 0.1 {
                self.scroll_x = (self.scroll_x - sd.y).clamp(0.0, max_scroll);
            }
        }

        let ptr = ui.input(|i| i.pointer.interact_pos());
        let hit_test = |pos: Pos2,
                        cam_clips: &[CameraClip],
                        step_clips: &[DisassemblyClip]|
         -> Option<MovieSelection> {
            let r = 8.5;
            // First check diamond endpoints (higher priority than clip bodies).
            for (i, c) in cam_clips.iter().enumerate() {
                let s_pt = Pos2::new(time_to_x(c.start), cam_track_rect.center().y);
                let e_pt = Pos2::new(time_to_x(c.end), cam_track_rect.center().y);
                if pos.distance(s_pt) <= r {
                    return Some(MovieSelection::CameraStart(i));
                }
                if pos.distance(e_pt) <= r {
                    return Some(MovieSelection::CameraEnd(i));
                }
            }
            for (i, c) in step_clips.iter().enumerate() {
                let s_pt = Pos2::new(time_to_x(c.start), step_track_rect.center().y);
                let e_pt = Pos2::new(time_to_x(c.end), step_track_rect.center().y);
                if pos.distance(s_pt) <= r {
                    return Some(MovieSelection::StepStart(i));
                }
                if pos.distance(e_pt) <= r {
                    return Some(MovieSelection::StepEnd(i));
                }
            }
            // Then check clip bodies (draggable segments).
            for (i, c) in cam_clips.iter().enumerate() {
                let bar = Rect::from_min_max(
                    Pos2::new(time_to_x(c.start), cam_track_rect.top() + 8.0),
                    Pos2::new(time_to_x(c.end), cam_track_rect.bottom() - 8.0),
                );
                if bar.contains(pos) {
                    return Some(MovieSelection::CameraBody(i));
                }
            }
            for (i, c) in step_clips.iter().enumerate() {
                let bar = Rect::from_min_max(
                    Pos2::new(time_to_x(c.start), step_track_rect.top() + 8.0),
                    Pos2::new(time_to_x(c.end), step_track_rect.bottom() - 8.0),
                );
                if bar.contains(pos) {
                    return Some(MovieSelection::StepBody(i));
                }
            }
            None
        };

        // Double-click: delete key/clip if on a diamond, or add camera clip on empty Camera track.
        if resp.double_clicked() {
            if let Some(pos) = ptr {
                match hit_test(pos, &self.camera_clips, &self.step_clips) {
                    Some(
                        MovieSelection::CameraStart(i)
                        | MovieSelection::CameraEnd(i),
                    ) => {
                        self.delete_camera_clip(i);
                    }
                    Some(MovieSelection::StepStart(i) | MovieSelection::StepEnd(i)) => {
                        self.delete_step_clip(i);
                    }
                    None if cam_track_rect.contains(pos) => {
                        self.add_camera_clip_at(x_to_time(pos.x), cam);
                        actions.camera_edited = true;
                    }
                    _ => {}
                }
            }
        } else if resp.drag_started() || resp.clicked() {
            if let Some(pos) = ptr {
                let additive = ui.input(|i| i.modifiers.shift || i.modifiers.command);
                if let Some(sel) = hit_test(pos, &self.camera_clips, &self.step_clips) {
                    if additive && resp.clicked() {
                        match sel {
                            MovieSelection::CameraStart(i)
                            | MovieSelection::CameraEnd(i)
                            | MovieSelection::CameraBody(i) => {
                                if let Some(p) = self.multi_cam.iter().position(|&x| x == i) {
                                    self.multi_cam.remove(p);
                                } else {
                                    self.multi_cam.push(i);
                                }
                            }
                            MovieSelection::StepStart(i)
                            | MovieSelection::StepEnd(i)
                            | MovieSelection::StepBody(i) => {
                                if let Some(p) = self.multi_step.iter().position(|&x| x == i) {
                                    self.multi_step.remove(p);
                                } else {
                                    self.multi_step.push(i);
                                }
                            }
                        }
                        self.selected = Some(sel);
                        self.is_playing = false;
                    } else {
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
                        };
                        match sel {
                            MovieSelection::CameraStart(_) | MovieSelection::StepStart(_) => {
                                self.playhead = orig_start;
                            }
                            MovieSelection::CameraEnd(_) | MovieSelection::StepEnd(_) => {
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
                    // Clicking/scrubbing empty timeline deselects any camera point to prevent feedback.
                    self.selected = None;
                    self.multi_cam.clear();
                    self.multi_step.clear();
                    self.playhead = x_to_time(pos.x);
                    self.is_playing = false;
                    if resp.drag_started() {
                        self.scrubbing = true;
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
                                // Snap to previous clip's end and unify both camera poses.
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
                                // Snap to next clip's start and unify both camera poses.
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
                            let new_s = (d.orig_start + delta).clamp(min_s, (max_e - len).max(min_s));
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
                            let new_s = (d.orig_start + delta).clamp(min_s, (max_e - len).max(min_s));
                            self.step_clips[i].start = new_s;
                            self.step_clips[i].end = (new_s + len).min(max_e);
                        }
                        _ => {}
                    }
                } else if self.scrubbing {
                    self.selected = None;
                    self.playhead = nt;
                }
            }
        }

        if resp.drag_stopped() {
            self.drag = None;
            self.scrubbing = false;
        }

        // Draw camera clips & endpoint diamonds
        for (i, c) in self.camera_clips.iter().enumerate() {
            let x0 = time_to_x(c.start);
            let x1 = time_to_x(c.end);
            let body_sel = self.selected == Some(MovieSelection::CameraBody(i))
                || self.multi_cam.contains(&i);
            let s_sel = self.selected == Some(MovieSelection::CameraStart(i));
            let e_sel = self.selected == Some(MovieSelection::CameraEnd(i));
            let seg = Rect::from_min_max(
                Pos2::new(x0, cam_track_rect.top() + 9.0),
                Pos2::new(x1, cam_track_rect.bottom() - 9.0),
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
            if seg.width() >= 28.0 {
                tp.text(
                    seg.center(),
                    egui::Align2::CENTER_CENTER,
                    c.ease.short_label(),
                    small_font.clone(),
                    pal.timeline_cam_text,
                );
            }
            let joined_prev = i > 0
                && (self.camera_clips[i - 1].end - c.start).abs() <= TOUCH_EPS;
            let joined_next = i + 1 < self.camera_clips.len()
                && (c.end - self.camera_clips[i + 1].start).abs() <= TOUCH_EPS;
            // When two adjacent camera clips touch at the same time, draw a single merged diamond.
            let prev_end_sel =
                joined_prev && self.selected == Some(MovieSelection::CameraEnd(i - 1));
            let s_merged_sel = s_sel || prev_end_sel;
            draw_diamond(
                &tp,
                Pos2::new(x0, cam_track_rect.center().y),
                if s_merged_sel { 7.5 } else { 5.8 },
                cam_color,
                s_merged_sel,
                pal.timeline_selection_stroke,
            );
            if !joined_next {
                draw_diamond(
                    &tp,
                    Pos2::new(x1, cam_track_rect.center().y),
                    if e_sel { 7.5 } else { 5.8 },
                    cam_color,
                    e_sel,
                    pal.timeline_selection_stroke,
                );
            }
        }

        // Draw disassembly clips & endpoint diamonds (ASCII `->` so glyph always renders!)
        for (i, c) in self.step_clips.iter().enumerate() {
            let x0 = time_to_x(c.start);
            let x1 = time_to_x(c.end);
            let body_sel = self.selected == Some(MovieSelection::StepBody(i))
                || self.multi_step.contains(&i);
            let s_sel = self.selected == Some(MovieSelection::StepStart(i));
            let e_sel = self.selected == Some(MovieSelection::StepEnd(i));
            let seg = Rect::from_min_max(
                Pos2::new(x0, step_track_rect.top() + 9.0),
                Pos2::new(x1, step_track_rect.bottom() - 9.0),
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
            if seg.width() >= 34.0 {
                tp.text(
                    seg.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{:.0} -> {:.0}", c.from_step, c.to_step),
                    small_font.clone(),
                    pal.timeline_step_text,
                );
            }
            draw_diamond(
                &tp,
                Pos2::new(x0, step_track_rect.center().y),
                if s_sel { 7.5 } else { 5.8 },
                step_color,
                s_sel,
                pal.timeline_selection_stroke,
            );
            draw_diamond(
                &tp,
                Pos2::new(x1, step_track_rect.center().y),
                if e_sel { 7.5 } else { 5.8 },
                step_color,
                e_sel,
                pal.timeline_selection_stroke,
            );
        }

        // Playhead line + cap
        let px = time_to_x(self.playhead);
        let ph_col = Color32::from_rgb(245, 82, 82);
        tp.line_segment(
            [
                Pos2::new(px, ruler_rect.top()),
                Pos2::new(px, step_track_rect.bottom()),
            ],
            Stroke::new(2.0, ph_col),
        );
        tp.add(Shape::convex_polygon(
            vec![
                Pos2::new(px - 6.0, ruler_rect.top()),
                Pos2::new(px + 6.0, ruler_rect.top()),
                Pos2::new(px + 6.0, ruler_rect.top() + 8.0),
                Pos2::new(px, ruler_rect.top() + 14.0),
                Pos2::new(px - 6.0, ruler_rect.top() + 8.0),
            ],
            ph_col,
            Stroke::NONE,
        ));

        actions
    }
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
    let fwd = cam.forward();
    let view_dir = -fwd;
    let pitch = view_dir.y.clamp(-1.0, 1.0).asin().clamp(-1.48, 1.48);
    let yaw = view_dir.x.atan2(view_dir.z);
    SavedCameraPose::from_f32(
        yaw,
        pitch,
        cam.distance.clamp(1.5, 120.0),
        [cam.target.x, cam.target.y, cam.target.z],
    )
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
        assert!((tl.evaluate_step(4.0) - 2.0).abs() < 1e-5); // gap holds 2.0
        assert!((tl.evaluate_step(6.0) - 2.5).abs() < 1e-5); // 2 + 0.5^2 * 2
        assert!((tl.evaluate_step(9.0) - 4.0).abs() < 1e-5);

        // Try extending clip 0 past clip 1 start -> clamped cleanly, clip 1 untouched.
        tl.step_clips[0].end = 8.0;
        tl.clamp_step_clip(0);
        assert!((tl.step_clips[0].end - 5.0).abs() < 1e-5);
        assert!((tl.step_clips[1].start - 5.0).abs() < 1e-5);
    }

    #[test]
    fn timecode_formats_cleanly() {
        assert_eq!(format_timecode(0.0), "00:00.00");
        assert_eq!(format_timecode(65.5), "01:05.50");
    }
}
