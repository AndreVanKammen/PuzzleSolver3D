# UI Style Rules (`crates/puzzlesolver-ui`)

Compact conventions for keeping PuzzleSolver3D consistent across desktop and mobile. Read this before modifying UI panels, widgets, or dialogs.

## 1. Responsive Breakpoint & Sizing
- Shared constant: `icons::MOBILE_BREAKPOINT` (`750.0`) and `icons::is_mobile_ui(ui)` — never hardcode `750.0`.
- `compact = !is_mobile`.
- Control heights: checkbox rows `28px` desktop / `40px` mobile; action buttons `24–30px` desktop / `36–42px` mobile; sliders `22px` desktop / `32px` mobile.
- Standard grid/row gap: `5–6px`. Group horizontal button rows into equal-width columns filling `ui.available_width()`.

## 2. Popup Dialogs
- Always center over the app: `.anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)` and `.collapsible(false)`.
- Dialog footer: optional secondary/reset button on the **left**; `Cancel` / `Close` + primary action on the **right** (`Layout::right_to_left`).
- Primary action style: `RichText::new(label).color(Color32::WHITE)` with `.fill(Color32::from_rgb(24, 108, 152))`.
- Never mutate `.open(&mut open)` inside the window closure; use a local `cancel` flag and update `open` after `.show(...)`.
- **Prevent hover growth (recurring egui bug):** On non-resizable popup dialogs (`.resizable(false)`), `egui` auto-sizes the window from `min_rect` every frame. Placing `ui.with_layout(Layout::right_to_left(Align::Center), ...)` inside `ui.horizontal(...)` or directly in a vertical dialog layout — or passing dynamic `ui.available_width()` to `allocate_ui_with_layout` — causes a feedback loop where hovering a button/combobox grows the dialog every frame. **Rule:**
  1. Call `ui.set_width(DIALOG_W)` (fixed constant) at the top of `.show(ctx, |ui| { ... })`.
  2. Use `egui::Grid::new(...).num_columns(2)` for label/control form rows instead of `ui.horizontal` + `Layout::right_to_left(Align::Center)`.
  3. For footer button rows, pass the literal `DIALOG_W` (not `ui.available_width()`) to `ui.allocate_ui_with_layout(Vec2::new(DIALOG_W, row_h), Layout::right_to_left(Align::Center), ...)`.
  4. Always truncate long status messages/file paths with `egui::Label::new(...).truncate()` + `.on_hover_text(msg)`.

## 3. Collapsible Groups & Workflow
- Wrap related option groups and statistic blocks in `egui::CollapsingHeader::new(RichText::new("...").strong()).id_salt("unique_id")`.
- Generator splits settings into **`Generator options`**, **`Filter options`**, **`Validation options`**, and **`Progress & Statistics`** (mirrored in Preferences → Generating).
- Keep the primary action buttons (e.g., `Start solving` / `Generate`) and playback transport above collapsible headers.

## 4. Control Alignment
- **Labels on the left, controls right-aligned on the right** via `Layout::right_to_left(Align::Center)`, `checkbox_row_info`, or `full_slider_info`.
- Derive numeric bounds from the puzzle when possible (e.g., `Max empty voxels` caps at `max_variable_empty_voxels(&puzzle)`).

## 5. Help Text & Info Icons `(i)`
- **Desktop:** Do **not** render inline `(i)` icons. Attach `.on_hover_text(...)` / `.on_disabled_hover_text(...)` to labels, checkboxes, and **every button**.
- **Mobile:** Render a clickable `(i)` icon at the **beginning (left)** of each option line using `icons::info_icon`, `icons::checkbox_row_info`, or `icons::full_slider_info`. It opens a tap-to-toggle `egui::Popup` (`CloseOnClickOutside`) without toggling the row's checkbox.
- Write tooltips in plain, beginner-friendly language so woodworkers understand terms without solver jargon.

## 6. Themes, Status Banners & Non-Blocking Warnings
- PuzzleSolver3D supports **Dark**, **Light**, and **Auto (System)** themes configured via `theme::configure_egui_styles(ctx)` and semantic colors from `theme::UiPalette::from_ui(ui)`. Never hardcode dark-only `Color32` RGB values in panels, custom widgets, or dialogs.
- Status banners use `pal.banner_info`, `pal.banner_warn`, `pal.banner_error`, `pal.banner_success`, and `pal.banner_neutral` (dark mode keeps the classic palette below; light mode uses soft tinted fills with rich borders and dark readable text):
  - **Info** (blue, dark): fill `(24, 48, 62)`, stroke `(56, 128, 164)`, text `(198, 232, 248)`.
  - **Warning** (amber, dark): fill `(64, 52, 24)`, stroke `(194, 152, 62)`, text `(255, 228, 168)`.
  - **Error** (red, dark): fill `(72, 28, 30)`, stroke `(190, 76, 76)`, text `(255, 198, 198)`.
  - **Success** (green, dark): fill `(24, 58, 42)`, stroke `(68, 168, 112)`, text `(198, 248, 218)`.
- Workload warnings are non-blocking and offer quick actions (`Use Hill-climb`, `Continue (Exhaustive)` when exhaustive is feasible, and `Dismiss`).
- All selectable lists (Pieces, Placements, Solutions, Generated puzzles, Library, Shape Gallery) support keyboard navigation (`ArrowUp`/`ArrowDown`/`PageUp`/`PageDown`/`Home`/`End`, plus `ArrowLeft`/`ArrowRight` in grids) with automatic `scroll_to_me`.
- Toolbar and mobile nav buttons use procedural vector `icons::ToolbarIcon` (`toolbar_icon_button`, `nav_tab_button`) rendered crisp at any DPI, with the classic yellow outline (`#FFE040`) painted **only on hover**.

## 7. Font & Glyph Safety (No Tofu `▯`)
- `egui`'s bundled default font (`Ubuntu-Light` / `Hack`) does **not** include geometric shapes, dingbats, or emoji symbols (such as `▲`, `▼`, `▴`, `▾`, `✓`, `✗`, `⚠`, `⚙`, `★`, `📁`). Using them in UI strings renders as an unknown-character box (`▯`).
- **Rule:** Stick to plain ASCII (e.g., `^`/`v` for sort indicators, `OK`, `x` or `×`) or basic Latin-1 punctuation already verified in the bundled font (`×`, `−`, `—`, `–`, `…`, `«`, `»`, `°`, `©`, `→`). For any icon or indicator glyph (arrows, checkmarks, warnings, settings), draw it with `egui::Painter` vector primitives in `icons.rs` instead of putting a Unicode symbol in a label.
