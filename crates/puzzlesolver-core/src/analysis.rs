use std::cmp::Ordering;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

use crate::types::{
    offset_for_max, xyz_from_offset, Int3D, PiecePlacement, Puzzle, VoxelGrid, MAX_PIECES,
    MAX_PLACEMENTS,
};

#[derive(Debug, Clone)]
pub enum AnalysisError {
    NoPieces,
    EmptyPiece(usize),
    EmptyResult,
    PieceDoesNotFit(usize),
    TooManyPlacements(usize),
    MoreBlocksThanResult { piece_blocks: usize, result_blocks: usize },
    NoValidConfiguration,
    Cancelled,
}

impl fmt::Display for AnalysisError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AnalysisError::NoPieces => write!(f, "puzzle has fewer than 1 piece"),
            AnalysisError::EmptyPiece(p) => write!(f, "piece {p} is empty"),
            AnalysisError::EmptyResult => write!(f, "result volume is empty"),
            AnalysisError::PieceDoesNotFit(p) => write!(f, "piece {p} does not fit in result"),
            AnalysisError::TooManyPlacements(p) => {
                write!(f, "piece {p} exceeded maximum placements ({MAX_PLACEMENTS})")
            }
            AnalysisError::MoreBlocksThanResult {
                piece_blocks,
                result_blocks,
            } => write!(
                f,
                "pieces contain more blocks ({piece_blocks}) than result ({result_blocks})"
            ),
            AnalysisError::NoValidConfiguration => {
                write!(f, "pieces cannot fit together or fill required edges")
            }
            AnalysisError::Cancelled => write!(f, "analysis cancelled"),
        }
    }
}

impl std::error::Error for AnalysisError {}

/// Rotated piece voxels stored as sorted linear offsets in the destination (`ResultObj`) stride,
/// plus precomputed `u32` ray bitmasks along X, Y, and Z for fast directional distance checks.
#[derive(Debug, Clone)]
pub struct RotationOffsets {
    pub max: Int3D,
    pub offsets: Vec<u16>,
    /// Optional per-voxel 1-based constraint colors aligned with `offsets` (empty if uncolored).
    pub voxel_colors: Vec<u8>,
    pub rot_grid: VoxelGrid,
    /// `ray_masks[0]`: X-axis lines indexed by `z * max.y + y` (bit `x`).
    /// `ray_masks[1]`: Y-axis lines indexed by `z * max.x + x` (bit `y`).
    /// `ray_masks[2]`: Z-axis lines indexed by `y * max.x + x` (bit `z`).
    pub ray_masks: [Vec<u32>; 3],
}

impl RotationOffsets {
    /// Creates a `RotationOffsets` for all voxels where `voxel != scan_value`, matching
    /// `TRotationOffsets.Create`.
    pub fn new(obj: &VoxelGrid, dest_max: Int3D, scan_value: u8, rot: u8) -> Self {
        Self::new_with_colors(obj, None, dest_max, scan_value, rot)
    }

