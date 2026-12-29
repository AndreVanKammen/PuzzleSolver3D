use crate::types::{Int3D, VoxelGrid};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResultShapeCategory {
    Burr,
    Cube,
    Box,
}

impl ResultShapeCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::Burr => "Burrs",
            Self::Cube => "Cubes",
            Self::Box => "Boxes",
        }
    }
}

/// Built-in standard burr / cube / box Result shape preset.
#[derive(Debug, Clone)]
pub struct ResultShapePreset {
    /// Canonical shape ID (matches Puzzle Will Be Played shape IDs where applicable, e.g. `666-104`, `999-350`, `444`).
    pub id: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub category: ResultShapeCategory,
    pub grid: VoxelGrid,
    pub voxel_count: usize,
}

/// Match result for a preset against a set of puzzle pieces (and optional PWBP shape/goal hints).
#[derive(Debug, Clone, Copy)]
pub struct ResultShapeMatch {
    pub preset_index: usize,
    /// True if every piece's trimmed bounding box fits inside the preset's bounding box
    /// and `preset.voxel_count >= total_piece_voxels`.
    pub fits_pieces: bool,
    /// True if `preset.id` matches the optional PWBP shape hint (e.g. `999-350`).
    pub exact_hint_match: bool,
    /// `preset.voxel_count - total_piece_voxels` when `fits_pieces` is true.
    pub hole_delta: usize,
    /// Higher score = better match.
    pub score: i32,
}

fn fill_box(g: &mut VoxelGrid, x0: i16, x1: i16, y0: i16, y1: i16, z0: i16, z1: i16) {
    for z in z0..z1 {
        for y in y0..y1 {
            for x in x0..x1 {
                if g.in_bounds(x, y, z) {
                    g.set(x, y, z, 1);
                }
            }
        }
    }
}

fn build_solid_box(dx: i16, dy: i16, dz: i16) -> VoxelGrid {
    let mut g = VoxelGrid::new(Int3D::new(dx, dy, dz));
    fill_box(&mut g, 0, dx, 0, dy, 0, dz);
    g
}

/// Build a symmetric 3-axis burr cross where each axis has rods of length `len` and
/// cross-section intervals `ranges` (each `(a0, a1, b0, b1)` on the 2 perpendicular axes).
fn build_cyclic_burr(len: i16, z_rods: &[(i16, i16, i16, i16)]) -> VoxelGrid {
    let mut g = VoxelGrid::new(Int3D::new(len, len, len));
    for &(a0, a1, b0, b1) in z_rods {
        // Z-aligned rod: x in a, y in b, z in 0..len
        fill_box(&mut g, a0, a1, b0, b1, 0, len);
        // X-aligned rod: x in 0..len, y in a, z in b
        fill_box(&mut g, 0, len, a0, a1, b0, b1);
        // Y-aligned rod: x in b, y in 0..len, z in a
        fill_box(&mut g, b0, b1, 0, len, a0, a1);
    }
    g
}

fn make_preset(
    id: &'static str,
    name: &'static str,
    subtitle: &'static str,
    category: ResultShapeCategory,
    grid: VoxelGrid,
) -> ResultShapePreset {
    let voxel_count = grid.count_nonzero();
    ResultShapePreset {
        id,
        name,
        subtitle,
        category,
        grid,
        voxel_count,
    }
}

