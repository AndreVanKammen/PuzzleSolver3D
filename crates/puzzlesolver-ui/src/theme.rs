use eframe::egui::{self, Color32, Stroke, Visuals};

/// Fill, border stroke, and text color tuple for status banners and non-blocking warnings.
#[derive(Clone, Copy, Debug)]
pub struct BannerStyle {
    pub fill: Color32,
    pub stroke: Color32,
    pub text: Color32,
}

/// Centralized semantic UI palette for dark and light themes.
///
/// Always obtain via [`UiPalette::from_ui`] instead of hardcoding dark-only RGB values.
#[derive(Clone, Copy, Debug)]
pub struct UiPalette {
    // Surfaces & chrome
    pub panel_bg: Color32,
    pub bar_bg: Color32,
    pub viewport_bg: Color32,
    pub border: Color32,
    pub subtle_stripe: Color32,

    // Buttons / toggles / nav controls
    pub ctrl_bg: Color32,
    pub ctrl_bg_hover: Color32,
    pub ctrl_bg_active: Color32,
    pub ctrl_bg_disabled: Color32,
    pub ctrl_border: Color32,
    pub ctrl_border_hover: Color32,
    pub ctrl_border_active: Color32,
    pub ctrl_border_disabled: Color32,
    pub ctrl_fg: Color32,
    pub ctrl_fg_hover: Color32,
    pub ctrl_fg_disabled: Color32,

    // Checkbox rows & marks
    pub row_bg: Color32,
    pub row_bg_hover: Color32,
    pub row_bg_active: Color32,
    pub row_bg_disabled: Color32,
    pub row_border: Color32,
    pub check_box_bg: Color32,
    pub check_box_border: Color32,
    pub check_box_disabled_bg: Color32,
    pub check_box_disabled_checked_bg: Color32,
    pub check_box_disabled_border: Color32,
    pub check_box_disabled_mark: Color32,

    // Primary accent (selected tabs, primary actions, checked boxes)
    pub accent_bg: Color32,
    pub accent_bg_hover: Color32,
    pub accent_border: Color32,
    pub accent_fg: Color32,

    // Text hierarchy
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,

    // Info `(i)` badge
    pub info_bg: Color32,
    pub info_border: Color32,
    pub info_fg: Color32,
    pub info_hover_bg: Color32,
    pub info_hover_border: Color32,

    // Semantic text accents
    pub info_text: Color32,
    pub info_text_soft: Color32,
    pub warn_text: Color32,
    pub warn_text_soft: Color32,
    pub error_text: Color32,
    pub success_text: Color32,
    pub cam_accent: Color32,
    pub step_accent: Color32,
    pub view_accent: Color32,
    pub vis_accent: Color32,
    pub overlay_accent: Color32,

    // Status banners
    pub banner_info: BannerStyle,
    pub banner_warn: BannerStyle,
    pub banner_error: BannerStyle,
    pub banner_success: BannerStyle,
    pub banner_neutral: BannerStyle,

    // Selectable list rows
    pub list_row_bg: Color32,
    pub list_row_text: Color32,

    // Swatch borders
    pub swatch_selected_stroke: Color32,
    pub swatch_hover_stroke: Color32,
    pub swatch_idle_stroke: Color32,
    pub swatch_hover_overlay: Color32,

    // 2D voxel editor
    pub editor_canvas_bg: Color32,
    pub editor_empty_cell: Color32,
    pub editor_masked_cell: Color32,
    pub editor_masked_border: Color32,
    pub editor_cell_border: Color32,
    pub editor_hover_stroke: Color32,

    // Movie timeline
    pub timeline_bg: Color32,
    pub timeline_hdr_bg: Color32,
    pub timeline_ruler_bg: Color32,
    pub timeline_track_bg: Color32,
    pub timeline_border: Color32,
    pub timeline_tick_major: Color32,
    pub timeline_tick_minor: Color32,
    pub timeline_grid_line: Color32,
    pub timeline_label: Color32,
    pub timeline_ruler_text: Color32,
    pub timeline_cam_text: Color32,
    pub timeline_step_text: Color32,
    pub timeline_view_text: Color32,
    pub timeline_vis_text: Color32,
    pub timeline_overlay_text: Color32,
    pub timeline_selection_stroke: Color32,
    pub timeline_curve: Color32,
}

