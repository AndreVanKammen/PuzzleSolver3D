# 3D Burr Puzzle Generator Technical Reference

Location: `crates/puzzlesolver-core/src/generator.rs`, driven asynchronously by `crates/puzzlesolver-ui/src/generator_runner.rs`, UI in `crates/puzzlesolver-ui/src/app.rs` (`show_generate_panel`).

## Architecture & Key Structs
- `GeneratorOptions`: `outer_limits`, `require_connected`, `disassemble_only`, `notchable_only`, `max_notchable_combinations` (default `DEFAULT_MAX_NOTCHABLE_COMBINATIONS = 262_144`), `max_non_notchable_voxels` (default `DEFAULT_MAX_NON_NOTCHABLE_VOXELS = 16`), `allow_empty`, `max_empty_voxels`, `min_piece_voxels`, `min_move_level`, `max_saved`, `max_sample_attempts` (default `DEFAULT_MAX_SAMPLE_ATTEMPTS = 100_000`, UI configurable up to 10 billion as `u64`), `verify_unique`, `verify_unique_min_level` (default `4`), `reject_easier_solutions` (default `true`), `auto_refine_unique` (default `false`), `deduplicate`, `randomized`, `seed`.
- `GeneratorStats`: `checked`, `pruned`, `valid_connected`, `valid_disassemblable`, `unique_disassemblable`, `duplicates_skipped`, `uniqueness_checked`, `uniqueness_rejected`, `unique_verified`, `uniqueness_refined`, `best_level`, `best_moves`, `level_counts: [u64; 16]`, `hole_counts: [u64; 33]`, `progress` (`0..=100_000`), `elapsed_ms`, `is_sampled` (`true` when constructive sampling mode is active; shown as `Exhaustive` vs `Sampled (N max)` in the UI).
- `SlotPattern`: packed `u64` bitmask over overlap voxels (`bits`, `bit0`, `bit_count`) + `ro: Option<RotationOffsets>` (precomputed eagerly when `prod_est <= 4_096` and built lazily on demand with a bounded `MAX_CACHED_PATTERN_ROS = 16_384` cache for very large pattern sets so startup doesn't exhaust RAM; swapped in/out during disassembly for zero allocations once cached).
- `FastRotTable`: exact subgroup of proper rotations (`rot ∈ 0..24`) preserving the placement frame (`rots`, `dir_perm`, `slot_perm`, `bit_perm`, `complete_for_dedup`). Classic 6-piece burr yields **12** tetrahedral rotations ($T \cong A_4$).
- `FirstMoveTask`: independent exact-cover subproblem `(s_slots, ns_slots, s_target, ns_target)` produced by solid first-move closure decomposition.
- `IncrementalGenerator`: step-budgeted generator (`step_budget(max_steps) -> StepStatus`). Dispatches to:
  1. `step_budget_constructive` — low-RAM stochastic constructive search automatically activated when slots exceed exhaustive precomputation thresholds (`rem.len() > 16` non-notchable or `prod_est > 65_536` notchable) while staying within the user's configured limits (enables 12-piece `3×2×7` cages like `dd_generate.puz` without enumerating `2^30` masks or `1.89M` patterns/slot).
  2. `step_budget_first_move` — solid disassemblable fast path (`disassemble_only && !allow_empty && single_word && slot_count ∈ 2..=12`).
  3. `step_budget_u64` — single-word (`ov_count <= 64`) MRV forward-checked exact cover with optional zero-RAM canonical-min tree pruning.
  4. `step_budget_multi` — multi-word fallback (`ov_count > 64`).
- **Sharding API:** `root_pattern_count()`, `with_root_range(start, end)`, `root_child_count(root_idx)`, `restrict_to_root_child(root_idx, child_idx)`, `clone_fresh_worker()`, `depth1_tasks()`, `reset_to_root_range(start, end)`, `reset_to_root_child(r, c)`, `prepare_first_move_slices()`, `reset_to_first_move_slice(ti, s0, s1)`, `with_constructive_budget(seed, max_attempts)`, `take_delta_update()`, `merge_from(other)`.
- **Uniqueness verification & critical-path refinement (`uniqueness.rs`, `RefineRunner`):**
  - `verify_solution_uniqueness`: extracts trimmed pieces from a generated solution and runs the unrestricted `IncrementalSolver` (`allow_doubles: false`, no placement restrictions) against the effective `Result` shape to check whether the assembly is unique (`is_unique_assembly`) or has easier alternative assemblies (`easier_count`, `min_level`). Supports inline filtering in `IncrementalGenerator` for top-N candidates with `level >= verify_unique_min_level`.
  - `analyze_critical_path`: computes exact swept-volume clearance (`safe_additions`) along the high-level disassembly trajectory and classifies every editable occupied voxel as critical or non-critical by testing whether removing it breaks connectivity or drops the disassembly level below `target_level`.
  - `refine_to_unique`: critical-path-guided beam search (1–3 single-voxel fills, transfers, or carves on non-critical / trajectory-safe voxels) to eliminate easier alternative assemblies while preserving the high-level disassembly path; runs both on-demand via `RefineRunner` (`Check unique` / `Make unique` in `show_generate_panel`) and optionally inline during generation when `auto_refine_unique` is enabled (with cooperative cancellation via `with_cancel`).
- **Helpers:** `extract_pieces_from_solution(&PuzzleSolution)` (exports trimmed pieces for `Play`/`Solve`), `first_piece_shift_level(&PuzzleSolution)`.
- **Runner (`generator_runner.rs`):** Multi-threaded work-stealing worker pool on native (respecting the Preferences `max_threads` cap, default `32`, leaving 1 core free for UI responsiveness): uses `Arc`-shared `prepare_first_move_slices()` (~8,192-leaf chunks) for large solid `first_move_tasks` (keeping small exact-dedup solid runs `<= 250_000` leaves single-threaded for exact cross-orbit counts), `depth == 1` sharding (`depth1_tasks`) when `root_count <= 256`, `depth == 0` work-stealing for larger root counts / multi-word searches, and parallel seeded workers splitting `max_sample_attempts` for constructive large-puzzle mode. On `wasm32`, runs single-threaded per-frame `step_budget`. Streams incremental stats and deduplicated top-N solutions via `GeneratorUpdate` with bounded `sync_channel` backpressure and a shared `AtomicU64` global top-N rank cutoff.

## Algorithms & Heuristics
- **Pattern precomputation (`build_slot_patterns`):**
  - Splits each slot into `fixed` (1-owner) and `rem` (≥2-owner overlap) voxels.
  - `notchable_only = true`: enumerates transverse straight saw cuts along the slot's longest axis (`u128` slice masks up to 128 removable voxels/slice; drops empty middle slices between fixed ends when `require_connected` is true; capped by configurable `options.max_notchable_combinations`, default `262_144`). On the classic 6-piece burr this yields **147** oriented connected placements per rod (**59** unique physical notchable pieces, exact Cutler match).
  - `notchable_only = false`: enumerates all `1 << rem.len()` bitmasks when `rem.len() <= 16`; when the user overrides `max_non_notchable_voxels > 16`, slots with `rem.len() > 16` automatically run `step_budget_constructive` (randomized BFS spanning-tree carving + greedy fill).
  - Filters by `min_piece_voxels` and 6-connectedness (`is_connected_offsets` with stamped `occ` array).
  - **Pairwise conflict detection (`find_incompatible_slot_pairs_u64`):** Immediately after building `slot_patterns` (when `ov_count <= 64`), checks every pair of overlapping slots `(i, j)` to verify at least one disjoint pattern pair exists, returning an explicit error naming the conflicting pairs (e.g. two connected pieces forced to cross in a 1-voxel-thick plane as in `dd_generate.puz`) instead of failing silently with `checked == 0`.
- **Solid First-Move Closure Decomposition (`build_first_move_tasks`):**
  - In any solid (`allow_empty = false`) disassemblable puzzle, the first 1-unit shift of a non-empty proper subset `S` along axis `d ∈ {±X, ±Y, ±Z}` satisfies `v ∈ S ∧ v + d ∈ U ⇒ v + d ∈ S`.
  - Collapses `(d, S)` and `(-d, U\S)` orbits under `FastRotTable` (on the 6-piece burr, all `6 × 62` directed subsets reduce to **3 canonical orbits**: `(+X,{2})`, `(+X,{0,2})`, `(+X,{0,1,2})`).
  - Propagates `must_s` / `must_ns` from fixed voxels and ownability, then enumerates closure-consistent splits of `free_bits` (`<= 16`).
  - Each split decomposes into two tiny independent exact-cover subproblems (`enumerate_exact_cover_u64`). Collapses ~110B solid partitions to **189,703** leaves with zero approximations.
- **Zero-RAM Exact Canonical-Min Tree Pruning (`canonical_tree_pruning`):**
  - Active when `first_move_tasks.is_none() && deduplicate && use_fast_dedup` and verified that every `r ∈ G` preserves `required_bit0` and `slot_patterns`.
  - Sets `root_slot = 0` and prunes any subtree where a rotation sending `slot_idx -> 0` maps `pat_bit0` strictly below `chosen[0]`.
  - At leaves, accepts iff `cur` is lexicographically smallest in its `G`-orbit — eliminates `seen_fast` completely (0 bytes HashSet RAM, lock-free exact cross-thread deduplication).
- **Top-N fast reject:** Caches `worst_saved_rank = (level, shifts.len())` once `solutions.len() >= max_saved`, skipping `VoxelGrid` allocation and sorting for worse candidates.
- **Difficulty metric:** Ranked by `(first_piece_shift_level, total_moves)` descending. First-piece level is the count of moves before a single piece exits (`delta >= 20`).

## Verified Bill Cutler 6-Piece Burr Benchmarks (`--release`)
| Benchmark | Cutler Target | Our Result | Checked | Time | Best |
|---|---:|---:|---:|---:|---|
| Notchable solid (`25` pieces) | `314` | **`314`** | 605 | **9–14 ms** | L2 (8m) |
| General solid (`369` pieces) | `119,979` | **`119,979`** | 189,703 | **1.14–1.23 s** (1 thread) | L3 (9m) |
| Holey notchable (`max_empty = 1`) | — | **`3,056`** | 14,482 | **114 ms** (1 thread) | L3 (8m) |
| Holey notchable (`max_empty = 2`) | — | **`17,925`** | 88,562 | **520 ms** (1 thread) | L4 (10m) |
| Holey notchable (`max_empty = 3`) | — | **`76,661`** | 367,556 | **1,902 ms** (1 thread) | L5 (13m) |
| Holey notchable (`max_empty = 4`) | — | **`253,797`** | 1,147,171 | **5,746 ms** (1 thread) | L8 (14m) |
| Holey notchable (`max_empty = 32`) | max L10 (*NOTC*) | **`13,741,334`** | 36,750,869 | **30.3 s** (28 threads) | **L10 (16m)** |

- Full holey notchable level distribution: `L1=3,147,388`, `L2=6,849,267`, `L3=2,372,018`, `L4=1,032,370`, `L5=247,739`, `L6=86,866`, `L7=5,358`, `L8=272`, `L9=52`, **`L10=4`**.
- Peak hole counts: `h9=2,190,638`, `h10=2,183,530`; range `h0=314` to `h20=8`.
- **Important:** `unique_disassemblable` counts unique *assemblies*, not unique *piece sets*. High-level notchable assemblies (like the 4 `L10`s) can have multiple/easier assemblies; Cutler showed unique-solution notchable burrs max out at **L5**.

## Dead Ends & Bugs Avoided (Do Not Repeat)
- **Naive slot-by-slot backtracking for general solid burrs:** `110B` unconstrained partitions (99.6% locked) — timed out with `0.01%` progress in 30 s. Fixed by first-move closure decomposition (`1,000×–50,000×` speedup).
- **Requiring all 24 rotations in `try_build_fast_rot_table`:** The classic 6-piece burr frame is chiral (only **12** proper rotations), so requiring 24 disabled `fast_rot`. Fixed by collecting the exact symmetry subgroup `G`.
- **`do_rot` off-by-one (`max - 1` vs `max`):** Passing `max - 1` shifted flipped axes out of bounds, dropping 9 of 12 rotations and inflating counts by **4×** (`1,238` vs `314`, `479,878` vs `119,979`).
- **Double-offset bug in `direct_analysis`:** `RotationOffsets::new(&g, max, 0, 0)` does not trim `g`; setting `pl.offset = min_p` double-shifted pieces apart and falsely reported `12,597/12,597` `L1`. Must keep `pl.offset = 0`.
- **Root-only (`depth == 0`) sharding for holey parallel runs:** Canonical pruning eliminates ~140 of 147 root patterns immediately, leaving only ~7 heavy hollow roots active on 7 of 28 threads. Sharding at `depth == 1` (`2,151` tasks via `root_child_count`/`restrict_to_root_child`) fixes skew.
- **Unrestricted `seen_fast` on millions of holey assemblies:** Wastes RAM and adds cross-thread merge overhead; `canonical_tree_pruning` replaces it with 0 bytes.
- **`rem.len() <= 14` cap + hidden UI error:** Adding a 2×2×1 bump onto a 6-piece burr rod hits 15–16 removable voxels; previously failed silently because `status_message` wasn't shown in `show_generate_panel`. Fixed by raising cap to `16` and adding red/amber banners (`gen_error`, `gen_finished_empty`).
- **Count semantics (`duplicates_skipped` vs `unique_disassemblable`):** When dedup runs *before* disassembly, `duplicates_skipped` includes locked duplicates — always use `stats.unique_disassemblable`, never `valid_disassemblable - duplicates_skipped`.
- **Parallel OOM + coordinator starvation on high-hit-rate puzzles (`AK_design_test_from_scratch.puz`):** Draining `worker.solutions` via `take_delta_update()` reset `solutions.len()` to `0`, disabling the `solutions.len() >= cap` fast-reject check so 27 workers flooded an unbounded `mpsc::channel` while the coordinator spun forever in `try_recv()` computing 24-rotation `solution_dedup_key`s and growing `seen_keys` to 75+ GiB. Fixed by tracking `min_retain_rank` independently of `solutions.len()`, sharing a global `AtomicU64` rank cutoff across workers, using a bounded `sync_channel` with capped coordinator drain per tick, and rejecting `rank <= min_retain_rank` before allocating `VoxelGrid` or updating bounded fallback `seen_keys`.

## Current Status & Next Steps
- Core generator is fast, exact, and verified against Bill Cutler's `314`, `119,979`, and full `13,741,334` holey notchable (`L10`) benchmarks.
- Prioritized next steps:
  1. **Export / save generated `.puz`:** Let users inspect or export top discoveries (such as unique high-level burrs) directly as `.puz` files.
  2. **Holey first-move pruning:** Extend closure constraints to allow up to `max_empty_voxels` gaps so `max_empty = 1..4` and general holey searches prune even harder.
  3. **Mirror-image option:** Optional improper-rotation (48-symmetry) deduplication toggle when users want chiral pairs collapsed.
