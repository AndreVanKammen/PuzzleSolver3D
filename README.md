# PuzzleSolver3D

**PuzzleSolver3D** is a free, open-source, cross-platform (native desktop + browser WebAssembly) studio for designing, solving, generating, animating, and making 3D interlocking puzzles—including classic 6-piece burrs, board burrs, caged puzzles, and polycube packing puzzles.

## Links

- **Web App:** https://puzzle.kmn.info
- **Desktop Downloads (Windows / Linux / macOS):** https://puzzle.kmn.info/downloads.html
- **YouTube Tutorials & Demos:** https://www.youtube.com/@PuzzleSolver3D
- **Reddit Community:** https://www.reddit.com/r/PuzzleSolver3D/

## History

The original **PuzzleSolver3D** was created in **2000** in **Delphi 5** (preserved untouched in `delphi/`). In **2026**, it was reverse-engineered (documented in `docs/ARCHITECTURE_AND_SPEC.md`) and rewritten in modern **Rust** with a hardware-accelerated **OpenGL / WebGL2** 3D engine—preserving full compatibility with the original `.puz` format while adding BurrTools `.xmpuzzle` support, a high-speed burr generator, a Movie Editor, 3D printing / woodworking exports, and a browser PWA.

## Key Features

- **Solver Engine (`puzzlesolver-core`):**
  - 3D voxel grid, exact 24-orientation rotation table, symmetry/duplicate pruning (Rules 1–4), packed bitboard assembly solver, and multi-threaded BFS disassembly solver.
  - Supports **immovable cages**, **disassembly groups**, **piece weights**, **color constraints**, **outer-limits** validation, and **multi-stage disassembly levels** (e.g., `L10.2.1`).
  - Configurable easiest/hardest solution retention keeps the UI responsive even on puzzles with thousands of solutions.
- **Puzzle Generator & Placements:**
  - Interactive **Placements** editor with **From bounds**, **From pieces**, **Result Shape Gallery**, and **Extend inside** tools.
  - **Exhaustive**, **Sampled**, and **Hill-Climb** search modes, cumulative generation, pause/save/resume checkpoints, inline uniqueness verification, and critical-path refinement.
  - Constraints for **Notchable** (saw-cuttable), **No overhang** (support-free 3D printing), **Holey** (`Allow empty voxels`), and ranking by **Highest level** or **Highest total moves**.
  - Verified exact matches against **Bill Cutler's** classic 6-piece burr benchmarks:
    - **Notchable solid:** `314` unique assemblies (max L2, 8 moves) in `~9–14 ms`
    - **General solid:** `119,979` unique assemblies (max L3, 9 moves) in `~1.14 s` single-threaded
    - **Holey notchable (full):** `13,741,334` unique disassemblable assemblies (max **L10**, 16 moves) in `~30.3 s` across 28 threads
- **File Formats, Sharing & Maker Exports (`puzzlesolver-io`):**
  - Full legacy **`.puz`** compatibility (Windows-1252) plus backward-compatible extensions for cameras, placement volumes, cages, groups, weights, colors, generator checkpoints, and movie timelines.
  - **BurrTools `.xmpuzzle`** import & export (cages, groups, weights, color constraints, and separation trees).
  - **Compressed URL sharing** to share and open puzzles directly in the browser.
  - **Maker exports:** woodworking cut sheets (SVG/HTML with thin-neck and saw-cuttable checks), watertight binary **STL** (with automatic zero-overhang print-bed orientation), and **glTF 2.0 `.glb`** (with embedded wood textures and animations for Blender & Unreal Engine).
- **Movie Editor & Video Export:**
  - 5-track timeline with Rebuild presets, smooth interlocking **Auto Cam**, overlapping moves, text overlays, and 2D crossfades.
  - Multi-threaded headless **MP4 (`ffmpeg`)** and **PNG sequence** export.
- **Local Puzzle Library & PWBP Integration:**
  - Searchable/filterable Local Puzzle Library (`puzzle_library.tsv`), `.puz`/BurrTools Batch Importer, PWBP catalog browser & submission helper, and desktop `.puz_auto` autosave.
- **Adaptive Cross-Platform UI & 3D Renderer (`puzzlesolver-ui`):**
  - Desktop and mobile layouts (`Result`, `Placements`, `Generate`, `Pieces`, `Solutions`, `Movie`, `Maker`), 100-step Undo/Redo, and 2D Z-layer voxel editor with 3D hover preview.
  - Hardware-accelerated `three-d` renderer with chamfered blocks, **Solid Pieces** merging, wood-grain textures (**Mixed Woods**), real-time shadows & ambient occlusion, translucent **Show inside** mode, and view-relative quaternion trackball orbit with raycast pivot.

## Quick Start

### Prerequisites
- Rust toolchain (`rustup` / `cargo`, edition 2021)
- For web builds: `wasm32-unknown-unknown` target and [`trunk`](https://trunkrs.dev/)

### Build & Run (Desktop)
```bash
cargo build --release -p puzzlesolver-ui
cargo run --release -p puzzlesolver-ui
```

### Run Tests
```bash
# Core unit tests
cargo test -p puzzlesolver-core

# Integration & golden tests (release recommended)
cargo test -p puzzlesolver-io --release

# Optional Bill Cutler benchmark tests (ignored by default)
cargo test -p puzzlesolver-io --test golden --release -- --ignored cutler_general_solid_6_piece_burr --nocapture
cargo test -p puzzlesolver-io --test golden --release -- --ignored cutler_holey_notchable_full_parallel --nocapture
```

### Build for Web (WebAssembly)
```bash
rustup target add wasm32-unknown-unknown
cargo install trunk
cd crates/puzzlesolver-ui
trunk build --release
```
The output bundle is written to `dist/`.

## Repository Layout
- `crates/puzzlesolver-core/` — Voxel grid, rotations, analysis, solver, and burr generator
- `crates/puzzlesolver-io/` — `.puz`, BurrTools `.xmpuzzle`, URL sharing, STL, glTF, cut sheets, and integration/golden tests
- `crates/puzzlesolver-ui/` — Native & WebAssembly UI, 3D renderer, Movie Editor, and Local Puzzle Library
- `docs/` — Technical docs (`solver.md`, `generator.md`, `ui-style.md`, `movie-editor.md`, `library-and-autosave.md`, `maker-and-io.md`, `releases-and-web.md`, `ARCHITECTURE_AND_SPEC.md`)
- `delphi/` — Original Delphi 5 source code (2000)
- `test-data/` — Public sample & regression `.puz` test fixtures

## License
MIT
