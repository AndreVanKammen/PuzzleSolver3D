# PuzzleSolver3D

**PuzzleSolver3D** is a cross-platform (desktop + browser WebAssembly) tool for designing, solving, generating, and interactively visualizing 3D interlocking wood puzzles—especially classic 6-piece burrs, board burrs, and polycube packing puzzles.

It is built for puzzle enthusiasts, designers, and woodworkers who want to test custom shapes, verify solvability and disassembly sequences, explore high-level burr designs, and inspect step-by-step animated solutions in 3D.

## History

The original **PuzzleSolver3D** was created in **2000** in **Delphi 5** (preserved untouched in `delphi/`). In late **2026**, the project was reverse-engineered (documented in `docs/ARCHITECTURE_AND_SPEC.md`) and ported to modern **Rust** with a hardware-accelerated **OpenGL / WebGL2** 3D interface—preserving full compatibility with the original `.puz` file format (including Windows-1252 text encoding and embedded puzzle metadata) while fixing legacy bugs and adding modern performance and puzzle-generation capabilities.

## Summary of Work Done

- **Full `.puz` I/O Compatibility (`puzzlesolver-io`):**
  - Windows-1252-compatible parser and serializer matching the legacy format, plus backward-compatible extensions for saved per-move camera positions (`CAMERAS`) and piece placement volumes (`PLACEMENT`).
  - Verified against all 202 legacy `.puz` files in `test-data/` and golden solver tests.
- **High-Performance Solver Engine (`puzzlesolver-core`):**
  - 3D voxel grid, exact 24-orientation rotation table, symmetry/duplicate pruning (Rules 1–4), packed bitboard assembly solver, and BFS disassembly solver (fixing a legacy X/Y axis bug and using hash-set visited tracking).
  - Multi-threaded disassembly worker pool on native platforms, top-N fewest-move solution capping (keeps UI responsive on large puzzles like `dd 31.puz`), and `outer_limits` leaf validation fix.
- **Placement Volumes & Burr Generator:**
  - Interactive **Placements** editor with auto-generation **From bounds** and **From pieces** (OR'd valid piece placements).
  - Exact-cover burr generator with solid first-move closure decomposition, notchable (saw-cut) and general modes, holey mode (`Allow empty voxels`), zero-RAM canonical-min symmetry pruning, and visible error/empty-result feedback.
  - Verified exact matches against **Bill Cutler's** classic 6-piece burr benchmarks:
    - **Notchable solid:** `314` unique assemblies (max L2, 8 moves) in `~9–14 ms`
    - **General solid:** `119,979` unique assemblies (max L3, 9 moves) in `~1.14 s` single-threaded
    - **Holey notchable (full):** `13,741,334` unique disassemblable assemblies (max **L10**, 16 moves) in `~30.3 s` across 28 threads
- **Modern Cross-Platform UI & 3D Renderer (`puzzlesolver-ui`):**
  - Adaptive **desktop** and **mobile** layouts with `Pieces`, `Result`, `Placements`, `Solve`, `Generate`, and `Play` modes, plus a 100-step Undo/Redo stack.
  - Interactive 2D Z-layer voxel editor with 3D hover draw preview and Crop tool.
  - Hardware-accelerated `three-d` renderer with chamfered/beveled blocks, **Solid Pieces** merging, aligned wood-grain textures (including **Mixed Woods** per piece), tint/open/chamfer sliders, real-time viewer-relative shadows and ambient occlusion, and outside-only wireframe overlays.
  - **Auto Cam** with smooth quaternion slerp, per-move saved camera angles, loop playback with assembled pause, and detached sub-assembly handling.
  - View-relative **quaternion trackball orbit** (pivots around the clicked piece's bounding-box center, or viewport center when clicking empty space) and 1:1 **view-plane pan**.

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

# Golden & corpus integration tests (release recommended)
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
- `crates/puzzlesolver-io/` — `.puz` parser/serializer and integration/golden tests
- `crates/puzzlesolver-ui/` — Native & WebAssembly UI and 3D renderer
- `docs/` — Technical references (`solver.md`, `generator.md`)
- `delphi/` — Original Delphi 5 source code (2000)
- `test-data/` — Sample `.puz` puzzle collection
- `docs/ARCHITECTURE_AND_SPEC.md` — Detailed reverse-engineered specification of the original app

## License
MIT
