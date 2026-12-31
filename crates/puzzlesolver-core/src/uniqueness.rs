use std::cmp::Reverse;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::analysis::{AnalysisResult, AnalyzedPiece, RotationOffsets};
use crate::generator::{extract_pieces_from_solution, first_piece_shift_level};
use crate::solver::{Disassembler, IncrementalSolver, SolutionLimits, StepStatus};
use crate::types::{
    offset_for_max, xyz_from_offset, Int3D, PiecePlacement, Puzzle, PuzzleSolution, PuzzleStats,
    ShiftEntry, SolveOptions, UniquenessReport, VoxelGrid, MAX_PIECES, OUT_OF_PUZ_POS,
};

/// Default solver step budget for a single uniqueness verification call.
pub const DEFAULT_UNIQUENESS_MAX_STEPS: usize = 300_000;

/// Result of critical-path analysis on a high-level assembled puzzle.
#[derive(Debug, Clone)]
pub struct CriticalPathAnalysis {
    /// Per-voxel flag (`grid.data` index): `true` if removing this voxel from its owning piece
    /// either breaks connectivity or lowers the disassembly level below `target_level`.
    pub critical_voxels: Vec<bool>,
    /// Count of editable occupied voxels that are critical to keeping the high-level path intact.
    pub critical_count: usize,
    /// Count of occupied voxels in editable slots that are NOT critical.
    pub non_critical_count: usize,
    /// `(voxel_offset, piece_idx)` pairs where adding `voxel_offset` to `piece_idx` never collides
    /// with any other piece along the entire high-level disassembly trajectory.
    pub safe_additions: Vec<(usize, usize)>,
}

/// Configuration for critical-path-guided small-change refinement (`refine_to_unique`).
#[derive(Debug, Clone)]
pub struct RefineOptions {
    pub require_connected: bool,
    pub notchable_only: bool,
    pub no_overhang_only: bool,
    pub balanced_pieces: bool,
    pub max_piece_diff: usize,
    pub piece_fills_dimension: bool,
    pub equal_per_dimension: bool,
    pub allow_empty: bool,
    pub min_empty_voxels: usize,
    pub max_empty_voxels: usize,
    /// Maximum number of 1-voxel edits chained via beam search (`1..=3`, default `2`).
    pub max_edits: usize,
    /// If `true`, require strictly 1 unique disassemblable assembly; if `false`, stop as soon as
    /// there are zero easier assemblies (`min_level >= target_level`).
    pub require_strictly_unique: bool,
    /// Per-candidate unrestricted solver step cap.
    pub max_solver_steps: usize,
    /// Maximum number of candidate edits verified per beam depth.
    pub max_candidates_per_depth: usize,
}

impl Default for RefineOptions {
    fn default() -> Self {
        Self {
            require_connected: true,
            notchable_only: false,
            no_overhang_only: false,
            balanced_pieces: false,
            max_piece_diff: 1,
            piece_fills_dimension: false,
            equal_per_dimension: false,
            allow_empty: true,
            min_empty_voxels: 0,
            max_empty_voxels: 32,
            max_edits: 2,
            require_strictly_unique: true,
            max_solver_steps: DEFAULT_UNIQUENESS_MAX_STEPS,
            max_candidates_per_depth: 96,
        }
    }
}

/// Incremental progress snapshot emitted while `refine_to_unique` is running.
#[derive(Debug, Clone)]
pub struct RefineProgress {
    pub depth: usize,
    pub max_depth: usize,
    pub candidates_tested: usize,
    pub best_easier_count: usize,
    pub best_disassemblable_count: usize,
    pub best_min_level: Option<usize>,
    pub message: String,
}

/// Final result returned by `refine_to_unique`.
#[derive(Debug, Clone)]
pub struct RefineResult {
    pub original_report: UniquenessReport,
    pub final_report: UniquenessReport,
    pub critical_path: CriticalPathAnalysis,
    pub refined_solution: Option<PuzzleSolution>,
    pub edits_applied: usize,
    pub candidates_tested: usize,
    pub improved: bool,
    pub cancelled: bool,
    pub summary: String,
}

/// Build the target `Result` shape to use when checking unrestricted assemblies of a generated
/// solution: prefers `puzzle.result` when it covers `solution.grid`, otherwise falls back to the
/// union of `puzzle.placement_volumes` or the solid footprint of `solution.grid`.
pub fn effective_result_grid(puzzle: &Puzzle, solution: &PuzzleSolution) -> VoxelGrid {
    let max = solution.grid.max;
    let cage = puzzle.aligned_cage(max);
    let strip_cage = |mut g: VoxelGrid| {
        if let Some(ref cg) = cage {
            for (dst, &c) in g.data.iter_mut().zip(cg.data.iter()) {
                if c != 0 {
                    *dst = 0;
                }
            }
        }
        g
    };
    if puzzle.result.max == max && puzzle.result.count_nonzero() > 0 {
        let covers = solution
            .grid
            .data
            .iter()
            .zip(puzzle.result.data.iter())
            .all(|(&s, &r)| s == 0 || r != 0);
        if covers {
            return strip_cage(puzzle.result.clone());
        }
    }

    let mut union = VoxelGrid::new(max);
    let mut any_pv = false;
    for pv in &puzzle.placement_volumes {
        if pv.max == max {
            for (dst, &src) in union.data.iter_mut().zip(pv.data.iter()) {
                if src != 0 {
                    *dst = 1;
                    any_pv = true;
                }
            }
        }
    }
    if any_pv {
        for (dst, &src) in union.data.iter_mut().zip(solution.grid.data.iter()) {
            if src != 0 {
                *dst = 1;
            }
        }
        return strip_cage(union);
    }

    for (dst, &src) in union.data.iter_mut().zip(solution.grid.data.iter()) {
        if src != 0 {
            *dst = 1;
        }
    }
    strip_cage(union)
}

