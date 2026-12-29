# PuzzleSolver 3D v2.0.1 Release Notes

**Release Date:** December 29, 2026

PuzzleSolver 3D **v2.0.1** brings compact shareable puzzle URLs, an integrated **Puzzle Will Be Played** online catalog browser and submission helper, a visual **Result Shape Gallery** for standard burrs, 3D-print-friendly overhang-free generation, and several generator & UI quality-of-life improvements.

---

## Highlights & New Features

### Shareable Puzzle URLs (`puzzle.kmn.info?puzzle=...`)
- **File → Share Solution URL…** encodes the active solution into a compact, headerless raw-DEFLATE + URL-safe Base64 link (a 6×6×6 6-piece burr fits in ~116 characters).
- Preserves internal empty `Result` voxels (`N + 1` cell encoding) as well as immovable cages (`last_piece_is_cage` trailing flag).
- Opening a shared link on `puzzle.kmn.info` automatically decodes the puzzle, runs direct BFS disassembly on load, and opens ready to play in 3D.
- **File → Open Solution URL…** lets desktop and web users paste a share link or code directly into the app.

### Puzzle Will Be Played Online Library & Submission Helper
- **Puzzle Will Be Played tab** inside **Puzzle Library (`Ctrl+L`)** (Desktop): fetches and caches the full 7,400+ puzzle XML catalog from `puzzlewillbeplayed.com` with instant search by name, designer, category, shape, minimum level, and **exact move sequence** (including a one-click **`Current`** button to check if your active puzzle is already listed).
- Includes keyboard navigation (`Up`/`Down`/`PageUp`/`PageDown`/`Home`/`End`) in both **Local Library** and **Puzzle Will Be Played**, a bottom-left preview image viewer, per-row `Web` links, and **Import Puzzle…** (decoding `<pre class="piece">` ASCII grids, `W.H.D-<HEX>.gif` 3D bitmaps, and `Boards/` bitmaps).
- **File → Submit to Puzzle Will Be Played…** (Desktop & Web): 2-step helper that exports a ready-to-attach BurrTools `.xmpuzzle` file and prepares a pre-filled submission email to Keiichiro Ishino (`k16@chiba.email.ne.jp`) with stats, stage moves, your favorite point/notes, and an optional interactive `puzzle.kmn.info` 3D link.

### Result Shape Gallery & Irregular Burr Placements
- **Result → Shape Gallery (Burrs / Cubes / Boxes)…** (Desktop & Web): visual isometric 3D thumbnail gallery of standard burr shapes (classic 6-piece, offset 6-piece including *Wallace* `999-350`, wide 6-piece, 3-piece cross, 5×5×5 cross, 12-piece, 18-piece, flat burrs), cubes, and boxes.
- Automatically filters and ranks shapes that fit your current pieces (`Matching pieces only`) and is also embedded inside the Puzzle Will Be Played importer.
- **Placements → Extend inside / Extend all inside**: adds all interior `Result` voxels (`Can contain` and not `Must contain`, excluding cages) to the selected placement or all placements in one click, making it easy to generate irregular interlocking burrs.

### Generator & 3D Printing Improvements
- **No overhang (3D printable)** option in the generator: restricts generated pieces to shapes with zero overhangs in at least one axis-aligned build-plate orientation; **STL Print Bed** export also automatically picks a zero-overhang orientation first.
- **Sort by: Highest total moves** filter alongside **Highest level**, with `Check from moves` / `Check from level` uniqueness gating and Hill-climb ranking aligned to the active sort mode.
- **Cumulative multi-run generation**: clicking **Generate** now preserves and merges previous generated results (deduplicated and ranked) until you click **Clear**, letting you run multiple seeds to find even higher-level puzzles.
- Large notchable slots in `Auto`, `Sampled`, `Hill-climb`, and `Start from solution` modes automatically fall back to low-RAM slice-based constructive search.

---

## Fixes & Polish
- **Consistent multi-stage move notation**: updated `PuzzleSolution::shift_level_string` to include multi-piece sub-assembly splits (`disassembly_stage_levels`), matching Solutions, Movie overlays, Library, and PWBP submission emails.
- **Translucent 3D voxel rendering**: fixed translucent voxel z-ordering using L1 voxel-center sorting.
- **Movie Editor**: fixed Movie Export dialog vertical hover growth and added 100% movie clip overlap support.
- **Puzzle Library**: locked table scroll-area height so the window no longer jumps when search filters down to 0–1 results, raised minimum window height, and unified row coloring across both tabs.
- **About dialog**: added version number and acknowledgments for Bill Cutler, Andreas Röver (BurrTools), Keiichiro Ishino (Puzzle Will Be Played), and open-source libraries.
