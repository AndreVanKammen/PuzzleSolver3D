# Solver Engine Technical Reference

Location: `crates/puzzlesolver-core/src/{types.rs, analysis.rs, solver.rs}`, driven asynchronously by `crates/puzzlesolver-ui/src/solver_runner.rs`.

## Architecture & Delphi 5 Mapping
- `VoxelGrid` / `Int3D` (`types.rs`): replaces legacy fixed-size byte arrays. Linear X-fastest layout: `offset(x, y, z) = max.x * (max.y * z + y) + x`. `Puzzle.cage: VoxelGrid` stores an optional immovable cage (serialized as `CAGE` in `.puz`) in the same `result.max` frame. Optional per-voxel color restrictions are stored in `Puzzle.color_palette: Vec<ConstraintColor>`, `color_rules: Vec<(u8, u8)>` (1-based `(piece_color, result_color)` pairs; `0` = uncolored/wildcard), `result_colors: VoxelGrid`, and `piece_colors: Vec<VoxelGrid>` (serialized as `COLORS`, `COLORRULES`, `RESULTCOLORS`, `PIECECOLORS` in `.puz`).
- `RotationOffsets` (`analysis.rs`): port of `TRotationOffsets`; stores sorted `u16` destination-stride voxel offsets, optional parallel `voxel_colors: Vec<u8>` (empty when uncolored), `rot_grid`, and precomputed `u32` `ray_masks: [Vec<u32>; 3]` (X/Y/Z axis lines, bit = coordinate `< 32`).
- `AnalyzedPiece` / `AnalysisResult` (`analysis.rs`): precomputes valid rotations/placements per piece, canonical identical-piece grouping (`canonical_index`, `group_count`), `sorted_indices`, `result_offsets`, `edge_offsets`, and `result_symmetry: [bool; 24]`.
- `IncrementalSolver` (`solver.rs`): non-blocking, step-budgeted assembly solver (`step_budget(max_steps) -> StepStatus`).
  - `PieceBitInfo`: packed `u64`-word bitset representation (`TPieceBitInfo`).
  - `ScanFrame`: explicit iterative backtracking stack (no recursion overflow on wasm32 or deep searches).
- `Disassembler` / `DisassemblyWorker` (`solver.rs`): reusable per-thread BFS disassembly solver holding cleared/reused frontier, visited, and `history` buffers plus an initial locked-assembly fast-fail check before seeding BFS structures to eliminate repeated allocations on locked candidates.
- `SolutionCollector` (`solver.rs`): deduplicates solutions across all **48 octahedral symmetries** (24 proper + 24 mirrored) and piece relabelings using an `O(1)` canonical `HashSet<Box<[u8]>, FxBuildHasher>`. Optionally caps saved solutions via `SolutionLimits` to the `easiest` fewest-move and `hardest` most-move results (default `DEFAULT_MAX_EASIEST_SOLUTIONS = 50` + `DEFAULT_MAX_HARDEST_SOLUTIONS = 50`, sorted ascending by `(shifts.len(), first_piece_shift_level)` with no duplicates across buckets) while continuing to count all unique solutions in `stats.solutions_disassembled`.
- `SolverRunner` (`solver_runner.rs`):
  - Native: background assembly producer thread pushing `AssemblyCandidate`s into a bounded `VecDeque` (`DisasmQueue`) drained by a multi-thread `DisassemblyWorker` pool (capped by the Preferences `max_threads` setting, default `32`, leaving 1 core free for UI responsiveness); results flow back via `mpsc` channel. Uses assembly-only fast path when `!options.disassemble`.
  - Web (`wasm32`): single-threaded incremental stepping per animation frame.

## Solving Algorithms
1. **Piece Analysis (`analyze_puzzle_inner`):**
   - Generates up to 24 unique rotations per piece (deduplicated by `RotationOffsets::check_equal`).
   - Scans legal grid translations against `result` and optional `placement_volumes` restriction (`puzzle.placement_volumes`).
   - Enforces required `Must contain` (`Puzzle.edge`) voxels (populates `edge_offsets`, defaulting to the outer shell when `!edge_edited`) and tracks `empty_room = result_blocks - piece_blocks`.
   - When `puzzle.has_cage()` is true, masks cage voxels out of `result_offsets` and `edge_offsets`, stores `cage_ro: Option<RotationOffsets>` on `AnalysisResult`, and restricts `result_symmetry` (Rule 4) to rotations that also preserve `puzzle.cage`.
   - When `puzzle.has_color_constraints()` is true, carries per-voxel `voxel_colors` in `RotationOffsets` (so Rule 1 identical-piece grouping and Rule 2 rotation deduplication distinguish color patterns), pre-filters piece placements against `result_colors` + `color_rules` (with color `0` acting as an unrestricted wildcard on either side), restricts Rule 4 `result_symmetry` to exact `result_colors`-preserving rotations, and restricts `SolutionCollector` deduplication via `with_constraints` to symmetries preserving both `cage` and `result_colors`.
   - Groups identical pieces and sorts by ascending placement count (most-constrained first).
2. **Assembly Search (`IncrementalSolver`):**
   - Iterative DFS backtracking over packed `u64` bitboards (`PieceBitInfo.bits`).
   - Checks overlap with bitwise AND and places with bitwise OR.
   - Tracks `piece_mask` (already placed pieces) and `empty_room` budget.
   - **Critical `edge_offsets` leaf check:** at `p_left == 0`, required `edge_offsets` must still be verified — never skip the required-voxel check on the final piece placement (fixed bug from `8c2bd04`, tested by `outer_limits_rejects_leaf_placement_with_outer_hole` and `regression_altekube_outer_limits_has_no_outer_holes`).
