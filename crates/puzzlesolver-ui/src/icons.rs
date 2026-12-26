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

/// Crisp low-block-count procedural toolbar icons inspired by the classic Delphi block icons,
/// rendered vector-sharp at any DPI scale. The yellow outline is painted **only** when hovered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarIcon {
    Result,
    Placements,
    Generate,
    Pieces,
    Solutions,
    Movie,
    Maker,
    Undo,
    Redo,
    Info,
    #[allow(dead_code)]
    Download,
}

impl ToolbarIcon {
    fn logical_width(self, height: f32) -> f32 {
        match self {
            ToolbarIcon::Undo | ToolbarIcon::Redo => height * 1.05,
            ToolbarIcon::Download => height * 1.15,
            ToolbarIcon::Info => height * 1.25,
            ToolbarIcon::Pieces => height * 1.48,
            _ => height * 1.38,
        }
    }
}

fn with_alpha(c: Color32, enabled: bool) -> Color32 {
    if enabled {
        c
    } else {
        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (c.a() as f32 * 0.42).round() as u8)
    }
}

/// Paint a mini classic shaded puzzle block inside `r`.
fn paint_block(
    p: &egui::Painter,
    r: Rect,
    fill: Color32,
    hi: Color32,
    shade: Color32,
    border: Color32,
    enabled: bool,
) {
    let f = with_alpha(fill, enabled);
    let h = with_alpha(hi, enabled);
    let s = with_alpha(shade, enabled);
    let b = with_alpha(border, enabled);
    p.rect_filled(r, 0.5, f);
    // Subtle top/left highlight + bottom/right shade for classic beveled voxel look.
    let bevel = (r.height() * 0.16).clamp(0.8, 1.3);
    p.line_segment(
        [Pos2::new(r.left() + 0.5, r.top() + 0.7), Pos2::new(r.right() - 0.5, r.top() + 0.7)],
        Stroke::new(bevel, h),
    );
    p.line_segment(
        [Pos2::new(r.left() + 0.7, r.top() + 0.5), Pos2::new(r.left() + 0.7, r.bottom() - 0.5)],
        Stroke::new(bevel, h),
    );
    p.line_segment(
        [Pos2::new(r.left() + 0.5, r.bottom() - 0.7), Pos2::new(r.right() - 0.5, r.bottom() - 0.7)],
        Stroke::new(bevel, s),
    );
    p.line_segment(
        [Pos2::new(r.right() - 0.7, r.top() + 0.5), Pos2::new(r.right() - 0.7, r.bottom() - 0.5)],
        Stroke::new(bevel, s),
    );
    p.rect_stroke(r, 0.5, Stroke::new(0.8, b), StrokeKind::Inside);
}

fn paint_hover_outline_rect(p: &egui::Painter, r: Rect, glow: Color32) {
    p.rect_filled(r.expand(1.5), 1.6, glow);
}

