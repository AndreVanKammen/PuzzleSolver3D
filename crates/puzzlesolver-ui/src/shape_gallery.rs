use eframe::egui::{self, Color32, RichText, Sense, Stroke, StrokeKind, Vec2};
use puzzlesolver_core::{
    match_result_shapes_for_pieces, standard_result_shapes, Int3D, ResultShapeCategory,
    ResultShapePreset, VoxelGrid,
};

use crate::icons::MOBILE_BREAKPOINT;
use crate::library::draw_voxel_thumbnail;
use crate::theme::UiPalette;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GalleryCategoryFilter {
    All,
    Burr,
    Cube,
    Box,
}

impl GalleryCategoryFilter {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Burr => "Burrs",
            Self::Cube => "Cubes",
            Self::Box => "Boxes",
        }
    }

    fn matches(self, cat: ResultShapeCategory) -> bool {
        match self {
            Self::All => true,
            Self::Burr => cat == ResultShapeCategory::Burr,
            Self::Cube => cat == ResultShapeCategory::Cube,
            Self::Box => cat == ResultShapeCategory::Box,
        }
    }
}

/// Reusable state for the Result Shape Gallery (both standalone Result tab modal and PWBP import).
pub struct ShapeGalleryState {
    pub presets: Vec<ResultShapePreset>,
    pub category: GalleryCategoryFilter,
    pub matching_only: bool,
    pub selected_idx: Option<usize>,
    /// Optional custom bounding-box grid (e.g. PWBP page's `Goal: WxHxD` when not a built-in preset).
    pub custom_box_grid: Option<(String, VoxelGrid)>,
    pub use_custom_box: bool,
}

impl Default for ShapeGalleryState {
    fn default() -> Self {
        Self {
            presets: standard_result_shapes(),
            category: GalleryCategoryFilter::All,
            matching_only: false,
            selected_idx: Some(0),
            custom_box_grid: None,
            use_custom_box: false,
        }
    }
}

impl ShapeGalleryState {
    /// Reset selection and auto-enable piece-matching filter based on the provided `pieces`
    /// and optional PWBP `shape_hint` / `goal_dims_hint`.
    pub fn prepare_for_pieces(
        &mut self,
        pieces: &[VoxelGrid],
        shape_hint: Option<&str>,
        goal_dims_hint: Option<Int3D>,
    ) {
        let has_pieces = pieces.iter().any(|p| p.count_nonzero() > 0);
        let matches =
            match_result_shapes_for_pieces(&self.presets, pieces, shape_hint, goal_dims_hint);
        let any_fits = matches.iter().any(|m| m.fits_pieces);
        self.category = GalleryCategoryFilter::All;
        self.matching_only = has_pieces && any_fits;
        self.use_custom_box = false;
        self.selected_idx = matches.first().map(|m| m.preset_index);

        // Offer a fallback solid WxHxD box if goal_dims_hint is provided and isn't already a preset.
        self.custom_box_grid = goal_dims_hint.and_then(|d| {
            let already_box = self.presets.iter().any(|p| {
                p.category != ResultShapeCategory::Burr
                    && p.grid.max == d
                    && p.voxel_count == (d.x as usize) * (d.y as usize) * (d.z as usize)
            });
            if already_box || d.x <= 0 || d.y <= 0 || d.z <= 0 {
                None
            } else {
                let mut g = VoxelGrid::new(d);
                g.data.fill(1);
                Some((format!("Goal Box ({}×{}×{})", d.x, d.y, d.z), g))
            }
        });
    }

    /// Return the currently selected `VoxelGrid` (and its display name), if any.
    pub fn selected_grid(&self) -> Option<(String, VoxelGrid)> {
        if self.use_custom_box {
            return self.custom_box_grid.clone();
        }
        let idx = self.selected_idx?;
        let p = self.presets.get(idx)?;
        Some((p.name.to_string(), p.grid.clone()))
    }

