# PuzzleSolver3D

Rust workspace (native + `wasm32-unknown-unknown`) ported from a legacy Delphi 5 (2000) 3D interlocking/burr puzzle solver, extended with placement volumes, an exact-cover burr generator, and a hardware-accelerated 3D viewer (`eframe`/`egui` + `three-d`).

## Directory Map
- `crates/puzzlesolver-core/src/types.rs` — `Int3D`, `VoxelGrid`, `do_rot`, `Puzzle`, `PuzzleSolution`, `SavedCameraPose`, placements helpers
- `crates/puzzlesolver-core/src/analysis.rs` — `RotationOffsets`, piece analysis, symmetry rules, `generate_placements_from_pieces`
- `crates/puzzlesolver-core/src/solver.rs` — `IncrementalSolver` (bitboard assembly), `Disassembler` / `DisassemblyWorker` (BFS), `SolutionCollector`
- `crates/puzzlesolver-core/src/generator.rs` — `IncrementalGenerator`, first-move closure decomposition, canonical-min pruning, zero-RAM `VoxelExhaustive`
- `crates/puzzlesolver-core/src/gpu_gen.rs` — Optional (`feature = "gpu"`) `wgpu` compute backend (General + Holey First-Move Closure WGSL shaders, 12×/24× symmetry)
- `crates/puzzlesolver-io/src/` — `.puz` (Windows-1252), BurrTools `.xmpuzzle`, woodworking cut sheets, binary STL, and glTF 2.0 `.glb`
- `crates/puzzlesolver-io/tests/` — Corpus parser test (`parse_corpus.rs`) & golden/benchmark tests (`golden.rs`)
- `crates/puzzlesolver-ui/src/app.rs` — Adaptive desktop/mobile UI (`Result`, `Placements`, `Generate`, `Pieces`, `Solutions`, `Movie`, `Maker`), undo/redo stack, desktop `.puz_auto` autosave
- `crates/puzzlesolver-ui/src/movie.rs` & `movie_export.rs` — 5-track Movie Editor timeline, Rebuild presets, overlays, and ffmpeg/PNG video export
- `crates/puzzlesolver-ui/src/library.rs` — Local Puzzle Library database (`puzzle_library.tsv`), search/filter/sort browser, and `.puz`/BurrTools Batch Importer
- `crates/puzzlesolver-ui/src/renderer_3d.rs` — `three-d` renderer (chamfered voxels, wood textures, shadows/AO, quaternion camera, raycast pivot, opaque 2D crossfade)
- `crates/puzzlesolver-ui/src/editor_2d.rs` — 2D Z-layer voxel grid editor
- `crates/puzzlesolver-ui/src/solver_runner.rs` — Native thread-pool / wasm32 per-frame solver driver
- `crates/puzzlesolver-ui/src/generator_runner.rs` — Native background thread / wasm32 per-frame generator driver
- `delphi/` — Legacy Delphi 5 sources (read-only reference; do not modify)
- `test-data/` — Legacy `.puz` corpus (do not modify)
- `docs/ARCHITECTURE_AND_SPEC.md` — Original Delphi 5 reverse-engineered specification

## Context Routing
- If the task involves modifying, debugging, or extending the 3D puzzle generator, read `docs/generator.md` first before making changes.
- If the task involves modifying, debugging, or optimizing the puzzle solver engine, read `docs/solver.md` first before making changes.
- If the task involves modifying or extending the UI (`crates/puzzlesolver-ui`), read `docs/ui-style.md` first before making changes.
- If the task involves the Movie Editor, auto-camera, timeline, overlays, crossfades, or video export, read `docs/movie-editor.md` first.
- If the task involves the Local Puzzle Library database, Batch Importer, or desktop `.puz_auto` autosave, read `docs/library-and-autosave.md` first.
- If the task involves BurrTools `.xmpuzzle` I/O, woodworking cut sheets, STL 3D printing, or glTF/Blender/Unreal export, read `docs/maker-and-io.md` first.
- If the task involves the web bundle, PWA/service worker, `download.html`, GitHub Actions desktop releases, or server deployment, read `docs/releases-and-web.md` first.
- After completing any major feature or architectural change to the solver or generator, update the corresponding Markdown file (`docs/solver.md` or `docs/generator.md`) to keep it current.

## Global Spatial & Camera Invariants
- **Grid layout:** Row-major X-fastest: `offset(x, y, z) = max.x * (max.y * z + y) + x`. Limits: `MAX_DIM = 24`, `MAX_PIECES = 32`, `MAX_PLACEMENTS = 2_000`, `OUT_OF_PUZ_POS = 41`.
- **Rotations (`do_rot`):** 24 proper octahedral orientations (`0..24`). **Always pass `max` (not `max - 1`)** as the 3rd argument to `do_rot(rot, p, max)`.
- **Classic 6-piece burr frame symmetry:** Chiral tetrahedral group $T \cong A_4$ (**12** proper rotations, not 24).
- **3D view coordinate mapping:** Grid `(x, y, z)` maps to world `(x - half_x, -(y - half_y), -(z - half_z))` (Y and Z negated); animation offsets map `(ox, oy, oz)` to `(ox, -oy, -oz)`.
- **Camera orientation:** `OrbitCamera` uses a camera-to-world unit quaternion (`+X` right, `+Y` up, `+Z` back). `SavedCameraPose` in `.puz` stores backward-compatible `(yaw, pitch, distance, target)`.
- **Repository hygiene:** Never commit `target/` or `test-data/local/` (gitignored local-only puzzles), and do not modify `delphi/`. Stage `crates/` (and `docs/`/`AGENTS.md` when updated, `dist/` only when deploying). **Always commit your changes to git after completing a prompt** once tests/checks pass (without pushing unless asked).

## Commands
- Unit tests: `cargo test -p puzzlesolver-core`
- Golden tests (release): `cargo test -p puzzlesolver-io --test golden --release`
- Ignored Cutler benchmarks: `cargo test -p puzzlesolver-io --test golden --release -- --ignored <test_name> --nocapture`
- GPU Cutler parity benchmark: `cargo test -p puzzlesolver-io --features gpu --test golden --release -- --ignored cutler_holey_notchable_gpu_exact_parity --nocapture`
- Lint: `cargo clippy --workspace --all-targets`
- Native UI check/run: `cargo check -p puzzlesolver-ui` / `cargo run --release -p puzzlesolver-ui`
- Wasm32 check: `cargo check -p puzzlesolver-ui --target wasm32-unknown-unknown`
- Web bundle: `cd crates/puzzlesolver-ui && trunk build --release`
- Website deploy: `rsync -avz --exclude='.trunk-lock' dist/ andre@192.168.1.20:/var/www/puzzle.kmn.info/html/` (uses `ksshaskpass`; do not pass `BatchMode=yes`)
