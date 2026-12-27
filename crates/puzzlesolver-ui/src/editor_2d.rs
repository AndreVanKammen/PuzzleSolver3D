use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use puzzlesolver_core::{ConstraintColor, Int3D, VoxelGrid, MAX_DIM};

use crate::icons::{glyph_button, info_icon, is_mobile_ui, toggle_button, AppIcons};
use crate::palette::{darken_color, piece_color};

/// Optional per-voxel constraint color context passed into the 2D voxel editor.
pub struct ColorPaintContext<'a> {
    pub colors: &'a mut VoxelGrid,
    pub palette: &'a [ConstraintColor],
    /// `0` = uncolored / neutral, `1..=palette.len()` = 1-based constraint color to paint.
    pub paint_color: u8,
    /// When `true`, render voxels using their constraint color (falling back to piece/result color for `0`).
    pub show_constraint_colors: bool,
    /// When `true`, allow painting/clearing constraint colors on existing occupied voxels even when
    /// geometry editing is locked (e.g. while solutions exist).
    pub color_only: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawMode {
    Set,
    Clear,
}

#[derive(Clone, Debug)]
pub struct EditorState {
    pub z_layer: i16,
    pub draw_mode: DrawMode,
    pub sym_x: bool,
    pub sym_y: bool,
    pub sym_z: bool,
    pub stream_x: bool,
    pub stream_y: bool,
    pub stream_z: bool,
    pub checkered: bool,
    pub show_ghost: bool,
    /// Pre-edit grid captured on the first mutation of a stroke or discrete action.
    pending_undo_grid: Option<VoxelGrid>,
    /// Pre-edit constraint color grid captured alongside `pending_undo_grid`.
    pending_undo_colors: Option<VoxelGrid>,
    stroke_undo_pushed: bool,
    resize_undo_pushed: bool,
    /// Voxels previewed in the 3D viewport when hovering over the 2D editor grid.
    pub hovered_cells: Vec<Int3D>,
    /// Active Z-layer slice previewed in the 3D viewport when hovering over the 2D editor grid.
    pub hovered_layer: Option<i16>,
    /// True when the active hover gesture would erase voxels instead of adding them.
    pub hovered_is_erase: bool,
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            z_layer: 0,
            draw_mode: DrawMode::Set,
            sym_x: false,
            sym_y: false,
            sym_z: false,
            stream_x: false,
            stream_y: false,
            stream_z: false,
            checkered: true,
            show_ghost: true,
            pending_undo_grid: None,
            pending_undo_colors: None,
            stroke_undo_pushed: false,
            resize_undo_pushed: false,
            hovered_cells: Vec::new(),
            hovered_layer: None,
            hovered_is_erase: false,
        }
    }
}

impl EditorState {
    pub fn take_pending_undo(&mut self) -> Option<VoxelGrid> {
        self.pending_undo_grid.take()
    }

    pub fn take_pending_undo_colors(&mut self) -> Option<VoxelGrid> {
        self.pending_undo_colors.take()
    }

    pub fn reset_stroke_state(&mut self) {
        self.pending_undo_grid = None;
        self.pending_undo_colors = None;
        self.stroke_undo_pushed = false;
        self.resize_undo_pushed = false;
    }

    fn is_masked_out(mask: Option<&VoxelGrid>, x: i16, y: i16, z: i16) -> bool {
        mask.is_some_and(|m| !m.in_bounds(x, y, z) || m.get(x, y, z) == 0)
    }