    /// Creates a `RotationOffsets` carrying optional per-voxel 1-based constraint colors.
    pub fn new_with_colors(
        obj: &VoxelGrid,
        colors: Option<&VoxelGrid>,
        dest_max: Int3D,
        scan_value: u8,
        rot: u8,
    ) -> Self {
        let rot_grid = if rot == 0 {
            obj.clone()
        } else {
            obj.rotated(rot)
        };
        let rot_colors = colors.map(|cg| if rot == 0 { cg.clone() } else { cg.rotated(rot) });
        let max = rot_grid.max;
        let mut pairs: Vec<(u16, u8)> = Vec::new();
        let mut any_color = false;
        let mut mask_x = vec![0u32; (max.y * max.z) as usize];
        let mut mask_y = vec![0u32; (max.x * max.z) as usize];
        let mut mask_z = vec![0u32; (max.x * max.y) as usize];
        for z in 0..rot_grid.max.z {
            for y in 0..rot_grid.max.y {
                for x in 0..rot_grid.max.x {
                    let p = Int3D::new(x, y, z);
                    if rot_grid.data[offset_for_max(rot_grid.max, p)] != scan_value {
                        if x < dest_max.x && y < dest_max.y && z < dest_max.z {
                            let c = rot_colors
                                .as_ref()
                                .map(|rc| rc.get(x, y, z))
                                .unwrap_or(0);
                            if c != 0 {
                                any_color = true;
                            }
                            pairs.push((offset_for_max(dest_max, p) as u16, c));
                        }
                        if x < 32 {
                            mask_x[(z * max.y + y) as usize] |= 1u32 << x;
                        }
                        if y < 32 {
                            mask_y[(z * max.x + x) as usize] |= 1u32 << y;
                        }
                        if z < 32 {
                            mask_z[(y * max.x + x) as usize] |= 1u32 << z;
                        }
                    }
                }
            }
        }
        pairs.sort_unstable_by_key(|&(off, _)| off);
        let offsets: Vec<u16> = pairs.iter().map(|&(off, _)| off).collect();
        let voxel_colors: Vec<u8> = if any_color {
            pairs.iter().map(|&(_, c)| c).collect()
        } else {
            Vec::new()
        };
        Self {
            max,
            offsets,
            voxel_colors,
            rot_grid,
            ray_masks: [mask_x, mask_y, mask_z],
        }
    }

    pub fn check_equal(&self, other: &RotationOffsets) -> bool {
        self.offsets == other.offsets && self.voxel_colors == other.voxel_colors
    }

    pub fn fits_in(&self, grid: &VoxelGrid, start_offset: usize) -> bool {
        self.offsets
            .iter()
            .all(|&o| matches!(grid.data[start_offset + o as usize], 0 | 123))
    }

    pub fn place_in(&self, grid: &mut VoxelGrid, start_offset: usize, color: u8) {
        for &o in &self.offsets {
            grid.data[start_offset + o as usize] = color;
        }
    }

    pub fn fit_and_place_in(
        &self,
        grid: &mut VoxelGrid,
        start_offset: usize,
        color: u8,
    ) -> bool {
        if !self.fits_in(grid, start_offset) {
            return false;
        }
        self.place_in(grid, start_offset, color);
        true
    }
}

/// Analyzed metadata for a single 1-based piece (`TStukInfo`).
#[derive(Debug, Clone)]
pub struct AnalyzedPiece {
    /// 1-based original piece index (also its voxel color in solutions).
    pub color: u8,
    /// 1-based canonical piece group index (`StukIndex`).
    pub canonical_index: usize,
    /// Multiplicity of this piece group (non-zero only for canonical representative).
    pub group_count: usize,
    /// Disassembly group ID (`0` = independent; pieces sharing a non-zero group stay assembled together).
    pub disasm_group: u16,
    /// Piece weight (`1` = default; heavier subsets stay stationary during disassembly).
    pub weight: u32,
    pub block_count: usize,
    /// Deduplicated rotations (up to 24); identical orientations are `None`.
    pub rotations: [Option<RotationOffsets>; 24],
    /// Valid placements shared across identical pieces in the group.
    pub placements: Vec<PiecePlacement>,
}

/// Result of analyzing a `Puzzle` before assembly/disassembly solving.
#[derive(Debug, Clone)]
pub struct AnalysisResult {
    pub result_max: Int3D,
    pub result_offsets: Vec<u16>,
    pub edge_offsets: Vec<u16>,
    pub empty_room: usize,
    /// Optional immovable cage (`max == result_max`, anchored at `(0, 0, 0)`).
    pub cage_ro: Option<RotationOffsets>,
    /// Optional aligned per-voxel 1-based constraint colors on the result volume (`max == result_max`).
    pub result_colors: Option<VoxelGrid>,
    /// Indexed by 0-based original piece index (`0..piece_count`).
    pub pieces: Vec<AnalyzedPiece>,
    /// Piece indices (0-based into `pieces`) sorted as in `SortPieces` (ascending placement count,
    /// descending block count, descending canonical index, descending group count).
    pub sorted_indices: Vec<usize>,
    /// Result rotational symmetry mask (`RotatieOplossingSym`).
    pub result_symmetry: [bool; 24],
}