/// Return the full catalog of built-in standard burr, cube, and box Result shapes.
pub fn standard_result_shapes() -> Vec<ResultShapePreset> {
    vec![
        // --- Burrs ---
        make_preset(
            "666-104",
            "Classic 6-Piece Burr",
            "6×6×6 (2×2×6 sticks)",
            ResultShapeCategory::Burr,
            build_cyclic_burr(6, &[(1, 3, 2, 4), (3, 5, 2, 4)]),
        ),
        make_preset(
            "888-152",
            "Long 6-Piece Burr",
            "8×8×8 (2×2×8 sticks)",
            ResultShapeCategory::Burr,
            build_cyclic_burr(8, &[(2, 4, 3, 5), (4, 6, 3, 5)]),
        ),
        make_preset(
            "777-128",
            "Offset 6-Piece Burr (7)",
            "7×7×7 (2×2×7 offset by 1)",
            ResultShapeCategory::Burr,
            build_cyclic_burr(7, &[(1, 3, 3, 5), (3, 5, 2, 4)]),
        ),
        make_preset(
            "999-350",
            "Offset 6-Piece Burr (9)",
            "9×9×9 (3×3×9 offset by 1, Wallace)",
            ResultShapeCategory::Burr,
            build_cyclic_burr(9, &[(1, 4, 3, 6), (4, 7, 2, 5)]),
        ),
        make_preset(
            "666-160",
            "Wide 6-Piece Burr (6)",
            "6×6×6 (6×4×2 sticks)",
            ResultShapeCategory::Burr,
            build_cyclic_burr(6, &[(1, 3, 1, 5), (3, 5, 1, 5)]),
        ),
        make_preset(
            "888-352",
            "Wide 6-Piece Burr (8)",
            "8×8×8 (8×6×3 / 12-piece burr)",
            ResultShapeCategory::Burr,
            build_cyclic_burr(8, &[(1, 4, 2, 6), (4, 7, 2, 6)]),
        ),
        make_preset(
            "666-56",
            "3-Piece Burr Cross",
            "6×6×6 (3× 2×2×6 sticks)",
            ResultShapeCategory::Burr,
            build_cyclic_burr(6, &[(2, 4, 2, 4)]),
        ),
        make_preset(
            "555-81",
            "5×5×5 Burr Cross",
            "5×5×5 (3× 3×3×5 beams)",
            ResultShapeCategory::Burr,
            build_cyclic_burr(5, &[(1, 4, 1, 4)]),
        ),
        make_preset(
            "888-296",
            "12-Piece Burr (8)",
            "8×8×8 (12× 2×2×8 sticks)",
            ResultShapeCategory::Burr,
            build_cyclic_burr(
                8,
                &[(1, 3, 1, 3), (5, 7, 1, 3), (1, 3, 5, 7), (5, 7, 5, 7)],
            ),
        ),
        make_preset(
            "101010-416",
            "12-Piece Burr (10)",
            "10×10×10 (12× 2×2×10 sticks)",
            ResultShapeCategory::Burr,
            build_cyclic_burr(
                10,
                &[(2, 4, 2, 4), (6, 8, 2, 4), (2, 4, 6, 8), (6, 8, 6, 8)],
            ),
        ),
        make_preset(
            "999-353",
            "18-Piece Burr (9)",
            "9×9×9 (3× 3×3×9 spaced)",
            ResultShapeCategory::Burr,
            build_cyclic_burr(
                9,
                &[(1, 3, 1, 3), (6, 8, 1, 3), (1, 3, 6, 8), (6, 8, 6, 8)],
            ),
        ),
        make_preset(
            "664-88",
            "6-Piece Flat Burr",
            "6×6×4 (4 boards + 2 sticks)",
            ResultShapeCategory::Burr,
            {
                let mut g = VoxelGrid::new(Int3D::new(6, 6, 4));
                fill_box(&mut g, 0, 6, 1, 5, 1, 3);
                fill_box(&mut g, 1, 5, 0, 6, 1, 3);
                fill_box(&mut g, 2, 4, 2, 4, 0, 4);
                g
            },
        ),
        // --- Cubes ---
        make_preset(
            "333",
            "3×3×3 Cube",
            "Solid cube",
            ResultShapeCategory::Cube,
            build_solid_box(3, 3, 3),
        ),
        make_preset(
            "444",
            "4×4×4 Cube",
            "Solid cube",
            ResultShapeCategory::Cube,
            build_solid_box(4, 4, 4),
        ),
        make_preset(
            "555",
            "5×5×5 Cube",
            "Solid cube",
            ResultShapeCategory::Cube,
            build_solid_box(5, 5, 5),
        ),
        make_preset(
            "666",
            "6×6×6 Cube",
            "Solid cube",
            ResultShapeCategory::Cube,
            build_solid_box(6, 6, 6),
        ),
        make_preset(
            "777",
            "7×7×7 Cube",
            "Solid cube",
            ResultShapeCategory::Cube,
            build_solid_box(7, 7, 7),
        ),
        make_preset(
            "888",
            "8×8×8 Cube",
            "Solid cube",
            ResultShapeCategory::Cube,
            build_solid_box(8, 8, 8),
        ),
        // --- Boxes ---
        make_preset(
            "432",
            "4×3×2 Box",
            "Rectangular box",
            ResultShapeCategory::Box,
            build_solid_box(4, 3, 2),
        ),
        make_preset(
            "554",
            "5×5×4 Box",
            "Rectangular box",
            ResultShapeCategory::Box,
            build_solid_box(5, 5, 4),
        ),
        make_preset(
            "644",
            "6×4×4 Box",
            "Rectangular box",
            ResultShapeCategory::Box,
            build_solid_box(6, 4, 4),
        ),
        make_preset(
            "664",
            "6×6×4 Box",
            "Rectangular box",
            ResultShapeCategory::Box,
            build_solid_box(6, 6, 4),
        ),
        make_preset(
            "775",
            "7×7×5 Box",
            "Rectangular box",
            ResultShapeCategory::Box,
            build_solid_box(7, 7, 5),
        ),
        make_preset(
            "886",
            "8×8×6 Box",
            "Rectangular box",
            ResultShapeCategory::Box,
            build_solid_box(8, 8, 6),
        ),
        make_preset(
            "101005",
            "10×10×5 Box",
            "Rectangular box",
            ResultShapeCategory::Box,
            build_solid_box(10, 10, 5),
        ),
    ]
}