/// Draw a procedural low-block toolbar icon inside `rect`. Yellow outline appears ONLY on hover.
pub fn paint_toolbar_icon(
    p: &egui::Painter,
    rect: Rect,
    icon: ToolbarIcon,
    hovered: bool,
    enabled: bool,
) {
    let glow = Color32::from_rgb(255, 224, 64);
    let show_glow = hovered && enabled;

    // Classic block palette matching original Delphi toolbar icons.
    let red = Color32::from_rgb(220, 62, 56);
    let red_hi = Color32::from_rgb(252, 128, 120);
    let red_sh = Color32::from_rgb(142, 24, 22);
    let red_dk = Color32::from_rgb(184, 38, 34);
    let red_dk_hi = Color32::from_rgb(232, 92, 86);
    let red_dk_sh = Color32::from_rgb(112, 18, 18);

    let grn = Color32::from_rgb(56, 178, 78);
    let grn_hi = Color32::from_rgb(134, 232, 144);
    let grn_sh = Color32::from_rgb(26, 108, 42);

    let seam = Color32::from_rgb(30, 32, 36);

    let cell = |origin: Pos2, cs: f32, x: f32, y: f32| -> Rect {
        Rect::from_min_size(Pos2::new(origin.x + x * cs, origin.y + y * cs), Vec2::splat(cs))
    };

    match icon {
        ToolbarIcon::Result => {
            // 3×2 checkered target block shape (classic toolbar_03 style).
            let cs = (rect.width() / 3.25).min(rect.height() / 2.25);
            let origin = Pos2::new(rect.center().x - 1.5 * cs, rect.center().y - cs);
            let full = Rect::from_min_size(origin, Vec2::new(3.0 * cs, 2.0 * cs));
            if show_glow {
                paint_hover_outline_rect(p, full, glow);
            }
            for gy in 0..2 {
                for gx in 0..3 {
                    let r = cell(origin, cs, gx as f32, gy as f32);
                    if (gx + gy) % 2 == 0 {
                        paint_block(p, r, red, red_hi, red_sh, seam, enabled);
                    } else {
                        paint_block(p, r, red_dk, red_dk_hi, red_dk_sh, seam, enabled);
                    }
                }
            }
        }
        ToolbarIcon::Pieces => {
            // Two separated L-triominoes: red L (left) and green L (right) — classic toolbar_02.
            let cs = (rect.width() / 3.8).min(rect.height() / 2.25);
            let gap = cs * 0.45;
            let total_w = 3.0 * cs + gap;
            let ox = rect.center().x - total_w * 0.5;
            let oy = rect.center().y - cs;
            let red_cells = [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0)];
            let grn_origin = Pos2::new(ox + gap, oy);
            let grn_cells = [(1.0, 0.0), (2.0, 0.0), (2.0, 1.0)];

            if show_glow {
                for &(cx, cy) in &red_cells {
                    paint_hover_outline_rect(p, cell(Pos2::new(ox, oy), cs, cx, cy), glow);
                }
                for &(cx, cy) in &grn_cells {
                    paint_hover_outline_rect(p, cell(grn_origin, cs, cx, cy), glow);
                }
            }
            for &(cx, cy) in &red_cells {
                paint_block(p, cell(Pos2::new(ox, oy), cs, cx, cy), red, red_hi, red_sh, seam, enabled);
            }
            for &(cx, cy) in &grn_cells {
                paint_block(p, cell(grn_origin, cs, cx, cy), grn, grn_hi, grn_sh, seam, enabled);
            }
        }
        ToolbarIcon::Solutions => {
            // The exact same red L + green L interlocked into a 3×2 target — classic toolbar_04.
            let cs = (rect.width() / 3.25).min(rect.height() / 2.25);
            let origin = Pos2::new(rect.center().x - 1.5 * cs, rect.center().y - cs);
            let full = Rect::from_min_size(origin, Vec2::new(3.0 * cs, 2.0 * cs));
            if show_glow {
                paint_hover_outline_rect(p, full, glow);
            }
            for &(cx, cy) in &[(0.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                paint_block(p, cell(origin, cs, cx, cy), red, red_hi, red_sh, seam, enabled);
            }
            for &(cx, cy) in &[(1.0, 0.0), (2.0, 0.0), (2.0, 1.0)] {
                paint_block(p, cell(origin, cs, cx, cy), grn, grn_hi, grn_sh, seam, enabled);
            }
        }
        ToolbarIcon::Placements => {
            // 3×2 subtle target grid with two distinct overlapping placement zone frames (cyan + amber).
            let cs = (rect.width() / 3.25).min(rect.height() / 2.25);
            let origin = Pos2::new(rect.center().x - 1.5 * cs, rect.center().y - cs);
            let full = Rect::from_min_size(origin, Vec2::new(3.0 * cs, 2.0 * cs));
            if show_glow {
                paint_hover_outline_rect(p, full, glow);
            }
            // Faint background target cells
            for gy in 0..2 {
                for gx in 0..3 {
                    let r = cell(origin, cs, gx as f32, gy as f32);
                    p.rect_filled(r, 0.4, with_alpha(Color32::from_rgba_unmultiplied(110, 120, 138, 65), enabled));
                    p.rect_stroke(
                        r,
                        0.4,
                        Stroke::new(0.7, with_alpha(Color32::from_rgba_unmultiplied(140, 152, 170, 130), enabled)),
                        StrokeKind::Inside,
                    );
                }
            }
            // Zone A: 2×2 cyan placement region on left
            let zone_a = Rect::from_min_size(origin, Vec2::new(2.0 * cs, 2.0 * cs));
            p.rect_filled(
                zone_a.shrink(0.8),
                1.0,
                with_alpha(Color32::from_rgba_unmultiplied(56, 172, 232, 115), enabled),
            );
            p.rect_stroke(
                zone_a.shrink(0.4),
                1.0,
                Stroke::new(1.3, with_alpha(Color32::from_rgb(72, 196, 252), enabled)),
                StrokeKind::Inside,
            );
            // Zone B: 2×1 amber placement region overlapping bottom-right
            let zone_b = Rect::from_min_size(Pos2::new(origin.x + cs, origin.y + cs), Vec2::new(2.0 * cs, cs));
            p.rect_filled(
                zone_b.shrink(0.8),
                1.0,
                with_alpha(Color32::from_rgba_unmultiplied(244, 180, 56, 145), enabled),
            );
            p.rect_stroke(
                zone_b.shrink(0.4),
                1.0,
                Stroke::new(1.3, with_alpha(Color32::from_rgb(255, 204, 88), enabled)),
                StrokeKind::Inside,
            );
        }
        ToolbarIcon::Generate => {
            // Solid teal L-base + amber block popping in + crisp gold 4-point sparkle star.
            let cs = (rect.width() / 3.45).min(rect.height() / 2.35);
            let origin = Pos2::new(rect.center().x - 1.5 * cs, rect.center().y - 0.85 * cs);
            let teal = Color32::from_rgb(44, 168, 162);
            let teal_hi = Color32::from_rgb(112, 224, 218);
            let teal_sh = Color32::from_rgb(22, 102, 98);
            let amb = Color32::from_rgb(238, 168, 44);
            let amb_hi = Color32::from_rgb(255, 214, 120);
            let amb_sh = Color32::from_rgb(154, 96, 14);
            let spark_c = Pos2::new(origin.x + 2.35 * cs, origin.y + 0.35 * cs);
            let sr = cs * 0.72;
            let base_cells = [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0)];
            let pop_rect = cell(origin, cs, 2.0, 1.0).translate(Vec2::new(0.0, -cs * 0.12));

            let star_pts = |c: Pos2, r_out: f32, r_in: f32| -> Vec<Pos2> {
                vec![
                    Pos2::new(c.x, c.y - r_out),
                    Pos2::new(c.x + r_in, c.y - r_in),
                    Pos2::new(c.x + r_out, c.y),
                    Pos2::new(c.x + r_in, c.y + r_in),
                    Pos2::new(c.x, c.y + r_out),
                    Pos2::new(c.x - r_in, c.y + r_in),
                    Pos2::new(c.x - r_out, c.y),
                    Pos2::new(c.x - r_in, c.y - r_in),
                ]
            };

            if show_glow {
                for &(cx, cy) in &base_cells {
                    paint_hover_outline_rect(p, cell(origin, cs, cx, cy), glow);
                }
                paint_hover_outline_rect(p, pop_rect, glow);
                p.add(egui::Shape::convex_polygon(
                    star_pts(spark_c, sr + 1.4, sr * 0.34 + 0.8),
                    glow,
                    Stroke::NONE,
                ));
            }
            for &(cx, cy) in &base_cells {
                paint_block(p, cell(origin, cs, cx, cy), teal, teal_hi, teal_sh, seam, enabled);
            }
            paint_block(p, pop_rect, amb, amb_hi, amb_sh, seam, enabled);
            p.add(egui::Shape::convex_polygon(
                star_pts(spark_c, sr, sr * 0.30),
                with_alpha(Color32::from_rgb(255, 224, 92), enabled),
                Stroke::new(0.7, with_alpha(Color32::from_rgb(138, 92, 12), enabled)),
            ));
        }
        ToolbarIcon::Movie => {
            // Classic red+green interlocked blocks framed in a dark filmstrip bezel + play badge.
            let fw = (rect.width() * 0.94).min(rect.height() * 1.40);
            let fh = (rect.height() * 0.94).min(fw / 1.32);
            let frame = Rect::from_center_size(rect.center(), Vec2::new(fw, fh));
            if show_glow {
                paint_hover_outline_rect(p, frame, glow);
            }
            p.rect_filled(frame, 1.5, with_alpha(Color32::from_rgb(36, 40, 48), enabled));
            p.rect_stroke(
                frame,
                1.5,
                Stroke::new(0.9, with_alpha(Color32::from_rgb(18, 20, 24), enabled)),
                StrokeKind::Inside,
            );
            // Tiny sprocket holes top & bottom
            let hole_c = with_alpha(Color32::from_rgb(214, 220, 230), enabled);
            for i in 0..4 {
                let hx = frame.left() + 2.2 + i as f32 * ((fw - 6.0) / 3.0);
                p.rect_filled(Rect::from_min_size(Pos2::new(hx, frame.top() + 1.0), Vec2::new(1.8, 1.3)), 0.3, hole_c);
                p.rect_filled(Rect::from_min_size(Pos2::new(hx, frame.bottom() - 2.3), Vec2::new(1.8, 1.3)), 0.3, hole_c);
            }
            // Inner 3×2 mini puzzle screen
            let screen = Rect::from_min_max(
                Pos2::new(frame.left() + 1.6, frame.top() + 3.1),
                Pos2::new(frame.right() - 1.6, frame.bottom() - 3.1),
            );
            let cw = screen.width() / 3.0;
            let ch = screen.height() / 2.0;
            let mcell = |x: f32, y: f32| {
                Rect::from_min_size(Pos2::new(screen.left() + x * cw, screen.top() + y * ch), Vec2::new(cw, ch))
            };
            for &(cx, cy) in &[(0.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                paint_block(p, mcell(cx, cy), red, red_hi, red_sh, seam, enabled);
            }
            for &(cx, cy) in &[(1.0, 0.0), (2.0, 0.0), (2.0, 1.0)] {
                paint_block(p, mcell(cx, cy), grn, grn_hi, grn_sh, seam, enabled);
            }
            // Crisp play triangle centered on screen
            let pc = screen.center();
            let pr = ch * 0.62;
            let tri = vec![
                Pos2::new(pc.x - pr * 0.6, pc.y - pr),
                Pos2::new(pc.x + pr * 0.95, pc.y),
                Pos2::new(pc.x - pr * 0.6, pc.y + pr),
            ];
            p.add(egui::Shape::convex_polygon(
                tri,
                with_alpha(Color32::from_rgb(255, 248, 224), enabled),
                Stroke::new(0.8, with_alpha(Color32::from_rgb(28, 30, 34), enabled)),
            ));
        }
        ToolbarIcon::Maker => {
            // Warm oak notched burr block + steel sawblade edge accent along lower-right.
            let cs = (rect.width() / 3.45).min(rect.height() / 2.35);
            let origin = Pos2::new(rect.center().x - 1.5 * cs, rect.center().y - cs);
            let oak = Color32::from_rgb(196, 138, 74);
            let oak_hi = Color32::from_rgb(232, 184, 122);
            let oak_sh = Color32::from_rgb(132, 84, 38);
            let oak_dk = Color32::from_rgb(168, 112, 56);
            let oak_dk_hi = Color32::from_rgb(212, 158, 96);
            let oak_dk_sh = Color32::from_rgb(112, 68, 28);
            let wood_cells = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (2.0, 0.0)];

            let saw_c = Pos2::new(origin.x + 2.15 * cs, origin.y + 1.35 * cs);
            let saw_r = cs * 0.72;
            let steel = with_alpha(Color32::from_rgb(196, 206, 220), enabled);
            let steel_dk = with_alpha(Color32::from_rgb(76, 86, 102), enabled);

            if show_glow {
                for &(cx, cy) in &wood_cells {
                    paint_hover_outline_rect(p, cell(origin, cs, cx, cy), glow);
                }
                p.circle_filled(saw_c, saw_r + 1.5, glow);
            }
            for &(cx, cy) in &wood_cells {
                let r = cell(origin, cs, cx, cy);
                if (cx + cy) as i32 % 2 == 0 {
                    paint_block(p, r, oak, oak_hi, oak_sh, seam, enabled);
                } else {
                    paint_block(p, r, oak_dk, oak_dk_hi, oak_dk_sh, seam, enabled);
                }
            }
            // Tiny crisp circular saw blade badge (maker / woodworking + fabrication icon)
            let teeth = 8;
            let mut blade_pts = Vec::with_capacity(teeth * 2);
            for i in 0..teeth * 2 {
                let ang = (i as f32 / (teeth * 2) as f32) * std::f32::consts::TAU - 0.3;
                let rr = if i % 2 == 0 { saw_r } else { saw_r * 0.70 };
                blade_pts.push(Pos2::new(saw_c.x + ang.cos() * rr, saw_c.y + ang.sin() * rr));
            }
            p.add(egui::Shape::convex_polygon(
                blade_pts,
                steel,
                Stroke::new(0.75, steel_dk),
            ));
            p.circle_filled(saw_c, (saw_r * 0.28).max(1.1), steel_dk);
        }
        ToolbarIcon::Undo | ToolbarIcon::Redo => {
            // Classic curved red arrow (toolbar_07 style), mirrored for Redo.
            let dir = if icon == ToolbarIcon::Redo { -1.0 } else { 1.0 };
            let c = rect.center();
            let s = rect.height().min(rect.width()) * 0.44;
            let arrow_fill = with_alpha(Color32::from_rgb(220, 54, 48), enabled);
            let arrow_border = with_alpha(Color32::from_rgb(104, 18, 18), enabled);

            // Arc path points (curves from bottom-right up to top-left for Undo)
            let tip = Pos2::new(c.x - dir * s * 0.85, c.y - s * 0.15);
            let head = vec![
                tip,
                Pos2::new(c.x - dir * s * 0.10, c.y - s * 0.78),
                Pos2::new(c.x - dir * s * 0.10, c.y + s * 0.42),
            ];
            let mut curve = Vec::with_capacity(9);
            for i in 0..=8 {
                let t = i as f32 / 8.0;
                let ang = -std::f32::consts::FRAC_PI_2 + t * std::f32::consts::PI * 0.92;
                let rx = s * 0.82;
                let ry = s * 0.68;
                curve.push(Pos2::new(
                    c.x - dir * s * 0.08 + dir * ang.cos() * rx,
                    c.y + s * 0.50 + ang.sin() * ry,
                ));
            }
            if show_glow {
                p.add(egui::Shape::line(
                    curve.clone(),
                    Stroke::new(5.6, glow),
                ));
                let ghead = vec![
                    Pos2::new(tip.x - dir * 1.4, tip.y),
                    Pos2::new(c.x - dir * s * 0.10 + dir * 1.4, c.y - s * 0.78 - 1.4),
                    Pos2::new(c.x - dir * s * 0.10 + dir * 1.4, c.y + s * 0.42 + 1.4),
                ];
                p.add(egui::Shape::convex_polygon(ghead, glow, Stroke::NONE));
            }
            p.add(egui::Shape::line(
                curve.clone(),
                Stroke::new(3.6, arrow_border),
            ));
            p.add(egui::Shape::line(curve, Stroke::new(2.2, arrow_fill)));
            p.add(egui::Shape::convex_polygon(
                head,
                arrow_fill,
                Stroke::new(0.9, arrow_border),
            ));
        }
        ToolbarIcon::Info => {
            // Subtle faded 3×2 blocks behind a bold royal-blue `i` circle — classic toolbar_10.
            let cs = (rect.width() / 3.4).min(rect.height() / 2.4);
            let origin = Pos2::new(rect.center().x - 1.5 * cs, rect.center().y - cs);
            let ghost_a = Color32::from_rgba_unmultiplied(165, 174, 190, 95);
            let ghost_b = Color32::from_rgba_unmultiplied(128, 138, 156, 95);
            let ghost_s = Color32::from_rgba_unmultiplied(84, 92, 108, 110);
            for gy in 0..2 {
                for gx in 0..3 {
                    let r = cell(origin, cs, gx as f32, gy as f32);
                    let f = if (gx + gy) % 2 == 0 { ghost_a } else { ghost_b };
                    p.rect_filled(r, 0.4, with_alpha(f, enabled));
                    p.rect_stroke(r, 0.4, Stroke::new(0.6, with_alpha(ghost_s, enabled)), StrokeKind::Inside);
                }
            }
            let c = rect.center();
            let rad = rect.height().min(rect.width()) * 0.43;
            if show_glow {
                p.circle_filled(c, rad + 1.5, glow);
            }
            p.circle_filled(c, rad, with_alpha(Color32::from_rgb(44, 120, 212), enabled));
            p.circle_stroke(c, rad, Stroke::new(0.9, with_alpha(Color32::from_rgb(20, 62, 124), enabled)));
            let white = with_alpha(Color32::WHITE, enabled);
            p.circle_filled(Pos2::new(c.x, c.y - rad * 0.40), (rad * 0.17).max(1.0), white);
            p.line_segment(
                [Pos2::new(c.x, c.y - rad * 0.08), Pos2::new(c.x, c.y + rad * 0.48)],
                Stroke::new((rad * 0.27).max(1.5), white),
            );
        }
        ToolbarIcon::Download => {
            // Crisp green downward arrow over a dark-slate tray bar (matches low-block style).
            let c = rect.center();
            let s = rect.height().min(rect.width()) * 0.46;
            let arrow_fill = with_alpha(Color32::from_rgb(56, 178, 78), enabled);
            let arrow_border = with_alpha(Color32::from_rgb(20, 74, 30), enabled);
            let tray_fill = with_alpha(Color32::from_rgb(92, 108, 132), enabled);
            let tray_border = with_alpha(Color32::from_rgb(28, 34, 44), enabled);

            let shaft = Rect::from_min_max(
                Pos2::new(c.x - s * 0.28, c.y - s * 0.90),
                Pos2::new(c.x + s * 0.28, c.y - s * 0.05),
            );
            let head = vec![
                Pos2::new(c.x - s * 0.68, c.y - s * 0.12),
                Pos2::new(c.x + s * 0.68, c.y - s * 0.12),
                Pos2::new(c.x, c.y + s * 0.48),
            ];
            let tray = Rect::from_min_max(
                Pos2::new(c.x - s * 0.85, c.y + s * 0.58),
                Pos2::new(c.x + s * 0.85, c.y + s * 0.94),
            );

            if show_glow {
                p.rect_filled(shaft.expand(1.4), 1.0, glow);
                let ghead = vec![
                    Pos2::new(c.x - s * 0.68 - 1.5, c.y - s * 0.12 - 1.1),
                    Pos2::new(c.x + s * 0.68 + 1.5, c.y - s * 0.12 - 1.1),
                    Pos2::new(c.x, c.y + s * 0.48 + 1.6),
                ];
                p.add(egui::Shape::convex_polygon(ghead, glow, Stroke::NONE));
                p.rect_filled(tray.expand(1.4), 1.2, glow);
            }

            p.rect_filled(shaft, 0.5, arrow_fill);
            p.rect_stroke(shaft, 0.5, Stroke::new(0.8, arrow_border), StrokeKind::Inside);
            p.add(egui::Shape::convex_polygon(head, arrow_fill, Stroke::new(0.85, arrow_border)));
            p.rect_filled(tray, 0.8, tray_fill);
            p.rect_stroke(tray, 0.8, Stroke::new(0.8, tray_border), StrokeKind::Inside);
        }
    }
}

