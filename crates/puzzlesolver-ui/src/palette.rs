use eframe::egui::Color32;

/// Original Delphi 5 piece colors from `Alg/AKColors.pas` (stored in Win32 BGR `0xBBGGRR`).
/// Converted cleanly to RGB `Color32`.
const BASE_COLORS_BGR: [u32; 20] = [
    0x2F2040, // 0: empty / background hint
    0xFF0000, // 1: blue in Win32 BGR -> wait: Delphi TColor is $00BBGGRR
    0x00FF00, // 2: green
    0x0000FF, // 3: red
    0xFFFF00, // 4: cyan
    0x00FFFF, // 5: yellow
    0xFF00FF, // 6: magenta
    0xFF7F3F, // 7
    0x3FFFBF, // 8
    0x7F7FAF, // 9
    0xAFAF7F, // 10
    0x7FAFAF, // 11
    0xAF7FAF, // 12
    0x7FAF00, // 13
    0x007FAF, // 14
    0xAF007F, // 15
    0x7F00AF, // 16
    0xAF7F00, // 17
    0x00FF7F, // 18
    0xFFFFFF, // 19
];

/// Reserved palette ID for rendering immovable cage voxels in the 2D editor and UI chips.
pub const CAGE_COLOR_ID: u8 = 250;

/// Steel-slate color used for immovable cage voxels in 2D/3D views.
pub const CAGE_COLOR: Color32 = Color32::from_rgb(108, 120, 138);

/// Return the RGB color for piece/color index `idx` (0..=255), matching `AKColors.ColorTable`.
pub fn piece_color(idx: u8) -> Color32 {
    if idx == CAGE_COLOR_ID {
        return CAGE_COLOR;
    }
    let bgr = if (idx as usize) < BASE_COLORS_BGR.len() {
        BASE_COLORS_BGR[idx as usize]
    } else {
        // Deterministic fallback matching AKColors xor mixing pattern.
        let mut c = BASE_COLORS_BGR[1];
        for i in 20..=(idx as usize) {
            let pick = (i.wrapping_mul(37).wrapping_add(13)) % 17;
            c ^= BASE_COLORS_BGR[pick];
        }
        c
    };
    let r = (bgr & 0xFF) as u8;
    let g = ((bgr >> 8) & 0xFF) as u8;
    let b = ((bgr >> 16) & 0xFF) as u8;
    Color32::from_rgb(r, g, b)
}

/// Return color darkened by `steps * 8`, matching `AKColors.ChangeColor`.
pub fn darken_color(c: Color32, steps: u8) -> Color32 {
    let delta = steps.saturating_mul(8);
    Color32::from_rgb(
        c.r().saturating_sub(delta),
        c.g().saturating_sub(delta),
        c.b().saturating_sub(delta),
    )
}

/// Contrasting text color (black or white) for a piece swatch background.
pub fn contrast_text(bg: Color32) -> Color32 {
    let lum = 0.299 * (bg.r() as f32) + 0.587 * (bg.g() as f32) + 0.114 * (bg.b() as f32);
    if lum > 140.0 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}