impl UiPalette {
    pub fn from_ui(ui: &egui::Ui) -> Self {
        Self::from_dark_mode(ui.visuals().dark_mode)
    }

    pub fn from_dark_mode(dark_mode: bool) -> Self {
        if dark_mode {
            Self::dark()
        } else {
            Self::light()
        }
    }

    pub fn dark() -> Self {
        Self {
            panel_bg: Color32::from_rgb(24, 26, 32),
            bar_bg: Color32::from_rgb(28, 31, 38),
            viewport_bg: Color32::from_rgb(20, 22, 28),
            border: Color32::from_rgb(52, 56, 66),
            subtle_stripe: Color32::from_rgba_unmultiplied(255, 255, 255, 10),

            ctrl_bg: Color32::from_rgb(44, 48, 57),
            ctrl_bg_hover: Color32::from_rgb(58, 63, 75),
            ctrl_bg_active: Color32::from_rgb(66, 72, 86),
            ctrl_bg_disabled: Color32::from_rgb(36, 39, 46),
            ctrl_border: Color32::from_rgb(72, 77, 90),
            ctrl_border_hover: Color32::from_rgb(106, 114, 132),
            ctrl_border_active: Color32::from_rgb(125, 135, 154),
            ctrl_border_disabled: Color32::from_rgb(52, 56, 64),
            ctrl_fg: Color32::from_rgb(225, 229, 238),
            ctrl_fg_hover: Color32::WHITE,
            ctrl_fg_disabled: Color32::from_rgb(115, 120, 130),

            row_bg: Color32::from_rgb(34, 38, 46),
            row_bg_hover: Color32::from_rgb(44, 49, 59),
            row_bg_active: Color32::from_rgb(56, 62, 74),
            row_bg_disabled: Color32::from_rgb(31, 34, 41),
            row_border: Color32::from_rgb(54, 59, 70),
            check_box_bg: Color32::from_rgb(26, 29, 36),
            check_box_border: Color32::from_rgb(98, 106, 124),
            check_box_disabled_bg: Color32::from_rgb(36, 40, 48),
            check_box_disabled_checked_bg: Color32::from_rgb(45, 76, 98),
            check_box_disabled_border: Color32::from_rgb(76, 82, 94),
            check_box_disabled_mark: Color32::from_rgb(160, 168, 180),

            accent_bg: Color32::from_rgb(24, 108, 152),
            accent_bg_hover: Color32::from_rgb(32, 118, 166),
            accent_border: Color32::from_rgb(76, 180, 232),
            accent_fg: Color32::WHITE,

            text_primary: Color32::WHITE,
            text_secondary: Color32::from_rgb(198, 204, 216),
            text_muted: Color32::from_rgb(164, 172, 186),

            info_bg: Color32::from_rgb(40, 46, 58),
            info_border: Color32::from_rgb(98, 108, 128),
            info_fg: Color32::from_rgb(185, 194, 212),
            info_hover_bg: Color32::from_rgb(36, 98, 138),
            info_hover_border: Color32::from_rgb(104, 198, 245),

            info_text: Color32::from_rgb(100, 175, 255),
            info_text_soft: Color32::from_rgb(140, 212, 248),
            warn_text: Color32::from_rgb(245, 170, 70),
            warn_text_soft: Color32::from_rgb(246, 198, 108),
            error_text: Color32::from_rgb(245, 130, 110),
            success_text: Color32::from_rgb(112, 232, 162),
            cam_accent: Color32::from_rgb(80, 168, 255),
            step_accent: Color32::from_rgb(242, 166, 73),
            view_accent: Color32::from_rgb(174, 128, 255),
            vis_accent: Color32::from_rgb(76, 206, 152),
            overlay_accent: Color32::from_rgb(245, 118, 156),

            banner_info: BannerStyle {
                fill: Color32::from_rgb(24, 48, 62),
                stroke: Color32::from_rgb(56, 128, 164),
                text: Color32::from_rgb(198, 232, 248),
            },
            banner_warn: BannerStyle {
                fill: Color32::from_rgb(64, 52, 24),
                stroke: Color32::from_rgb(194, 152, 62),
                text: Color32::from_rgb(255, 228, 168),
            },
            banner_error: BannerStyle {
                fill: Color32::from_rgb(72, 28, 30),
                stroke: Color32::from_rgb(190, 76, 76),
                text: Color32::from_rgb(255, 198, 198),
            },
            banner_success: BannerStyle {
                fill: Color32::from_rgb(24, 58, 42),
                stroke: Color32::from_rgb(68, 168, 112),
                text: Color32::from_rgb(198, 248, 218),
            },
            banner_neutral: BannerStyle {
                fill: Color32::from_rgb(42, 48, 60),
                stroke: Color32::from_rgb(86, 102, 128),
                text: Color32::from_rgb(218, 226, 240),
            },

            list_row_bg: Color32::from_rgb(44, 49, 59),
            list_row_text: Color32::from_rgb(220, 224, 232),

            swatch_selected_stroke: Color32::YELLOW,
            swatch_hover_stroke: Color32::from_rgb(225, 230, 240),
            swatch_idle_stroke: Color32::from_rgba_unmultiplied(0, 0, 0, 140),
            swatch_hover_overlay: Color32::from_rgba_unmultiplied(255, 255, 255, 28),

            editor_canvas_bg: Color32::from_rgb(18, 19, 24),
            editor_empty_cell: Color32::from_rgb(28, 30, 38),
            editor_masked_cell: Color32::BLACK,
            editor_masked_border: Color32::from_rgb(24, 24, 28),
            editor_cell_border: Color32::from_rgb(65, 70, 82),
            editor_hover_stroke: Color32::from_rgb(255, 230, 120),

            timeline_bg: Color32::from_rgb(20, 22, 28),
            timeline_hdr_bg: Color32::from_rgb(28, 32, 42),
            timeline_ruler_bg: Color32::from_rgb(28, 31, 39),
            timeline_track_bg: Color32::from_rgb(22, 25, 32),
            timeline_border: Color32::from_rgb(56, 62, 74),
            timeline_tick_major: Color32::from_rgb(95, 102, 118),
            timeline_tick_minor: Color32::from_rgb(65, 70, 82),
            timeline_grid_line: Color32::from_rgba_unmultiplied(255, 255, 255, 12),
            timeline_label: Color32::from_rgb(220, 228, 242),
            timeline_ruler_text: Color32::from_rgb(175, 182, 198),
            timeline_cam_text: Color32::from_rgb(185, 222, 255),
            timeline_step_text: Color32::from_rgb(255, 228, 185),
            timeline_view_text: Color32::from_rgb(224, 204, 255),
            timeline_vis_text: Color32::from_rgb(186, 246, 218),
            timeline_overlay_text: Color32::from_rgb(255, 204, 220),
            timeline_selection_stroke: Color32::YELLOW,
            timeline_curve: Color32::from_rgb(100, 195, 255),
        }
    }