impl AnalysisResult {
    pub fn empty_board(&self) -> VoxelGrid {
        let mut g = VoxelGrid::new(self.result_max);
        g.data.fill(255);
        for &o in &self.result_offsets {
            g.data[o as usize] = 0;
        }
        g
    }
}

/// Analyze a puzzle with all symmetry/duplicate pruning rules (Section 4.3, rules 1–4).
pub fn analyze_puzzle(puzzle: &Puzzle) -> Result<AnalysisResult, AnalysisError> {
    analyze_puzzle_inner(puzzle, true, None)
}

/// Analyze a puzzle with cooperative cancellation checked during placement reachability pruning.
pub fn analyze_puzzle_cancellable(
    puzzle: &Puzzle,
    cancel: Option<&AtomicBool>,
) -> Result<AnalysisResult, AnalysisError> {
    analyze_puzzle_inner(puzzle, true, cancel)
}

/// Generate placement volumes by computing all legal piece placements (ignoring existing
/// `placement_volumes` and Rule 4 symmetry stripping), grouping placements by their placed
/// axis-aligned bounding box, and OR'ing together all occupied voxels in each group.
pub fn generate_placements_from_pieces(puzzle: &Puzzle) -> Result<Vec<VoxelGrid>, AnalysisError> {
    let mut unrestricted = puzzle.clone();
    unrestricted.placement_volumes.clear();
    let res = analyze_puzzle_inner(&unrestricted, false, None)?;
    let max = res.result_max;

    let mut groups: Vec<((i16, i16, i16, i16, i16, i16), Vec<usize>)> = Vec::new();
    for piece in &res.pieces {
        // Deduplicate identical groups so duplicate pieces don't do redundant work.
        if piece.group_count == 0 {
            continue;
        }
        for pl in &piece.placements {
            let Some(ref ro) = piece.rotations[pl.rotation as usize] else {
                continue;
            };
            let base = pl.offset as usize;
            let o = xyz_from_offset(max, base);
            let bbox = (
                o.x,
                o.y,
                o.z,
                o.x + ro.max.x - 1,
                o.y + ro.max.y - 1,
                o.z + ro.max.z - 1,
            );
            let entry = if let Some(found) = groups.iter_mut().find(|(k, _)| *k == bbox) {
                &mut found.1
            } else {
                groups.push((bbox, Vec::new()));
                &mut groups.last_mut().unwrap().1
            };
            for &rel in &ro.offsets {
                entry.push(base + rel as usize);
            }
        }
    }

    groups.sort_by_key(|(bbox, _)| *bbox);

    let mut out = Vec::with_capacity(groups.len());
    for (idx, (_, offsets)) in groups.into_iter().enumerate() {
        let mut g = VoxelGrid::new(max);
        let color = (idx + 1).min(MAX_PIECES) as u8;
        for off in offsets {
            if off < g.data.len() {
                g.data[off] = color;
            }
        }
        out.push(g);
    }
    Ok(out)
}