/// Build the `Must contain` (`edge`) grid matching `result_shape`.
pub fn effective_edge_grid(puzzle: &Puzzle, result_shape: &VoxelGrid) -> VoxelGrid {
    let mut edge = if puzzle.edge_edited {
        if puzzle.edge.max == result_shape.max {
            puzzle.edge.clone()
        } else {
            puzzle.edge.resized(result_shape.max)
        }
    } else {
        result_shape.default_edge_grid(false)
    };
    if let Some(cg) = puzzle.aligned_cage(result_shape.max) {
        for (dst, &c) in edge.data.iter_mut().zip(cg.data.iter()) {
            if c != 0 {
                *dst = 0;
            }
        }
    }
    edge
}

/// Run the unrestricted `IncrementalSolver` on the pieces extracted from `solution` to check
/// whether `solution` is the unique disassemblable assembly or whether easier assemblies exist.
///
/// When `stop_after_easier` is `true`, the solver exits immediately upon finding any disassemblable
/// assembly whose level is strictly below `solution`'s level (fast path for generator filtering).
pub fn verify_solution_uniqueness(
    solution: &PuzzleSolution,
    result_shape: &VoxelGrid,
    edge_shape: Option<&VoxelGrid>,
    cage_shape: Option<&VoxelGrid>,
    stop_after_easier: bool,
    max_solver_steps: usize,
) -> UniquenessReport {
    verify_solution_uniqueness_cancellable(
        solution,
        result_shape,
        edge_shape,
        cage_shape,
        stop_after_easier,
        max_solver_steps,
        None,
    )
}

/// Cancellable variant of `verify_solution_uniqueness` that checks `cancel` during analysis,
/// assembly steps, and BFS disassembly so Stop responds immediately even on large caged puzzles.
#[allow(clippy::too_many_arguments)]
pub fn verify_solution_uniqueness_cancellable(
    solution: &PuzzleSolution,
    result_shape: &VoxelGrid,
    edge_shape: Option<&VoxelGrid>,
    cage_shape: Option<&VoxelGrid>,
    stop_after_easier: bool,
    max_solver_steps: usize,
    cancel: Option<&AtomicBool>,
) -> UniquenessReport {
    let target_level = first_piece_shift_level(solution);
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        return UniquenessReport {
            target_level,
            disassemblable_count: 0,
            easier_count: 0,
            min_level: None,
            exhaustive: false,
            is_unique_assembly: false,
            has_no_easier_solution: false,
        };
    }
    let pieces = extract_pieces_from_solution(solution);
    if pieces.is_empty() {
        return UniquenessReport {
            target_level,
            disassemblable_count: 0,
            easier_count: 0,
            min_level: None,
            exhaustive: true,
            is_unique_assembly: false,
            has_no_easier_solution: false,
        };
    }

    let mut tmp = Puzzle::new();
    tmp.pieces = pieces;
    tmp.result = result_shape.clone();
    if let Some(edge) = edge_shape {
        tmp.edge = edge.clone();
        tmp.edge_edited = true;
    } else {
        tmp.edge = result_shape.default_edge_grid(false);
        tmp.edge_edited = false;
    }
    if let Some(cage) = cage_shape {
        tmp.cage = cage.clone();
    }
    tmp.options = SolveOptions {
        save_solutions: true,
        disassemble: true,
        allow_doubles: false,
        scan_for_placement: false,
    };

    let Ok(mut solver) = IncrementalSolver::new_with_cancel(&tmp, cancel)
        .map(|s| s.with_solution_limits(Some(SolutionLimits::new(64, 0))))
    else {
        let was_cancelled = cancel.is_some_and(|c| c.load(Ordering::Relaxed));
        return UniquenessReport {
            target_level,
            disassemblable_count: 0,
            easier_count: 0,
            min_level: None,
            exhaustive: !was_cancelled,
            is_unique_assembly: false,
            has_no_easier_solution: false,
        };
    };

    let budget = max_solver_steps.max(256);
    let mut done_steps = 0usize;
    let mut exhaustive = false;
    while done_steps < budget {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            break;
        }
        let chunk = (budget - done_steps).min(256);
        let status = solver.step_budget_cancellable(chunk, cancel);
        done_steps += chunk;

        if stop_after_easier
            && solver
                .solutions
                .iter()
                .any(|s| first_piece_shift_level(s) < target_level)
        {
            break;
        }
        if status == StepStatus::Finished {
            exhaustive = true;
            break;
        }
    }

    let disassemblable_count = solver.stats.solutions_disassembled as usize;
    let min_level = solver.solutions.iter().map(first_piece_shift_level).min();
    let easier_count = solver
        .solutions
        .iter()
        .filter(|s| first_piece_shift_level(s) < target_level)
        .count();

    let is_unique_assembly =
        exhaustive && disassemblable_count == 1 && min_level.is_some_and(|m| m >= target_level);
    let has_no_easier_solution = exhaustive && easier_count == 0 && disassemblable_count >= 1;

    UniquenessReport {
        target_level,
        disassemblable_count,
        easier_count,
        min_level,
        exhaustive,
        is_unique_assembly,
        has_no_easier_solution,
    }
}

