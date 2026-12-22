use eframe::egui::{
    self, Color32, ColorImage, Pos2, Rect, Response, Sense, Stroke, StrokeKind, TextureHandle,
    TextureOptions, Vec2,
};

/// Embedded original Delphi 5 application icon (`MAINICON`, 64x64 RGBA PNG).
pub const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icons/app_icon.png");

/// Decode the embedded application icon into `egui::IconData` for the native window/taskbar.
#[cfg(not(target_arch = "wasm32"))]
pub fn load_app_icon_data() -> Option<egui::IconData> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(APP_ICON_PNG));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let raw = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for &[r, g, b] in raw.as_chunks::<3>().0 {
                out.extend_from_slice(&[r, g, b, 255]);
            }
            out
        }
        _ => return None,
    };
    Some(egui::IconData {
        rgba,
        width: info.width,
        height: info.height,
    })
}

/// Embedded original Delphi 5 icons decoded once into `egui::TextureHandle`s.
pub struct AppIcons {
    pub app: Option<TextureHandle>,

    pub tb_open: Option<TextureHandle>,
    pub tb_save: Option<TextureHandle>,
    pub tb_pieces: Option<TextureHandle>,
    pub tb_result: Option<TextureHandle>,
    pub tb_solve: Option<TextureHandle>,
    pub tb_play: Option<TextureHandle>,
    pub tb_undo: Option<TextureHandle>,
    pub tb_info: Option<TextureHandle>,

    pub piece_new: Option<TextureHandle>,
    pub piece_copy: Option<TextureHandle>,
    pub piece_delete: Option<TextureHandle>,

    pub sym_x: Option<TextureHandle>,
    pub sym_y: Option<TextureHandle>,
    pub sym_z: Option<TextureHandle>,
    pub stream_x: Option<TextureHandle>,
    pub stream_y: Option<TextureHandle>,
    pub stream_z: Option<TextureHandle>,

    pub move_left: Option<TextureHandle>,
    pub move_right: Option<TextureHandle>,
    pub move_up: Option<TextureHandle>,
    pub move_down: Option<TextureHandle>,
    pub move_front: Option<TextureHandle>,
    pub move_back: Option<TextureHandle>,

    pub rot_x_up: Option<TextureHandle>,
    pub rot_x_down: Option<TextureHandle>,
    pub rot_y_left: Option<TextureHandle>,
    pub rot_y_right: Option<TextureHandle>,
    pub rot_z_left: Option<TextureHandle>,
    pub rot_z_right: Option<TextureHandle>,

    pub mirror_x: Option<TextureHandle>,
    pub mirror_y: Option<TextureHandle>,
    pub mirror_z: Option<TextureHandle>,
}

impl AppIcons {
    pub fn load(ctx: &egui::Context) -> Self {
        let ld = |name: &str, bytes: &[u8]| {
            load_png_texture(ctx, name, bytes, TextureOptions::NEAREST)
        };
        Self {
            app: load_png_texture(ctx, "app_icon", APP_ICON_PNG, TextureOptions::LINEAR),

            tb_open: ld("tb_open", include_bytes!("../assets/icons/toolbar_00.png")),
            tb_save: ld("tb_save", include_bytes!("../assets/icons/toolbar_01.png")),
            tb_pieces: ld("tb_pieces", include_bytes!("../assets/icons/toolbar_02.png")),
            tb_result: ld("tb_result", include_bytes!("../assets/icons/toolbar_03.png")),
            tb_solve: ld("tb_solve", include_bytes!("../assets/icons/toolbar_04.png")),
            tb_play: ld("tb_play", include_bytes!("../assets/icons/toolbar_09.png")),
            tb_undo: ld("tb_undo", include_bytes!("../assets/icons/toolbar_07.png")),
            tb_info: ld("tb_info", include_bytes!("../assets/icons/toolbar_10.png")),

            piece_new: ld(
                "piece_new",
                include_bytes!("../assets/icons/piece_SpeedButtonNewPiece.png"),
            ),
            piece_copy: ld(
                "piece_copy",
                include_bytes!("../assets/icons/piece_SpeedButtonCopyPiece.png"),
            ),
            piece_delete: ld(
                "piece_delete",
                include_bytes!("../assets/icons/piece_SpeedButtonDeletePiece.png"),
            ),

            sym_x: ld("sym_x", include_bytes!("../assets/icons/edit_ToolsSymX.png")),
            sym_y: ld("sym_y", include_bytes!("../assets/icons/edit_ToolsSymY.png")),
            sym_z: ld("sym_z", include_bytes!("../assets/icons/edit_ToolsSymZ.png")),
            stream_x: ld(
                "stream_x",
                include_bytes!("../assets/icons/edit_ToolsStreamX.png"),
            ),
            stream_y: ld(
                "stream_y",
                include_bytes!("../assets/icons/edit_ToolsStreamY.png"),
            ),
            stream_z: ld(
                "stream_z",
                include_bytes!("../assets/icons/edit_ToolsStreamZ.png"),
            ),

            move_left: ld(
                "move_left",
                include_bytes!("../assets/icons/edit_MoveLeft.png"),
            ),
            move_right: ld(
                "move_right",
                include_bytes!("../assets/icons/edit_MoveRight.png"),
            ),
            move_up: ld("move_up", include_bytes!("../assets/icons/edit_MoveUp.png")),
            move_down: ld(
                "move_down",
                include_bytes!("../assets/icons/edit_MoveDown.png"),
            ),
            move_front: ld(
                "move_front",
                include_bytes!("../assets/icons/edit_MoveFront.png"),
            ),
            move_back: ld(
                "move_back",
                include_bytes!("../assets/icons/edit_MoveBack.png"),
            ),

            rot_x_up: ld(
                "rot_x_up",
                include_bytes!("../assets/icons/edit_RotateXUp.png"),
            ),
            rot_x_down: ld(
                "rot_x_down",
                include_bytes!("../assets/icons/edit_RotateXDown.png"),
            ),
            rot_y_left: ld(
                "rot_y_left",
                include_bytes!("../assets/icons/edit_RotateYLeft.png"),
            ),
            rot_y_right: ld(
                "rot_y_right",
                include_bytes!("../assets/icons/edit_RotateYRight.png"),
            ),
            rot_z_left: ld(
                "rot_z_left",
                include_bytes!("../assets/icons/edit_RotateZLeft.png"),
            ),
            rot_z_right: ld(
                "rot_z_right",
                include_bytes!("../assets/icons/edit_RotateZRight.png"),
            ),

            mirror_x: ld(
                "mirror_x",
                include_bytes!("../assets/icons/edit_MirrorX.png"),
            ),
            mirror_y: ld(
                "mirror_y",
                include_bytes!("../assets/icons/edit_MirrorY.png"),
            ),
            mirror_z: ld(
                "mirror_z",
                include_bytes!("../assets/icons/edit_MirrorZ.png"),
            ),
        }
    }
}