fn analyze_puzzle_inner(
    puzzle: &Puzzle,
    apply_result_symmetry: bool,
    cancel: Option<&AtomicBool>,
) -> Result<AnalysisResult, AnalysisError> {
    if puzzle.pieces.is_empty() {
        return Err(AnalysisError::NoPieces);
    }
    if puzzle.result.count_nonzero() == 0 {
        return Err(AnalysisError::EmptyResult);
    }

    let result_max = puzzle.result.max;
    let aligned_cage = puzzle.aligned_cage(result_max);
    let cage_ro = aligned_cage
        .as_ref()
        .map(|cg| RotationOffsets::new(cg, result_max, 0, 0));

    let effective_result = puzzle.effective_result_without_cage();
    if effective_result.count_nonzero() == 0 {
        return Err(AnalysisError::EmptyResult);
    }

    let mut edge_grid = if puzzle.edge_edited {
        if puzzle.edge.max == result_max {
            puzzle.edge.clone()
        } else {
            puzzle.edge.resized(result_max)
        }
    } else {
        effective_result.default_edge_grid(false)
    };
    if let Some(ref cg) = aligned_cage {
        for (e, &c) in edge_grid.data.iter_mut().zip(cg.data.iter()) {
            if c != 0 {
                *e = 0;
            }
        }
    }

    let result_rot = RotationOffsets::new(&effective_result, result_max, 0, 0);
    let result_offsets = result_rot.offsets;
    let edge_rot = RotationOffsets::new(&edge_grid, result_max, 0, 0);
    let edge_offsets = edge_rot.offsets;

    let mut board = VoxelGrid::new(result_max);
    board.data.fill(255);
    for &o in &result_offsets {
        board.data[o as usize] = 0;
    }

    // Optional placement volume restrictions (empty list = original unrestricted solver path).
    let active_placements: Vec<&VoxelGrid> = puzzle
        .placement_volumes
        .iter()
        .filter(|pv| pv.max == result_max && pv.count_nonzero() > 0)
        .collect();

    // Optional color constraint lookup table (`piece_color * stride + result_color`).
    let aligned_result_colors = puzzle.aligned_result_colors(result_max);
    let color_stride = puzzle.color_palette.len() + 1;
    let color_rule_table: Vec<bool> = if aligned_result_colors.is_some() {
        let mut tbl = vec![false; color_stride * color_stride];
        for &(pc, rc) in &puzzle.color_rules {
            if (pc as usize) < color_stride && (rc as usize) < color_stride {
                tbl[(pc as usize) * color_stride + (rc as usize)] = true;
            }
        }
        tbl
    } else {
        Vec::new()
    };

    let piece_count = puzzle.pieces.len();
    let mut analyzed: Vec<AnalyzedPiece> = Vec::with_capacity(piece_count);
    let mut total_blocks = 0usize;

    for cur in 0..piece_count {
        let piece_grid = &puzzle.pieces[cur];
        if piece_grid.count_nonzero() == 0 {
            return Err(AnalysisError::EmptyPiece(cur + 1));
        }
        let piece_color_grid = if aligned_result_colors.is_some() {
            puzzle.aligned_piece_colors(cur)
        } else {
            None
        };

        let cur_disasm_group = puzzle.piece_group(cur);
        let cur_weight = puzzle.piece_weight(cur);
        let mut canonical_index = cur + 1;
        let mut rotations: [Option<RotationOffsets>; 24] = std::array::from_fn(|_| None);
        let mut block_count = 0usize;
        let mut placements: Vec<PiecePlacement> = Vec::new();
        let mut group_count = 0usize;

        for rot in 0..24u8 {
            let ro = RotationOffsets::new_with_colors(
                piece_grid,
                piece_color_grid.as_ref(),
                result_max,
                0,
                rot,
            );
            if rot == 0 {
                // Rule 1: Identical-piece grouping against earlier canonical pieces.
                for prev in 0..cur {
                    let prev_piece = &analyzed[prev];
                    if prev_piece.canonical_index != prev + 1
                        || prev_piece.disasm_group != cur_disasm_group
                        || prev_piece.weight != cur_weight
                    {
                        continue;
                    }
                    let matched = prev_piece
                        .rotations
                        .iter()
                        .flatten()
                        .any(|prev_ro| ro.check_equal(prev_ro));
                    if matched {
                        canonical_index = prev + 1;
                        analyzed[prev].group_count += 1;
                        block_count = analyzed[prev].block_count;
                        rotations = analyzed[prev].rotations.clone();
                        placements = analyzed[prev].placements.clone();
                        break;
                    }
                }
                if canonical_index != cur + 1 {
                    break;
                }
                rotations[0] = Some(ro);
            } else {
                // Rule 2: Self-symmetry rotation deduplication.
                let dup = rotations[..rot as usize]
                    .iter()
                    .flatten()
                    .any(|prev_ro| ro.check_equal(prev_ro));
                if !dup {
                    rotations[rot as usize] = Some(ro);
                }
            }
        }

        if canonical_index == cur + 1 {
            group_count = 1;
            // Enumerate all placements inside result volume.
            for rot in 0..24u8 {
                let Some(ref ro) = rotations[rot as usize] else {
                    continue;
                };
                block_count = block_count.max(ro.offsets.len());
                if ro.max.x > result_max.x || ro.max.y > result_max.y || ro.max.z > result_max.z {
                    continue;
                }
                for z in 0..=(result_max.z - ro.max.z) {
                    for y in 0..=(result_max.y - ro.max.y) {
                        for x in 0..=(result_max.x - ro.max.x) {
                            let off = offset_for_max(result_max, Int3D::new(x, y, z));
                            if ro.fits_in(&board, off) {
                                if !active_placements.is_empty()
                                    && !active_placements.iter().any(|pv| {
                                        ro.offsets
                                            .iter()
                                            .all(|&rel| pv.data[off + rel as usize] != 0)
                                    })
                                {
                                    continue;
                                }
                                if let Some(ref rc_grid) = aligned_result_colors {
                                    if !ro.voxel_colors.is_empty() {
                                        let color_ok = ro
                                            .offsets
                                            .iter()
                                            .zip(ro.voxel_colors.iter())
                                            .all(|(&rel, &pc)| {
                                                if pc == 0 {
                                                    return true;
                                                }
                                                let rc = rc_grid.data[off + rel as usize];
                                                rc == 0
                                                    || color_rule_table
                                                        [(pc as usize) * color_stride + (rc as usize)]
                                            });
                                        if !color_ok {
                                            continue;
                                        }
                                    }
                                }
                                if placements.len() >= MAX_PLACEMENTS {
                                    return Err(AnalysisError::TooManyPlacements(cur + 1));
                                }
                                placements.push(PiecePlacement {
                                    offset: off as u16,
                                    rotation: rot,
                                });
                            }
                        }
                    }
                }
            }
        }

        total_blocks += block_count;
        if placements.is_empty() {
            return Err(AnalysisError::PieceDoesNotFit(cur + 1));
        }

        analyzed.push(AnalyzedPiece {
            color: (cur + 1) as u8,
            canonical_index,
            group_count,
            disasm_group: cur_disasm_group,
            weight: cur_weight,
            block_count,
            rotations,
            placements,
        });
    }

    if total_blocks > result_offsets.len() {
        return Err(AnalysisError::MoreBlocksThanResult {
            piece_blocks: total_blocks,
            result_blocks: result_offsets.len(),
        });
    }
    let empty_room = result_offsets.len() - total_blocks;

    // Rule 3: Placement reachability & edge pruning (`ControleerVulling`).
    for cur in 0..piece_count {
        if analyzed[cur].group_count == 0 {
            continue;
        }
        let mut kept = Vec::with_capacity(analyzed[cur].placements.len());
        let candidates = analyzed[cur].placements.clone();
        for (ci, pl) in candidates.into_iter().enumerate() {
            if (ci & 15) == 0 && cancel.is_some_and(|c| c.load(AtomicOrdering::Relaxed)) {
                return Err(AnalysisError::Cancelled);
            }
            board.data.fill(255);
            for &o in &result_offsets {
                board.data[o as usize] = 0;
            }
            if let Some(ref ro) = analyzed[cur].rotations[pl.rotation as usize] {
                ro.place_in(&mut board, pl.offset as usize, (cur + 1) as u8);
            } else {
                continue;
            }
            if check_fill_reachability(
                &mut board,
                &analyzed,
                cur,
                &result_offsets,
                &edge_offsets,
                empty_room,
            ) {
                kept.push(pl);
            }
        }
        if kept.is_empty() {
            return Err(AnalysisError::NoValidConfiguration);
        }
        analyzed[cur].placements = kept;
    }

    // Sync pruned placements from canonical representatives to duplicates BEFORE sorting so
    // duplicate pieces have identical placement counts and stay contiguous in `sorted_indices`.
    for i in 0..piece_count {
        let canon = analyzed[i].canonical_index - 1;
        if canon != i {
            analyzed[i].placements = analyzed[canon].placements.clone();
        }
    }

    // Rule 4: Target-volume rotational symmetry breaking & sorting (`ScanSymetryAndSortPieces`).
    board.data.fill(255);
    for &o in &result_offsets {
        board.data[o as usize] = 0;
    }
    let mut result_symmetry = compute_result_symmetry(&board);
    if let Some(ref cg) = aligned_cage {
        for rot in 1..24u8 {
            if result_symmetry[rot as usize] && !grid_invariant_under_rot(cg, result_max, rot) {
                result_symmetry[rot as usize] = false;
            }
        }
    }
    if !active_placements.is_empty() {
        for rot in 1..24u8 {
            if result_symmetry[rot as usize]
                && !placements_invariant_under_rot(&active_placements, result_max, rot)
            {
                result_symmetry[rot as usize] = false;
            }
        }
    }
    if let Some(ref rc_grid) = aligned_result_colors {
        for rot in 1..24u8 {
            if result_symmetry[rot as usize]
                && !grid_values_invariant_under_rot(rc_grid, result_max, rot)
            {
                result_symmetry[rot as usize] = false;
            }
        }
    }

    let mut sorted_indices: Vec<usize> = (0..piece_count).collect();
    sort_piece_indices(&analyzed, &mut sorted_indices);

    // Strip symmetric rotations from the last sorted unique piece (group_count == 1).
    if apply_result_symmetry {
        for &idx in sorted_indices.iter().rev() {
            if analyzed[idx].group_count == 1 {
                analyzed[idx]
                    .placements
                    .retain(|pl| !result_symmetry[pl.rotation as usize]);
                break;
            }
        }
    }

    // Ensure duplicate pieces remain contiguous with canonical representative first even if
    // Rule 4 changed placement counts (only `group_count == 1` pieces are modified above).
    sort_piece_indices(&analyzed, &mut sorted_indices);

    // Sync placements from canonical representatives to duplicates for convenience.
    for i in 0..piece_count {
        let canon = analyzed[i].canonical_index - 1;
        if canon != i {
            analyzed[i].placements = analyzed[canon].placements.clone();
        }
    }

    Ok(AnalysisResult {
        result_max,
        result_offsets,
        edge_offsets,
        empty_room,
        cage_ro,
        result_colors: aligned_result_colors,
        pieces: analyzed,
        sorted_indices,
        result_symmetry,
    })
}