    fn apply_mask(grid: &mut VoxelGrid, mask: Option<&VoxelGrid>) {
        if let Some(m) = mask {
            for z in 0..grid.max.z {
                for y in 0..grid.max.y {
                    for x in 0..grid.max.x {
                        if !m.in_bounds(x, y, z) || m.get(x, y, z) == 0 {
                            grid.set(x, y, z, 0);
                        }
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_paint(
        &self,
        grid: &mut VoxelGrid,
        mut colors: Option<&mut VoxelGrid>,
        x: i16,
        y: i16,
        z: i16,
        val: u8,
        paint_color: u8,
        color_only: bool,
        mask: Option<&VoxelGrid>,
    ) -> bool {
        let mut changed = false;
        let max = grid.max;
        let target_c = if val == 0 { 0 } else { paint_color };

        let mut stamp = |gx: i16, gy: i16, gz: i16| {
            let xs = if self.sym_x { [gx, max.x - 1 - gx] } else { [gx, gx] };
            let ys = if self.sym_y { [gy, max.y - 1 - gy] } else { [gy, gy] };
            let zs = if self.sym_z { [gz, max.z - 1 - gz] } else { [gz, gz] };
            for &px in &xs {
                for &py in &ys {
                    for &pz in &zs {
                        if grid.in_bounds(px, py, pz) && !Self::is_masked_out(mask, px, py, pz) {
                            if color_only {
                                if grid.get(px, py, pz) != 0 {
                                    if let Some(ref mut cg) = colors {
                                        if cg.in_bounds(px, py, pz) && cg.get(px, py, pz) != target_c {
                                            cg.set(px, py, pz, target_c);
                                            changed = true;
                                        }
                                    }
                                }
                            } else {
                                if grid.get(px, py, pz) != val {
                                    grid.set(px, py, pz, val);
                                    changed = true;
                                }
                                if let Some(ref mut cg) = colors {
                                    if cg.in_bounds(px, py, pz) && cg.get(px, py, pz) != target_c {
                                        cg.set(px, py, pz, target_c);
                                        changed = true;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        };

        if self.stream_x {
            for px in 0..max.x {
                stamp(px, y, z);
            }
        }
        if self.stream_y {
            for py in 0..max.y {
                stamp(x, py, z);
            }
        }
        if self.stream_z {
            for pz in 0..max.z {
                stamp(x, y, pz);
            }
        }
        stamp(x, y, z);
        changed
    }

    fn is_highlighted(&self, max: Int3D, hx: i16, hy: i16, hz: i16, cx: i16, cy: i16, cz: i16) -> bool {
        let match_sym = |a: i16, b: i16, m: i16, sym: bool| a == b || (sym && a == m - 1 - b);
        if hx == cx && hy == cy && hz == cz {
            return true;
        }
        if match_sym(cx, hx, max.x, self.sym_x)
            && match_sym(cy, hy, max.y, self.sym_y)
            && match_sym(cz, hz, max.z, self.sym_z)
        {
            return true;
        }
        if self.stream_x
            && match_sym(cy, hy, max.y, self.sym_y)
            && match_sym(cz, hz, max.z, self.sym_z)
        {
            return true;
        }
        if self.stream_y
            && match_sym(cx, hx, max.x, self.sym_x)
            && match_sym(cz, hz, max.z, self.sym_z)
        {
            return true;
        }
        if self.stream_z
            && match_sym(cx, hx, max.x, self.sym_x)
            && match_sym(cy, hy, max.y, self.sym_y)
        {
            return true;
        }
        false
    }

    fn compute_preview_cells(
        &self,
        max: Int3D,
        x: i16,
        y: i16,
        z: i16,
        mask: Option<&VoxelGrid>,
    ) -> Vec<Int3D> {
        let mut cells = Vec::new();
        let mut stamp = |gx: i16, gy: i16, gz: i16| {
            let xs = if self.sym_x { [gx, max.x - 1 - gx] } else { [gx, gx] };
            let ys = if self.sym_y { [gy, max.y - 1 - gy] } else { [gy, gy] };
            let zs = if self.sym_z { [gz, max.z - 1 - gz] } else { [gz, gz] };
            for &px in &xs {
                for &py in &ys {
                    for &pz in &zs {
                        if px >= 0
                            && px < max.x
                            && py >= 0
                            && py < max.y
                            && pz >= 0
                            && pz < max.z
                            && !Self::is_masked_out(mask, px, py, pz)
                        {
                            let pt = Int3D::new(px, py, pz);
                            if !cells.contains(&pt) {
                                cells.push(pt);
                            }
                        }
                    }
                }
            }
        };
        if self.stream_x {
            for px in 0..max.x {
                stamp(px, y, z);
            }
        }
        if self.stream_y {
            for py in 0..max.y {
                stamp(x, py, z);
            }
        }
        if self.stream_z {
            for pz in 0..max.z {
                stamp(x, y, pz);
            }
        }
        stamp(x, y, z);
        cells
    }

    /// Render the interactive 2D Z-layer voxel editor and tools.
    /// Returns `true` if `grid` was modified.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        icons: &AppIcons,
        grid: &mut VoxelGrid,
        draw_color: u8,
        editable: bool,
        allow_resize: bool,
        mask: Option<&VoxelGrid>,
    ) -> bool {
        self.show_with_hint(ui, icons, grid, draw_color, editable, allow_resize, mask, None)
    }

    /// Render the interactive 2D Z-layer voxel editor with an optional background reference grid
    /// (for example showing Cage voxels while editing Can Contain, or vice versa).
    #[allow(clippy::too_many_arguments)]
    pub fn show_with_hint(
        &mut self,
        ui: &mut egui::Ui,
        icons: &AppIcons,
        grid: &mut VoxelGrid,
        draw_color: u8,
        editable: bool,
        allow_resize: bool,
        mask: Option<&VoxelGrid>,
        hint_overlay: Option<(&VoxelGrid, Color32)>,
    ) -> bool {
        self.show_with_options(
            ui,
            icons,
            grid,
            draw_color,
            editable,
            allow_resize,
            mask,
            hint_overlay,
            None,
        )
    }

    /// Render the interactive 2D Z-layer voxel editor with optional background reference grid
    /// and optional per-voxel constraint color painting/rendering.
    #[allow(clippy::too_many_arguments)]
    pub fn show_with_options(
        &mut self,
        ui: &mut egui::Ui,
        icons: &AppIcons,
        grid: &mut VoxelGrid,
        draw_color: u8,
        editable: bool,
        allow_resize: bool,
        mask: Option<&VoxelGrid>,
        hint_overlay: Option<(&VoxelGrid, Color32)>,
        mut color_ctx: Option<ColorPaintContext<'_>>,
    ) -> bool {
        let mut modified = false;
        self.hovered_cells.clear();
        self.hovered_layer = None;
        self.hovered_is_erase = false;

        if grid.max.x <= 0 || grid.max.y <= 0 || grid.max.z <= 0 {
            *grid = VoxelGrid::new(Int3D::new(6, 6, 6));
        }
        if let Some(ref mut ctx) = color_ctx {
            if ctx.colors.max != grid.max {
                *ctx.colors = ctx.colors.resized(grid.max);
            }
        }

        if self.z_layer < 0 {
            self.z_layer = 0;
        }
        if self.z_layer >= grid.max.z {
            self.z_layer = grid.max.z - 1;
        }

        let is_mobile = is_mobile_ui(ui);

        // Z-layer bar (label + readout on top, full-width slider with −/+ buttons below)
        let max_z = (grid.max.z - 1).max(0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = if is_mobile { 4.0 } else { 2.0 };
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Layer Z").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak(format!("{} / {}", self.z_layer + 1, grid.max.z));
                });
            });
            ui.horizontal(|ui| {
                let gap = 6.0;
                ui.spacing_mut().item_spacing.x = gap;
                let step_sz = if is_mobile {
                    Vec2::new(42.0, 38.0)
                } else {
                    Vec2::new(28.0, 24.0)
                };
                if ui
                    .add_sized(step_sz, egui::Button::new("−"))
                    .on_hover_text("Previous Z layer")
                    .clicked()
                    && self.z_layer > 0
                {
                    self.z_layer -= 1;
                }
                let slider_w = (ui.available_width() - step_sz.x - gap).max(60.0);
                ui.scope(|ui| {
                    ui.spacing_mut().slider_width = slider_w;
                    ui.spacing_mut().interact_size.y = if is_mobile { 32.0 } else { 22.0 };
                    ui.spacing_mut().slider_rail_height = if is_mobile { 10.0 } else { 7.0 };
                    ui.add(egui::Slider::new(&mut self.z_layer, 0..=max_z).show_value(false));
                });
                if ui
                    .add_sized(step_sz, egui::Button::new("+"))
                    .on_hover_text("Next Z layer")
                    .clicked()
                    && self.z_layer < max_z
                {
                    self.z_layer += 1;
                }
            });
        });
        ui.add_space(4.0);

        if is_mobile && editable {
            let gap = 6.0;
            let bw = ((ui.available_width() - gap) / 2.0).floor().max(80.0);
            let sz = Vec2::new(bw, 38.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                if toggle_button(
                    ui,
                    "Set block",
                    sz,
                    self.draw_mode == DrawMode::Set,
                    true,
                )
                .on_hover_text("Tap or drag on the grid to add blocks")
                .clicked()
                {
                    self.draw_mode = DrawMode::Set;
                }
                if toggle_button(
                    ui,
                    "Clear block",
                    sz,
                    self.draw_mode == DrawMode::Clear,
                    true,
                )
                .on_hover_text("Tap or drag on the grid to remove blocks")
                .clicked()
                {
                    self.draw_mode = DrawMode::Clear;
                }
            });
            ui.add_space(4.0);
        }

        // Interactive X×Y grid canvas
        let avail_w = ui.available_width().max(120.0);
        let (min_h, max_h) = if is_mobile {
            (180.0, 290.0)
        } else {
            (140.0, 260.0)
        };
        let canvas_h = (avail_w * (grid.max.y as f32 / grid.max.x.max(1) as f32))
            .clamp(min_h, max_h);
        let (canvas_rect, response) =
            ui.allocate_exact_size(Vec2::new(avail_w, canvas_h), Sense::click_and_drag());

        let pal = crate::theme::UiPalette::from_ui(ui);
        let dark_mode = ui.visuals().dark_mode;
        let painter = ui.painter_at(canvas_rect);
        painter.rect_filled(canvas_rect, 4.0, pal.editor_canvas_bg);

        let cell_size = ((canvas_rect.width() - 8.0) / grid.max.x as f32)
            .min((canvas_rect.height() - 8.0) / grid.max.y as f32)
            .floor()
            .max(4.0);
        let grid_w = cell_size * grid.max.x as f32;
        let grid_h = cell_size * grid.max.y as f32;
        let origin = Pos2::new(
            canvas_rect.center().x - grid_w * 0.5,
            canvas_rect.center().y - grid_h * 0.5,
        );

        let hovered_cell = response.hover_pos().and_then(|pos| {
            let lx = pos.x - origin.x;
            let ly = pos.y - origin.y;
            if lx >= 0.0 && lx < grid_w && ly >= 0.0 && ly < grid_h {
                Some((
                    (lx / cell_size) as i16,
                    (ly / cell_size) as i16,
                    self.z_layer,
                ))
            } else {
                None
            }
        });

        // Mouse wheel scrolls Z slice when hovering grid.
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 8.0 {
                let delta = if scroll > 0.0 { 1 } else { -1 };
                self.z_layer = (self.z_layer + delta).clamp(0, grid.max.z - 1);
            }
        }

        // Paint / erase handling.
        let color_only = !editable && color_ctx.as_ref().is_some_and(|c| c.color_only);
        let paint_allowed = editable || color_only;
        if paint_allowed {
            let primary_down = response.is_pointer_button_down_on()
                && ui.input(|i| i.pointer.primary_down());
            let secondary_down = response.is_pointer_button_down_on()
                && ui.input(|i| i.pointer.secondary_down());

            if let Some((hx, hy, hz)) = hovered_cell {
                if !Self::is_masked_out(mask, hx, hy, hz) {
                    self.hovered_cells = self.compute_preview_cells(grid.max, hx, hy, hz, mask);
                    self.hovered_layer = Some(hz);
                    self.hovered_is_erase =
                        secondary_down || (is_mobile && self.draw_mode == DrawMode::Clear);
                }
            }

            if (primary_down || secondary_down) && hovered_cell.is_some() {
                let (cx, cy, cz) = hovered_cell.unwrap();
                if !Self::is_masked_out(mask, cx, cy, cz) {
                    let val = if secondary_down {
                        0
                    } else if is_mobile && self.draw_mode == DrawMode::Clear {
                        0
                    } else {
                        draw_color
                    };
                    let pre = (!self.stroke_undo_pushed).then(|| grid.clone());
                    let pre_colors = (!self.stroke_undo_pushed)
                        .then(|| color_ctx.as_ref().map(|c| c.colors.clone()))
                        .flatten();
                    let paint_c = color_ctx.as_ref().map(|c| c.paint_color).unwrap_or(0);
                    let colors_mut = color_ctx.as_mut().map(|c| &mut *c.colors);
                    if self.apply_paint(grid, colors_mut, cx, cy, cz, val, paint_c, color_only, mask)
                    {
                        if let Some(old) = pre {
                            self.pending_undo_grid = Some(old);
                            self.pending_undo_colors = pre_colors;
                            self.stroke_undo_pushed = true;
                        }
                        modified = true;
                    }
                }
            } else if !primary_down && !secondary_down {
                self.stroke_undo_pushed = false;
            }
        }

        // Draw cells.
        let resolve_cell_color = |v: u8, x: i16, y: i16, z: i16| -> Color32 {
            if let Some(ref ctx) = color_ctx {
                if ctx.show_constraint_colors {
                    let ci = ctx.colors.get(x, y, z);
                    if ci > 0 && (ci as usize) <= ctx.palette.len() {
                        let cc = ctx.palette[(ci - 1) as usize];
                        return Color32::from_rgb(cc.r, cc.g, cc.b);
                    }
                }
            }
            piece_color(v)
        };
        for y in 0..grid.max.y {
            for x in 0..grid.max.x {
                let rect = Rect::from_min_size(
                    Pos2::new(origin.x + x as f32 * cell_size, origin.y + y as f32 * cell_size),
                    Vec2::splat(cell_size),
                );
                let masked_out = Self::is_masked_out(mask, x, y, self.z_layer);
                let v = grid.get(x, y, self.z_layer);
                let hint_col = hint_overlay.and_then(|(hg, col)| {
                    (hg.in_bounds(x, y, self.z_layer) && hg.get(x, y, self.z_layer) != 0)
                        .then_some(col)
                });
                let fill = if masked_out {
                    pal.editor_masked_cell
                } else if v != 0 {
                    let base = resolve_cell_color(v, x, y, self.z_layer);
                    if self.checkered && ((self.z_layer + x + y) & 1) == 1 {
                        darken_color(base, 2)
                    } else {
                        base
                    }
                } else if let Some(hc) = hint_col {
                    crate::theme::blend_color(pal.editor_empty_cell, hc, 0.45)
                } else if self.show_ghost {
                    let v1 = grid.get(x, y, self.z_layer + 1);
                    let v2 = grid.get(x, y, self.z_layer + 2);
                    if v1 != 0 {
                        let c1 = resolve_cell_color(v1, x, y, self.z_layer + 1);
                        if dark_mode {
                            darken_color(c1, 11)
                        } else {
                            crate::theme::blend_color(pal.editor_empty_cell, c1, 0.30)
                        }
                    } else if v2 != 0 {
                        let c2 = resolve_cell_color(v2, x, y, self.z_layer + 2);
                        if dark_mode {
                            darken_color(c2, 18)
                        } else {
                            crate::theme::blend_color(pal.editor_empty_cell, c2, 0.16)
                        }
                    } else {
                        pal.editor_empty_cell
                    }
                } else {
                    pal.editor_empty_cell
                };

                painter.rect_filled(rect, 0.0, fill);
                if let Some(hc) = hint_col {
                    // Subtle diagonal cross-hatch marker so overlapping or nearby hint voxels
                    // (e.g. Cage vs Can Contain) are immediately recognizable on the slice.
                    let line_col = Color32::from_rgba_unmultiplied(hc.r(), hc.g(), hc.b(), 150);
                    painter.line_segment(
                        [rect.left_bottom(), rect.right_top()],
                        Stroke::new(1.0, line_col),
                    );
                }
                let border = if masked_out {
                    pal.editor_masked_border
                } else if v != 0 {
                    Color32::from_rgba_unmultiplied(0, 0, 0, 90)
                } else {
                    pal.editor_cell_border
                };
                painter.rect_stroke(
                    rect,
                    0.0,
                    Stroke::new(0.8, border),
                    StrokeKind::Inside,
                );

                if paint_allowed && !masked_out {
                    if let Some((hx, hy, hz)) = hovered_cell {
                        if !Self::is_masked_out(mask, hx, hy, hz)
                            && self.is_highlighted(grid.max, hx, hy, hz, x, y, self.z_layer)
                        {
                            painter.rect_stroke(
                                rect.shrink(1.0),
                                0.0,
                                Stroke::new(1.5, pal.editor_hover_stroke),
                                StrokeKind::Inside,
                            );
                        }
                    }
                }
            }
        }

        // Caption row
        ui.horizontal(|ui| {
            if let Some((hx, hy, hz)) = hovered_cell {
                ui.weak(format!("({}, {}, {})", hx + 1, hy + 1, hz + 1));
            } else if is_mobile {
                let hint = if self.draw_mode == DrawMode::Set {
                    "Tap/drag: set block"
                } else {
                    "Tap/drag: clear block"
                };
                ui.weak(hint);
            } else {
                ui.weak("LMB: draw  RMB: erase");
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.weak(format!("{} voxels", grid.count_nonzero()));
            });
        });

        ui.separator();

        if !editable {
            ui.weak("Editing is locked while solver results exist.");
            return false;
        }

        // Size controls
        if allow_resize {
            const INFO_DIMS: &str =
                "Set the X × Y × Z voxel bounding size of this grid, or click Crop to trim empty outer layers.";
            egui::CollapsingHeader::new(egui::RichText::new("Dimensions").strong())
                .id_salt("editor_dims")
                .default_open(true)
                .show(ui, |ui| {
                    let mut sx = grid.max.x;
                    let mut sy = grid.max.y;
                    let mut sz = grid.max.z;
                    let max_d = MAX_DIM as i16;
                    let mut changed = false;
                    let mut resize_active = false;

                    let gap = 6.0;
                    let crop_w = if is_mobile { 58.0 } else { 52.0 };
                    let input_h = if is_mobile { 34.0 } else { 26.0 };
                    let cell_w = ((ui.available_width() - crop_w - gap * 3.0) / 3.0)
                        .floor()
                        .max(48.0);
                    ui.horizontal(|ui| {
                        info_icon(ui, INFO_DIMS);
                        ui.label(egui::RichText::new("Size (X × Y × Z)").weak())
                            .on_hover_text(INFO_DIMS);
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        ui.vertical(|ui| {
                            ui.weak("X");
                            let r = ui.add_sized(
                                [cell_w, input_h],
                                egui::DragValue::new(&mut sx).range(1..=max_d),
                            );
                            changed |= r.changed();
                            resize_active |= r.dragged() || r.has_focus();
                        });
                        ui.vertical(|ui| {
                            ui.weak("Y");
                            let r = ui.add_sized(
                                [cell_w, input_h],
                                egui::DragValue::new(&mut sy).range(1..=max_d),
                            );
                            changed |= r.changed();
                            resize_active |= r.dragged() || r.has_focus();
                        });
                        ui.vertical(|ui| {
                            ui.weak("Z");
                            let r = ui.add_sized(
                                [cell_w, input_h],
                                egui::DragValue::new(&mut sz).range(1..=max_d),
                            );
                            changed |= r.changed();
                            resize_active |= r.dragged() || r.has_focus();
                        });
                        ui.vertical(|ui| {
                            ui.weak(" ");
                            if ui
                                .add_sized([crop_w, input_h], egui::Button::new("Crop"))
                                .on_hover_text("Remove empty outer layers around the shape")
                                .clicked()
                            {
                                let before = grid.clone();
                                let before_c = color_ctx.as_ref().map(|c| c.colors.clone());
                                let trimmed = if let Some(ref mut ctx) = color_ctx {
                                    grid.trim_with_colors(ctx.colors)
                                } else {
                                    grid.trim()
                                };
                                if trimmed {
                                    self.pending_undo_grid = Some(before);
                                    self.pending_undo_colors = before_c;
                                    self.z_layer = self.z_layer.min(grid.max.z - 1);
                                    sx = grid.max.x;
                                    sy = grid.max.y;
                                    sz = grid.max.z;
                                    modified = true;
                                }
                            }
                        });
                    });

                    if changed {
                        if !self.resize_undo_pushed {
                            self.pending_undo_grid = Some(grid.clone());
                            self.pending_undo_colors = color_ctx.as_ref().map(|c| c.colors.clone());
                            self.resize_undo_pushed = true;
                        }
                        let new_max = Int3D::new(sx, sy, sz);
                        *grid = grid.resized(new_max);
                        if let Some(ref mut ctx) = color_ctx {
                            *ctx.colors = ctx.colors.resized(new_max);
                        }
                        self.z_layer = self.z_layer.min(sz - 1);
                        modified = true;
                    }
                    if !resize_active {
                        self.resize_undo_pushed = false;
                    }
                });
            ui.add_space(4.0);
        }

        // Drawing symmetry & stream toggles with original Delphi glyphs
        let tool_sz = if is_mobile {
            let lbl_w = 42.0;
            let gap = 6.0;
            let w = ((ui.available_width() - lbl_w - gap * 3.0) / 3.0)
                .floor()
                .max(48.0);
            Vec2::new(w, 40.0)
        } else {
            Vec2::new(40.0, 32.0)
        };
        egui::Grid::new("editor_sym_grid")
            .num_columns(4)
            .spacing([6.0, if is_mobile { 6.0 } else { 4.0 }])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    info_icon(
                        ui,
                        "Mirror painted voxels across the center of the selected axis (X, Y, or Z)",
                    );
                    ui.label("Sym:").on_hover_text(
                        "Mirror painted voxels across the center of the selected axis (X, Y, or Z)",
                    );
                });
                if glyph_button(ui, icons.sym_x.as_ref(), tool_sz, "X", self.sym_x, true)
                    .on_hover_text("Symmetry along X axis")
                    .clicked()
                {
                    self.sym_x = !self.sym_x;
                }
                if glyph_button(ui, icons.sym_y.as_ref(), tool_sz, "Y", self.sym_y, true)
                    .on_hover_text("Symmetry along Y axis")
                    .clicked()
                {
                    self.sym_y = !self.sym_y;
                }
                if glyph_button(ui, icons.sym_z.as_ref(), tool_sz, "Z", self.sym_z, true)
                    .on_hover_text("Symmetry along Z axis")
                    .clicked()
                {
                    self.sym_z = !self.sym_z;
                }
                ui.end_row();

                ui.horizontal(|ui| {
                    info_icon(
                        ui,
                        "Extrude painted voxels through the full span of the selected axis (X, Y, or Z)",
                    );
                    ui.label("Line:").on_hover_text(
                        "Extrude painted voxels through the full span of the selected axis (X, Y, or Z)",
                    );
                });
                if glyph_button(ui, icons.stream_x.as_ref(), tool_sz, "X", self.stream_x, true)
                    .on_hover_text("Fill line along X axis")
                    .clicked()
                {
                    self.stream_x = !self.stream_x;
                }
                if glyph_button(ui, icons.stream_y.as_ref(), tool_sz, "Y", self.stream_y, true)
                    .on_hover_text("Fill line along Y axis")
                    .clicked()
                {
                    self.stream_y = !self.stream_y;
                }
                if glyph_button(ui, icons.stream_z.as_ref(), tool_sz, "Z", self.stream_z, true)
                    .on_hover_text("Fill line along Z axis")
                    .clicked()
                {
                    self.stream_z = !self.stream_z;
                }
                ui.end_row();
            });