fn load_png_texture(
    ctx: &egui::Context,
    name: &str,
    bytes: &[u8],
    options: TextureOptions,
) -> Option<TextureHandle> {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let raw = &buf[..info.buffer_size()];
    let image = match info.color_type {
        png::ColorType::Rgba => {
            ColorImage::from_rgba_unmultiplied([info.width as usize, info.height as usize], raw)
        }
        png::ColorType::Rgb => {
            ColorImage::from_rgb([info.width as usize, info.height as usize], raw)
        }
        _ => return None,
    };
    Some(ctx.load_texture(name, image, options))
}

/// Draw a fixed-size toolbar button containing an embedded Delphi icon and text label.
pub fn toolbar_button(
    ui: &mut egui::Ui,
    icon: Option<&TextureHandle>,
    label: &str,
    selected: bool,
    enabled: bool,
) -> Response {
    toolbar_button_impl(ui, icon, label, selected, enabled, false)
}

/// Same as `toolbar_button`, but horizontally mirrors the icon (used for Redo from Undo icon).
pub fn toolbar_button_flipped(
    ui: &mut egui::Ui,
    icon: Option<&TextureHandle>,
    label: &str,
    selected: bool,
    enabled: bool,
) -> Response {
    toolbar_button_impl(ui, icon, label, selected, enabled, true)
}

fn toolbar_button_impl(
    ui: &mut egui::Ui,
    icon: Option<&TextureHandle>,
    label: &str,
    selected: bool,
    enabled: bool,
    flip_x: bool,
) -> Response {
    let btn_h = 26.0;
    let icon_h = 16.0;
    let icon_w = icon.map_or(0.0, |t| {
        let sz = t.resolution_vec2();
        (sz.x / sz.y.max(1.0) * icon_h).clamp(14.0, 38.0)
    });
    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let text_galley = ui.painter().layout_no_wrap(
        label.to_string(),
        font_id,
        Color32::WHITE,
    );
    let pad_x = 8.0;
    let gap = if icon.is_some() { 5.0 } else { 0.0 };
    let total_w = pad_x * 2.0 + icon_w + gap + text_galley.size().x;

    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(total_w, btn_h), sense);

    let (bg, border, fg) = if !enabled {
        (
            Color32::from_rgb(38, 41, 48),
            Color32::from_rgb(55, 58, 66),
            Color32::from_rgb(120, 125, 135),
        )
    } else if selected {
        (
            Color32::from_rgb(24, 108, 152),
            Color32::from_rgb(76, 180, 232),
            Color32::WHITE,
        )
    } else if response.is_pointer_button_down_on() {
        (
            Color32::from_rgb(66, 72, 86),
            Color32::from_rgb(115, 124, 142),
            Color32::WHITE,
        )
    } else if response.hovered() {
        (
            Color32::from_rgb(58, 63, 75),
            Color32::from_rgb(98, 106, 124),
            Color32::WHITE,
        )
    } else {
        (
            Color32::from_rgb(44, 48, 57),
            Color32::from_rgb(70, 75, 88),
            Color32::from_rgb(225, 229, 238),
        )
    };

    let p = ui.painter();
    p.rect_filled(rect, 4.0, bg);
    p.rect_stroke(rect, 4.0, Stroke::new(1.0, border), StrokeKind::Inside);

    let mut x = rect.left() + pad_x;
    if let Some(tex) = icon {
        let img_rect = Rect::from_min_size(
            Pos2::new(x, rect.center().y - icon_h * 0.5),
            Vec2::new(icon_w, icon_h),
        );
        let tint = if enabled {
            Color32::WHITE
        } else {
            Color32::from_rgba_unmultiplied(180, 180, 180, 120)
        };
        let uv = if flip_x {
            Rect::from_min_max(Pos2::new(1.0, 0.0), Pos2::new(0.0, 1.0))
        } else {
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))
        };
        p.image(tex.id(), img_rect, uv, tint);
        x += icon_w + gap;
    }

    let text_pos = Pos2::new(x, rect.center().y - text_galley.size().y * 0.5);
    p.galley(text_pos, text_galley, fg);
    response
}