fn check_fill_reachability(
    board: &mut VoxelGrid,
    analyzed: &[AnalyzedPiece],
    fixed_piece: usize,
    result_offsets: &[u16],
    edge_offsets: &[u16],
    empty_room: usize,
) -> bool {
    let mut ok = true;
    for (st, piece) in analyzed.iter().enumerate() {
        if st == fixed_piece {
            continue;
        }
        let mut fits_any = false;
        for pl in &piece.placements {
            if pl.rotation == 255 {
                continue;
            }
            if let Some(ref ro) = piece.rotations[pl.rotation as usize] {
                if ro.fit_and_place_in(board, pl.offset as usize, 123) {
                    fits_any = true;
                }
            }
        }
        if !fits_any {
            ok = false;
            break;
        }
    }

    if ok {
        for &o in edge_offsets {
            if board.data[o as usize] == 0 {
                ok = false;
                break;
            }
        }
    }

    let mut empty_count = 0usize;
    for &o in result_offsets {
        let v = board.data[o as usize];
        if v == 0 {
            empty_count += 1;
        } else if v == 123 {
            board.data[o as usize] = 0;
        }
    }

    ok && empty_count <= empty_room
}

fn compute_result_symmetry(sym_grid: &VoxelGrid) -> [bool; 24] {
    let mut sym = [true; 24];
    sym[0] = false;
    let mut rots: Vec<RotationOffsets> = Vec::with_capacity(24);
    for rot in 0..24u8 {
        let ro = RotationOffsets::new(sym_grid, sym_grid.max, 255, rot);
        if rot > 0 {
            sym[rot as usize] = rots[..rot as usize].iter().any(|prev| ro.check_equal(prev));
        }
        rots.push(ro);
    }
    sym
}

