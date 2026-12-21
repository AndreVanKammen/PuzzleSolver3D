use std::cmp::Ordering;
use std::fmt;

use crate::types::{offset_for_max, Int3D, PiecePlacement, Puzzle, VoxelGrid, MAX_PLACEMENTS};

#[derive(Debug, Clone)]
pub enum AnalysisError {
    NoPieces,
    EmptyPiece(usize),
    EmptyResult,
    PieceDoesNotFit(usize),
    TooManyPlacements(usize),
    MoreBlocksThanResult { piece_blocks: usize, result_blocks: usize },
    NoValidConfiguration,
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
        let rot_grid = if rot == 0 {
            obj.clone()
        } else {
            obj.rotated(rot)
        };
        let max = rot_grid.max;
        let mut offsets = Vec::new();
        let mut mask_x = vec![0u32; (max.y * max.z) as usize];
        let mut mask_y = vec![0u32; (max.x * max.z) as usize];
        let mut mask_z = vec![0u32; (max.x * max.y) as usize];
        for z in 0..rot_grid.max.z {
            for y in 0..rot_grid.max.y {
                for x in 0..rot_grid.max.x {
                    let p = Int3D::new(x, y, z);
                    if rot_grid.data[offset_for_max(rot_grid.max, p)] != scan_value {
                        if x < dest_max.x && y < dest_max.y && z < dest_max.z {
                            offsets.push(offset_for_max(dest_max, p) as u16);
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
        offsets.sort_unstable();
        Self {
            max,
            offsets,
            rot_grid,
            ray_masks: [mask_x, mask_y, mask_z],
        }
    }

    pub fn check_equal(&self, other: &RotationOffsets) -> bool {
        self.offsets == other.offsets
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
    if puzzle.pieces.is_empty() {
        return Err(AnalysisError::NoPieces);
    }
    if puzzle.result.count_nonzero() == 0 {
        return Err(AnalysisError::EmptyResult);
    }

    let edge_grid = if puzzle.edge_edited {
        puzzle.edge.clone()
    } else {
        puzzle.result.default_edge_grid(false)
    };

    let result_max = puzzle.result.max;
    let result_rot = RotationOffsets::new(&puzzle.result, result_max, 0, 0);
    let result_offsets = result_rot.offsets;
    let edge_rot = RotationOffsets::new(&edge_grid, result_max, 0, 0);
    let edge_offsets = edge_rot.offsets;

    let mut board = VoxelGrid::new(result_max);
    board.data.fill(255);
    for &o in &result_offsets {
        board.data[o as usize] = 0;
    }

    let piece_count = puzzle.pieces.len();
    let mut analyzed: Vec<AnalyzedPiece> = Vec::with_capacity(piece_count);
    let mut total_blocks = 0usize;

    for cur in 0..piece_count {
        let piece_grid = &puzzle.pieces[cur];
        if piece_grid.count_nonzero() == 0 {
            return Err(AnalysisError::EmptyPiece(cur + 1));
        }

        let mut canonical_index = cur + 1;
        let mut rotations: [Option<RotationOffsets>; 24] = std::array::from_fn(|_| None);
        let mut block_count = 0usize;
        let mut placements: Vec<PiecePlacement> = Vec::new();
        let mut group_count = 0usize;

        for rot in 0..24u8 {
            let ro = RotationOffsets::new(piece_grid, result_max, 0, rot);
            if rot == 0 {
                // Rule 1: Identical-piece grouping against earlier canonical pieces.
                for prev in 0..cur {
                    let prev_piece = &analyzed[prev];
                    if prev_piece.canonical_index != prev + 1 {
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
        for pl in candidates {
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
                puzzle.options.outer_limits,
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
    let result_symmetry = compute_result_symmetry(&board);

    let mut sorted_indices: Vec<usize> = (0..piece_count).collect();
    sort_piece_indices(&analyzed, &mut sorted_indices);

    // Strip symmetric rotations from the last sorted unique piece (group_count == 1).
    for &idx in sorted_indices.iter().rev() {
        if analyzed[idx].group_count == 1 {
            analyzed[idx]
                .placements
                .retain(|pl| !result_symmetry[pl.rotation as usize]);
            break;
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
    outer_limits: bool,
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

    if ok && outer_limits {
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