/// Draw a fixed-size toolbar dropdown button with a crisp vector down-caret.
pub fn toolbar_dropdown_button(ui: &mut egui::Ui, label: &str) -> Response {
    let btn_h = 26.0;
    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let text_galley =
        ui.painter()
            .layout_no_wrap(label.to_string(), font_id, Color32::WHITE);
    let pad_x = 8.0;
    let caret_w = 12.0;
    let total_w = pad_x * 2.0 + text_galley.size().x + caret_w;

    let (rect, response) = ui.allocate_exact_size(Vec2::new(total_w, btn_h), Sense::click());

    let (bg, border, fg) = if response.is_pointer_button_down_on() {
        (
            Color32::from_rgb(66, 72, 86),
            Color32::from_rgb(115, 124, 142),
            Color32::WHITE,
        )
    } else if response.hovered() {
        (
            Color32::from_rgb(58, 63, 75),
            Color32::from_rgb(98, 106, 124),
            Color32::WHITE,
        )
    } else {
        (
            Color32::from_rgb(44, 48, 57),
            Color32::from_rgb(70, 75, 88),
            Color32::from_rgb(225, 229, 238),
        )
    };

    let p = ui.painter();
    p.rect_filled(rect, 4.0, bg);
    p.rect_stroke(rect, 4.0, Stroke::new(1.0, border), StrokeKind::Inside);

    let text_pos = Pos2::new(
        rect.left() + pad_x,
        rect.center().y - text_galley.size().y * 0.5,
    );
    p.galley(text_pos, text_galley, fg);

    let cx = rect.right() - pad_x - 3.0;
    let cy = rect.center().y + 0.5;
    p.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(cx - 3.5, cy - 2.0),
            Pos2::new(cx + 3.5, cy - 2.0),
            Pos2::new(cx, cy + 2.5),
        ],
        fg,
        Stroke::NONE,
    ));

    response
}

/// Draw a fixed-size button with an embedded Delphi icon and centered label (no hover jitter).
pub fn icon_label_button(
    ui: &mut egui::Ui,
    icon: Option<&TextureHandle>,
    label: &str,
    size: Vec2,
    enabled: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);

    let (bg, border, fg) = if !enabled {
        (
            Color32::from_rgb(36, 39, 46),
            Color32::from_rgb(52, 56, 64),
            Color32::from_rgb(115, 120, 130),
        )
    } else if response.is_pointer_button_down_on() {
        (
            Color32::from_rgb(66, 72, 86),
            Color32::from_rgb(125, 135, 154),
            Color32::WHITE,
        )
    } else if response.hovered() {
        (
            Color32::from_rgb(58, 63, 75),
            Color32::from_rgb(106, 114, 132),
            Color32::WHITE,
        )
    } else {
        (
            Color32::from_rgb(44, 48, 57),
            Color32::from_rgb(72, 77, 90),
            Color32::from_rgb(225, 229, 238),
        )
    };

    let p = ui.painter();
    p.rect_filled(rect, 3.0, bg);
    p.rect_stroke(rect, 3.0, Stroke::new(1.0, border), StrokeKind::Inside);

    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let text_galley = p.layout_no_wrap(label.to_string(), font_id, fg);
    let icon_h = 14.0;
    let icon_w = icon.map_or(0.0, |t| {
        let sz = t.resolution_vec2();
        (sz.x / sz.y.max(1.0) * icon_h).clamp(14.0, 26.0)
    });
    let gap = if icon.is_some() { 5.0 } else { 0.0 };
    let content_w = icon_w + gap + text_galley.size().x;
    let mut x = rect.center().x - content_w * 0.5;

    if let Some(tex) = icon {
        let img_rect = Rect::from_min_size(
            Pos2::new(x, rect.center().y - icon_h * 0.5),
            Vec2::new(icon_w, icon_h),
        );
        let tint = if enabled {
            Color32::WHITE
        } else {
            Color32::from_rgba_unmultiplied(170, 170, 170, 110)
        };
        p.image(
            tex.id(),
            img_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            tint,
        );
        x += icon_w + gap;
    }

    let text_pos = Pos2::new(x, rect.center().y - text_galley.size().y * 0.5);
    p.galley(text_pos, text_galley, fg);
    response
}

