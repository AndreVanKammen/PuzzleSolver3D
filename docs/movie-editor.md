# Movie Editor, Auto-Camera & Video Export

On-demand reference for modifying, debugging, or extending the 5-track Movie Editor (`crates/puzzlesolver-ui/src/movie.rs`, `movie_export.rs`), smooth interlocking auto-camera (`app.rs`), and 3D crossfade/overlay rendering (`renderer_3d.rs`).

## Auto-Camera & Separate-Mode Overlap
- `compute_auto_camera_pose(sol, move_idx, default_distance, prev_pose)` in `crates/puzzlesolver-ui/src/app.rs`:
  - Identifies **interlocking voxels** (moving piece voxels 6-adjacent to active stationary pieces, with `1.5×` weight on faces perpendicular to `shift.delta`).
  - Raymarches candidate directions over 24 azimuths × 3 showcase elevations (`0.28, 0.46, 0.68` rad) to maximize unoccluded visibility of interlocking voxels at an oblique angle to `delta`, while penalizing angular distance from `prev_pose` (clamped to `~75°` max single-step turn) and anchoring `target` near `puzzle_center * 0.65 + focus_world * 0.35`.
  - Always chain `prev_pose` deterministically across steps (`populate_default_cameras`, `update_auto_camera`, `rebuild_with_options`) so camera targets never drift frame-to-frame.
- **Ease-out overlap**:
  - In `Solutions` mode (`camera_separate`), `update_auto_camera` releases `auto_cam_moving` once `ang_diff <= 0.15` rad (`~8.5°`), letting the piece start sliding during the camera's final ease-out.
  - In `Movie` mode (`rebuild_with_options`), piece clips start `cam_move_overlap` (`0%–100%`, default `28%`) before the end of each camera glide (with `100%` starting camera and piece motion simultaneously), and redundant camera moves (`< 0.10` rad) are skipped.
- Per-step camera buttons in the Solutions move sequence list were intentionally removed—all camera keyframe editing lives in the Movie Editor.

## 5-Track Timeline (`crates/puzzlesolver-ui/src/movie.rs`)
1. **Camera** (`camera_clips: Vec<CameraClip>`): Tween segments with `EaseType` (`Linear`, `EaseIn`, `EaseOut`, `EaseInOut`, `Step`). Selecting a start/end diamond updates directly when orbiting/zooming the 3D view.
2. **Disassembly** (`step_clips: Vec<DisassemblyClip>`): Tween segments over solution steps; gaps hold the preceding `to_step`.
3. **Viewport** (`viewport_keys: Vec<ViewportKey>`): Smoothly interpolates `exploded`, `opacity`, `open_amount`, `edges_amount`, `wood_tint_amount`, `texture_amount`, `shadow_amount`, `checkered_amount`, `chamfer_amount`, plus `solid_pieces` and `material`. Inspector reuses `show_view_settings_groups` from the View panel.
4. **Visibility** (`visibility_keys: Vec<VisibilityKey>`): Per-piece visibility bitmask, `show_result_overlay`, `show_cage`, `show_pieces_grid` (All-Pieces 3D Grid), and `fade_duration`.
   - `show_cage` fades smoothly via `EvaluatedVisibility::cage_alpha` → `RenderSceneData::cage_opacity`. Hidden cage ghost wireframes in `renderer_3d.rs` are gated on `scene.cage_opacity > 0.01` so faded-out cages vanish cleanly without popping the cage grid back in.
   - Transitioning from `show_pieces_grid = true` to `false` uses the All-Pieces key's `fade_duration` as the crossfade fade-out duration into the solution view.
5. **Overlay** (`overlay_clips: Vec<OverlayClip>`): Title, subtitle/stats, and multi-line extra note (`body`, with a multi-line editor dialog supporting **Copy from Puzzle Info**) with `fade_in`, `fade_out`, 7 `OverlayPosition` corners, `OverlayFont` (`Sans` / `Monospace`), font size, text color, and optional backdrop card.
   - Live preview (`paint_movie_overlays_egui`) keeps the currently selected overlay visible (`alpha >= 0.95`) when paused on its start/end key so edits are immediately visible.