/// Returns `true` when `grid` (of dimensions `result_max`) has identical voxel values under
/// proper octahedral rotation `rot`.
pub fn grid_values_invariant_under_rot(grid: &VoxelGrid, result_max: Int3D, rot: u8) -> bool {
    let (_, rot_max) = crate::types::do_rot(rot, Int3D::ZERO, result_max);
    if rot_max != result_max {
        return false;
    }
    for z in 0..result_max.z {
        for y in 0..result_max.y {
            for x in 0..result_max.x {
                let a = grid.get(x, y, z);
                let (np, _) = crate::types::do_rot(rot, Int3D::new(x, y, z), result_max);
                let b = grid.get(np.x, np.y, np.z);
                if a != b {
                    return false;
                }
            }
        }
    }
    true
}

/// Returns `true` when `grid` (of dimensions `result_max`) maps identically onto itself under
/// proper octahedral rotation `rot`.
pub fn grid_invariant_under_rot(grid: &VoxelGrid, result_max: Int3D, rot: u8) -> bool {
    let (_, rot_max) = crate::types::do_rot(rot, Int3D::ZERO, result_max);
    if rot_max != result_max {
        return false;
    }
    for z in 0..result_max.z {
        for y in 0..result_max.y {
            for x in 0..result_max.x {
                let a = grid.get(x, y, z) != 0;
                let (np, _) = crate::types::do_rot(rot, Int3D::new(x, y, z), result_max);
                let b = grid.get(np.x, np.y, np.z) != 0;
                if a != b {
                    return false;
                }
            }
        }
    }
    true
}

