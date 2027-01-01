# PuzzleSolver 3D v2.0.2 Release Notes

**Release Date:** January 1, 2027

PuzzleSolver 3D **v2.0.2** delivers major **GPU & CPU generator speedups**, a **tabbed right-side results panel** with organized generation folders, **batch multiselect editing** in the Movie Editor, a new compressed **`.puzz`** file format, smoother **120+ FPS 3D rendering**, and a live **Diagnostic overlay**.

---

## Highlights & New Features

### GPU & Exhaustive Generator Engine
- **GPU Compute Acceleration (`wgpu`) & Holey First-Move Closure:** Offloads exact-cover overlap, hole, lock, and 12×/24× canonical symmetry filtering to Vulkan/Metal/DX12 compute shaders while CPU threads disassemble survivors in parallel (`6–90 ms` GPU filtering on Bill Cutler holey benchmarks).
- **Collapse Mirror Twins (2× faster):** Optional 24× achiral symmetry deduplication across CPU, GPU, and `VoxelExhaustive` engines.
- **Zero-RAM `VoxelExhaustive` Engine Upgrades:** Generalized exact first-move `+X` forcing to 2–5 piece symmetric cubes (disjoint single-piece and 2-piece moves), added O(1) fast-path connectivity & sealed-piece rejection, tightened incremental `no_overhang_only` build-plate pruning, and added global-sum `balanced_pieces` bounds — delivering **>18,000× faster** discovery on 4-piece `4×4×4` printable cubes and **1.5×–3.0× faster** full completions.
- **New Generator Constraints:** Added **Balanced pieces** (`max_piece_diff`), **Piece fills dimension**, **Equal on each dimension** (exact Hall's Marriage Theorem pruning), and **Min / Max empty voxels** hole bands across all 6 engines.

### Generator UI & Tabbed Right Panel
- **Fixed Generate Header:** Action buttons (`Generate` / `Stop` / `Continue` / `Clear`) and workload warnings now stay pinned at the top of the left panel while options scroll cleanly underneath.
- **Shared Right Panel (`View` | `Generated` tabs):** Moved **Progress & Statistics** and **Generated puzzles** into a tabbed right panel alongside **View** settings.
- **Per-Options Folders with Highest Level & Highest Moves Subfolders:** Generated results are grouped into collapsible folders named after their generator options, each keeping both **Highest Level** and **Highest Moves** subfolders.
- **High-Accuracy Progress & Editable Min Level:** Progress displays up to 9 decimal places (`0.000000001%`) near `0%`, and **Min separation level** now has a numeric edit box supporting values up to `500`.

### 3D Rendering & Diagnostics
- **120+ FPS World-Fixed Shadows:** Shadows now stay world-fixed by default so orbiting the camera triggers **zero** shadow-map rebuilds (with an opt-in **Camera-locked shadows** toggle in **View → Advanced**).
- **Diagnostic Overlay (View → Advanced):** Live HUD over the 3D viewport showing FPS, frame time, process CPU %, UI & 3D CPU render times, active OpenGL renderer (with `[SOFTWARE!]` warning on `llvmpipe`), non-blocking `GL_TIME_ELAPSED` GPU render time & load, and mesh/shadow cache rebuild counters.

### Movie Editor, File Formats & Solver
- **Movie Editor Multiselect & Batch Editing:** Fixed Shift/Ctrl-click multiselect on the timeline (works reliably on the first click with Shift range-select and Ctrl toggle) and added batch editing for **Easing**, **Clip duration**, and **Time shift** across all selected clips.
- **Autocam Subassembly Centering:** Auto-camera now isolates the active connected subassembly after multi-piece splits so the camera centers directly on the moving subassembly rather than empty space between halves.
- **Compressed `.puzz` Binary Stream Format:** Save and open compact DEFLATE-compressed `.puzz` files (`PUZZ\x01` binary stream, plus transparent gzip support) alongside classic `.puz`.
- **Solving & Preferences:** Added **Move counting** preferences (`Standard`, `Unit steps`, `Exclude trailing free exits`, and BurrTools stage breakdown), fast counting when solving without disassembly once the solution cap is full, and keyboard cursor navigation (`Up`/`Down`/`PageUp`/`PageDown`/`Home`/`End`) in the Solutions **Move sequence** list.

---

## Fixes & Polish
- **Solid Scrollbars:** Panels now reserve dedicated scrollbar space instead of drawing scrollbars over content.
- **Light Mode Contrast:** Darkened light-theme typography for crisp readability.
- **Desktop Window State:** Fixed multi-DPI (`ui_scale`) window position/size restoration and added debounced live saving of `window_state.ini`.
- **Movie Export Dialog:** Fixed recurring vertical hover growth using fixed-width `egui::Grid` form rows.
- **Movie Tab Crash:** Fixed an out-of-bounds panic when opening the Movie tab with a saved movie snapshot and an empty solutions list.