/// Draw a fixed-size button displaying a centered Delphi bitmap glyph (with fallback label).
pub fn glyph_button(
    ui: &mut egui::Ui,
    icon: Option<&TextureHandle>,
    size: Vec2,
    fallback: &str,
    active: bool,
    enabled: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);

    let (bg, border) = if !enabled {
        (Color32::from_rgb(36, 39, 46), Color32::from_rgb(52, 56, 64))
    } else if active {
        (
            Color32::from_rgb(28, 98, 138),
            Color32::from_rgb(90, 195, 245),
        )
    } else if response.is_pointer_button_down_on() {
        (
            Color32::from_rgb(66, 72, 86),
            Color32::from_rgb(130, 140, 160),
        )
    } else if response.hovered() {
        (
            Color32::from_rgb(58, 63, 75),
            Color32::from_rgb(110, 120, 138),
        )
    } else {
        (Color32::from_rgb(44, 48, 57), Color32::from_rgb(72, 77, 90))
    };

    let p = ui.painter();
    p.rect_filled(rect, 3.0, bg);
    p.rect_stroke(rect, 3.0, Stroke::new(1.0, border), StrokeKind::Inside);

    if let Some(tex) = icon {
        let tex_sz = tex.resolution_vec2();
        let max_w = (size.x - 6.0).max(8.0);
        let max_h = (size.y - 6.0).max(8.0);
        let scale = (max_w / tex_sz.x.max(1.0))
            .min(max_h / tex_sz.y.max(1.0))
            .min(2.0);
        let draw_sz = tex_sz * scale;
        let img_rect = Rect::from_center_size(rect.center(), draw_sz);
        let tint = if enabled {
            Color32::WHITE
        } else {
            Color32::from_rgba_unmultiplied(170, 170, 170, 110)
        };
        p.image(
            tex.id(),
            img_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            tint,
        );
    } else {
        let fg = if enabled {
            Color32::from_rgb(225, 229, 238)
        } else {
            Color32::from_rgb(120, 125, 135)
        };
        p.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            fallback,
            egui::TextStyle::Button.resolve(ui.style()),
            fg,
        );
    }

    response
}

#[derive(Clone, Copy, Debug)]
pub enum MediaIcon {
    First,
    Prev,
    Play,
    Pause,
    Stop,
    Next,
    Last,
}

/// Crisp vector-painted media/playback button (never relies on emoji font glyphs).
pub fn media_button(
    ui: &mut egui::Ui,
    kind: MediaIcon,
    label: Option<&str>,
    width: f32,
    height: f32,
    enabled: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), sense);

    let (bg, border, fg) = if !enabled {
        (
            Color32::from_rgb(36, 39, 46),
            Color32::from_rgb(52, 56, 64),
            Color32::from_rgb(110, 115, 125),
        )
    } else if response.is_pointer_button_down_on() {
        (
            Color32::from_rgb(66, 72, 86),
            Color32::from_rgb(130, 140, 160),
            Color32::WHITE,
        )
    } else if response.hovered() {
        (
            Color32::from_rgb(58, 63, 75),
            Color32::from_rgb(108, 116, 134),
            Color32::WHITE,
        )
    } else {
        (
            Color32::from_rgb(44, 48, 57),
            Color32::from_rgb(72, 77, 90),
            Color32::from_rgb(225, 229, 238),
        )
    };

    let p = ui.painter();
    p.rect_filled(rect, 3.0, bg);
    p.rect_stroke(rect, 3.0, Stroke::new(1.0, border), StrokeKind::Inside);

    let r = 4.5;
    let label_galley = label.map(|txt| {
        p.layout_no_wrap(
            txt.to_string(),
            egui::TextStyle::Button.resolve(ui.style()),
            fg,
        )
    });
    let (icon_center, label_pos) = if let Some(ref galley) = label_galley {
        let icon_w = r * 1.8;
        let gap = 6.0;
        let content_w = icon_w + gap + galley.size().x;
        let start_x = rect.center().x - content_w * 0.5;
        (
            Pos2::new(start_x + icon_w * 0.5, rect.center().y),
            Some(Pos2::new(
                start_x + icon_w + gap,
                rect.center().y - galley.size().y * 0.5,
            )),
        )
    } else {
        (rect.center(), None)
    };

    match kind {
        MediaIcon::Play => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(icon_center.x - r * 0.7, icon_center.y - r),
                    Pos2::new(icon_center.x + r * 0.9, icon_center.y),
                    Pos2::new(icon_center.x - r * 0.7, icon_center.y + r),
                ],
                fg,
                Stroke::NONE,
            ));
        }
        MediaIcon::Pause => {
            let bw = 2.6;
            p.rect_filled(
                Rect::from_center_size(Pos2::new(icon_center.x - 2.6, icon_center.y), Vec2::new(bw, r * 1.9)),
                0.5,
                fg,
            );
            p.rect_filled(
                Rect::from_center_size(Pos2::new(icon_center.x + 2.6, icon_center.y), Vec2::new(bw, r * 1.9)),
                0.5,
                fg,
            );
        }
        MediaIcon::Stop => {
            p.rect_filled(Rect::from_center_size(icon_center, Vec2::splat(r * 1.7)), 1.0, fg);
        }
        MediaIcon::Next => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(icon_center.x - r * 0.65, icon_center.y - r * 0.9),
                    Pos2::new(icon_center.x + r * 0.8, icon_center.y),
                    Pos2::new(icon_center.x - r * 0.65, icon_center.y + r * 0.9),
                ],
                fg,
                Stroke::NONE,
            ));
        }
        MediaIcon::Prev => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(icon_center.x + r * 0.65, icon_center.y - r * 0.9),
                    Pos2::new(icon_center.x - r * 0.8, icon_center.y),
                    Pos2::new(icon_center.x + r * 0.65, icon_center.y + r * 0.9),
                ],
                fg,
                Stroke::NONE,
            ));
        }
        MediaIcon::First => {
            p.rect_filled(
                Rect::from_center_size(Pos2::new(icon_center.x - 4.0, icon_center.y), Vec2::new(2.0, r * 1.85)),
                0.5,
                fg,
            );
            p.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(icon_center.x + 4.5, icon_center.y - r * 0.85),
                    Pos2::new(icon_center.x - 2.3, icon_center.y),
                    Pos2::new(icon_center.x + 4.5, icon_center.y + r * 0.85),
                ],
                fg,
                Stroke::NONE,
            ));
        }
        MediaIcon::Last => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(icon_center.x - 4.5, icon_center.y - r * 0.85),
                    Pos2::new(icon_center.x + 2.3, icon_center.y),
                    Pos2::new(icon_center.x - 4.5, icon_center.y + r * 0.85),
                ],
                fg,
                Stroke::NONE,
            ));
            p.rect_filled(
                Rect::from_center_size(Pos2::new(icon_center.x + 4.0, icon_center.y), Vec2::new(2.0, r * 1.85)),
                0.5,
                fg,
            );
        }
    }

    if let (Some(galley), Some(pos)) = (label_galley, label_pos) {
        p.galley(pos, galley, fg);
    }

    response
}