    pub fn light() -> Self {
        Self {
            panel_bg: Color32::from_rgb(242, 244, 248),
            bar_bg: Color32::from_rgb(234, 238, 244),
            viewport_bg: Color32::from_rgb(227, 231, 237),
            border: Color32::from_rgb(198, 205, 218),
            subtle_stripe: Color32::from_rgba_unmultiplied(24, 34, 52, 12),

            ctrl_bg: Color32::from_rgb(250, 251, 253),
            ctrl_bg_hover: Color32::from_rgb(230, 236, 245),
            ctrl_bg_active: Color32::from_rgb(212, 222, 236),
            ctrl_bg_disabled: Color32::from_rgb(235, 238, 243),
            ctrl_border: Color32::from_rgb(184, 192, 207),
            ctrl_border_hover: Color32::from_rgb(122, 138, 162),
            ctrl_border_active: Color32::from_rgb(92, 110, 138),
            ctrl_border_disabled: Color32::from_rgb(210, 215, 224),
            ctrl_fg: Color32::from_rgb(16, 20, 28),
            ctrl_fg_hover: Color32::from_rgb(6, 10, 16),
            ctrl_fg_disabled: Color32::from_rgb(112, 120, 134),

            row_bg: Color32::from_rgb(250, 251, 253),
            row_bg_hover: Color32::from_rgb(233, 239, 247),
            row_bg_active: Color32::from_rgb(218, 227, 240),
            row_bg_disabled: Color32::from_rgb(236, 239, 244),
            row_border: Color32::from_rgb(202, 209, 222),
            check_box_bg: Color32::WHITE,
            check_box_border: Color32::from_rgb(142, 152, 170),
            check_box_disabled_bg: Color32::from_rgb(228, 232, 238),
            check_box_disabled_checked_bg: Color32::from_rgb(148, 182, 204),
            check_box_disabled_border: Color32::from_rgb(186, 194, 206),
            check_box_disabled_mark: Color32::from_rgb(245, 247, 250),

            accent_bg: Color32::from_rgb(22, 106, 154),
            accent_bg_hover: Color32::from_rgb(18, 92, 136),
            accent_border: Color32::from_rgb(14, 80, 120),
            accent_fg: Color32::WHITE,

            text_primary: Color32::from_rgb(12, 16, 24),
            text_secondary: Color32::from_rgb(36, 44, 58),
            text_muted: Color32::from_rgb(66, 74, 90),

            info_bg: Color32::from_rgb(230, 236, 245),
            info_border: Color32::from_rgb(144, 156, 178),
            info_fg: Color32::from_rgb(48, 60, 82),
            info_hover_bg: Color32::from_rgb(22, 106, 154),
            info_hover_border: Color32::from_rgb(14, 80, 120),

            info_text: Color32::from_rgb(20, 96, 168),
            info_text_soft: Color32::from_rgb(32, 112, 184),
            warn_text: Color32::from_rgb(164, 98, 12),
            warn_text_soft: Color32::from_rgb(148, 92, 16),
            error_text: Color32::from_rgb(176, 38, 38),
            success_text: Color32::from_rgb(24, 126, 62),
            cam_accent: Color32::from_rgb(24, 112, 198),
            step_accent: Color32::from_rgb(196, 114, 18),
            view_accent: Color32::from_rgb(122, 68, 204),
            vis_accent: Color32::from_rgb(24, 142, 92),
            overlay_accent: Color32::from_rgb(196, 52, 98),

            banner_info: BannerStyle {
                fill: Color32::from_rgb(226, 241, 250),
                stroke: Color32::from_rgb(46, 124, 168),
                text: Color32::from_rgb(18, 66, 94),
            },
            banner_warn: BannerStyle {
                fill: Color32::from_rgb(254, 244, 218),
                stroke: Color32::from_rgb(196, 144, 34),
                text: Color32::from_rgb(116, 76, 10),
            },
            banner_error: BannerStyle {
                fill: Color32::from_rgb(253, 232, 232),
                stroke: Color32::from_rgb(198, 68, 68),
                text: Color32::from_rgb(138, 28, 28),
            },
            banner_success: BannerStyle {
                fill: Color32::from_rgb(224, 246, 232),
                stroke: Color32::from_rgb(46, 148, 86),
                text: Color32::from_rgb(20, 92, 48),
            },
            banner_neutral: BannerStyle {
                fill: Color32::from_rgb(234, 238, 245),
                stroke: Color32::from_rgb(148, 160, 178),
                text: Color32::from_rgb(42, 50, 64),
            },

            list_row_bg: Color32::from_rgb(235, 239, 246),
            list_row_text: Color32::from_rgb(16, 20, 28),

            swatch_selected_stroke: Color32::from_rgb(214, 122, 0),
            swatch_hover_stroke: Color32::from_rgb(32, 40, 56),
            swatch_idle_stroke: Color32::from_rgba_unmultiplied(0, 0, 0, 110),
            swatch_hover_overlay: Color32::from_rgba_unmultiplied(0, 0, 0, 18),

            editor_canvas_bg: Color32::from_rgb(224, 229, 238),
            editor_empty_cell: Color32::from_rgb(246, 248, 252),
            editor_masked_cell: Color32::from_rgb(196, 202, 214),
            editor_masked_border: Color32::from_rgb(176, 184, 198),
            editor_cell_border: Color32::from_rgb(184, 192, 206),
            editor_hover_stroke: Color32::from_rgb(214, 122, 0),

            timeline_bg: Color32::from_rgb(242, 244, 248),
            timeline_hdr_bg: Color32::from_rgb(230, 234, 242),
            timeline_ruler_bg: Color32::from_rgb(232, 236, 244),
            timeline_track_bg: Color32::from_rgb(248, 249, 252),
            timeline_border: Color32::from_rgb(190, 198, 212),
            timeline_tick_major: Color32::from_rgb(112, 122, 140),
            timeline_tick_minor: Color32::from_rgb(170, 178, 194),
            timeline_grid_line: Color32::from_rgba_unmultiplied(24, 34, 52, 22),
            timeline_label: Color32::from_rgb(30, 38, 52),
            timeline_ruler_text: Color32::from_rgb(76, 86, 104),
            timeline_cam_text: Color32::from_rgb(18, 72, 132),
            timeline_step_text: Color32::from_rgb(122, 66, 8),
            timeline_view_text: Color32::from_rgb(76, 38, 144),
            timeline_vis_text: Color32::from_rgb(14, 92, 56),
            timeline_overlay_text: Color32::from_rgb(136, 28, 64),
            timeline_selection_stroke: Color32::from_rgb(214, 122, 0),
            timeline_curve: Color32::from_rgb(22, 106, 154),
        }
    }
}