/// Disassemble an assembled grid directly using `Disassembler::disassemble` (zero piece-analysis
/// overhead, matching `IncrementalGenerator`).
fn disassemble_assembled_grid(
    disasm: &mut Disassembler,
    grid: &VoxelGrid,
    piece_count: usize,
    cage_ro: Option<&RotationOffsets>,
    cancel: Option<&AtomicBool>,
) -> Option<Vec<ShiftEntry>> {
    let max = grid.max;
    let mut pieces_grids: Vec<VoxelGrid> = (0..piece_count).map(|_| VoxelGrid::new(max)).collect();
    for (idx, &v) in grid.data.iter().enumerate() {
        if v >= 1 && (v as usize) <= piece_count {
            pieces_grids[(v - 1) as usize].data[idx] = 1;
        }
    }
    let mut analyzed = Vec::with_capacity(piece_count);
    let mut placements = Vec::with_capacity(piece_count);
    for (pi, pg) in pieces_grids.iter().enumerate() {
        let ro = RotationOffsets::new(pg, max, 0, 0);
        let bc = ro.offsets.len();
        if bc == 0 {
            return None;
        }
        let mut rotations: [Option<RotationOffsets>; 24] = std::array::from_fn(|_| None);
        rotations[0] = Some(ro);
        analyzed.push(AnalyzedPiece {
            rotations,
            placements: Vec::new(),
            block_count: bc,
            color: (pi + 1) as u8,
            canonical_index: pi,
            group_count: 1,
            disasm_group: 0,
            weight: 1,
        });
        placements.push(PiecePlacement {
            offset: 0,
            rotation: 0,
        });
    }
    let analysis = AnalysisResult {
        pieces: analyzed,
        sorted_indices: (0..piece_count).collect(),
        result_offsets: Vec::new(),
        edge_offsets: Vec::new(),
        cage_ro: cage_ro.cloned(),
        result_colors: None,
        result_symmetry: [false; 24],
        result_max: max,
        empty_room: 0,
    };
    let mut dummy_stats = PuzzleStats::default();
    disasm.disassemble_cancellable(&analysis, &placements, piece_count, &mut dummy_stats, cancel)
}

/// Count 6-connected components for voxels with color `piece_val` inside `grid`.
fn piece_is_connected_and_nonempty(grid: &VoxelGrid, piece_val: u8) -> bool {
    let mut first = None;
    let mut total = 0usize;
    for (idx, &v) in grid.data.iter().enumerate() {
        if v == piece_val {
            total += 1;
            if first.is_none() {
                first = Some(idx);
            }
        }
    }
    let Some(start) = first else {
        return false;
    };
    if total == 1 {
        return true;
    }

    let max = grid.max;
    let mut visited = vec![false; grid.data.len()];
    let mut stack = Vec::with_capacity(total);
    visited[start] = true;
    stack.push(start);
    let mut seen = 0usize;
    while let Some(cur) = stack.pop() {
        seen += 1;
        let p = xyz_from_offset(max, cur);
        const DIRS: [(i16, i16, i16); 6] = [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (0, 0, 1),
            (0, 0, -1),
        ];
        for (dx, dy, dz) in DIRS {
            let (nx, ny, nz) = (p.x + dx, p.y + dy, p.z + dz);
            if grid.in_bounds(nx, ny, nz) {
                let nidx = grid.offset(nx, ny, nz);
                if !visited[nidx] && grid.data[nidx] == piece_val {
                    visited[nidx] = true;
                    stack.push(nidx);
                }
            }
        }
    }
    seen == total
}

/// Check whether piece `piece_val` inside its allowed slot/bounding box is saw-cuttable
/// (notchable): along its longest axis, no empty voxel inside a cross-section slice is enclosed on
/// both sides of BOTH transverse axes (no blind internal pockets).
pub fn piece_is_notchable(
    grid: &VoxelGrid,
    piece_val: u8,
    slot_volume: Option<&VoxelGrid>,
) -> bool {
    let max = grid.max;
    let (mut min_p, mut max_p) = (
        Int3D::new(i16::MAX, i16::MAX, i16::MAX),
        Int3D::new(i16::MIN, i16::MIN, i16::MIN),
    );
    let mut any = false;
    for z in 0..max.z {
        for y in 0..max.y {
            for x in 0..max.x {
                let idx = grid.offset(x, y, z);
                let in_box = match slot_volume {
                    Some(sv) if sv.max == max => sv.data[idx] != 0,
                    _ => grid.data[idx] == piece_val,
                };
                if in_box {
                    any = true;
                    min_p.x = min_p.x.min(x);
                    min_p.y = min_p.y.min(y);
                    min_p.z = min_p.z.min(z);
                    max_p.x = max_p.x.max(x);
                    max_p.y = max_p.y.max(y);
                    max_p.z = max_p.z.max(z);
                }
            }
        }
    }
    if !any {
        return false;
    }

    let dx = max_p.x - min_p.x + 1;
    let dy = max_p.y - min_p.y + 1;
    let dz = max_p.z - min_p.z + 1;
    // Longest axis is the rod axis; transverse cuts happen in the other two axes.
    let long_axis = if dx >= dy && dx >= dz {
        0
    } else if dy >= dx && dy >= dz {
        1
    } else {
        2
    };

    let has = |x: i16, y: i16, z: i16| -> bool {
        grid.in_bounds(x, y, z) && grid.data[grid.offset(x, y, z)] == piece_val
    };

    for z in min_p.z..=max_p.z {
        for y in min_p.y..=max_p.y {
            for x in min_p.x..=max_p.x {
                if has(x, y, z) {
                    continue;
                }
                if let Some(sv) = slot_volume {
                    if sv.max == max && sv.data[grid.offset(x, y, z)] == 0 {
                        continue;
                    }
                }
                // Check clear saw entry along the two transverse axes (u, v) in this slice.
                let (u_neg, u_pos, v_neg, v_pos) = match long_axis {
                    0 => {
                        let yn = (min_p.y..y).all(|yy| !has(x, yy, z));
                        let yp = ((y + 1)..=max_p.y).all(|yy| !has(x, yy, z));
                        let zn = (min_p.z..z).all(|zz| !has(x, y, zz));
                        let zp = ((z + 1)..=max_p.z).all(|zz| !has(x, y, zz));
                        (yn, yp, zn, zp)
                    }
                    1 => {
                        let xn = (min_p.x..x).all(|xx| !has(xx, y, z));
                        let xp = ((x + 1)..=max_p.x).all(|xx| !has(xx, y, z));
                        let zn = (min_p.z..z).all(|zz| !has(x, y, zz));
                        let zp = ((z + 1)..=max_p.z).all(|zz| !has(x, y, zz));
                        (xn, xp, zn, zp)
                    }
                    _ => {
                        let xn = (min_p.x..x).all(|xx| !has(xx, y, z));
                        let xp = ((x + 1)..=max_p.x).all(|xx| !has(xx, y, z));
                        let yn = (min_p.y..y).all(|yy| !has(x, yy, z));
                        let yp = ((y + 1)..=max_p.y).all(|yy| !has(x, yy, z));
                        (xn, xp, yn, yp)
                    }
                };
                // A straight transverse saw cut must reach the exterior from at least one side.
                if !(u_neg || u_pos || v_neg || v_pos) {
                    return false;
                }
            }
        }
    }
    true
}

