# Local Puzzle Library, Batch Import & Desktop Autosave

On-demand reference for modifying, debugging, or extending the local puzzle catalog database (`crates/puzzlesolver-ui/src/library.rs`), `.puz`/BurrTools batch importer, and desktop `.puz_auto` periodic autosave (`app.rs`, `preferences.rs`).

## Local Puzzle Library (`crates/puzzlesolver-ui/src/library.rs`)
- **Storage**:
  - Desktop: `<native_config_dir>/puzzle_library.tsv` (`native_config_dir()` in `preferences.rs`: `~/.config/puzzlesolver-3d` on Linux, `%APPDATA%\puzzlesolver-3d` on Windows, `~/Library/Application Support/puzzlesolver-3d` on macOS).
  - Web (`wasm32`): `localStorage` key `puzzlesolver3d.library.v1`.
  - Zero-dependency TSV format (`# PuzzleSolver3D Library v1`) with `\t`/`\n`/`\\` escaping.
- **Unique entry keys (`PuzzleSource`)**:
  - `File(PathBuf)` → `puz:<path>`
  - `BurrTools { path, problem_index, cage_slot, use_solution_ranges }` → `bt:<problem_index>:<path>`
  - `Sample(String)` → `sample:<filename>`
- **Indexed metrics (`PuzzleRecord::from_puzzle`)**:
  - **Physical**: `piece_count`, `result_dims`, `result_voxels` (effective result without cage), `total_piece_voxels`, `empty_voxels` / `has_empty_voxels`, `has_cage`, `min_piece_dim` / `max_piece_dim` (sorted per-piece trimmed bounding boxes), `piece_dims_summary`, `same_piece_bbox` (true iff all pieces share the same sorted bounding box), `all_pieces_notchable` (via `piece_is_notchable`).
  - **Solution**: `solved`, `solution_count`, `assemblies_count`, `first_piece_moves` (`disassembly_level_of_shifts(&sol.shifts, sol.grid.max).first_separation`), `total_moves`, `level_str`, `is_unique`.
- **Auto-indexing hooks (`app.rs`)**: `record_current_puzzle_in_library()` is called in `apply_loaded_puzzle`, `FileEvent::Saved`, and `if solver_done` so physical and solution metrics stay up to date automatically.
- **UI**: Opened via `File → Puzzle Library…` or `Ctrl+L`. On desktop, displays two tabs: **Local Library** and **Puzzle Will Be Played**. Full-text search, physical & solution range filters, `TriFilter` (`Any`/`Yes`/`No`) toggles, clickable column header sorting, **Rescan** & **Prune missing** (desktop), **Remove entry**, bottom-left isometric 3D voxel thumbnail viewer (rendered on the fly via `egui::Painter` from a compact RLE-encoded `preview_grid` of the 1st solution or result shape stored in optional TSV column 23), and double-click / **Open Puzzle** (`open_from_library`).

## Puzzle Will Be Played Online Library (`pwbp.rs`, `pwbp_browser.rs`, Desktop-Only)
- **Catalog XML parsing (`crates/puzzlesolver-io/src/pwbp.rs`)**: fetches and parses `https://www.puzzlewillbeplayed.com/-/puzzle-index.xml`, `puzzle-designer.xml`, and `puzzle-category.xml` (~7,400+ puzzles) on a background thread via `ureq` (desktop-only due to lack of CORS headers on `puzzlewillbeplayed.com`), cached locally in `<native_config_dir>/pwbp_cache/` with a **Refresh** button.
- **Browser UI (`crates/puzzlesolver-ui/src/pwbp_browser.rs`)**: second tab inside **Puzzle Library** with search (name, designer, category, shape, URI), category filter, minimum moves filter, sortable virtualized table (`show_rows`), **Open in Browser**, and **Import Puzzle…**.
- **Piece & design importer (`parse_pwbp_puzzle_html`)**: fetches individual puzzle pages on demand and decodes `<pre class="piece">` ASCII 3D grids, `W.H.D-<HEX>.gif` 3D bitmaps, and `Boards/LxH/<HEX>.gif` 2D board bitmaps; clearly reports any undecoded catalog-ID pieces or frame/box cages and embeds the **Result Shape Gallery** pre-selected to the best matching shape (e.g. *Wallace* → `999-350` Offset 6-Piece Burr).

