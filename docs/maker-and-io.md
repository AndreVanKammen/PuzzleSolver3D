# Maker & I/O Reference (`crates/puzzlesolver-io`, `maker_panel.rs`)

On-demand reference for BurrTools `.xmpuzzle` interoperability, woodworking cut sheets, watertight STL export, and glTF 2.0 (`.glb`) export for Blender & Unreal Engine. Keep `crates/puzzlesolver-core` zero-dependency and `crates/puzzlesolver-io` free of UI dependencies (all new exporters are pure Rust and work on both native and `wasm32`).

## BurrTools Interop (`.xmpuzzle` / `.xml`) & Compressed `.puzz`
- `crates/puzzlesolver-io/src/puz.rs` — `.puz` (Windows-1252) and compressed binary-stream `.puzz` (`PUZZ\x01` magic + best raw DEFLATE stream; `parse_puz_bytes` transparently reads plain `.puz`, `PUZZ\x01` `.puzz`, and gzip `0x1f 0x8b`; `write_puz_file` and `FileDialogBridge::save_puz` automatically compress when the target filename ends in `.puzz`).
- `crates/puzzlesolver-io/src/burrtools.rs` — parser/exporter, rotation bijection tables (`BT_ROT_MATRICES`, `BT_TO_PS_ROT`, `PS_TO_BT_ROT`), cage slot auto-detection (`cage_candidate_slots`, `detect_cage_slot`), full color constraint (`<colors>`, `<bitmap>`, per-voxel color indices) import/export, and `ConversionReport` / `CompatibilityNote` for omitted features.
- `crates/puzzlesolver-ui/src/burrtools_dialog.rs` — import/export dialogs displaying compatibility notes.

## Shareable Solution URL Import / Export (`crates/puzzlesolver-io/src/url_share.rs`)
- Encodes the active solution into `https://puzzle.kmn.info?puzzle={base64-solution-data}` and decodes full URLs, `?puzzle=...` query strings, or raw Base64 payloads back into a playable `Puzzle` (with `result`, canonically trimmed `pieces`, optional `cage`, and BFS disassembly `shifts`).
- **Binary stream (Version 1, little-endian):**
  1. **10-byte header:** `version_nr: u16` (`1`), `num_pieces: u16` (`N`), `dim_x: u16`, `dim_y: u16`, `dim_z: u16`.
  2. **Bit-packed voxel stream:** `dim_x * dim_y * dim_z` entries in `VoxelGrid` row-major X-fastest order, LSB-first, using `bits_per_cell(N) = ceil(log2(N + 2))` bits/cell:
     - `0`: empty (outside `Result`).
     - `1..=N`: occupied by piece `1..=N` (when `last_piece_is_cage` is set, piece `N` is the immovable `cage` and `1..=(N - 1)` are movable pieces).
     - `N + 1`: internal empty voxel inside `Result`.
  3. **Optional trailing `flags: u16` (2 bytes LE after the byte-aligned cell stream):** omitted when `0`; read on import whenever extra bytes follow the cell stream.
     - Bit `0` (`URL_SHARE_FLAG_LAST_PIECE_IS_CAGE = 1 << 0`): the last piece (`N`) is `puzzle.cage`.
- **Compression & encoding:** compressed with headerless raw DEFLATE (`flate2::write::DeflateEncoder`, `Compression::best()`, bounded to `16 KiB` on decode), then URL-safe Base64 (no `=` padding).
- **UI & web entrypoints:** **File → Share Solution URL…** and **File → Open Solution URL…** in `crates/puzzlesolver-ui/src/app.rs` (desktop & mobile menus), plus automatic `window.location.search` `?puzzle=...` loading on `wasm32` startup (takes precedence over web autosave).

## Maker Section (`AppMode::Maker`)
- UI panel: `crates/puzzlesolver-ui/src/maker_panel.rs` (3 collapsible groups following `docs/ui-style.md`: **Woodworking**, **3D Printing (STL)**, **3D Export (Blender & Unreal Engine)**).
- Generic save helper: `crates/puzzlesolver-ui/src/file_dialog.rs` → `FileDialogBridge::save_exported_file` (spawns `rfd::FileDialog` on native, `rfd::AsyncFileDialog` via `spawn_local` on `wasm32`; emits `FileEvent::Exported`).