        ui.add_space(if is_mobile { 8.0 } else { 4.0 });

        // Transform controls matching original PuzzEditFrame icons & axis alignment
        let mut move_delta: Option<(i16, i16, i16)> = None;
        let mut rot_idx: Option<u8> = None;
        let mut mirror_axis: Option<u8> = None;

        egui::CollapsingHeader::new(egui::RichText::new("Transform").strong())
            .id_salt("editor_transform")
            .default_open(true)
            .show(ui, |ui| {
        if is_mobile {
            // At most 3 items per row with generous touch height.
            let gap = 6.0;
            let axis_w = 24.0;
            let half_btn_w = ((ui.available_width() - axis_w - gap * 2.0) / 2.0)
                .floor()
                .max(64.0);
            let half_btn = Vec2::new(half_btn_w, 40.0);
            let third_btn_w = ((ui.available_width() - gap * 2.0) / 3.0).floor().max(64.0);
            let third_btn = Vec2::new(third_btn_w, 40.0);

            ui.weak("Move");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.add_sized([axis_w, half_btn.y], egui::Label::new("X"));
                if glyph_button(ui, icons.move_left.as_ref(), half_btn, "−X", false, true)
                    .on_hover_text("Move −X (left)")
                    .clicked()
                {
                    move_delta = Some((-1, 0, 0));
                }
                if glyph_button(ui, icons.move_right.as_ref(), half_btn, "+X", false, true)
                    .on_hover_text("Move +X (right)")
                    .clicked()
                {
                    move_delta = Some((1, 0, 0));
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.add_sized([axis_w, half_btn.y], egui::Label::new("Y"));
                if glyph_button(ui, icons.move_up.as_ref(), half_btn, "−Y", false, true)
                    .on_hover_text("Move −Y (up)")
                    .clicked()
                {
                    move_delta = Some((0, -1, 0));
                }
                if glyph_button(ui, icons.move_down.as_ref(), half_btn, "+Y", false, true)
                    .on_hover_text("Move +Y (down)")
                    .clicked()
                {
                    move_delta = Some((0, 1, 0));
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.add_sized([axis_w, half_btn.y], egui::Label::new("Z"));
                if glyph_button(ui, icons.move_front.as_ref(), half_btn, "−Z", false, true)
                    .on_hover_text("Move −Z (front)")
                    .clicked()
                {
                    move_delta = Some((0, 0, -1));
                }
                if glyph_button(ui, icons.move_back.as_ref(), half_btn, "+Z", false, true)
                    .on_hover_text("Move +Z (back)")
                    .clicked()
                {
                    move_delta = Some((0, 0, 1));
                }
            });

            ui.add_space(4.0);
            ui.weak("Rotate");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.add_sized([axis_w, half_btn.y], egui::Label::new("X"));
                if glyph_button(ui, icons.rot_x_up.as_ref(), half_btn, "X+", false, true)
                    .on_hover_text("Rotate X+")
                    .clicked()
                {
                    rot_idx = Some(12);
                }
                if glyph_button(ui, icons.rot_x_down.as_ref(), half_btn, "X−", false, true)
                    .on_hover_text("Rotate X−")
                    .clicked()
                {
                    rot_idx = Some(4);
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.add_sized([axis_w, half_btn.y], egui::Label::new("Y"));
                if glyph_button(ui, icons.rot_y_left.as_ref(), half_btn, "Y−", false, true)
                    .on_hover_text("Rotate Y−")
                    .clicked()
                {
                    rot_idx = Some(16);
                }
                if glyph_button(ui, icons.rot_y_right.as_ref(), half_btn, "Y+", false, true)
                    .on_hover_text("Rotate Y+")
                    .clicked()
                {
                    rot_idx = Some(22);
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.add_sized([axis_w, half_btn.y], egui::Label::new("Z"));
                if glyph_button(ui, icons.rot_z_left.as_ref(), half_btn, "Z−", false, true)
                    .on_hover_text("Rotate Z−")
                    .clicked()
                {
                    rot_idx = Some(3);
                }
                if glyph_button(ui, icons.rot_z_right.as_ref(), half_btn, "Z+", false, true)
                    .on_hover_text("Rotate Z+")
                    .clicked()
                {
                    rot_idx = Some(1);
                }
            });

            ui.add_space(4.0);
            ui.weak("Mirror");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                if glyph_button(ui, icons.mirror_x.as_ref(), third_btn, "X", false, true)
                    .on_hover_text("Mirror along X axis")
                    .clicked()
                {
                    mirror_axis = Some(0);
                }
                if glyph_button(ui, icons.mirror_y.as_ref(), third_btn, "Y", false, true)
                    .on_hover_text("Mirror along Y axis")
                    .clicked()
                {
                    mirror_axis = Some(1);
                }
                if glyph_button(ui, icons.mirror_z.as_ref(), third_btn, "Z", false, true)
                    .on_hover_text("Mirror along Z axis")
                    .clicked()
                {
                    mirror_axis = Some(2);
                }
            });
        } else {
            let pair_btn = Vec2::new(28.0, 26.0);
            let pair_gap = 3.0;
            let mirror_btn = Vec2::new(pair_btn.x * 2.0 + pair_gap, 24.0);

            egui::Grid::new("editor_transform_grid")
                .num_columns(4)
                .spacing([8.0, 5.0])
                .show(ui, |ui| {
                    // Header row
                    ui.label("");
                    ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                        ui.weak("X");
                    });
                    ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                        ui.weak("Y");
                    });
                    ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                        ui.weak("Z");
                    });
                    ui.end_row();

                    // Move row
                    ui.label("Move:");
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = pair_gap;
                        if glyph_button(ui, icons.move_left.as_ref(), pair_btn, "−X", false, true)
                            .on_hover_text("Move −X (left)")
                            .clicked()
                        {
                            move_delta = Some((-1, 0, 0));
                        }
                        if glyph_button(ui, icons.move_right.as_ref(), pair_btn, "+X", false, true)
                            .on_hover_text("Move +X (right)")
                            .clicked()
                        {
                            move_delta = Some((1, 0, 0));
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = pair_gap;
                        if glyph_button(ui, icons.move_up.as_ref(), pair_btn, "−Y", false, true)
                            .on_hover_text("Move −Y (up)")
                            .clicked()
                        {
                            move_delta = Some((0, -1, 0));
                        }
                        if glyph_button(ui, icons.move_down.as_ref(), pair_btn, "+Y", false, true)
                            .on_hover_text("Move +Y (down)")
                            .clicked()
                        {
                            move_delta = Some((0, 1, 0));
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = pair_gap;
                        if glyph_button(ui, icons.move_front.as_ref(), pair_btn, "−Z", false, true)
                            .on_hover_text("Move −Z (front)")
                            .clicked()
                        {
                            move_delta = Some((0, 0, -1));
                        }
                        if glyph_button(ui, icons.move_back.as_ref(), pair_btn, "+Z", false, true)
                            .on_hover_text("Move +Z (back)")
                            .clicked()
                        {
                            move_delta = Some((0, 0, 1));
                        }
                    });
                    ui.end_row();

                    // Rotate row
                    ui.label("Rotate:");
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = pair_gap;
                        if glyph_button(ui, icons.rot_x_up.as_ref(), pair_btn, "X+", false, true)
                            .on_hover_text("Rotate X+")
                            .clicked()
                        {
                            rot_idx = Some(12);
                        }
                        if glyph_button(ui, icons.rot_x_down.as_ref(), pair_btn, "X−", false, true)
                            .on_hover_text("Rotate X−")
                            .clicked()
                        {
                            rot_idx = Some(4);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = pair_gap;
                        if glyph_button(ui, icons.rot_y_left.as_ref(), pair_btn, "Y−", false, true)
                            .on_hover_text("Rotate Y−")
                            .clicked()
                        {
                            rot_idx = Some(16);
                        }
                        if glyph_button(ui, icons.rot_y_right.as_ref(), pair_btn, "Y+", false, true)
                            .on_hover_text("Rotate Y+")
                            .clicked()
                        {
                            rot_idx = Some(22);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = pair_gap;
                        if glyph_button(ui, icons.rot_z_left.as_ref(), pair_btn, "Z−", false, true)
                            .on_hover_text("Rotate Z−")
                            .clicked()
                        {
                            rot_idx = Some(3);
                        }
                        if glyph_button(ui, icons.rot_z_right.as_ref(), pair_btn, "Z+", false, true)
                            .on_hover_text("Rotate Z+")
                            .clicked()
                        {
                            rot_idx = Some(1);
                        }
                    });
                    ui.end_row();

                    // Mirror row
                    ui.label("Mirror:");
                    if glyph_button(ui, icons.mirror_x.as_ref(), mirror_btn, "X", false, true)
                        .on_hover_text("Mirror along X axis")
                        .clicked()
                    {
                        mirror_axis = Some(0);
                    }
                    if glyph_button(ui, icons.mirror_y.as_ref(), mirror_btn, "Y", false, true)
                        .on_hover_text("Mirror along Y axis")
                        .clicked()
                    {
                        mirror_axis = Some(1);
                    }
                    if glyph_button(ui, icons.mirror_z.as_ref(), mirror_btn, "Z", false, true)
                        .on_hover_text("Mirror along Z axis")
                        .clicked()
                    {
                        mirror_axis = Some(2);
                    }
                    ui.end_row();
                });
        }
        });

        if let Some((dx, dy, dz)) = move_delta {
            let before = grid.clone();
            let before_c = color_ctx.as_ref().map(|c| c.colors.clone());
            let mut next = grid.moved(dx, dy, dz);
            Self::apply_mask(&mut next, mask);
            if next != before {
                self.pending_undo_grid = Some(before);
                self.pending_undo_colors = before_c;
                *grid = next;
                if let Some(ref mut ctx) = color_ctx {
                    let mut nc = ctx.colors.moved(dx, dy, dz);
                    Self::apply_mask(&mut nc, mask);
                    *ctx.colors = nc;
                }
                modified = true;
            }
        }
        if let Some(r) = rot_idx {
            let before = grid.clone();
            let before_c = color_ctx.as_ref().map(|c| c.colors.clone());
            let mut next = grid.rotated(r);
            Self::apply_mask(&mut next, mask);
            if next != before {
                self.pending_undo_grid = Some(before);
                self.pending_undo_colors = before_c;
                *grid = next;
                if let Some(ref mut ctx) = color_ctx {
                    let mut nc = ctx.colors.rotated(r);
                    Self::apply_mask(&mut nc, mask);
                    *ctx.colors = nc;
                }
                self.z_layer = self.z_layer.min(grid.max.z - 1);
                modified = true;
            }
        }
        if let Some(axis) = mirror_axis {
            let before = grid.clone();
            let before_c = color_ctx.as_ref().map(|c| c.colors.clone());
            let mut next = grid.mirrored(axis);
            Self::apply_mask(&mut next, mask);
            if next != before {
                self.pending_undo_grid = Some(before);
                self.pending_undo_colors = before_c;
                *grid = next;
                if let Some(ref mut ctx) = color_ctx {
                    let mut nc = ctx.colors.mirrored(axis);
                    Self::apply_mask(&mut nc, mask);
                    *ctx.colors = nc;
                }
                modified = true;
            }
        }

        modified
    }
}