#[derive(Clone, Copy, Debug)]
pub enum NavIcon {
    Hamburger,
    Back,
    Eye,
}

/// Touch-friendly vector-drawn navigation button (`☰`, `←`, or eye) for the mobile bottom bar.
pub fn nav_icon_button(ui: &mut egui::Ui, kind: NavIcon, size: Vec2) -> Response {
    nav_icon_toggle_button(ui, kind, size, false)
}

/// Touch-friendly vector-drawn navigation button with an active/selected highlight state.
pub fn nav_icon_toggle_button(
    ui: &mut egui::Ui,
    kind: NavIcon,
    size: Vec2,
    selected: bool,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let (bg, border, fg) = if selected {
        (
            Color32::from_rgb(24, 108, 152),
            Color32::from_rgb(76, 180, 232),
            Color32::WHITE,
        )
    } else if response.is_pointer_button_down_on() {
        (
            Color32::from_rgb(66, 72, 86),
            Color32::from_rgb(130, 140, 160),
            Color32::WHITE,
        )
    } else if response.hovered() {
        (
            Color32::from_rgb(56, 61, 73),
            Color32::from_rgb(104, 112, 130),
            Color32::WHITE,
        )
    } else {
        (
            Color32::from_rgb(42, 46, 55),
            Color32::from_rgb(68, 73, 86),
            Color32::from_rgb(225, 229, 238),
        )
    };

    let p = ui.painter();
    p.rect_filled(rect, 5.0, bg);
    p.rect_stroke(rect, 5.0, Stroke::new(1.0, border), StrokeKind::Inside);

    let c = rect.center();
    match kind {
        NavIcon::Hamburger => {
            let hw = 8.5;
            for dy in [-5.5f32, 0.0, 5.5] {
                p.line_segment(
                    [Pos2::new(c.x - hw, c.y + dy), Pos2::new(c.x + hw, c.y + dy)],
                    Stroke::new(2.0, fg),
                );
            }
        }
        NavIcon::Back => {
            p.line_segment(
                [Pos2::new(c.x - 6.5, c.y), Pos2::new(c.x + 7.5, c.y)],
                Stroke::new(2.0, fg),
            );
            p.line_segment(
                [Pos2::new(c.x - 7.0, c.y), Pos2::new(c.x - 1.0, c.y - 5.5)],
                Stroke::new(2.0, fg),
            );
            p.line_segment(
                [Pos2::new(c.x - 7.0, c.y), Pos2::new(c.x - 1.0, c.y + 5.5)],
                Stroke::new(2.0, fg),
            );
        }
        NavIcon::Eye => {
            let hw = 9.5;
            let hh = 5.8;
            let steps = 10;
            let mut upper = Vec::with_capacity(steps + 1);
            let mut lower = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let x = c.x - hw + t * hw * 2.0;
                let arch = (t * std::f32::consts::PI).sin() * hh;
                upper.push(Pos2::new(x, c.y - arch));
                lower.push(Pos2::new(x, c.y + arch));
            }
            p.add(egui::Shape::line(upper, Stroke::new(1.8, fg)));
            p.add(egui::Shape::line(lower, Stroke::new(1.8, fg)));
            p.circle_stroke(c, 3.0, Stroke::new(1.6, fg));
            p.circle_filled(c, 1.3, fg);
        }
    }

    response
}