## Timeline Interaction, Undo/Redo & Rebuild Presets
- **Ruler header**: Clicking/dragging within `10px` of the red playhead scrubs; dragging elsewhere on the ruler selects a `time_range` with inline **`+ Insert`**, **`Delete`** (ripple edit across all 5 tracks), and **`×`** clear controls.
- **Zoom & Crop**: Scroll wheel over the timeline zooms `1×–12×` anchored under the cursor (`Shift + scroll` or horizontal scroll pans). **Crop** next to **Duration (s)** trims `duration` to the playhead (`crop_to_playhead`). `Space` plays/pauses; `Delete`/`Backspace` removes selected keys/clips.
- **Undo / Redo**: `app.rs` maintains `movie_undo_stack` / `movie_redo_stack` backed by `SavedMovieData`. `record_movie_undo_if_changed` snapshots only when `!pointer.any_down() && !movie.is_dragging()` so drags coalesce into one undo step.
- **Rebuild Dialog** (`RebuildMovieOptions`): Presets `FullShowcase`, `SpoilerFree` (assembled turntable + All Pieces grid, zero disassembly moves, badge disabled), `DisassemblyOnly`, `AssemblyReverse`, `DisassembleAndReassemble`.
- **Options section**: `Live move counter badge` (with collapsible **Badge settings** matching all overlay style controls) and **Custom background** RGB color picker (`RenderSceneData::custom_background`).

## Rendering & Video Export Invariants (`renderer_3d.rs`, `movie_export.rs`)
- **Double-shadow trap**: In `paint_single_overlay_egui`, always pass `Color32::PLACEHOLDER` to `fonts.layout(...)` so `painter.galley(..., shadow_c)` renders the shadow in translucent black instead of a second white copy.
- **True opaque 2D crossfade**: `composite_opaque_piece_grid_crossfade` renders the solution 100% opaque, renders the All-Pieces grid 100% opaque into an offscreen `Texture2D`, and blends them with `RawCrossfadeMaterial` (raw sRGB passthrough—never use `three_d::ColorMaterial` for this, as it double-gamma encodes sRGB FBO textures and washes them out, and do not flip V twice).
- **Portrait FOV & 6-piece grid**: `effective_vertical_fov_deg(aspect)` expands vertical FOV when `aspect < 1.0` so horizontal FOV stays `>= 42°` in `9:16` portrait frames (applied in `paint`, `render_to_rgba`, `render_piece_grid`, and `pick_voxel_pivot`). `compute_grid_dims` uses an empty-slot penalty of `0.45` so 6 pieces fit cleanly in `3×2` (16:9) / `2×3` (9:16).
- **WYSIWYG Export Frame**: When `show_aspect_guide` is enabled, `CentralPanel` resizes the 3D viewport and overlay rect itself (`target_rect`) to the selected export aspect ratio inside a matte surround.
- **Offscreen Export Parity**: `step_movie_export` renders via `render_offscreen_rgba` (supporting `piece_grid`, crossfades, and `custom_background`) and composites active overlays + step badge via `composite_movie_overlays_rgba` using `epaint::Fonts` atlas blitting. Supports `Mp4H264`, `WebmVp9`, `Gif`, `PngSequence`, and presets up to `4K UHD` + `Vertical 9:16 (1080×1920)`.
- **Export Dialog Hover-Growth Rule**: In `show_movie_export_dialog` (`app.rs`), always use a fixed `DIALOG_W` with `ui.set_width(DIALOG_W)`, `egui::Grid` for form rows (never `ui.horizontal` + `Layout::right_to_left(Align::Center)`), and `Vec2::new(DIALOG_W, 28.0)` for footer buttons so hovering widgets never triggers egui's auto-size growth feedback loop (see `docs/ui-style.md` §2).

## `.puz` Persistence (`types.rs`, `puz.rs`)
- `SavedMovieData` persists all 5 tracks (`C`, `S`, `V`, `H`, `O` + escaped `OT`/`OS`/`OB` lines) plus header fields for `step_badge` (enabled, position, font, size, text/bg colors, backdrop), `show_aspect_guide`, and `custom_bg`.
- All fields beyond the original 5-field `MOVIE` header and 12-field `V` line are optional on parse so legacy `.puz` files remain 100% backward-compatible.