### 1. Woodworking Analysis & Cut Sheet (`crates/puzzlesolver-io/src/maker.rs`)
- Uses `puzzlesolver_core::grid_is_notchable` (normalizes non-zero voxels to `1`, delegates to `piece_is_notchable`).
- `analyze_piece_woodworking`: computes blank size, longest-axis grain direction, saw-cuttable flag, 6-connectedness, **thin 1-voxel necks** (articulation points whose removal leaves ≥ 2 components of size ≥ 2), and **cross-grain spurs** (degree-1 tabs perpendicular to `grain_axis`).
- `generate_cut_sheet_html`: self-contained printable `.html` with stock cut list table and inline `<svg>` slice diagrams (sliced along the shortest blank axis) marking cutaways, thin necks, short-grain tabs, and dimensions in `mm` or `in`.

### 2. Watertight Chamfered Mesh & Binary STL (`crates/puzzlesolver-io/src/mesh_export.rs`)
- **2-stage topological manifold builder** (`build_piece_export_mesh`):
  1. Builds closed exposed-face quads using unified `eroded_grid_corner(gx, gy, gz)` positions (2×2×2 neighbor count per axis) so `margin > 0` never tears seams on solid pieces.
  2. When `chamfer > 0`, classifies convex dihedral edges using exact cardinal normals (`dot_nn == 0 && dot_n2_in1 < -0.5`), unifies chamfer shifts per `(VKey, normal_i)` across coplanar faces, subdivides collinear edge splits via interior centroid fan triangulation (prevents T-junctions), and emits single bridge quads / inner-corner miter triangles / reversed-ring vertex corner caps.
- **Coordinate convention:** `z_up: true` applies right-handed `(x, -z, y)` for STL print beds; `z_up: false` keeps PuzzleSolver/glTF Y-up.
- **STL layouts:** `PrintBed` (`orient_grid_flat_for_printing` minimizes overhanging voxels first—guaranteeing 0 overhangs whenever a no-overhang orientation exists—then minimizes Z height and maximizes bottom contact, shelf-packed onto `Z = 0`), `SelectedPiece`, and `Assembled`.
- **Binary STL invariant:** 80-byte header must **not** start with `"solid"`; byte length is exactly `84 + 50 * tri_count`.
- **Tests:** `cube_l_and_notched_piece_are_watertight_across_params` verifies 0 unmatched half-edges and positive signed volume across `(margin, chamfer)` pairs `(0, 0)`, `(0.15, 0)`, `(0, 0.4)`, `(0.15, 0.4)`.

### 3. Pure-Rust glTF 2.0 `.glb` Exporter (`crates/puzzlesolver-io/src/gltf.rs`)
- Emits 4-byte-aligned `glTF` v2 container (`JSON` space-padded + `BIN\0` zero-padded) with `POSITION`, `NORMAL`, `TEXCOORD_0`, and `COLOR_0` (linear AO).
- **Presets:** `Blender` (`PuzzleRoot`, `Piece_01`, `Cage`, `Camera`) and `UnrealEngine` (`Root`, `SM_Piece_01`, `SM_Cage`, `CineCamera`, tuned roughness). Both export meters / Y-up (UE5 Interchange converts to cm / Z-up automatically).
- **Materials:** Solid linear PBR colors or embedded PNG wood textures (`WOOD_TEXTURES`) with optional per-piece wood species and tint blend.
- **Animations:** `Disassembly`, `Movie` (samples `MovieTimeline::evaluate_step` + `evaluate_camera` with sign-aligned quaternion SLERP), or `None`.
- Single-piece exits to `±OUT_OF_PUZ_POS` are parked at `exit_start + unit * slide_dist` (optionally scaling down to `0.0001` if `hide_removed_pieces` is true).

## Tests
- `cargo test -p puzzlesolver-io --lib`