/// Touch-friendly bottom navigation tab button with optional icon and label.
pub fn nav_tab_button(
    ui: &mut egui::Ui,
    icon: Option<&TextureHandle>,
    label: &str,
    size: Vec2,
    selected: bool,
    enabled: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);

    let (bg, border, fg) = if !enabled {
        (
            Color32::from_rgb(36, 39, 46),
            Color32::from_rgb(52, 56, 64),
            Color32::from_rgb(112, 118, 128),
        )
    } else if selected {
        (
            Color32::from_rgb(24, 108, 152),
            Color32::from_rgb(76, 180, 232),
            Color32::WHITE,
        )
    } else if response.is_pointer_button_down_on() {
        (
            Color32::from_rgb(66, 72, 86),
            Color32::from_rgb(122, 132, 152),
            Color32::WHITE,
        )
    } else if response.hovered() {
        (
            Color32::from_rgb(54, 59, 71),
            Color32::from_rgb(96, 104, 122),
            Color32::WHITE,
        )
    } else {
        (
            Color32::from_rgb(42, 46, 55),
            Color32::from_rgb(68, 73, 86),
            Color32::from_rgb(225, 229, 238),
        )
    };

    let p = ui.painter();
    p.rect_filled(rect, 5.0, bg);
    p.rect_stroke(rect, 5.0, Stroke::new(1.0, border), StrokeKind::Inside);

    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let text_galley = p.layout_no_wrap(label.to_string(), font_id, fg);
    let icon_h = 16.0;
    let icon_w = icon.map_or(0.0, |t| {
        let sz = t.resolution_vec2();
        (sz.x / sz.y.max(1.0) * icon_h).clamp(14.0, 26.0)
    });
    let gap = if icon.is_some() { 5.0 } else { 0.0 };
    let content_w = icon_w + gap + text_galley.size().x;
    let mut x = rect.center().x - content_w * 0.5;

    if let Some(tex) = icon {
        let img_rect = Rect::from_min_size(
            Pos2::new(x, rect.center().y - icon_h * 0.5),
            Vec2::new(icon_w, icon_h),
        );
        let tint = if enabled {
            Color32::WHITE
        } else {
            Color32::from_rgba_unmultiplied(170, 170, 170, 110)
        };
        p.image(
            tex.id(),
            img_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            tint,
        );
        x += icon_w + gap;
    }

    let text_pos = Pos2::new(x, rect.center().y - text_galley.size().y * 0.5);
    p.galley(text_pos, text_galley, fg);
    response
}

/// Compact vector-drawn camera icon button (tinted blue when a custom camera pose is saved).
pub fn camera_icon_button(ui: &mut egui::Ui, size: Vec2, saved: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let (bg, border, fg) = if saved {
        if response.hovered() {
            (
                Color32::from_rgb(32, 118, 166),
                Color32::from_rgb(100, 198, 248),
                Color32::WHITE,
            )
        } else {
            (
                Color32::from_rgb(24, 96, 138),
                Color32::from_rgb(72, 168, 220),
                Color32::WHITE,
            )
        }
    } else if response.hovered() {
        (
            Color32::from_rgb(56, 61, 73),
            Color32::from_rgb(104, 112, 130),
            Color32::from_rgb(235, 240, 248),
        )
    } else {
        (
            Color32::from_rgb(40, 44, 52),
            Color32::from_rgb(66, 71, 84),
            Color32::from_rgb(175, 182, 196),
        )
    };

    let p = ui.painter();
    p.rect_filled(rect, 3.0, bg);
    p.rect_stroke(rect, 3.0, Stroke::new(1.0, border), StrokeKind::Inside);

    let c = rect.center() + Vec2::new(0.0, 0.8);
    let body = Rect::from_center_size(c, Vec2::new(13.0, 9.0));
    p.rect_stroke(body, 1.5, Stroke::new(1.3, fg), StrokeKind::Inside);
    // Top viewfinder bump
    let bump = Rect::from_center_size(Pos2::new(c.x, body.top() - 1.5), Vec2::new(5.5, 2.5));
    p.rect_filled(bump, 0.5, fg);
    // Lens circle
    p.circle_stroke(c, 2.5, Stroke::new(1.3, fg));

    response
}

/// Paint a crisp circular `(i)` information badge at `center`.
fn draw_info_badge(
    p: &egui::Painter,
    center: Pos2,
    radius: f32,
    hovered: bool,
    enabled: bool,
) {
    let (fill, stroke, fg) = if hovered {
        (
            Color32::from_rgb(36, 98, 138),
            Color32::from_rgb(104, 198, 245),
            Color32::WHITE,
        )
    } else if !enabled {
        (
            Color32::from_rgb(36, 40, 48),
            Color32::from_rgb(80, 86, 100),
            Color32::from_rgb(125, 132, 146),
        )
    } else {
        (
            Color32::from_rgb(40, 46, 58),
            Color32::from_rgb(98, 108, 128),
            Color32::from_rgb(185, 194, 212),
        )
    };
    p.circle_filled(center, radius, fill);
    p.circle_stroke(center, radius, Stroke::new(1.0, stroke));
    // Crisp vector 'i' (dot + stem)
    let dot_r = (radius * 0.16).max(1.0);
    p.circle_filled(Pos2::new(center.x, center.y - radius * 0.36), dot_r, fg);
    p.line_segment(
        [
            Pos2::new(center.x, center.y - radius * 0.06),
            Pos2::new(center.x, center.y + radius * 0.44),
        ],
        Stroke::new((radius * 0.24).max(1.3), fg),
    );
}

/// Compact circular `(i)` info icon that shows a hover tooltip (even inside disabled UI).
pub fn info_icon(ui: &mut egui::Ui, tooltip: &str) -> Response {
    let size = 15.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    draw_info_badge(
        ui.painter(),
        rect.center(),
        6.2,
        response.hovered(),
        ui.is_enabled(),
    );
    response
        .on_hover_text(tooltip)
        .on_disabled_hover_text(tooltip)
}