/// Linearly blend two RGB colors (`t = 0.0` -> `a`, `t = 1.0` -> `b`).
pub fn blend_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    Color32::from_rgb(
        (a.r() as f32 * inv + b.r() as f32 * t).round() as u8,
        (a.g() as f32 * inv + b.g() as f32 * t).round() as u8,
        (a.b() as f32 * inv + b.b() as f32 * t).round() as u8,
    )
}

/// Configure both egui `Dark` and `Light` styles to prevent widget hover jitter,
/// reserve dedicated scrollbar space so scrollbars never overlay content,
/// and give the light theme crisp, high-contrast dark text on cool-neutral surfaces.
pub fn configure_egui_styles(ctx: &egui::Context) {
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.spacing.scroll = egui::style::ScrollStyle::solid();
        zero_widget_expansion(&mut style.visuals);
    });
    ctx.style_mut_of(egui::Theme::Light, |style| {
        style.spacing.scroll = egui::style::ScrollStyle::solid();
        let mut visuals = Visuals::light();
        visuals.panel_fill = Color32::from_rgb(242, 244, 248);
        visuals.window_fill = Color32::from_rgb(248, 249, 252);
        visuals.faint_bg_color = Color32::from_rgb(234, 238, 244);
        visuals.extreme_bg_color = Color32::WHITE;
        visuals.window_stroke = Stroke::new(1.0, Color32::from_rgb(192, 200, 214));
        visuals.selection.bg_fill = Color32::from_rgb(22, 106, 154);
        visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        // Darken light-mode text strokes for crisp contrast (default egui light is medium grey).
        let text_dark = Color32::from_rgb(16, 20, 28);
        let text_hover = Color32::from_rgb(6, 10, 16);
        visuals.override_text_color = Some(text_dark);
        visuals.widgets.noninteractive.fg_stroke.color = Color32::from_rgb(22, 28, 38);
        visuals.widgets.inactive.fg_stroke.color = text_dark;
        visuals.widgets.hovered.fg_stroke.color = text_hover;
        visuals.widgets.active.fg_stroke.color = Color32::BLACK;
        visuals.widgets.open.fg_stroke.color = text_dark;
        zero_widget_expansion(&mut visuals);
        style.visuals = visuals;
    });
}

fn zero_widget_expansion(visuals: &mut Visuals) {
    visuals.widgets.noninteractive.expansion = 0.0;
    visuals.widgets.inactive.expansion = 0.0;
    visuals.widgets.hovered.expansion = 0.0;
    visuals.widgets.active.expansion = 0.0;
    visuals.widgets.open.expansion = 0.0;
}