/// Check whether an individual piece `VoxelGrid` is saw-cuttable (notchable),
/// treating any non-zero voxel as part of the piece. Returns `false` for empty grids.
pub fn grid_is_notchable(grid: &VoxelGrid) -> bool {
    let mut norm = VoxelGrid::new(grid.max);
    let mut any = false;
    for (dst, &src) in norm.data.iter_mut().zip(grid.data.iter()) {
        if src != 0 {
            *dst = 1;
            any = true;
        }
    }
    if !any {
        return false;
    }
    piece_is_notchable(&norm, 1, None)
}

/// Check whether piece `piece_val` in `grid` can be 3D printed flat on a build plate without
/// overhangs or supports: there exists at least one of the 6 axis-aligned orientations
/// (`-X`, `+X`, `-Y`, `+Y`, `-Z`, `+Z` facing the build plate) where every voxel either touches
/// the piece's build-plate plane (`min`/`max` along that axis) or has an occupied voxel of the
/// same piece directly underneath it. Returns `false` if the piece has no voxels.
pub fn piece_has_no_overhang(grid: &VoxelGrid, piece_val: u8) -> bool {
    let max = grid.max;
    let mx = max.x as usize;
    let my = max.y as usize;
    let stride_y = mx;
    let stride_z = mx * my;

    let (mut min_x, mut min_y, mut min_z) = (i16::MAX, i16::MAX, i16::MAX);
    let (mut max_x, mut max_y, mut max_z) = (i16::MIN, i16::MIN, i16::MIN);
    let mut count = 0usize;

    for z in 0..max.z {
        for y in 0..max.y {
            let row = (z as usize) * stride_z + (y as usize) * stride_y;
            for x in 0..max.x {
                if grid.data[row + x as usize] == piece_val {
                    count += 1;
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                    min_z = min_z.min(z);
                    max_z = max_z.max(z);
                }
            }
        }
    }
    if count == 0 {
        return false;
    }
    if count == 1 {
        return true;
    }

    // Bitmask of valid build-plate "down" directions:
    // bit 0: -X, bit 1: +X, bit 2: -Y, bit 3: +Y, bit 4: -Z, bit 5: +Z.
    let mut ok_mask: u8 = 0b11_1111;
    for z in min_z..=max_z {
        for y in min_y..=max_y {
            let row = (z as usize) * stride_z + (y as usize) * stride_y;
            for x in min_x..=max_x {
                let off = row + x as usize;
                if grid.data[off] != piece_val {
                    continue;
                }
                if (ok_mask & 1) != 0 && x > min_x && grid.data[off - 1] != piece_val {
                    ok_mask &= !1;
                }
                if (ok_mask & 2) != 0 && x < max_x && grid.data[off + 1] != piece_val {
                    ok_mask &= !2;
                }
                if (ok_mask & 4) != 0 && y > min_y && grid.data[off - stride_y] != piece_val {
                    ok_mask &= !4;
                }
                if (ok_mask & 8) != 0 && y < max_y && grid.data[off + stride_y] != piece_val {
                    ok_mask &= !8;
                }
                if (ok_mask & 16) != 0 && z > min_z && grid.data[off - stride_z] != piece_val {
                    ok_mask &= !16;
                }
                if (ok_mask & 32) != 0 && z < max_z && grid.data[off + stride_z] != piece_val {
                    ok_mask &= !32;
                }
                if ok_mask == 0 {
                    return false;
                }
            }
        }
    }
    ok_mask != 0
}

/// Check whether an individual piece `VoxelGrid` can be 3D printed without overhangs,
/// treating any non-zero voxel as part of the piece. Returns `false` for empty grids.
pub fn grid_has_no_overhang(grid: &VoxelGrid) -> bool {
    let mut norm = VoxelGrid::new(grid.max);
    let mut any = false;
    for (dst, &src) in norm.data.iter_mut().zip(grid.data.iter()) {
        if src != 0 {
            *dst = 1;
            any = true;
        }
    }
    if !any {
        return false;
    }
    piece_has_no_overhang(&norm, 1)
}

/// Analyze which voxels in `solution` are critical to maintaining its high-level disassembly path
/// and which `(voxel_offset, piece_idx)` additions stay collision-free along the swept trajectory.
pub fn analyze_critical_path(
    solution: &PuzzleSolution,
    result_shape: &VoxelGrid,
    placement_volumes: &[VoxelGrid],
    cage_shape: Option<&VoxelGrid>,
    require_connected: bool,
) -> CriticalPathAnalysis {
    analyze_critical_path_cancellable(
        solution,
        result_shape,
        placement_volumes,
        cage_shape,
        require_connected,
        None,
    )
}