/// Full-width checkbox row with the label on the left and the checkbox aligned right.
/// Pass `compact = true` on desktop for a tighter row height.
pub fn checkbox_row(
    ui: &mut egui::Ui,
    value: &mut bool,
    label: impl Into<egui::WidgetText>,
    compact: bool,
) -> Response {
    checkbox_row_impl(ui, value, label, None, compact)
}

/// Full-width checkbox row with an inline `(i)` badge and hover tooltip explaining the option.
pub fn checkbox_row_info(
    ui: &mut egui::Ui,
    value: &mut bool,
    label: impl Into<egui::WidgetText>,
    info: &str,
    compact: bool,
) -> Response {
    checkbox_row_impl(ui, value, label, Some(info), compact)
}

fn checkbox_row_impl(
    ui: &mut egui::Ui,
    value: &mut bool,
    label: impl Into<egui::WidgetText>,
    info: Option<&str>,
    compact: bool,
) -> Response {
    let w = ui.available_width().max(120.0);
    let h = if compact { 28.0 } else { 40.0 };
    let pad_x = if compact { 10.0 } else { 12.0 };
    let box_sz = if compact { 18.0 } else { 22.0 };
    let badge_r = if compact { 6.2 } else { 7.5 };
    let badge_space = if info.is_some() {
        badge_r * 2.0 + 8.0
    } else {
        0.0
    };
    let enabled = ui.is_enabled();
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(w, h), sense);

    if enabled && response.clicked() {
        *value = !*value;
        response.mark_changed();
    }

    let bg = if !enabled {
        Color32::from_rgb(31, 34, 41)
    } else if response.is_pointer_button_down_on() {
        Color32::from_rgb(56, 62, 74)
    } else if response.hovered() {
        Color32::from_rgb(44, 49, 59)
    } else {
        Color32::from_rgb(34, 38, 46)
    };
    let p = ui.painter();
    p.rect_filled(rect, 5.0, bg);
    p.rect_stroke(
        rect,
        5.0,
        Stroke::new(1.0, Color32::from_rgb(54, 59, 70)),
        StrokeKind::Inside,
    );

    let text: egui::WidgetText = label.into();
    let fg = if enabled {
        Color32::from_rgb(232, 236, 244)
    } else {
        Color32::from_rgb(132, 138, 150)
    };
    let max_text_w = (w - pad_x * 2.0 - box_sz - badge_space - 10.0).max(40.0);
    let galley = text.into_galley(ui, Some(egui::TextWrapMode::Wrap), max_text_w, egui::TextStyle::Body);
    p.galley(
        Pos2::new(rect.left() + pad_x, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );

    let box_rect = Rect::from_center_size(
        Pos2::new(rect.right() - pad_x - box_sz * 0.5, rect.center().y),
        Vec2::splat(box_sz),
    );
    if info.is_some() {
        let badge_center = Pos2::new(box_rect.left() - 8.0 - badge_r, rect.center().y);
        draw_info_badge(p, badge_center, badge_r, response.hovered(), enabled);
    }
    draw_checkbox_mark(p, box_rect, *value, enabled);
    if let Some(tip) = info {
        response = response.on_hover_text(tip).on_disabled_hover_text(tip);
    }
    response
}

/// Compact checkbox tile for grids (label left, checkbox right).
pub fn checkbox_tile(
    ui: &mut egui::Ui,
    value: &mut bool,
    label: impl Into<egui::WidgetText>,
    size: Vec2,
    compact: bool,
) -> Response {
    let box_sz = if compact { 16.0 } else { 20.0 };
    let pad_l = if compact { 8.0 } else { 10.0 };
    let pad_r = if compact { 7.0 } else { 8.0 };
    let enabled = ui.is_enabled();
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut response) = ui.allocate_exact_size(size, sense);

    if enabled && response.clicked() {
        *value = !*value;
        response.mark_changed();
    }

    let bg = if response.is_pointer_button_down_on() {
        Color32::from_rgb(58, 64, 76)
    } else if response.hovered() {
        Color32::from_rgb(46, 51, 61)
    } else {
        Color32::from_rgb(35, 39, 47)
    };
    let p = ui.painter();
    p.rect_filled(rect, 5.0, bg);
    p.rect_stroke(
        rect,
        5.0,
        Stroke::new(1.0, Color32::from_rgb(58, 63, 75)),
        StrokeKind::Inside,
    );

    let text: egui::WidgetText = label.into();
    let galley = text.into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        (size.x - pad_l - pad_r - box_sz - 6.0).max(20.0),
        egui::TextStyle::Button,
    );
    p.galley(
        Pos2::new(rect.left() + pad_l, rect.center().y - galley.size().y * 0.5),
        galley,
        Color32::from_rgb(232, 236, 244),
    );

    let box_rect = Rect::from_center_size(
        Pos2::new(rect.right() - pad_r - box_sz * 0.5, rect.center().y),
        Vec2::splat(box_sz),
    );
    draw_checkbox_mark(p, box_rect, *value, enabled);
    response
}