/// Draw a fixed-size toolbar button with a crisp procedural vector icon (yellow outline on hover only).
pub fn toolbar_icon_button(
    ui: &mut egui::Ui,
    icon: ToolbarIcon,
    label: &str,
    selected: bool,
    enabled: bool,
) -> Response {
    let btn_h = 26.0;
    let icon_h = 16.0;
    let icon_w = icon.logical_width(icon_h);
    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let text_galley = ui.painter().layout_no_wrap(
        label.to_string(),
        font_id,
        Color32::PLACEHOLDER,
    );
    let pad_x = 8.0;
    let gap = 5.0;
    let total_w = pad_x * 2.0 + icon_w + gap + text_galley.size().x;

    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(total_w, btn_h), sense);

    let pal = crate::theme::UiPalette::from_ui(ui);
    let (bg, border, fg) = if !enabled {
        (pal.ctrl_bg_disabled, pal.ctrl_border_disabled, pal.ctrl_fg_disabled)
    } else if selected {
        (pal.accent_bg, pal.accent_border, pal.accent_fg)
    } else if response.is_pointer_button_down_on() {
        (pal.ctrl_bg_active, pal.ctrl_border_active, pal.ctrl_fg_hover)
    } else if response.hovered() {
        (pal.ctrl_bg_hover, pal.ctrl_border_hover, pal.ctrl_fg_hover)
    } else {
        (pal.ctrl_bg, pal.ctrl_border, pal.ctrl_fg)
    };

    let p = ui.painter();
    p.rect_filled(rect, 4.0, bg);
    p.rect_stroke(rect, 4.0, Stroke::new(1.0, border), StrokeKind::Inside);

    let x = rect.left() + pad_x;
    let icon_rect = Rect::from_min_size(
        Pos2::new(x, rect.center().y - icon_h * 0.5),
        Vec2::new(icon_w, icon_h),
    );
    paint_toolbar_icon(p, icon_rect, icon, response.hovered(), enabled);

    let text_pos = Pos2::new(x + icon_w + gap, rect.center().y - text_galley.size().y * 0.5);
    p.galley(text_pos, text_galley, fg);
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

    let pal = crate::theme::UiPalette::from_ui(ui);
    let (bg, border, fg) = if !enabled {
        (pal.ctrl_bg_disabled, pal.ctrl_border_disabled, pal.ctrl_fg_disabled)
    } else if response.is_pointer_button_down_on() {
        (pal.ctrl_bg_active, pal.ctrl_border_active, pal.ctrl_fg_hover)
    } else if response.hovered() {
        (pal.ctrl_bg_hover, pal.ctrl_border_hover, pal.ctrl_fg_hover)
    } else {
        (pal.ctrl_bg, pal.ctrl_border, pal.ctrl_fg)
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
            Color32::from_rgba_unmultiplied(255, 255, 255, 110)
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

    let pal = crate::theme::UiPalette::from_ui(ui);
    let (bg, border) = if !enabled {
        (pal.ctrl_bg_disabled, pal.ctrl_border_disabled)
    } else if active {
        (pal.accent_bg, pal.accent_border)
    } else if response.is_pointer_button_down_on() {
        (pal.ctrl_bg_active, pal.ctrl_border_active)
    } else if response.hovered() {
        (pal.ctrl_bg_hover, pal.ctrl_border_hover)
    } else {
        (pal.ctrl_bg, pal.ctrl_border)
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
            Color32::from_rgba_unmultiplied(255, 255, 255, 110)
        };
        p.image(
            tex.id(),
            img_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            tint,
        );
    } else {
        let fg = if !enabled {
            pal.ctrl_fg_disabled
        } else if active {
            pal.accent_fg
        } else {
            pal.ctrl_fg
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

    let pal = crate::theme::UiPalette::from_ui(ui);
    let (bg, border, fg) = if !enabled {
        (pal.ctrl_bg_disabled, pal.ctrl_border_disabled, pal.ctrl_fg_disabled)
    } else if response.is_pointer_button_down_on() {
        (pal.ctrl_bg_active, pal.ctrl_border_active, pal.ctrl_fg_hover)
    } else if response.hovered() {
        (pal.ctrl_bg_hover, pal.ctrl_border_hover, pal.ctrl_fg_hover)
    } else {
        (pal.ctrl_bg, pal.ctrl_border, pal.ctrl_fg)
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
    let pal = crate::theme::UiPalette::from_ui(ui);
    let (bg, border, fg) = if selected {
        (pal.accent_bg, pal.accent_border, pal.accent_fg)
    } else if response.is_pointer_button_down_on() {
        (pal.ctrl_bg_active, pal.ctrl_border_active, pal.ctrl_fg_hover)
    } else if response.hovered() {
        (pal.ctrl_bg_hover, pal.ctrl_border_hover, pal.ctrl_fg_hover)
    } else {
        (pal.ctrl_bg, pal.ctrl_border, pal.ctrl_fg)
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

/// Touch-friendly bottom navigation tab button with procedural vector icon and label.
pub fn nav_tab_button(
    ui: &mut egui::Ui,
    icon: ToolbarIcon,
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

    let pal = crate::theme::UiPalette::from_ui(ui);
    let (bg, border, fg) = if !enabled {
        (pal.ctrl_bg_disabled, pal.ctrl_border_disabled, pal.ctrl_fg_disabled)
    } else if selected {
        (pal.accent_bg, pal.accent_border, pal.accent_fg)
    } else if response.is_pointer_button_down_on() {
        (pal.ctrl_bg_active, pal.ctrl_border_active, pal.ctrl_fg_hover)
    } else if response.hovered() {
        (pal.ctrl_bg_hover, pal.ctrl_border_hover, pal.ctrl_fg_hover)
    } else {
        (pal.ctrl_bg, pal.ctrl_border, pal.ctrl_fg)
    };

    let p = ui.painter();
    p.rect_filled(rect, 5.0, bg);
    p.rect_stroke(rect, 5.0, Stroke::new(1.0, border), StrokeKind::Inside);

    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let text_galley = p.layout_no_wrap(label.to_string(), font_id, Color32::PLACEHOLDER);
    let icon_h = 16.0;
    let icon_w = icon.logical_width(icon_h);
    let gap = 5.0;
    let content_w = icon_w + gap + text_galley.size().x;
    let x = rect.center().x - content_w * 0.5;

    let icon_rect = Rect::from_min_size(
        Pos2::new(x, rect.center().y - icon_h * 0.5),
        Vec2::new(icon_w, icon_h),
    );
    paint_toolbar_icon(p, icon_rect, icon, response.hovered(), enabled);

    let text_pos = Pos2::new(x + icon_w + gap, rect.center().y - text_galley.size().y * 0.5);
    p.galley(text_pos, text_galley, fg);
    response
}

/// Compact vector-drawn camera icon button (tinted blue when a custom camera pose is saved).
#[allow(dead_code)]
pub fn camera_icon_button(ui: &mut egui::Ui, size: Vec2, saved: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let pal = crate::theme::UiPalette::from_ui(ui);
    let (bg, border, fg) = if saved {
        if response.hovered() {
            (pal.accent_bg_hover, pal.accent_border, pal.accent_fg)
        } else {
            (pal.accent_bg, pal.accent_border, pal.accent_fg)
        }
    } else if response.hovered() {
        (pal.ctrl_bg_hover, pal.ctrl_border_hover, pal.ctrl_fg_hover)
    } else {
        (pal.ctrl_bg, pal.ctrl_border, pal.text_muted)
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
    pal: &crate::theme::UiPalette,
    center: Pos2,
    radius: f32,
    hovered: bool,
    enabled: bool,
) {
    let (fill, stroke, fg) = if hovered {
        (pal.info_hover_bg, pal.info_hover_border, pal.accent_fg)
    } else if !enabled {
        (pal.ctrl_bg_disabled, pal.ctrl_border_disabled, pal.ctrl_fg_disabled)
    } else {
        (pal.info_bg, pal.info_border, pal.info_fg)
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

/// Responsive viewport width breakpoint switching between desktop and mobile layouts.
pub const MOBILE_BREAKPOINT: f32 = 750.0;

/// Returns `true` when the UI is currently rendered in the compact mobile layout.
pub fn is_mobile_ui(ui: &egui::Ui) -> bool {
    ui.ctx().content_rect().width() < MOBILE_BREAKPOINT
}

/// Clickable circular `(i)` info icon rendered **only** on mobile layouts (at the start of a row).
/// On desktop, it allocates zero space and relies on hover tooltips attached to labels/controls.
pub fn info_icon(ui: &mut egui::Ui, tooltip: &str) {
    if !is_mobile_ui(ui) {
        return;
    }
    let size = 22.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let pal = crate::theme::UiPalette::from_ui(ui);
    let popup_open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
    draw_info_badge(
        ui.painter(),
        &pal,
        rect.center(),
        7.5,
        response.hovered() || popup_open,
        true,
    );
    let max_w = (ui.ctx().content_rect().width() - 32.0).clamp(180.0, 280.0);
    egui::Popup::from_toggle_button_response(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .width(max_w)
        .show(|ui| {
            ui.label(tooltip);
        });
    let _ = response
        .on_hover_text(tooltip)
        .on_disabled_hover_text(tooltip);
}

/// Full-width checkbox row with an inline tooltip (hover on desktop, clickable leading `(i)` on mobile).
pub fn checkbox_row_info(
    ui: &mut egui::Ui,
    value: &mut bool,
    label: impl Into<egui::WidgetText>,
    info: &str,
    compact: bool,
) -> Response {
    let mobile = is_mobile_ui(ui);
    let w = ui.available_width().max(120.0);
    let h = if compact { 28.0 } else { 40.0 };
    let pad_x = if compact { 10.0 } else { 12.0 };
    let box_sz = if compact { 18.0 } else { 22.0 };
    let badge_r = 7.5;
    let info_w = if mobile { 28.0 } else { 0.0 };
    let enabled = ui.is_enabled();
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, base_resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());

    let (info_resp_opt, mut response) = if mobile {
        let info_rect = Rect::from_min_max(
            Pos2::new(rect.left() + 4.0, rect.top()),
            Pos2::new(rect.left() + 4.0 + info_w, rect.bottom()),
        );
        let toggle_rect = Rect::from_min_max(
            Pos2::new(info_rect.right(), rect.top()),
            rect.right_bottom(),
        );
        let info_id = ui.make_persistent_id(base_resp.id.with("info"));
        let info_resp = ui.interact(info_rect, info_id, Sense::click());
        let toggle_id = ui.make_persistent_id(base_resp.id.with("toggle"));
        let toggle_resp = ui.interact(toggle_rect, toggle_id, sense);
        (Some((info_rect, info_resp)), toggle_resp)
    } else {
        let toggle_id = ui.make_persistent_id(base_resp.id.with("toggle"));
        let toggle_resp = ui.interact(rect, toggle_id, sense);
        (None, toggle_resp)
    };

    if enabled && response.clicked() {
        *value = !*value;
        response.mark_changed();
    }

    let pal = crate::theme::UiPalette::from_ui(ui);
    let bg = if !enabled {
        pal.row_bg_disabled
    } else if response.is_pointer_button_down_on() {
        pal.row_bg_active
    } else if response.hovered() {
        pal.row_bg_hover
    } else {
        pal.row_bg
    };
    let p = ui.painter();
    p.rect_filled(rect, 5.0, bg);
    p.rect_stroke(
        rect,
        5.0,
        Stroke::new(1.0, pal.row_border),
        StrokeKind::Inside,
    );

    let text: egui::WidgetText = label.into();
    let fg = if enabled {
        pal.ctrl_fg
    } else {
        pal.ctrl_fg_disabled
    };
    let text_left = if mobile {
        rect.left() + 4.0 + info_w + 4.0
    } else {
        rect.left() + pad_x
    };
    let right_limit = rect.right() - pad_x - box_sz - 8.0;
    let max_text_w = (right_limit - text_left).max(40.0);
    let galley = text.into_galley(ui, Some(egui::TextWrapMode::Wrap), max_text_w, egui::TextStyle::Body);
    p.galley(
        Pos2::new(text_left, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );

    let box_rect = Rect::from_center_size(
        Pos2::new(rect.right() - pad_x - box_sz * 0.5, rect.center().y),
        Vec2::splat(box_sz),
    );
    draw_checkbox_mark(p, &pal, box_rect, *value, enabled);

    if let Some((info_rect, info_resp)) = info_resp_opt {
        let popup_open =
            egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&info_resp));
        draw_info_badge(
            ui.painter(),
            &pal,
            info_rect.center(),
            badge_r,
            info_resp.hovered() || popup_open,
            true,
        );
        let max_w = (ui.ctx().content_rect().width() - 32.0).clamp(180.0, 280.0);
        egui::Popup::from_toggle_button_response(&info_resp)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .width(max_w)
            .show(|ui| {
                ui.label(info);
            });
        let _ = info_resp.on_hover_text(info).on_disabled_hover_text(info);
    }

    response.on_hover_text(info).on_disabled_hover_text(info)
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

    let pal = crate::theme::UiPalette::from_ui(ui);
    let bg = if !enabled {
        pal.row_bg_disabled
    } else if response.is_pointer_button_down_on() {
        pal.row_bg_active
    } else if response.hovered() {
        pal.row_bg_hover
    } else {
        pal.row_bg
    };
    let p = ui.painter();
    p.rect_filled(rect, 5.0, bg);
    p.rect_stroke(
        rect,
        5.0,
        Stroke::new(1.0, pal.row_border),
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
        if enabled { pal.ctrl_fg } else { pal.ctrl_fg_disabled },
    );

    let box_rect = Rect::from_center_size(
        Pos2::new(rect.right() - pad_r - box_sz * 0.5, rect.center().y),
        Vec2::splat(box_sz),
    );
    draw_checkbox_mark(p, &pal, box_rect, *value, enabled);
    response
}

fn draw_checkbox_mark(
    p: &egui::Painter,
    pal: &crate::theme::UiPalette,
    box_rect: Rect,
    checked: bool,
    enabled: bool,
) {
    let (box_bg, box_border, mark_fg) = if !enabled {
        (
            if checked {
                pal.check_box_disabled_checked_bg
            } else {
                pal.check_box_disabled_bg
            },
            pal.check_box_disabled_border,
            pal.check_box_disabled_mark,
        )
    } else if checked {
        (pal.accent_bg, pal.accent_border, pal.accent_fg)
    } else {
        (pal.check_box_bg, pal.check_box_border, pal.accent_fg)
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
            if let Some(tip) = info {
                info_icon(ui, tip);
                ui.label(label)
                    .on_hover_text(tip)
                    .on_disabled_hover_text(tip);
            } else {
                ui.label(label);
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
    let pal = crate::theme::UiPalette::from_ui(ui);
    let (bg, border, fg) = if !enabled {
        (pal.ctrl_bg_disabled, pal.ctrl_border_disabled, pal.ctrl_fg_disabled)
    } else if selected {
        (pal.accent_bg, pal.accent_border, pal.accent_fg)
    } else if response.is_pointer_button_down_on() {
        (pal.ctrl_bg_active, pal.ctrl_border_active, pal.ctrl_fg_hover)
    } else if response.hovered() {
        (pal.ctrl_bg_hover, pal.ctrl_border_hover, pal.ctrl_fg_hover)
    } else {
        (pal.ctrl_bg, pal.ctrl_border, pal.ctrl_fg)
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