fn sorted_dims(m: Int3D) -> [i16; 3] {
    let mut d = [m.x, m.y, m.z];
    d.sort_unstable();
    d
}

/// Evaluate all `presets` against `pieces` (and optional PWBP `shape_hint` / `goal_dims_hint`),
/// returning matches sorted best-first.
pub fn match_result_shapes_for_pieces(
    presets: &[ResultShapePreset],
    pieces: &[VoxelGrid],
    shape_hint: Option<&str>,
    goal_dims_hint: Option<Int3D>,
) -> Vec<ResultShapeMatch> {
    let active_pieces: Vec<VoxelGrid> = pieces
        .iter()
        .filter(|p| p.count_nonzero() > 0)
        .map(|p| {
            let mut g = p.clone();
            g.trim();
            g
        })
        .collect();
    let total_piece_voxels: usize = active_pieces.iter().map(|p| p.count_nonzero()).sum();
    let mut max_piece_sorted = [0i16; 3];
    for p in &active_pieces {
        let sd = sorted_dims(p.max);
        for k in 0..3 {
            max_piece_sorted[k] = max_piece_sorted[k].max(sd[k]);
        }
    }
    let hint_norm = shape_hint.map(|s| s.trim().to_ascii_lowercase());
    let goal_sorted = goal_dims_hint.map(sorted_dims);

    let mut matches: Vec<ResultShapeMatch> = presets
        .iter()
        .enumerate()
        .map(|(idx, preset)| {
            let p_sorted = sorted_dims(preset.grid.max);
            let dims_fit = active_pieces.is_empty()
                || (p_sorted[0] >= max_piece_sorted[0]
                    && p_sorted[1] >= max_piece_sorted[1]
                    && p_sorted[2] >= max_piece_sorted[2]);
            let fits_pieces = dims_fit && preset.voxel_count >= total_piece_voxels;
            let hole_delta = preset.voxel_count.saturating_sub(total_piece_voxels);

            let exact_hint_match = hint_norm.as_deref().is_some_and(|h| {
                h == preset.id.to_ascii_lowercase()
                    || h.strip_suffix("-2") == Some(preset.id)
                    || h.strip_suffix("-3") == Some(preset.id)
            });

            let mut score: i32 = 0;
            if exact_hint_match {
                score += 10_000;
            }
            if goal_sorted.is_some_and(|gs| gs == p_sorted) {
                score += 2_000;
            }
            if fits_pieces {
                score += 1_000;
                // Prefer tight fits (exact or small hole count) and exact longest-axis match.
                if !active_pieces.is_empty() && p_sorted[2] == max_piece_sorted[2] {
                    score += 400;
                }
                score -= (hole_delta.min(500)) as i32;
            } else {
                score -= 5_000;
            }

            ResultShapeMatch {
                preset_index: idx,
                fits_pieces,
                exact_hint_match,
                hole_delta,
                score,
            }
        })
        .collect();

    matches.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.preset_index.cmp(&b.preset_index))
    });
    matches
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_burr_shapes_have_expected_voxel_counts() {
        let presets = standard_result_shapes();
        let by_id = |id: &str| presets.iter().find(|p| p.id == id).expect(id);
        assert_eq!(by_id("666-104").voxel_count, 104);
        assert_eq!(by_id("888-152").voxel_count, 152);
        assert_eq!(by_id("999-350").voxel_count, 350);
        assert_eq!(by_id("888-352").voxel_count, 352);
        assert_eq!(by_id("666-56").voxel_count, 56);
        assert_eq!(by_id("555-81").voxel_count, 81);
        assert_eq!(by_id("444").voxel_count, 64);
    }

    #[test]
    fn match_prefers_wallace_offset_burr_for_9x3x3_pieces() {
        let presets = standard_result_shapes();
        let mut piece = VoxelGrid::new(Int3D::new(9, 3, 3));
        for x in 0..9 {
            for y in 0..3 {
                for z in 0..2 {
                    piece.set(x, y, z, 1);
                }
            }
        }
        let pieces = vec![piece; 6]; // 6 * 54 = 324 voxels
        let matches =
            match_result_shapes_for_pieces(&presets, &pieces, Some("999-350"), Some(Int3D::new(9, 9, 9)));
        assert_eq!(presets[matches[0].preset_index].id, "999-350");
        assert!(matches[0].exact_hint_match);
        assert!(matches[0].fits_pieces);
    }
}