/// Cancellable variant of `analyze_critical_path`.
pub fn analyze_critical_path_cancellable(
    solution: &PuzzleSolution,
    result_shape: &VoxelGrid,
    placement_volumes: &[VoxelGrid],
    cage_shape: Option<&VoxelGrid>,
    require_connected: bool,
    cancel: Option<&AtomicBool>,
) -> CriticalPathAnalysis {
    let max = solution.grid.max;
    let total_voxels = solution.grid.data.len();
    let piece_count = solution
        .grid
        .data
        .iter()
        .copied()
        .max()
        .unwrap_or(0) as usize;
    let target_level = first_piece_shift_level(solution);

    let active_cage = cage_shape.filter(|cg| cg.max == max && cg.count_nonzero() > 0);
    let cage_ro = active_cage.map(|cg| RotationOffsets::new(cg, max, 0, 0));
    let mut cage_coords: Vec<Int3D> = Vec::new();
    if let Some(cg) = active_cage {
        for (idx, &v) in cg.data.iter().enumerate() {
            if v != 0 {
                cage_coords.push(xyz_from_offset(max, idx));
            }
        }
    }

    let has_valid_placements = placement_volumes.len() == piece_count
        && placement_volumes.iter().all(|pv| pv.max == max);

    // Allowed voxels per piece (its placement volume if defined, else `result_shape`), minus cage.
    let mut allowed: Vec<Vec<bool>> = vec![vec![false; total_voxels]; piece_count];
    for p in 0..piece_count {
        let src = if has_valid_placements {
            &placement_volumes[p]
        } else {
            result_shape
        };
        if src.max == max {
            for i in 0..total_voxels {
                let blocked_by_cage = active_cage.is_some_and(|cg| cg.data[i] != 0);
                allowed[p][i] = src.data[i] != 0 && !blocked_by_cage;
            }
        }
    }

    // Collect occupied voxel coordinates per piece in the assembled state.
    let mut piece_coords: Vec<Vec<Int3D>> = vec![Vec::new(); piece_count];
    for (idx, &v) in solution.grid.data.iter().enumerate() {
        if v >= 1 && (v as usize) <= piece_count {
            piece_coords[(v - 1) as usize].push(xyz_from_offset(max, idx));
        }
    }

    // Step 1: Swept-volume collision check along the entire disassembly trajectory.
    // `safe_add[p][v]` starts true for every allowed voxel not already owned by piece `p`.
    let mut safe_add: Vec<Vec<bool>> = vec![vec![false; total_voxels]; piece_count];
    for p in 0..piece_count {
        let pval = (p + 1) as u8;
        for i in 0..total_voxels {
            if allowed[p][i] && solution.grid.data[i] != pval {
                safe_add[p][i] = true;
            }
        }
    }

    let max_dim = max.x.max(max.y).max(max.z).max(1);
    let mut cur_pos = [Int3D::ZERO; MAX_PIECES];
    let mut exited = [false; MAX_PIECES];
    for sh in solution.shifts.iter().skip(1) {
        let mut moving = [false; MAX_PIECES];
        for &pnr in &sh.pieces {
            if pnr >= 1 && (pnr as usize) <= piece_count {
                moving[(pnr - 1) as usize] = true;
            }
        }
        let d = sh.delta;
        let mag = d.x.abs().max(d.y.abs()).max(d.z.abs());
        if mag == 0 {
            continue;
        }
        let unit = Int3D::new(d.x.signum(), d.y.signum(), d.z.signum());
        let is_single_exit = sh.pieces.len() == 1 && mag >= OUT_OF_PUZ_POS - 1;
        let sim_steps = if is_single_exit {
            (max_dim + 2).min(mag)
        } else {
            mag.min(max_dim * 2 + 2)
        };

        for step in 1..=sim_steps {
            let mut step_pos = cur_pos;
            for p in 0..piece_count {
                if moving[p] {
                    step_pos[p] = Int3D::new(
                        cur_pos[p].x + unit.x * step,
                        cur_pos[p].y + unit.y * step,
                        cur_pos[p].z + unit.z * step,
                    );
                }
            }
            for p in 0..piece_count {
                if exited[p] {
                    continue;
                }
                if moving[p] && !cage_coords.is_empty() {
                    // Candidate voxel `v` on piece `p` collides with stationary cage voxel `u` iff:
                    //   v + step_pos[p] == u  =>  v == u - step_pos[p]
                    let sp = step_pos[p];
                    for &u in &cage_coords {
                        let vx = u.x - sp.x;
                        let vy = u.y - sp.y;
                        let vz = u.z - sp.z;
                        if vx >= 0 && vy >= 0 && vz >= 0 && vx < max.x && vy < max.y && vz < max.z {
                            let vidx = offset_for_max(max, Int3D::new(vx, vy, vz));
                            safe_add[p][vidx] = false;
                        }
                    }
                }
                for q in 0..piece_count {
                    if q == p || exited[q] || (!moving[p] && !moving[q]) {
                        continue;
                    }
                    // Candidate voxel `v` on piece `p` collides with `u` on piece `q` iff:
                    //   v + step_pos[p] == u + step_pos[q]  =>  v == u + (step_pos[q] - step_pos[p])
                    let rel = step_pos[q].sub(step_pos[p]);
                    for &u in &piece_coords[q] {
                        let vx = u.x + rel.x;
                        let vy = u.y + rel.y;
                        let vz = u.z + rel.z;
                        if vx >= 0 && vy >= 0 && vz >= 0 && vx < max.x && vy < max.y && vz < max.z {
                            let vidx = offset_for_max(max, Int3D::new(vx, vy, vz));
                            safe_add[p][vidx] = false;
                        }
                    }
                }
            }
        }

        for p in 0..piece_count {
            if moving[p] {
                cur_pos[p] = cur_pos[p].add(d);
                if is_single_exit {
                    exited[p] = true;
                }
            }
        }
    }

    let mut safe_additions = Vec::new();
    for p in 0..piece_count {
        for (i, &ok) in safe_add[p].iter().enumerate() {
            if ok {
                safe_additions.push((i, p));
            }
        }
    }

    // Step 2: Per-voxel criticality test (which voxels are needed to maintain `target_level`).
    let mut critical_voxels = vec![false; total_voxels];
    let mut critical_count = 0usize;
    let mut non_critical_count = 0usize;
    let mut test_grid = solution.grid.clone();
    let mut disasm = Disassembler::new();

    for idx in 0..total_voxels {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            break;
        }
        let owner = solution.grid.data[idx];
        if owner == 0 || (owner as usize) > piece_count {
            continue;
        }
        // Only classify voxels that lie in multi-piece overlap (or any voxel if no placements).
        if has_valid_placements {
            let owners_possible = (0..piece_count).filter(|&p| allowed[p][idx]).count();
            if owners_possible <= 1 {
                critical_voxels[idx] = true;
                continue;
            }
        }

        test_grid.data[idx] = 0;
        let is_critical = if require_connected && !piece_is_connected_and_nonempty(&test_grid, owner)
        {
            true
        } else {
            match disassemble_assembled_grid(
                &mut disasm,
                &test_grid,
                piece_count,
                cage_ro.as_ref(),
                cancel,
            ) {
                Some(sh) => {
                    let tmp_sol = PuzzleSolution::new(test_grid.clone(), Vec::new(), sh);
                    first_piece_shift_level(&tmp_sol) < target_level
                }
                None => true,
            }
        };
        test_grid.data[idx] = owner;

        if is_critical {
            critical_voxels[idx] = true;
            critical_count += 1;
        } else {
            non_critical_count += 1;
        }
    }

    CriticalPathAnalysis {
        critical_voxels,
        critical_count,
        non_critical_count,
        safe_additions,
    }
}