## Result Shape Gallery (`shapes.rs`, `shape_gallery.rs`)
- **Presets (`crates/puzzlesolver-core/src/shapes.rs`)**: built-in standard burr shapes (`666-104` Classic 6-Piece Burr, `888-152`, `777-128` & `999-350` Offset 6-Piece Burrs, `666-160` & `888-352` Wide 6-Piece Burrs, `666-56` 3-Piece Cross, `555-81`, `888-296` & `101010-416` 12-Piece Burrs, `999-353` 18-Piece Burr, `664-88` Flat Burr), Cubes (`3×3×3`–`8×8×8`), and Boxes (`4×3×2`–`10×10×5`).
- **Piece matching (`match_result_shapes_for_pieces`)**: ranks and filters shapes that can fit the active pieces' bounding boxes and total voxel count (plus optional PWBP `shape` ID and `Goal` dimension hints).
- **UI (`crates/puzzlesolver-ui/src/shape_gallery.rs`)**: isometric 3D voxel thumbnail card gallery (reusing `draw_voxel_thumbnail`) accessible both from **Result tab → Shape Gallery…** (desktop & web) and embedded inside the PWBP Import dialog.

## Batch Importer (`BatchImportDialog` in `library.rs`)
- Desktop-only (`#[cfg(not(target_arch = "wasm32"))]`), accessible from `File → Batch Import…` or **Batch Import…** in the Library window.
- Supports **Add Files…** and **Add Folder…** (optional recursive scan for `.puz`, `.puzzle`, `.xmpuzzle`, `.xml`), plus **Skip puzzles already in library**.
- **BurrTools `.xmpuzzle` question policies**:
  - `BatchMultiProblemPolicy`: `ImportAll` | `FirstOnly` | `AskPerFile`
  - `BatchRangePolicy`: `FirstSolutionOrFixed` | `FixedCounts` | `AskPerFile`
  - `BatchCagePolicy`: `AutoDetect` | `None` | `AskPerFile`
  - Plus `include_bt_solutions` and `save_converted_puz` (optional sibling `.puz` export; when `false`, indexes the `.xmpuzzle` directly).
- **Non-blocking execution**: `BatchImportDialog::tick(&mut library)` processes up to 6 files per frame so the progress bar stays responsive. When an `AskPerFile` condition triggers, it pauses on `PendingBtPrompt` with a **"Do the same for all remaining imports"** checkbox that promotes the user's answer into the active batch policy for all remaining files.

## Desktop `.puz_auto` Periodic Autosave (`app.rs`, `preferences.rs`)
- Controlled by `AppearancePreferences::desktop_autosave` (default `true`, stored as `desktop_autosave` in `preferences.ini`, toggled under **Preferences → Appearance** on desktop).
- Reuses the shared `autosave_fingerprint()` hash (used by both desktop and `wasm32` web autosave).
- `tick_desktop_autosave` periodically writes `<file>.puz_auto` (`autosave_path_for`) whenever a saved `.puz` file has unsaved changes (after 3s idle or every 15s during active edits/runs, and in `eframe::App::on_exit` if dirty).
- **Normal save cleanup**: `FileEvent::Saved` deletes the sibling `.puz_auto` file and resets the dirty fingerprint.
- **Recovery on open**: Opening a `.puz` via startup restore (`LastPuzzleRef::File`), `FileEvent::Opened`, drag-and-drop, or `open_from_library` calls `maybe_queue_autosave_recovery`:
  - `check_newer_autosave` compares `mtime` of `<file>.puz_auto` vs `<file>.puz`.
  - If newer, suppresses `show_info_window` (`deferred_info_popup`) while **Recover Autosaved Puzzle** (`show_autosave_recovery_dialog`) is open so the puzzle Information popup only appears once.
  - Choosing **Recover autosave** deletes the older `.puz`, renames `.puz_auto` → `.puz`, and loads it; choosing **Keep original** restores `deferred_info_popup`.