3. **Disassembly Search (`Disassembler::disassemble`):**
   - Level-by-level BFS (`tree_depth += 1`) over relative piece positions (anchored at the first **active** piece `piece1_index` with `!out_of_puzzle && sub_move_level == 0`).
   - **Exact closed-subset move enumeration (BurrTools-compatible):** for each of the 6 axis directions, runs a backward 0-gap BFS from `piece1_index` to eliminate anchor-blocked pieces immediately, compresses the remaining unconstrained pieces into strongly connected components (`u32` bitmask transitive closure), and enumerates **all** non-empty 0-closed subsets (single-SCC closures first, then multi-SCC unions via fixed-stack DFS, capped only for pathological `>12`-SCC loose states). This finds simultaneous same-direction moves of non-touching pieces (e.g. `burr_L12_1.puz` solving at its true BurrTools Level 10 instead of L11.2/L12), fixes the legacy `collect_move_group` mid-DFS `max_move_len` corruption bug, deduplicates complementary partitions `(S, dir)` vs `(A\S, -dir)` canonically (flipping to the smaller half `move_count <= pieces_remaining / 2` for animation and splits), and prefers smaller-`move_count` exits (e.g. 1-piece exits over multi-piece splits) at the same BFS depth.
   - Uses `ray_masks` for fast directional shift-distance checks (`update_distance_array`, with the legacy Delphi X/Y axis bug and sub-assembly anchor/collision bugs fixed). Inactive pieces (`out_of_puzzle[i] || sub_move_level[i] != 0`) are excluded from relative keys, distance checks, and move groups so detached sub-assemblies cannot inchworm past a frozen anchor or collide with already-separated halves (and removes the legacy `pos.abs() >= 100` collision cutoff).
   - Uses `HashSet` with `FxBuildHasher` for visited BFS states (`make_key` over relative offsets of active pieces).
   - **Immovable Cage support:** When `analysis.cage_ro` is `Some`, the cage acts as the permanent fixed anchor at `(0, 0, 0)` for every wave where `cage_active = cage_present && cage_sub_level == 0`. Directional distances to the cage (`cage_dist_pos`, `cage_dist_neg`) are computed with the same `u64` ray-mask `compute_pair_distances` routine; single remaining pieces still run BFS to navigate out of the cage; subsets are never flipped against the cage (allowing all active pieces to slide inside or exit the cage together); multi-piece sub-assemblies escaping the cage detach with `cage_sub_level += 1` so the cage stays paired with the deferred pieces remaining inside it; and `SolutionCollector` restricts symmetry deduplication to cage-preserving octahedral symmetries.

## Symmetry-Breaking & Pruning Rules
- **Rule 1–3:** Deduplicate identical rotations per piece; group identical pieces into ordered canonical chains (prevents permuting identical pieces).
- **Rule 4:** Restrict the first piece's rotations using `result_symmetry` — **only** for rotations where `placements_invariant_under_rot` holds when `placement_volumes` are active (preserves soundness for chiral placement frames such as `dnorty.puz`'s 6 rods).
- **Exact-cover / empty-room pruning:** Prunes branches when remaining pieces cannot fill required `edge_offsets` or exceed `empty_room`.
- **Duplicate-group fast-path:** Tested by `regression_dd_31_duplicate_groups_and_progress` (fixes slowness/hang on `dd 31.puz`).
- **48-symmetry dedup:** `SolutionCollector` checks all proper rotations + mirrors and piece relabelings when `allow_doubles` is false.

## Key Optimizations & Threading
- `FxBuildHasher`: non-cryptographic FxHash for short integer BFS keys and canonical solution keys.
- `defer_disassembly(true)`: decouples fast bitboard assembly search from expensive BFS disassembly so the native thread pool saturates CPU cores without stalling assembly.
- `SolutionLimits` (default `50` easiest + `50` hardest, configurable in Preferences): bounds memory on combinatorial puzzles like `dd 31.puz` while retaining both the fewest-move and most-move solutions (`top_n_solution_cap_keeps_fewest_moves`, `solution_limits_keeps_easiest_and_hardest`).
- Reusable `DisassemblyWorker` buffers avoid per-candidate BFS allocations.

## Invariants (Do Not Break)
- `offset(x, y, z) = max.x * (max.y * z + y) + x` across `types.rs`, `analysis.rs`, and `solver.rs`.
- `do_rot(rot, p, max)` expects **`max`** (not `max - 1`).
- Required `edge_offsets` (`Must contain`) must be checked on leaf placement (`p_left == 0`) as well as internal nodes.
- Rule 4 symmetry pruning must verify `placements_invariant_under_rot` when placements are defined.
- `SolverRunner` must stay non-blocking on both native and `wasm32` (`step_budget` yields regularly).
- `generate_placements_from_pieces` runs unrestricted analysis, groups placements by bounding box, and OR's occupied voxels together (does not OR literal pieces).

## Known Limitations & Planned Improvements
- Assembly bitboard loop is currently single-threaded scalar `u64` words (SIMD/AVX2 acceleration not yet implemented).
- `ray_masks` use `u32`, capping directional ray-mask acceleration at `dim <= 32` (safe for `MAX_DIM = 24`).
- `Disassembler` is greedy after the first split; it does not exhaustively search all disassembly trees to guarantee global minimum total moves across multi-split puzzles.