/// Score tuple for ranking refinement candidates (smaller is better).
#[inline]
fn report_rank_key(r: &UniquenessReport) -> (usize, usize, Reverse<usize>, Reverse<usize>) {
    (
        r.easier_count,
        r.disassemblable_count,
        Reverse(r.min_level.unwrap_or(0)),
        Reverse(r.target_level),
    )
}

#[inline]
fn satisfies_goal(r: &UniquenessReport, require_strictly_unique: bool) -> bool {
    if require_strictly_unique {
        r.is_unique_assembly
    } else {
        r.has_no_easier_solution
    }
}

/// Use critical-path analysis + beam search over small 1-voxel edits (fills, transfers, and
/// optional carves) to eliminate easier alternative assemblies while keeping the high-level
/// disassembly path intact.
#[allow(clippy::too_many_arguments)]
pub fn refine_to_unique(
    solution: &PuzzleSolution,
    result_shape: &VoxelGrid,
    edge_shape: Option<&VoxelGrid>,
    cage_shape: Option<&VoxelGrid>,
    placement_volumes: &[VoxelGrid],
    options: &RefineOptions,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(RefineProgress),
) -> RefineResult {
    let target_level = first_piece_shift_level(solution);
    let max = solution.grid.max;
    let piece_count = solution
        .grid
        .data
        .iter()
        .copied()
        .max()
        .unwrap_or(0) as usize;
    let active_cage = cage_shape.filter(|cg| cg.max == max && cg.count_nonzero() > 0);
    let cage_ro = active_cage.map(|cg| RotationOffsets::new(cg, max, 0, 0));
    let has_valid_placements = placement_volumes.len() == piece_count
        && placement_volumes.iter().all(|pv| pv.max == max);

    on_progress(RefineProgress {
        depth: 0,
        max_depth: options.max_edits.clamp(1, 3),
        candidates_tested: 0,
        best_easier_count: 0,
        best_disassemblable_count: 0,
        best_min_level: None,
        message: "Running full solver & critical-path analysis…".to_string(),
    });

    let original_report = verify_solution_uniqueness_cancellable(
        solution,
        result_shape,
        edge_shape,
        active_cage,
        false,
        options.max_solver_steps,
        Some(cancel),
    );
    let initial_cp = analyze_critical_path_cancellable(
        solution,
        result_shape,
        placement_volumes,
        active_cage,
        options.require_connected,
        Some(cancel),
    );
    if cancel.load(Ordering::Relaxed) {
        return RefineResult {
            original_report,
            final_report: original_report,
            critical_path: initial_cp,
            refined_solution: None,
            edits_applied: 0,
            candidates_tested: 0,
            improved: false,
            cancelled: true,
            summary: "Stopped.".to_string(),
        };
    }

    if satisfies_goal(&original_report, options.require_strictly_unique) {
        let summary = if original_report.is_unique_assembly {
            format!(
                "Already unique! L{} ({} moves, 1 unique assembly; {} critical voxels).",
                original_report.target_level,
                solution.shifts.len().saturating_sub(1),
                initial_cp.critical_count
            )
        } else {
            format!(
                "Already has no easier solutions! L{} ({} assemblies, min L{}; {} critical voxels).",
                original_report.target_level,
                original_report.disassemblable_count,
                original_report.min_level.unwrap_or(0),
                initial_cp.critical_count
            )
        };
        return RefineResult {
            original_report,
            final_report: original_report,
            critical_path: initial_cp,
            refined_solution: None,
            edits_applied: 0,
            candidates_tested: 0,
            improved: false,
            cancelled: false,
            summary,
        };
    }

    let edge_grid = edge_shape
        .cloned()
        .unwrap_or_else(|| result_shape.default_edge_grid(false));
    let puzzle_bounds = if options.piece_fills_dimension || options.equal_per_dimension {
        let mut owner_mask = vec![0u8; result_shape.data.len()];
        let mut any = false;
        if !placement_volumes.is_empty()
            && placement_volumes
                .iter()
                .all(|pv| pv.max == solution.grid.max)
        {
            for pv in placement_volumes {
                for (off, &v) in pv.data.iter().enumerate() {
                    if v != 0 && active_cage.is_none_or(|cg| cg.data[off] == 0) {
                        owner_mask[off] = 1;
                        any = true;
                    }
                }
            }
        }
        if !any {
            for (off, &v) in result_shape.data.iter().enumerate() {
                if v != 0 && active_cage.is_none_or(|cg| cg.data[off] == 0) {
                    owner_mask[off] = 1;
                }
            }
        }
        Some(crate::generator::PuzzleBounds::from_owner_counts(
            solution.grid.max,
            &owner_mask,
        ))
    } else {
        None
    };
    let max_depth = options.max_edits.clamp(1, 3);
    let max_cands = options.max_candidates_per_depth.max(16);
    let beam_width = 5usize;

    let mut seen_grids: HashSet<Vec<u8>> = HashSet::new();
    seen_grids.insert(solution.grid.data.clone());

    #[derive(Clone)]
    struct BeamNode {
        sol: PuzzleSolution,
        report: UniquenessReport,
        cp: CriticalPathAnalysis,
        edits: usize,
    }

    let mut beam = vec![BeamNode {
        sol: solution.clone(),
        report: original_report,
        cp: initial_cp.clone(),
        edits: 0,
    }];

    let mut best_node = beam[0].clone();
    let mut candidates_tested = 0usize;
    let mut disasm = Disassembler::new();

    for depth in 1..=max_depth {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let mut next_beam_pool: Vec<BeamNode> = Vec::new();
        let mut depth_tested = 0usize;

        for parent in &beam {
            if cancel.load(Ordering::Relaxed) || depth_tested >= max_cands {
                break;
            }
            let cur_empty = result_shape
                .data
                .iter()
                .zip(parent.sol.grid.data.iter())
                .filter(|&(&r, &g)| r != 0 && g == 0)
                .count();

            // Enumerate prioritized 1-voxel edits on `parent`:
            // Priority 0: Fill (0 -> p) along safe_additions (tightens puzzle, breaks easier fits)
            // Priority 1: Transfer (owner -> p) along safe_additions for non-critical voxels
            // Priority 2: Carve (owner -> 0) for non-critical non-edge voxels (when allow_empty)
            let mut edits: Vec<(u8, usize, u8)> = Vec::new();
            for &(vidx, p) in &parent.cp.safe_additions {
                let cur_owner = parent.sol.grid.data[vidx];
                let new_val = (p + 1) as u8;
                if cur_owner == new_val {
                    continue;
                }
                if cur_owner == 0 {
                    edits.push((0, vidx, new_val));
                } else if !parent.cp.critical_voxels[vidx] {
                    edits.push((1, vidx, new_val));
                }
            }
            if options.allow_empty && cur_empty < options.max_empty_voxels {
                for (vidx, &cur_owner) in parent.sol.grid.data.iter().enumerate() {
                    if cur_owner == 0 || (cur_owner as usize) > piece_count {
                        continue;
                    }
                    if parent.cp.critical_voxels[vidx] {
                        continue;
                    }
                    if edge_grid.data[vidx] != 0 {
                        continue;
                    }
                    edits.push((2, vidx, 0));
                }
            }
            edits.sort_by_key(|&(prio, vidx, new_val)| (prio, vidx, new_val));

            for (_prio, vidx, new_val) in edits {
                if cancel.load(Ordering::Relaxed) || depth_tested >= max_cands {
                    break;
                }
                let old_val = parent.sol.grid.data[vidx];
                if old_val == new_val {
                    continue;
                }

                let mut cand_grid = parent.sol.grid.clone();
                cand_grid.data[vidx] = new_val;

                if !seen_grids.insert(cand_grid.data.clone()) {
                    continue;
                }

                // Connectivity check on modified piece(s).
                if options.require_connected {
                    if old_val != 0 && !piece_is_connected_and_nonempty(&cand_grid, old_val) {
                        continue;
                    }
                    if new_val != 0 && !piece_is_connected_and_nonempty(&cand_grid, new_val) {
                        continue;
                    }
                }

                // Notchability check on modified piece(s) when requested.
                if options.notchable_only {
                    if old_val != 0 {
                        let sv = has_valid_placements
                            .then(|| &placement_volumes[(old_val - 1) as usize]);
                        if !piece_is_notchable(&cand_grid, old_val, sv) {
                            continue;
                        }
                    }
                    if new_val != 0 {
                        let sv = has_valid_placements
                            .then(|| &placement_volumes[(new_val - 1) as usize]);
                        if !piece_is_notchable(&cand_grid, new_val, sv) {
                            continue;
                        }
                    }
                }

                // Enforce min_empty_voxels when filling an empty voxel (`old_val == 0 && new_val != 0`).
                if options.allow_empty
                    && old_val == 0
                    && new_val != 0
                    && cur_empty <= options.min_empty_voxels
                {
                    continue;
                }
                // 3D-print no-overhang check on modified piece(s) when requested.
                if options.no_overhang_only {
                    if old_val != 0 && !piece_has_no_overhang(&cand_grid, old_val) {
                        continue;
                    }
                    if new_val != 0 && !piece_has_no_overhang(&cand_grid, new_val) {
                        continue;
                    }
                }

                // Piece-fills-dimension check on modified piece(s) when requested.
                if let Some(bounds) = puzzle_bounds {
                    let check_fills = |pid: u8| -> bool {
                        let voxels: Vec<usize> = cand_grid
                            .data
                            .iter()
                            .enumerate()
                            .filter_map(|(i, &v)| (v == pid).then_some(i))
                            .collect();
                        crate::generator::fills_dimension_offsets(
                            cand_grid.max,
                            bounds,
                            &voxels,
                            &[],
                        )
                    };
                    if old_val != 0 && !check_fills(old_val) {
                        continue;
                    }
                    if new_val != 0 && !check_fills(new_val) {
                        continue;
                    }
                    if options.equal_per_dimension && piece_count > 1 {
                        let dmasks: Vec<u8> = (1..=piece_count as u8)
                            .map(|pid| {
                                let vs: Vec<usize> = cand_grid
                                    .data
                                    .iter()
                                    .enumerate()
                                    .filter_map(|(i, &v)| (v == pid).then_some(i))
                                    .collect();
                                crate::generator::bridged_dims_mask(
                                    cand_grid.max,
                                    bounds,
                                    &vs,
                                    &[],
                                )
                            })
                            .collect();
                        if !crate::generator::dim_masks_can_be_equal(
                            &dmasks,
                            bounds.active_dims_mask(),
                        ) {
                            continue;
                        }
                    }
                }

                // Balanced piece block-count check when requested.
                if options.balanced_pieces && piece_count > 1 {
                    let mut counts = vec![0usize; piece_count];
                    for &v in &cand_grid.data {
                        if v >= 1 && (v as usize) <= piece_count {
                            counts[(v - 1) as usize] += 1;
                        }
                    }
                    if !crate::generator::counts_are_balanced(&counts, options.max_piece_diff) {
                        continue;
                    }
                }

                // Fast disassembly check: must preserve high-level disassembly (>= target_level).
                let Some(cand_shifts) = disassemble_assembled_grid(
                    &mut disasm,
                    &cand_grid,
                    piece_count,
                    cage_ro.as_ref(),
                    Some(cancel),
                ) else {
                    continue;
                };
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let mut cand_sol = PuzzleSolution::new(cand_grid, Vec::new(), cand_shifts);
                let cand_level = first_piece_shift_level(&cand_sol);
                if cand_level < target_level {
                    continue;
                }

                depth_tested += 1;
                candidates_tested += 1;

                let cand_report = verify_solution_uniqueness_cancellable(
                    &cand_sol,
                    result_shape,
                    edge_shape,
                    active_cage,
                    false,
                    options.max_solver_steps,
                    Some(cancel),
                );
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                cand_sol.uniqueness = Some(cand_report);

                if report_rank_key(&cand_report) < report_rank_key(&best_node.report) {
                    let cand_cp = if depth < max_depth {
                        analyze_critical_path_cancellable(
                            &cand_sol,
                            result_shape,
                            placement_volumes,
                            active_cage,
                            options.require_connected,
                            Some(cancel),
                        )
                    } else {
                        parent.cp.clone()
                    };
                    best_node = BeamNode {
                        sol: cand_sol.clone(),
                        report: cand_report,
                        cp: cand_cp,
                        edits: depth,
                    };
                }

                on_progress(RefineProgress {
                    depth,
                    max_depth,
                    candidates_tested,
                    best_easier_count: best_node.report.easier_count,
                    best_disassemblable_count: best_node.report.disassemblable_count,
                    best_min_level: best_node.report.min_level,
                    message: format!(
                        "Edit depth {depth}/{max_depth}: tested {candidates_tested} edits (best: {} easier, min L{})…",
                        best_node.report.easier_count,
                        best_node.report.min_level.unwrap_or(0)
                    ),
                });

                if satisfies_goal(&cand_report, options.require_strictly_unique) {
                    let summary = if cand_report.is_unique_assembly {
                        format!(
                            "Made unique in {depth} voxel edit{}! L{} ({} moves, 1 unique assembly; {} critical voxels protected, {} edits tested).",
                            if depth == 1 { "" } else { "s" },
                            cand_report.target_level,
                            cand_sol.shifts.len().saturating_sub(1),
                            initial_cp.critical_count,
                            candidates_tested,
                        )
                    } else {
                        format!(
                            "Eliminated all easier solutions in {depth} edit{}! L{} ({} assemblies, min L{}; {} edits tested).",
                            if depth == 1 { "" } else { "s" },
                            cand_report.target_level,
                            cand_report.disassemblable_count,
                            cand_report.min_level.unwrap_or(0),
                            candidates_tested,
                        )
                    };
                    return RefineResult {
                        original_report,
                        final_report: cand_report,
                        critical_path: initial_cp,
                        refined_solution: Some(cand_sol),
                        edits_applied: depth,
                        candidates_tested,
                        improved: true,
                        cancelled: false,
                        summary,
                    };
                }

                if depth < max_depth {
                    next_beam_pool.push(BeamNode {
                        sol: cand_sol,
                        report: cand_report,
                        cp: parent.cp.clone(),
                        edits: depth,
                    });
                }
            }
        }

        if depth < max_depth {
            next_beam_pool.sort_by_key(|n| report_rank_key(&n.report));
            next_beam_pool.truncate(beam_width);
            for node in &mut next_beam_pool {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                node.cp = analyze_critical_path_cancellable(
                    &node.sol,
                    result_shape,
                    placement_volumes,
                    active_cage,
                    options.require_connected,
                    Some(cancel),
                );
            }
            beam = next_beam_pool;
            if beam.is_empty() {
                break;
            }
        }
    }

    let was_cancelled = cancel.load(Ordering::Relaxed);
    let improved = best_node.edits > 0
        && report_rank_key(&best_node.report) < report_rank_key(&original_report);
    let summary = if improved {
        format!(
            "Improved in {} edit{} (not fully unique within {} edits): easier {} → {}, min L{} → L{} ({} critical voxels protected, {} edits tested).",
            best_node.edits,
            if best_node.edits == 1 { "" } else { "s" },
            max_depth,
            original_report.easier_count,
            best_node.report.easier_count,
            original_report.min_level.unwrap_or(0),
            best_node.report.min_level.unwrap_or(0),
            initial_cp.critical_count,
            candidates_tested,
        )
    } else if was_cancelled {
        format!(
            "Stopped after testing {candidates_tested} edits ({} critical voxels protected).",
            initial_cp.critical_count
        )
    } else {
        format!(
            "No {}-edit change reduced the {} easier solution(s) while preserving L{} ({} critical voxels protected, {} edits tested).",
            max_depth,
            original_report.easier_count,
            target_level,
            initial_cp.critical_count,
            candidates_tested,
        )
    };

    RefineResult {
        original_report,
        final_report: best_node.report,
        critical_path: initial_cp,
        refined_solution: improved.then_some(best_node.sol),
        edits_applied: if improved { best_node.edits } else { 0 },
        candidates_tested,
        improved,
        cancelled: was_cancelled,
        summary,
    }
}