fn draw_checkbox_mark(p: &egui::Painter, box_rect: Rect, checked: bool, enabled: bool) {
    let (box_bg, box_border, mark_fg) = if !enabled {
        (
            if checked {
                Color32::from_rgb(45, 76, 98)
            } else {
                Color32::from_rgb(36, 40, 48)
            },
            Color32::from_rgb(76, 82, 94),
            Color32::from_rgb(160, 168, 180),
        )
    } else if checked {
        (
            Color32::from_rgb(26, 122, 174),
            Color32::from_rgb(82, 186, 238),
            Color32::WHITE,
        )
    } else {
        (
            Color32::from_rgb(26, 29, 36),
            Color32::from_rgb(98, 106, 124),
            Color32::WHITE,
        )
    };
    p.rect_filled(box_rect, 4.0, box_bg);
    p.rect_stroke(box_rect, 4.0, Stroke::new(1.4, box_border), StrokeKind::Inside);

    if checked {
        let c = box_rect.center();
        let s = box_rect.width() * 0.28;
        p.line_segment(
            [Pos2::new(c.x - s, c.y + 0.2 * s), Pos2::new(c.x - 0.15 * s, c.y + 0.9 * s)],
            Stroke::new(2.2, mark_fg),
        );
        p.line_segment(
            [Pos2::new(c.x - 0.15 * s, c.y + 0.9 * s), Pos2::new(c.x + 1.05 * s, c.y - 0.85 * s)],
            Stroke::new(2.2, mark_fg),
        );
    }
}

/// Full-width slider with its label (and optional right-aligned value text) on top.
/// Pass `compact = true` on desktop for a tighter rail and hit height.
pub fn full_slider<Num: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    label: &str,
    value_text: Option<&str>,
    value: &mut Num,
    range: std::ops::RangeInclusive<Num>,
    compact: bool,
) -> Response {
    full_slider_impl(ui, label, value_text, None, value, range, compact)
}

/// Full-width slider with an `(i)` info icon and hover tooltip explaining the setting.
pub fn full_slider_info<Num: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    label: &str,
    value_text: Option<&str>,
    info: &str,
    value: &mut Num,
    range: std::ops::RangeInclusive<Num>,
    compact: bool,
) -> Response {
    full_slider_impl(ui, label, value_text, Some(info), value, range, compact)
}

fn full_slider_impl<Num: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    label: &str,
    value_text: Option<&str>,
    info: Option<&str>,
    value: &mut Num,
    range: std::ops::RangeInclusive<Num>,
    compact: bool,
) -> Response {
    let mut resp: Option<Response> = None;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            let lbl = ui.label(label);
            if let Some(tip) = info {
                lbl.on_hover_text(tip).on_disabled_hover_text(tip);
                info_icon(ui, tip);
            }
            if let Some(val_txt) = value_text {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak(val_txt);
                });
            }
        });
        ui.scope(|ui| {
            let w = ui.available_width().max(80.0);
            ui.spacing_mut().slider_width = w;
            ui.spacing_mut().interact_size.y = if compact { 22.0 } else { 32.0 };
            ui.spacing_mut().slider_rail_height = if compact { 7.0 } else { 10.0 };
            resp = Some(ui.add(egui::Slider::new(value, range).show_value(false)));
        });
    });
    resp.unwrap()
}

/// Rounded segmented toggle button for sub-tabs and draw modes.
pub fn toggle_button(
    ui: &mut egui::Ui,
    label: &str,
    size: Vec2,
    selected: bool,
    enabled: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let (bg, border, fg) = if !enabled {
        (
            Color32::from_rgb(35, 38, 46),
            Color32::from_rgb(52, 56, 66),
            Color32::from_rgb(115, 122, 134),
        )
    } else if selected {
        (
            Color32::from_rgb(24, 108, 152),
            Color32::from_rgb(76, 180, 232),
            Color32::WHITE,
        )
    } else if response.is_pointer_button_down_on() {
        (
            Color32::from_rgb(64, 70, 84),
            Color32::from_rgb(120, 130, 150),
            Color32::WHITE,
        )
    } else if response.hovered() {
        (
            Color32::from_rgb(52, 57, 69),
            Color32::from_rgb(92, 100, 118),
            Color32::WHITE,
        )
    } else {
        (
            Color32::from_rgb(40, 44, 53),
            Color32::from_rgb(66, 72, 85),
            Color32::from_rgb(225, 229, 238),
        )
    };
    let p = ui.painter();
    p.rect_filled(rect, 5.0, bg);
    p.rect_stroke(rect, 5.0, Stroke::new(1.0, border), StrokeKind::Inside);

    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = p.layout_no_wrap(label.to_string(), font, fg);
    p.galley(rect.center() - galley.size() * 0.5, galley, fg);
    response
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn app_icon_decodes_to_64x64_rgba() {
        let icon = load_app_icon_data().expect("embedded app_icon.png should decode");
        assert_eq!(icon.width, 64);
        assert_eq!(icon.height, 64);
        assert_eq!(icon.rgba.len(), 64 * 64 * 4);
        // Top-left corner should be transparent background; icon should contain opaque pixels.
        assert_eq!(icon.rgba[3], 0);
        assert!(icon.rgba.as_chunks::<4>().0.iter().any(|px| px[3] == 255));
    }
}