/// Returns `true` when the set of placement volumes is invariant under rotation `rot`
/// within the bounding box `result_max`.
fn placements_invariant_under_rot(
    placements: &[&VoxelGrid],
    result_max: Int3D,
    rot: u8,
) -> bool {
    let mut base_sets: Vec<Vec<usize>> = Vec::with_capacity(placements.len());
    for pv in placements {
        let mut s = Vec::new();
        for (i, &v) in pv.data.iter().enumerate() {
            if v != 0 {
                s.push(i);
            }
        }
        base_sets.push(s);
    }
    let rot_max_arg = Int3D::new(result_max.x - 1, result_max.y - 1, result_max.z - 1);
    let mut rot_set = Vec::new();
    for pv in placements {
        rot_set.clear();
        for z in 0..result_max.z {
            for y in 0..result_max.y {
                for x in 0..result_max.x {
                    if pv.get(x, y, z) != 0 {
                        let (np, _) = crate::types::do_rot(rot, Int3D::new(x, y, z), rot_max_arg);
                        if np.x < 0
                            || np.x >= result_max.x
                            || np.y < 0
                            || np.y >= result_max.y
                            || np.z < 0
                            || np.z >= result_max.z
                        {
                            return false;
                        }
                        rot_set.push(offset_for_max(result_max, np));
                    }
                }
            }
        }
        rot_set.sort_unstable();
        if !base_sets.iter().any(|b| b == &rot_set) {
            return false;
        }
    }
    true
}

/// Exact comparator matching Delphi's `SortSortPos`:
/// 1. Ascending `placements.len()`
/// 2. Descending `block_count`
/// 3. Descending `canonical_index`
/// 4. Descending `group_count`
fn sort_piece_indices(analyzed: &[AnalyzedPiece], indices: &mut [usize]) {
    indices.sort_by(|&ia, &ib| {
        let a = &analyzed[ia];
        let b = &analyzed[ib];
        match a.placements.len().cmp(&b.placements.len()) {
            Ordering::Equal => match b.block_count.cmp(&a.block_count) {
                Ordering::Equal => match b.canonical_index.cmp(&a.canonical_index) {
                    Ordering::Equal => b.group_count.cmp(&a.group_count),
                    other => other,
                },
                other => other,
            },
            other => other,
        }
    });
}