    /// Render the filter bar + isometric thumbnail card grid inline inside any UI container.
    /// Returns `true` if the user double-clicked a shape card (quick-apply).
    pub fn show_grid_ui(
        &mut self,
        ui: &mut egui::Ui,
        pieces: &[VoxelGrid],
        shape_hint: Option<&str>,
        goal_dims_hint: Option<Int3D>,
        max_height: f32,
    ) -> bool {
        let pal = UiPalette::from_ui(ui);
        let has_pieces = pieces.iter().any(|p| p.count_nonzero() > 0);
        let total_piece_voxels: usize = pieces.iter().map(|p| p.count_nonzero()).sum();
        let matches =
            match_result_shapes_for_pieces(&self.presets, pieces, shape_hint, goal_dims_hint);

        // Filter bar: category pills + "Matching pieces" toggle.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            for cat in [
                GalleryCategoryFilter::All,
                GalleryCategoryFilter::Burr,
                GalleryCategoryFilter::Cube,
                GalleryCategoryFilter::Box,
            ] {
                if ui
                    .selectable_label(self.category == cat, cat.label())
                    .clicked()
                {
                    self.category = cat;
                }
            }
            if has_pieces {
                ui.separator();
                ui.checkbox(&mut self.matching_only, "Matching pieces only")
                    .on_hover_text(
                        "Show only Result shapes large enough to hold all current pieces",
                    );
            }
        });

        if has_pieces {
            let p_count = pieces.iter().filter(|p| p.count_nonzero() > 0).count();
            ui.weak(format!(
                "Current pieces: {p_count} ({total_piece_voxels} voxels)"
            ));
        }
        ui.add_space(4.0);

        let visible: Vec<_> = matches
            .iter()
            .filter(|m| {
                let p = &self.presets[m.preset_index];
                self.category.matches(p.category) && (!self.matching_only || m.fits_pieces)
            })
            .copied()
            .collect();

        let mut double_clicked = false;
        let avail_w = ui.available_width().max(240.0);
        let gap = 8.0;
        let min_card_w = 136.0;
        let cols = ((avail_w + gap) / (min_card_w + gap)).floor().max(2.0) as usize;
        let card_w = ((avail_w - gap * (cols.saturating_sub(1) as f32) - 12.0) / cols as f32)
            .floor()
            .max(118.0);
        let card_h = 148.0;

        let mut scroll_to_sel = false;
        if !visible.is_empty() && !ui.ctx().egui_wants_keyboard_input() {
            let nav_delta: Option<isize> = ui.ctx().input(|i| {
                if i.key_pressed(egui::Key::ArrowRight) {
                    Some(1)
                } else if i.key_pressed(egui::Key::ArrowLeft) {
                    Some(-1)
                } else if i.key_pressed(egui::Key::ArrowDown) {
                    Some(cols as isize)
                } else if i.key_pressed(egui::Key::ArrowUp) {
                    Some(-(cols as isize))
                } else if i.key_pressed(egui::Key::PageDown) {
                    Some((cols * 3) as isize)
                } else if i.key_pressed(egui::Key::PageUp) {
                    Some(-((cols * 3) as isize))
                } else if i.key_pressed(egui::Key::Home) {
                    Some(isize::MIN)
                } else if i.key_pressed(egui::Key::End) {
                    Some(isize::MAX)
                } else {
                    None
                }
            });
            if let Some(delta) = nav_delta {
                let cur_pos = self.selected_idx.and_then(|sel| {
                    visible.iter().position(|m| m.preset_index == sel)
                });
                let last = visible.len() - 1;
                let next_pos = match (cur_pos, delta) {
                    (_, isize::MIN) => 0,
                    (_, isize::MAX) => last,
                    (None, d) if d > 0 => 0,
                    (None, _) => last,
                    (Some(p), d) => (p as isize + d).clamp(0, last as isize) as usize,
                };
                self.selected_idx = Some(visible[next_pos].preset_index);
                self.use_custom_box = false;
                scroll_to_sel = true;
            }
        }

        egui::ScrollArea::vertical()
            .id_salt("shape_gallery_scroll")
            .max_height(max_height)
            .show(ui, |ui| {
                if let Some((ref custom_name, ref custom_grid)) = self.custom_box_grid {
                    let selected = self.use_custom_box;
                    if ui
                        .selectable_label(
                            selected,
                            format!(
                                "{custom_name} ({} voxels) — fallback solid bounding box",
                                custom_grid.count_nonzero()
                            ),
                        )
                        .clicked()
                    {
                        self.use_custom_box = true;
                        self.selected_idx = None;
                    }
                    ui.add_space(4.0);
                }

                if visible.is_empty() {
                    ui.weak("No standard shapes match the current filter. Uncheck 'Matching pieces only' to browse all shapes.");
                    return;
                }

                for row in visible.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for m in row {
                            let p = &self.presets[m.preset_index];
                            let selected =
                                !self.use_custom_box && self.selected_idx == Some(m.preset_index);

                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::click());
                            let hovered = resp.hovered();

                            let bg = if selected {
                                pal.banner_info.fill
                            } else if hovered {
                                pal.ctrl_bg_hover
                            } else {
                                pal.list_row_bg
                            };
                            let border_col = if selected {
                                pal.accent_border
                            } else if m.exact_hint_match {
                                pal.banner_success.stroke
                            } else {
                                pal.border
                            };
                            let border_w = if selected { 2.0 } else { 1.0 };

                            let painter = ui.painter();
                            painter.rect(
                                rect,
                                5.0,
                                bg,
                                Stroke::new(border_w, border_col),
                                StrokeKind::Inside,
                            );

                            // Isometric 3D voxel thumbnail in the upper portion of the card.
                            let thumb_rect = egui::Rect::from_min_max(
                                rect.min + Vec2::new(6.0, 6.0),
                                egui::pos2(rect.max.x - 6.0, rect.min.y + 88.0),
                            );
                            draw_voxel_thumbnail(painter, thumb_rect, &p.grid);

                            // Optional badge in top-right corner when matching pieces.
                            if has_pieces && (m.exact_hint_match || m.fits_pieces) {
                                let badge_txt = if m.exact_hint_match {
                                    "Best match".to_string()
                                } else if m.hole_delta == 0 {
                                    "Exact fit".to_string()
                                } else {
                                    format!("+{} holes", m.hole_delta)
                                };
                                let badge_col = if m.exact_hint_match || m.hole_delta == 0 {
                                    pal.banner_success.text
                                } else {
                                    pal.banner_info.text
                                };
                                painter.text(
                                    egui::pos2(rect.max.x - 6.0, rect.min.y + 8.0),
                                    egui::Align2::RIGHT_TOP,
                                    badge_txt,
                                    egui::FontId::proportional(10.0),
                                    badge_col,
                                );
                            }

                            // Name + dims + voxel count below thumbnail.
                            painter.text(
                                egui::pos2(rect.center().x, rect.min.y + 102.0),
                                egui::Align2::CENTER_CENTER,
                                p.name,
                                egui::FontId::proportional(12.0),
                                pal.text_primary,
                            );
                            painter.text(
                                egui::pos2(rect.center().x, rect.min.y + 119.0),
                                egui::Align2::CENTER_CENTER,
                                format!(
                                    "{}×{}×{} · {} vox",
                                    p.grid.max.x, p.grid.max.y, p.grid.max.z, p.voxel_count
                                ),
                                egui::FontId::proportional(11.0),
                                pal.text_secondary,
                            );
                            painter.text(
                                egui::pos2(rect.center().x, rect.min.y + 135.0),
                                egui::Align2::CENTER_CENTER,
                                p.id,
                                egui::FontId::monospace(10.0),
                                pal.text_muted,
                            );

                            let resp = resp.on_hover_text(format!(
                                "{} ({})\n{}×{}×{}, {} voxels",
                                p.name,
                                p.subtitle,
                                p.grid.max.x,
                                p.grid.max.y,
                                p.grid.max.z,
                                p.voxel_count
                            ));
                            if selected && scroll_to_sel {
                                resp.scroll_to_me(Some(egui::Align::Center));
                            }
                            if resp.clicked() {
                                self.selected_idx = Some(m.preset_index);
                                self.use_custom_box = false;
                            }
                            if resp.double_clicked() {
                                self.selected_idx = Some(m.preset_index);
                                self.use_custom_box = false;
                                double_clicked = true;
                            }
                        }
                    });
                    ui.add_space(gap);
                }
            });

        double_clicked
    }

    /// Standalone centered modal window for loading a standard burr/cube/box shape into the Result tab.
    /// Returns `Some((name, grid))` when the user applies a shape.
    pub fn show_modal(
        &mut self,
        ctx: &egui::Context,
        open_flag: &mut bool,
        pieces: &[VoxelGrid],
    ) -> Option<(String, VoxelGrid)> {
        if !*open_flag {
            return None;
        }
        let mut open = *open_flag;
        let mut apply = false;
        let mut cancel = false;

        let avail = ctx.content_rect();
        let dlg_w = (avail.width() - 32.0).clamp(320.0, 660.0);
        let max_scroll_h = (avail.height() - 210.0).clamp(220.0, 440.0);
        let row_h = if avail.width() < MOBILE_BREAKPOINT {
            36.0
        } else {
            28.0
        };

        egui::Window::new("Result Shape Gallery")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_min_width(dlg_w);
                ui.set_max_width(dlg_w);

                if self.show_grid_ui(ui, pieces, None, None, max_scroll_h) {
                    apply = true;
                }

                ui.add_space(8.0);
                let can_apply = self.selected_grid().is_some();
                ui.allocate_ui_with_layout(
                    Vec2::new(dlg_w, row_h),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        if ui
                            .add_enabled(
                                can_apply,
                                egui::Button::new(
                                    RichText::new("Apply Shape").color(Color32::WHITE),
                                )
                                .fill(Color32::from_rgb(24, 108, 152))
                                .min_size(Vec2::new(104.0, row_h)),
                            )
                            .on_hover_text("Load the selected shape into the Result volume")
                            .clicked()
                        {
                            apply = true;
                        }
                        if ui
                            .add(egui::Button::new("Cancel").min_size(Vec2::new(76.0, row_h)))
                            .on_hover_text("Close without changing the Result shape")
                            .clicked()
                        {
                            cancel = true;
                        }
                    },
                );
            });

        let result = if apply {
            open = false;
            self.selected_grid()
        } else {
            None
        };
        if cancel {
            open = false;
        }
        *open_flag = open;
        result
    }
}
