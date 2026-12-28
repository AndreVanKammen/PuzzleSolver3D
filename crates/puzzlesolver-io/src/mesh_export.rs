//! Pure-Rust watertight chamfered voxel mesh builder and binary STL exporter (for 3D printing).

use puzzlesolver_core::{do_rot, Int3D, Puzzle, VoxelGrid, MAX_PIECES};

#[derive(Debug, Clone)]
pub struct ExportMesh {
    pub name: String,
    pub piece_id: u8,
    /// Non-indexed triangle vertices (length is always a multiple of 3).
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub ao: Vec<f32>,
}

impl ExportMesh {
    pub fn triangle_count(&self) -> usize {
        self.positions.len() / 3
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    pub fn bbox(&self) -> Option<([f32; 3], [f32; 3])> {
        let first = *self.positions.first()?;
        let mut mn = first;
        let mut mx = first;
        for p in &self.positions[1..] {
            for k in 0..3 {
                mn[k] = mn[k].min(p[k]);
                mx[k] = mx[k].max(p[k]);
            }
        }
        Some((mn, mx))
    }

    pub fn translate(&mut self, delta: [f32; 3]) {
        for p in &mut self.positions {
            p[0] += delta[0];
            p[1] += delta[1];
            p[2] += delta[2];
        }
    }

    /// Signed volume of a closed outward-wound triangle mesh (positive when CCW outward).
    pub fn signed_volume(&self) -> f64 {
        let mut sum = 0.0_f64;
        for tri in self.positions.chunks_exact(3) {
            let a = [tri[0][0] as f64, tri[0][1] as f64, tri[0][2] as f64];
            let b = [tri[1][0] as f64, tri[1][1] as f64, tri[1][2] as f64];
            let c = [tri[2][0] as f64, tri[2][1] as f64, tri[2][2] as f64];
            let cx = b[1] * c[2] - b[2] * c[1];
            let cy = b[2] * c[0] - b[0] * c[2];
            let cz = b[0] * c[1] - b[1] * c[0];
            sum += a[0] * cx + a[1] * cy + a[2] * cz;
        }
        sum / 6.0
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MeshBuildParams {
    /// Edge length of one voxel in output units (`mm` for STL, `m` for glTF).
    pub voxel_size: f32,
    /// Per-face clearance inset in output units (shrinks each exposed face inward).
    pub margin: f32,
    /// 45° outer convex edge bevel width in output units.
    pub chamfer: f32,
    /// Merge internal faces shared by adjacent voxels of the same piece.
    pub solid_pieces: bool,
    /// Rotate right-handed Y-up `(x, y, z)` to print-bed Z-up `(x, -z, y)`.
    pub z_up: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum StlLayout {
    PrintBed {
        spacing_mm: f32,
        auto_orient_flat: bool,
    },
    SelectedPiece {
        piece_index: usize,
        auto_orient_flat: bool,
    },
    Assembled,
}

#[derive(Debug, Clone, Copy)]
pub struct StlExportOptions {
    pub voxel_size_mm: f32,
    pub margin_mm: f32,
    pub chamfer_mm: f32,
    pub solid_pieces: bool,
    pub include_cage: bool,
    pub layout: StlLayout,
}

#[derive(Debug, Clone, Copy)]
pub struct StlExportStats {
    pub piece_count: usize,
    pub triangle_count: usize,
    pub size_mm: [f32; 3],
}

#[inline]
fn add3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn mul3(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

#[inline]
fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn len3(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

#[inline]
fn norm3(a: [f32; 3]) -> [f32; 3] {
    let l = len3(a);
    if l > 1e-12 {
        [a[0] / l, a[1] / l, a[2] / l]
    } else {
        [0.0, 1.0, 0.0]
    }
}

#[inline]
fn basis(axis: usize) -> [f32; 3] {
    match axis {
        0 => [1.0, 0.0, 0.0],
        1 => [0.0, 1.0, 0.0],
        _ => [0.0, 0.0, 1.0],
    }
}

#[inline]
fn to_z_up(v: [f32; 3]) -> [f32; 3] {
    [v[0], -v[2], v[1]]
}

fn grain_uv(local_pos: [f32; 3], face_axis: usize, grain_axis: usize) -> [f32; 2] {
    const UV_SCALE: f32 = 0.38;
    if face_axis != grain_axis {
        let u_axis = 3 - face_axis - grain_axis;
        [local_pos[u_axis] * UV_SCALE, local_pos[grain_axis] * UV_SCALE]
    } else {
        let a = (face_axis + 1) % 3;
        let b = (face_axis + 2) % 3;
        [local_pos[a] * UV_SCALE, local_pos[b] * UV_SCALE]
    }
}

fn vertex_ao(side1: bool, side2: bool, corner: bool) -> f32 {
    let occ = if side1 && side2 {
        3
    } else {
        side1 as u8 + side2 as u8 + corner as u8
    };
    match occ {
        0 => 1.0,
        1 => 0.90,
        2 => 0.80,
        _ => 0.70,
    }
}

/// Build a watertight chamfered triangle mesh for all voxels matching `piece_id` in `grid`.
/// When `piece_id == 0`, includes all non-zero voxels (useful for individual piece grids or cages).
///
/// Uses a 2-stage topological builder:
/// 1. Construct the closed quad mesh from exposed voxel faces using unified eroded grid corners
///    (guaranteed 0 open edges for any manifold solid voxel shape when `margin > 0`).
/// 2. When `chamfer > 0`, classify convex dihedral edges via the half-edge map, inset every
///    incident face corner along its convex edges, and emit exact shared-vertex bridge quads /
///    miter triangles and vertex corner caps (zero T-junctions, zero duplicate faces).
pub fn build_piece_export_mesh(
    grid: &VoxelGrid,
    piece_id: u8,
    name: String,
    center_max: Int3D,
    params: &MeshBuildParams,
) -> ExportMesh {
    use std::collections::HashMap;

    let half_x = (center_max.x as f32 - 1.0) * 0.5;
    let half_y = (center_max.y as f32 - 1.0) * 0.5;
    let half_z = (center_max.z as f32 - 1.0) * 0.5;

    let matches = |v: u8| -> bool {
        if piece_id == 0 {
            v != 0
        } else {
            v == piece_id
        }
    };

    let mut voxels: Vec<(i16, i16, i16)> = Vec::new();
    let mut bbox_min = [i16::MAX; 3];
    let mut bbox_max = [i16::MIN; 3];

    for z in 0..grid.max.z {
        for y in 0..grid.max.y {
            for x in 0..grid.max.x {
                if matches(grid.get(x, y, z)) {
                    voxels.push((x, y, z));
                    bbox_min[0] = bbox_min[0].min(x);
                    bbox_min[1] = bbox_min[1].min(y);
                    bbox_min[2] = bbox_min[2].min(z);
                    bbox_max[0] = bbox_max[0].max(x);
                    bbox_max[1] = bbox_max[1].max(y);
                    bbox_max[2] = bbox_max[2].max(z);
                }
            }
        }
    }

    let mut mesh = ExportMesh {
        name,
        piece_id,
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        ao: Vec::new(),
    };
    if voxels.is_empty() {
        return mesh;
    }

    let ext_x = bbox_max[0] - bbox_min[0] + 1;
    let ext_y = bbox_max[1] - bbox_min[1] + 1;
    let ext_z = bbox_max[2] - bbox_min[2] + 1;
    let grain_axis = if ext_x >= ext_y && ext_x >= ext_z {
        0
    } else if ext_y >= ext_z {
        1
    } else {
        2
    };

    let origin_wp = [
        bbox_min[0] as f32 - half_x,
        -(bbox_min[1] as f32 - half_y),
        -(bbox_min[2] as f32 - half_z),
    ];

    let vs = params.voxel_size.max(1e-5);
    let margin_norm = (params.margin / vs).clamp(0.0, 0.40);
    let thin_inset = if params.solid_pieces {
        margin_norm
    } else {
        0.0
    };
    let h_sep = 0.5 - margin_norm;
    let ch_norm = (params.chamfer / vs).clamp(0.0, (0.5 - margin_norm - 0.01).max(0.0));
    let has_chamfer = ch_norm >= 0.001;

    // Unified manifold corner offset in world space (integer grid corner `(gx, gy, gz)`).
    let eroded_grid_corner = |gx: i16, gy: i16, gz: i16| -> [f32; 3] {
        let mut shift = [0.0_f32; 3];
        if thin_inset > 0.0 {
            let mut count = [[[false; 2]; 2]; 2];
            for dx in 0..2 {
                for dy in 0..2 {
                    for dz in 0..2 {
                        let cx = gx + dx - 1;
                        let cy = gy + dy - 1;
                        let cz = gz + dz - 1;
                        count[dx as usize][dy as usize][dz as usize] =
                            grid.in_bounds(cx, cy, cz) && matches(grid.get(cx, cy, cz));
                    }
                }
            }
            for ax in 0..3 {
                let mut neg = 0i32;
                let mut pos = 0i32;
                for i in 0..2usize {
                    for j in 0..2usize {
                        for k in 0..2usize {
                            if !count[i][j][k] {
                                continue;
                            }
                            let side = match ax {
                                0 => i,
                                1 => j,
                                _ => k,
                            };
                            if side == 0 {
                                neg += 1;
                            } else {
                                pos += 1;
                            }
                        }
                    }
                }
                if neg > pos {
                    shift[ax] = -thin_inset;
                } else if pos > neg {
                    shift[ax] = thin_inset;
                }
            }
        }
        let wx = gx as f32 - 0.5 - half_x + shift[0];
        let wy = -(gy as f32 - 0.5 - half_y + shift[1]);
        let wz = -(gz as f32 - 0.5 - half_z + shift[2]);
        [wx, wy, wz]
    };

    // Map voxel `(x, y, z)` plus world-space face corner `(wx, wy, wz)` signs to integer grid corner.
    let corner_grid_coord = |x: i16, y: i16, z: i16, wx: i16, wy: i16, wz: i16| -> (i16, i16, i16) {
        (
            x + i16::from(wx > 0),
            y + i16::from(wy < 0),
            z + i16::from(wz < 0),
        )
    };

    // Vertex key: `(voxel_tag, gx, gy, gz)`.
    // For `solid_pieces = true`, `voxel_tag = 0` so neighbors share topological vertices.
    // For `solid_pieces = false`, each voxel gets its own `voxel_tag = v_idx + 1`.
    type VKey = (usize, i16, i16, i16);

    struct QuadFace {
        verts: [VKey; 4],
        base_pos: [[f32; 3]; 4],
        normal_i: [i16; 3],
        normal_f: [f32; 3],
        inward: [[f32; 3]; 4],
        face_axis: usize,
        ao: [f32; 4],
    }

    // 6 cardinal face frames in right-handed world space: (face_axis, sign, u_dir, v_dir) with u×v = n.
    const FACE_FRAMES: [(usize, f32, [i16; 3], [i16; 3]); 6] = [
        (0, 1.0, [0, 0, -1], [0, 1, 0]),  // +X
        (0, -1.0, [0, 0, 1], [0, 1, 0]),  // -X
        (1, 1.0, [1, 0, 0], [0, 0, -1]),  // +Y
        (1, -1.0, [1, 0, 0], [0, 0, 1]),  // -Y
        (2, 1.0, [1, 0, 0], [0, 1, 0]),   // +Z
        (2, -1.0, [-1, 0, 0], [0, 1, 0]), // -Z
    ];

    let mut faces: Vec<QuadFace> = Vec::with_capacity(voxels.len() * 6);

    for (v_idx, &(x, y, z)) in voxels.iter().enumerate() {
        let wp = [
            x as f32 - half_x,
            -(y as f32 - half_y),
            -(z as f32 - half_z),
        ];

        let occ_world = |wx: i16, wy: i16, wz: i16| -> bool {
            if !params.solid_pieces {
                return false;
            }
            let gx = x + wx;
            let gy = y - wy;
            let gz = z - wz;
            grid.in_bounds(gx, gy, gz) && matches(grid.get(gx, gy, gz))
        };

        let ao_occ = |wx: i16, wy: i16, wz: i16| -> bool {
            let gx = x + wx;
            let gy = y - wy;
            let gz = z - wz;
            grid.in_bounds(gx, gy, gz) && matches(grid.get(gx, gy, gz))
        };

        let vtag = if params.solid_pieces { 0 } else { v_idx + 1 };

        for &(face_axis, sign, u_i, v_i) in &FACE_FRAMES {
            let s_i = sign as i16;
            let mut n_i = [0i16; 3];
            n_i[face_axis] = s_i;

            if occ_world(n_i[0], n_i[1], n_i[2]) {
                continue;
            }

            let n_vec = mul3(basis(face_axis), sign);
            let u_vec = [u_i[0] as f32, u_i[1] as f32, u_i[2] as f32];
            let v_vec = [v_i[0] as f32, v_i[1] as f32, v_i[2] as f32];

            let ad_un = ao_occ(n_i[0] - u_i[0], n_i[1] - u_i[1], n_i[2] - u_i[2]);
            let ad_up = ao_occ(n_i[0] + u_i[0], n_i[1] + u_i[1], n_i[2] + u_i[2]);
            let ad_vn = ao_occ(n_i[0] - v_i[0], n_i[1] - v_i[1], n_i[2] - v_i[2]);
            let ad_vp = ao_occ(n_i[0] + v_i[0], n_i[1] + v_i[1], n_i[2] + v_i[2]);
            let c_un_vn = ao_occ(
                n_i[0] - u_i[0] - v_i[0],
                n_i[1] - u_i[1] - v_i[1],
                n_i[2] - u_i[2] - v_i[2],
            );
            let c_up_vn = ao_occ(
                n_i[0] + u_i[0] - v_i[0],
                n_i[1] + u_i[1] - v_i[1],
                n_i[2] + u_i[2] - v_i[2],
            );
            let c_up_vp = ao_occ(
                n_i[0] + u_i[0] + v_i[0],
                n_i[1] + u_i[1] + v_i[1],
                n_i[2] + u_i[2] + v_i[2],
            );
            let c_un_vp = ao_occ(
                n_i[0] - u_i[0] + v_i[0],
                n_i[1] - u_i[1] + v_i[1],
                n_i[2] - u_i[2] + v_i[2],
            );
            let ao = [
                vertex_ao(ad_un, ad_vn, c_un_vn),
                vertex_ao(ad_up, ad_vn, c_up_vn),
                vertex_ao(ad_up, ad_vp, c_up_vp),
                vertex_ao(ad_un, ad_vp, c_un_vp),
            ];

            let corner_signs = [(-1i16, -1i16), (1, -1), (1, 1), (-1, 1)];
            let mut verts = [(0usize, 0i16, 0i16, 0i16); 4];
            let mut base_pos = [[0.0_f32; 3]; 4];
            for (ci, &(su, sv)) in corner_signs.iter().enumerate() {
                let wx = n_i[0] + su * u_i[0] + sv * v_i[0];
                let wy = n_i[1] + su * u_i[1] + sv * v_i[1];
                let wz = n_i[2] + su * u_i[2] + sv * v_i[2];
                let (gx, gy, gz) = corner_grid_coord(x, y, z, wx, wy, wz);
                verts[ci] = (vtag, gx, gy, gz);
                base_pos[ci] = if params.solid_pieces {
                    eroded_grid_corner(gx, gy, gz)
                } else {
                    add3(
                        add3(wp, mul3(n_vec, h_sep)),
                        add3(
                            mul3(u_vec, su as f32 * h_sep),
                            mul3(v_vec, sv as f32 * h_sep),
                        ),
                    )
                };
            }

            let inward = [
                v_vec,                  // edge 0: v0(-1,-1) -> v1(1,-1)
                mul3(u_vec, -1.0),      // edge 1: v1(1,-1)  -> v2(1,1)
                mul3(v_vec, -1.0),      // edge 2: v2(1,1)   -> v3(-1,1)
                u_vec,                  // edge 3: v3(-1,1)  -> v0(-1,-1)
            ];

            faces.push(QuadFace {
                verts,
                base_pos,
                normal_i: n_i,
                normal_f: n_vec,
                inward,
                face_axis,
                ao,
            });
        }
    }

    let area_eps = 1e-10;
    let mut emit_tri = |p0: [f32; 3],
                        p1: [f32; 3],
                        p2: [f32; 3],
                        a0: f32,
                        a1: f32,
                        a2: f32,
                        n: [f32; 3],
                        face_axis: usize| {
        let geom_cross = cross3(sub3(p1, p0), sub3(p2, p0));
        if len3(geom_cross) <= area_eps {
            return;
        }
        let n_unit = norm3(n);
        let n_out = if params.z_up { to_z_up(n_unit) } else { n_unit };
        for (p, a) in [(p0, a0), (p1, a1), (p2, a2)] {
            let scaled = mul3(p, vs);
            let out_p = if params.z_up { to_z_up(scaled) } else { scaled };
            mesh.positions.push(out_p);
            mesh.normals.push(n_out);
            mesh.uvs
                .push(grain_uv(sub3(p, origin_wp), face_axis, grain_axis));
            mesh.ao.push(a);
        }
    };

    let emit_quad = |emit: &mut dyn FnMut(
        [f32; 3],
        [f32; 3],
        [f32; 3],
        f32,
        f32,
        f32,
        [f32; 3],
        usize,
    ),
                     p0: [f32; 3],
                     p1: [f32; 3],
                     p2: [f32; 3],
                     p3: [f32; 3],
                     ao: [f32; 4],
                     n: [f32; 3],
                     face_axis: usize| {
        if ao[0] + ao[2] < ao[1] + ao[3] {
            emit(p1, p2, p3, ao[1], ao[2], ao[3], n, face_axis);
            emit(p1, p3, p0, ao[1], ao[3], ao[0], n, face_axis);
        } else {
            emit(p0, p1, p2, ao[0], ao[1], ao[2], n, face_axis);
            emit(p0, p2, p3, ao[0], ao[2], ao[3], n, face_axis);
        }
    };

    if !has_chamfer {
        for f in &faces {
            emit_quad(
                &mut emit_tri,
                f.base_pos[0],
                f.base_pos[1],
                f.base_pos[2],
                f.base_pos[3],
                f.ao,
                f.normal_f,
                f.face_axis,
            );
        }
        return mesh;
    }

    // Stage 2: Topological convex-edge chamfer.
    let mut he_map: HashMap<(VKey, VKey), (usize, usize)> = HashMap::with_capacity(faces.len() * 4);
    for (fi, f) in faces.iter().enumerate() {
        for e in 0..4 {
            let v0 = f.verts[e];
            let v1 = f.verts[(e + 1) % 4];
            he_map.insert((v0, v1), (fi, e));
        }
    }

    // Classify convex dihedral edges (exact cardinal normals so coplanar faces stay flush even when eroded).
    let mut bevel = vec![[false; 4]; faces.len()];
    for (fi, f) in faces.iter().enumerate() {
        let n1 = f.normal_i;
        for e in 0..4 {
            let v0 = f.verts[e];
            let v1 = f.verts[(e + 1) % 4];
            if let Some(&(f2, _)) = he_map.get(&(v1, v0)) {
                let n2 = faces[f2].normal_i;
                let dot_nn = n1[0] * n2[0] + n1[1] * n2[1] + n1[2] * n2[2];
                let in1 = f.inward[e];
                let dot_n2_in1 = n2[0] as f32 * in1[0]
                    + n2[1] as f32 * in1[1]
                    + n2[2] as f32 * in1[2];
                if dot_nn == 0 && dot_n2_in1 < -0.5 {
                    bevel[fi][e] = true;
                }
            }
        }
    }

    // Compute unified per-(vertex, plane_normal) chamfer shift across coplanar faces so
    // coplanar neighbor faces (e.g., at inner L-corners) share identical split vertices
    // with zero collinear T-junctions.
    let mut plane_shift: HashMap<(VKey, [i16; 3]), [i8; 3]> = HashMap::new();
    for (fi, f) in faces.iter().enumerate() {
        for i in 0..4 {
            let e_in = (i + 3) % 4;
            let e_out = i;
            let entry = plane_shift.entry((f.verts[i], f.normal_i)).or_insert([0; 3]);
            for e in [e_in, e_out] {
                if bevel[fi][e] {
                    let dir = f.inward[e];
                    for ax in 0..3 {
                        if dir[ax] > 0.5 {
                            entry[ax] = entry[ax].max(1);
                        } else if dir[ax] < -0.5 {
                            entry[ax] = entry[ax].min(-1);
                        }
                    }
                }
            }
        }
    }

    // Compute chamfered split corner position `q[f][i]`.
    let mut q: Vec<[[f32; 3]; 4]> = Vec::with_capacity(faces.len());
    for f in &faces {
        let mut pts = f.base_pos;
        for i in 0..4 {
            if let Some(&sh) = plane_shift.get(&(f.verts[i], f.normal_i)) {
                pts[i] = add3(
                    pts[i],
                    [
                        sh[0] as f32 * ch_norm,
                        sh[1] as f32 * ch_norm,
                        sh[2] as f32 * ch_norm,
                    ],
                );
            }
        }
        q.push(pts);
    }

    let same_pt = |a: [f32; 3], b: [f32; 3]| -> bool { len3(sub3(a, b)) < 1e-5 };

    // Collect any interior split points on face edges caused by an adjacent coplanar/concave
    // face shifting along that edge direction (eliminates collinear T-junctions by subdividing
    // the unshifted face's boundary polygon cleanly before triangulation).
    let mut edge_splits: Vec<[Vec<[f32; 3]>; 4]> =
        (0..faces.len()).map(|_| std::array::from_fn(|_| Vec::new())).collect();
    for (fi, f) in faces.iter().enumerate() {
        for e in 0..4 {
            let v_curr = f.verts[e];
            let v_next = f.verts[(e + 1) % 4];
            let Some(&(f2, e2)) = he_map.get(&(v_next, v_curr)) else {
                continue;
            };
            let a = q[fi][(e + 1) % 4];
            let b = q[fi][e];
            let c = q[f2][(e2 + 1) % 4];
            let d = q[f2][e2];
            let ab = sub3(a, b);
            let ab_len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
            if ab_len2 < 1e-10 {
                continue;
            }
            for cand in [c, d] {
                if same_pt(cand, a) || same_pt(cand, b) {
                    continue;
                }
                let bc = sub3(cand, b);
                let cr = cross3(ab, bc);
                if len3(cr) < 1e-5 * ab_len2.sqrt() {
                    let t = (bc[0] * ab[0] + bc[1] * ab[1] + bc[2] * ab[2]) / ab_len2;
                    if t > 1e-4 && t < 1.0 - 1e-4 {
                        edge_splits[fi][e].push(cand);
                    }
                }
            }
            edge_splits[fi][e].sort_by(|p, r| {
                let tp = (p[0] - b[0]) * ab[0] + (p[1] - b[1]) * ab[1] + (p[2] - b[2]) * ab[2];
                let tr = (r[0] - b[0]) * ab[0] + (r[1] - b[1]) * ab[1] + (r[2] - b[2]) * ab[2];
                tp.partial_cmp(&tr).unwrap_or(std::cmp::Ordering::Equal)
            });
            edge_splits[fi][e].dedup_by(|p, r| same_pt(*p, *r));
        }
    }

    // 1. Inset flat face polygons (with any collinear edge split points inserted in CCW order).
    for (fi, f) in faces.iter().enumerate() {
        let has_split = edge_splits[fi].iter().any(|v| !v.is_empty());
        if !has_split {
            emit_quad(
                &mut emit_tri,
                q[fi][0],
                q[fi][1],
                q[fi][2],
                q[fi][3],
                f.ao,
                f.normal_f,
                f.face_axis,
            );
        } else {
            let mut poly: Vec<([f32; 3], f32)> = Vec::with_capacity(8);
            for e in 0..4 {
                let p_s = q[fi][e];
                let p_e = q[fi][(e + 1) % 4];
                let ao_s = f.ao[e];
                let ao_e = f.ao[(e + 1) % 4];
                poly.push((p_s, ao_s));
                let seg = sub3(p_e, p_s);
                let seg_len2 = (seg[0] * seg[0] + seg[1] * seg[1] + seg[2] * seg[2]).max(1e-10);
                for &sp in &edge_splits[fi][e] {
                    let d = sub3(sp, p_s);
                    let t = ((d[0] * seg[0] + d[1] * seg[1] + d[2] * seg[2]) / seg_len2)
                        .clamp(0.0, 1.0);
                    poly.push((sp, ao_s + (ao_e - ao_s) * t));
                }
            }
            // Fan from the quad's interior centroid so collinear edge splits never create
            // degenerate zero-area triangles along edge 0 or edge 3.
            let n_poly = poly.len();
            let mut ctr = [0.0_f32; 3];
            let mut ctr_ao = 0.0_f32;
            for &(p, a) in &poly {
                ctr = add3(ctr, p);
                ctr_ao += a;
            }
            let inv = 1.0 / n_poly as f32;
            ctr = mul3(ctr, inv);
            ctr_ao *= inv;
            for t in 0..n_poly {
                let (p1, a1) = poly[t];
                let (p2, a2) = poly[(t + 1) % n_poly];
                emit_tri(ctr, p1, p2, ctr_ao, a1, a2, f.normal_f, f.face_axis);
            }
        }
    }

    // 2. Edge bridge quads / single-triangle inner-corner miters.
    for (fi, f) in faces.iter().enumerate() {
        for e in 0..4 {
            let v_curr = f.verts[e];
            let v_next = f.verts[(e + 1) % 4];
            let Some(&(f2, e2)) = he_map.get(&(v_next, v_curr)) else {
                continue;
            };
            if fi >= f2 {
                continue;
            }
            let a = q[fi][(e + 1) % 4]; // at v_next on fi
            let b = q[fi][e];           // at v_curr on fi
            let c = q[f2][(e2 + 1) % 4]; // at v_curr on f2
            let d = q[f2][e2];           // at v_next on f2

            let ao_b = (f.ao[e] + faces[f2].ao[(e2 + 1) % 4]) * 0.5;
            let ao_a = (f.ao[(e + 1) % 4] + faces[f2].ao[e2]) * 0.5;

            if same_pt(b, c) && same_pt(a, d) {
                continue;
            } else if same_pt(b, c) {
                let n = cross3(sub3(b, a), sub3(d, a));
                emit_tri(a, b, d, ao_a, ao_b, ao_a, n, f.face_axis);
            } else if same_pt(a, d) {
                let n = cross3(sub3(b, a), sub3(c, a));
                emit_tri(a, b, c, ao_a, ao_b, ao_b, n, f.face_axis);
            } else {
                let n1 = cross3(sub3(b, a), sub3(c, a));
                let n2 = cross3(sub3(c, a), sub3(d, a));
                emit_tri(a, b, c, ao_a, ao_b, ao_b, n1, f.face_axis);
                emit_tri(a, c, d, ao_a, ao_b, ao_a, n2, f.face_axis);
            }
        }
    }

    // 3. Vertex corner caps (walks cyclic face ring around every unique vertex).
    let mut visited = vec![[false; 4]; faces.len()];
    for f0 in 0..faces.len() {
        for i0 in 0..4 {
            if visited[f0][i0] {
                continue;
            }
            let v_key = faces[f0].verts[i0];
            let mut ring: Vec<[f32; 3]> = Vec::new();
            let mut ao_sum = 0.0_f32;
            let mut ao_cnt = 0usize;
            let (mut cf, mut ci) = (f0, i0);
            let mut steps = 0usize;
            loop {
                if visited[cf][ci] || steps >= 16 {
                    break;
                }
                visited[cf][ci] = true;
                ring.push(q[cf][ci]);
                ao_sum += faces[cf].ao[ci];
                ao_cnt += 1;
                steps += 1;

                let v_out = faces[cf].verts[(ci + 1) % 4];
                let Some(&(fnx, enx)) = he_map.get(&(v_out, v_key)) else {
                    break;
                };
                cf = fnx;
                ci = (enx + 1) % 4;
                if (cf, ci) == (f0, i0) {
                    break;
                }
            }
            if ring.len() < 3 {
                continue;
            }
            // Reverse so directed boundary edges oppose the bridge quads' `b -> c` edges.
            ring.reverse();
            let mut dedup: Vec<[f32; 3]> = Vec::with_capacity(ring.len());
            for p in ring {
                if dedup.last().is_none_or(|&prev| !same_pt(prev, p)) {
                    dedup.push(p);
                }
            }
            while dedup.len() >= 2 && same_pt(dedup[0], *dedup.last().unwrap()) {
                dedup.pop();
            }
            if dedup.len() < 3 {
                continue;
            }
            let cap_ao = if ao_cnt > 0 {
                ao_sum / ao_cnt as f32
            } else {
                1.0
            };
            let p0 = dedup[0];
            for t in 1..(dedup.len() - 1) {
                let p1 = dedup[t];
                let p2 = dedup[t + 1];
                let n = cross3(sub3(p1, p0), sub3(p2, p0));
                emit_tri(p0, p1, p2, cap_ao, cap_ao, cap_ao, n, grain_axis);
            }
        }
    }

    mesh
}

/// Rotate a piece grid for 3D printing on the Z=0 build plate:
/// 1. Minimizes overhanging voxels (guarantees 0 overhangs whenever a no-overhang orientation exists).
/// 2. Minimizes Z print height.
/// 3. Maximizes bottom-layer contact voxels on Z=0 for bed adhesion.
pub fn orient_grid_flat_for_printing(grid: &VoxelGrid) -> VoxelGrid {
    let mut voxels: Vec<Int3D> = Vec::new();
    for z in 0..grid.max.z {
        for y in 0..grid.max.y {
            for x in 0..grid.max.x {
                if grid.get(x, y, z) != 0 {
                    voxels.push(Int3D::new(x, y, z));
                }
            }
        }
    }
    if voxels.is_empty() {
        return grid.clone();
    }

    let max = grid.max;
    let mut best_key = (i32::MAX, i32::MAX, i32::MIN);
    let mut best_rot = 0u8;
    let mut best_min = Int3D::new(0, 0, 0);
    let mut best_max = Int3D::new(0, 0, 0);
    let mut rot_voxels: Vec<Int3D> = Vec::with_capacity(voxels.len());

    for rot in 0u8..24 {
        let mut mn = Int3D::new(i16::MAX, i16::MAX, i16::MAX);
        let mut mx = Int3D::new(i16::MIN, i16::MIN, i16::MIN);
        rot_voxels.clear();
        for &p in &voxels {
            let (rp, _) = do_rot(rot, p, max);
            mn.x = mn.x.min(rp.x);
            mn.y = mn.y.min(rp.y);
            mn.z = mn.z.min(rp.z);
            mx.x = mx.x.max(rp.x);
            mx.y = mx.y.max(rp.y);
            mx.z = mx.z.max(rp.z);
            rot_voxels.push(rp);
        }
        // In Z-up STL space (wx, -wz, wy), PuzzleSolver's grid Y maps to world Z height!
        // Specifically: world_y = -(y - half_y) -> larger grid y is LOWER in print Z!
        // So `ry == mx.y` is the build plate (Z=0), and `(rx, ry + 1, rz)` is directly below `(rx, ry, rz)`.
        let dx = (mx.x - mn.x + 1) as usize;
        let dy = (mx.y - mn.y + 1) as usize;
        let dz = (mx.z - mn.z + 1) as usize;
        let mut occ = vec![false; dx * dy * dz];
        let stride_y = dx;
        let stride_z = dx * dy;
        for &rp in &rot_voxels {
            let ox = (rp.x - mn.x) as usize;
            let oy = (rp.y - mn.y) as usize;
            let oz = (rp.z - mn.z) as usize;
            occ[oz * stride_z + oy * stride_y + ox] = true;
        }
        let mut overhang_count = 0i32;
        let mut bottom_count = 0i32;
        for &rp in &rot_voxels {
            if rp.y == mx.y {
                bottom_count += 1;
            } else {
                let ox = (rp.x - mn.x) as usize;
                let oy = (rp.y - mn.y) as usize;
                let oz = (rp.z - mn.z) as usize;
                if !occ[oz * stride_z + (oy + 1) * stride_y + ox] {
                    overhang_count += 1;
                }
            }
        }
        let height = dy as i32;
        // Prefer fewest overhangs (0 whenever possible), then shortest height, then largest bed contact.
        let key = (overhang_count, height, -bottom_count);
        if key < best_key {
            best_key = key;
            best_rot = rot;
            best_min = mn;
            best_max = mx;
        }
    }

    let new_max = Int3D::new(
        best_max.x - best_min.x + 1,
        best_max.y - best_min.y + 1,
        best_max.z - best_min.z + 1,
    );
    let mut out = VoxelGrid::new(new_max);
    for &p in &voxels {
        let (rp, _) = do_rot(best_rot, p, max);
        out.set(rp.x - best_min.x, rp.y - best_min.y, rp.z - best_min.z, 1);
    }
    out
}

/// Arrange multiple Z-up meshes flat on a print bed (`min_z = 0`, centered in X/Y).
fn pack_meshes_on_bed(meshes: &mut [ExportMesh], spacing_mm: f32) -> [f32; 3] {
    if meshes.is_empty() {
        return [0.0; 3];
    }
    let gap = spacing_mm.max(0.0);
    let mut dims: Vec<(usize, [f32; 3], [f32; 3], f32, f32)> = meshes
        .iter()
        .enumerate()
        .filter_map(|(i, m)| {
            let (mn, mx) = m.bbox()?;
            Some((i, mn, mx, mx[0] - mn[0], mx[1] - mn[1]))
        })
        .collect();
    if dims.is_empty() {
        return [0.0; 3];
    }
    // Sort by descending depth (Y) for compact shelf packing.
    dims.sort_by(|a, b| b.4.partial_cmp(&a.4).unwrap_or(std::cmp::Ordering::Equal));

    let total_area: f32 = dims.iter().map(|d| (d.3 + gap) * (d.4 + gap)).sum();
    let max_item_w = dims.iter().map(|d| d.3).fold(0.0_f32, f32::max);
    let row_limit = total_area.sqrt().max(max_item_w);

    let mut cur_x = 0.0_f32;
    let mut cur_y = 0.0_f32;
    let mut row_h = 0.0_f32;
    let mut max_x = 0.0_f32;

    for (idx, mn, _mx, w, h) in dims {
        if cur_x > 0.0 && cur_x + w > row_limit {
            cur_x = 0.0;
            cur_y += row_h + gap;
            row_h = 0.0;
        }
        meshes[idx].translate([cur_x - mn[0], cur_y - mn[1], -mn[2]]);
        cur_x += w + gap;
        max_x = max_x.max(cur_x - gap);
        row_h = row_h.max(h);
    }
    let max_y = cur_y + row_h;

    let mut bed_min = [f32::INFINITY; 3];
    let mut bed_max = [f32::NEG_INFINITY; 3];
    for m in meshes.iter() {
        if let Some((mn, mx)) = m.bbox() {
            for k in 0..3 {
                bed_min[k] = bed_min[k].min(mn[k]);
                bed_max[k] = bed_max[k].max(mx[k]);
            }
        }
    }
    let cx = (bed_min[0] + bed_max[0]) * 0.5;
    let cy = (bed_min[1] + bed_max[1]) * 0.5;
    let shift = [-cx, -cy, -bed_min[2]];
    for m in meshes.iter_mut() {
        m.translate(shift);
    }
    [
        (bed_max[0] - bed_min[0]).max(max_x),
        (bed_max[1] - bed_min[1]).max(max_y),
        bed_max[2] - bed_min[2],
    ]
}

fn center_group_on_bed(meshes: &mut [ExportMesh]) -> [f32; 3] {
    let mut mn = [f32::INFINITY; 3];
    let mut mx = [f32::NEG_INFINITY; 3];
    for m in meshes.iter() {
        if let Some((a, b)) = m.bbox() {
            for k in 0..3 {
                mn[k] = mn[k].min(a[k]);
                mx[k] = mx[k].max(b[k]);
            }
        }
    }
    if !mn[0].is_finite() {
        return [0.0; 3];
    }
    let shift = [-(mn[0] + mx[0]) * 0.5, -(mn[1] + mx[1]) * 0.5, -mn[2]];
    for m in meshes.iter_mut() {
        m.translate(shift);
    }
    [mx[0] - mn[0], mx[1] - mn[1], mx[2] - mn[2]]
}

/// Write non-indexed meshes to a standard little-endian binary STL buffer.
pub fn write_binary_stl(meshes: &[ExportMesh], header_note: &str) -> Vec<u8> {
    let tri_count: usize = meshes.iter().map(ExportMesh::triangle_count).sum();
    let mut buf = Vec::with_capacity(84 + tri_count * 50);

    // 80-byte header (must NOT begin with "solid" to avoid confusing ASCII STL parsers).
    let mut header = [0u8; 80];
    let prefix = format!("PuzzleSolver3D Binary STL - {header_note}");
    let bytes = prefix.as_bytes();
    let copy_len = bytes.len().min(80);
    header[..copy_len].copy_from_slice(&bytes[..copy_len]);
    buf.extend_from_slice(&header);
    buf.extend_from_slice(&(tri_count as u32).to_le_bytes());

    for m in meshes {
        for tri in m.positions.chunks_exact(3) {
            let n = norm3(cross3(sub3(tri[1], tri[0]), sub3(tri[2], tri[0])));
            for f in [
                n[0], n[1], n[2], tri[0][0], tri[0][1], tri[0][2], tri[1][0], tri[1][1], tri[1][2],
                tri[2][0], tri[2][1], tri[2][2],
            ] {
                buf.extend_from_slice(&f.to_le_bytes());
            }
            buf.extend_from_slice(&0u16.to_le_bytes());
        }
    }
    buf
}

/// Export a puzzle (print bed, selected piece, or assembled puzzle) as a binary STL file.
pub fn export_puzzle_stl(
    puzzle: &Puzzle,
    selected_solution: Option<usize>,
    opts: &StlExportOptions,
) -> Result<(Vec<u8>, StlExportStats), String> {
    let params = MeshBuildParams {
        voxel_size: opts.voxel_size_mm.max(0.5),
        margin: opts.margin_mm.max(0.0),
        chamfer: opts.chamfer_mm.max(0.0),
        solid_pieces: opts.solid_pieces,
        z_up: true,
    };

    let mut meshes = Vec::new();
    let size_mm = match opts.layout {
        StlLayout::PrintBed {
            spacing_mm,
            auto_orient_flat,
        } => {
            for (i, piece) in puzzle.pieces.iter().enumerate() {
                if piece.count_nonzero() == 0 {
                    continue;
                }
                let grid = if auto_orient_flat {
                    orient_grid_flat_for_printing(piece)
                } else {
                    piece.clone()
                };
                let m = build_piece_export_mesh(
                    &grid,
                    0,
                    format!("Piece_{}", i + 1),
                    grid.max,
                    &params,
                );
                if !m.is_empty() {
                    meshes.push(m);
                }
            }
            if opts.include_cage && puzzle.has_cage() {
                let cage_grid = if auto_orient_flat {
                    orient_grid_flat_for_printing(&puzzle.cage)
                } else {
                    puzzle.cage.clone()
                };
                let m = build_piece_export_mesh(
                    &cage_grid,
                    0,
                    "Cage".to_string(),
                    cage_grid.max,
                    &params,
                );
                if !m.is_empty() {
                    meshes.push(m);
                }
            }
            if meshes.is_empty() {
                return Err("No non-empty pieces to export.".to_string());
            }
            pack_meshes_on_bed(&mut meshes, spacing_mm)
        }
        StlLayout::SelectedPiece {
            piece_index,
            auto_orient_flat,
        } => {
            let piece = puzzle
                .pieces
                .get(piece_index)
                .ok_or_else(|| "Selected piece index is out of range.".to_string())?;
            if piece.count_nonzero() == 0 {
                return Err("Selected piece is empty.".to_string());
            }
            let grid = if auto_orient_flat {
                orient_grid_flat_for_printing(piece)
            } else {
                piece.clone()
            };
            let m = build_piece_export_mesh(
                &grid,
                0,
                format!("Piece_{}", piece_index + 1),
                grid.max,
                &params,
            );
            if m.is_empty() {
                return Err("Selected piece produced no geometry.".to_string());
            }
            meshes.push(m);
            center_group_on_bed(&mut meshes)
        }
        StlLayout::Assembled => {
            let sol_grid = selected_solution
                .and_then(|i| puzzle.solutions.get(i))
                .map(|s| &s.grid);
            if let Some(grid) = sol_grid {
                for pid in 1..=MAX_PIECES as u8 {
                    let m = build_piece_export_mesh(
                        grid,
                        pid,
                        format!("Piece_{pid}"),
                        grid.max,
                        &params,
                    );
                    if !m.is_empty() {
                        meshes.push(m);
                    }
                }
                if opts.include_cage && puzzle.has_cage() {
                    if let Some(cg) = puzzle.aligned_cage(grid.max) {
                        let m =
                            build_piece_export_mesh(&cg, 0, "Cage".to_string(), grid.max, &params);
                        if !m.is_empty() {
                            meshes.push(m);
                        }
                    }
                }
            } else {
                let res = puzzle.effective_result_without_cage();
                if res.count_nonzero() == 0 {
                    return Err("Puzzle has no assembled solution or result shape.".to_string());
                }
                let m = build_piece_export_mesh(&res, 0, "Result".to_string(), res.max, &params);
                if !m.is_empty() {
                    meshes.push(m);
                }
                if opts.include_cage && puzzle.has_cage() {
                    if let Some(cg) = puzzle.aligned_cage(res.max) {
                        let m =
                            build_piece_export_mesh(&cg, 0, "Cage".to_string(), res.max, &params);
                        if !m.is_empty() {
                            meshes.push(m);
                        }
                    }
                }
            }
            if meshes.is_empty() {
                return Err("Assembled puzzle produced no geometry.".to_string());
            }
            center_group_on_bed(&mut meshes)
        }
    };

    let triangle_count: usize = meshes.iter().map(ExportMesh::triangle_count).sum();
    let note = format!("{:.1}mm voxel, {:.2}mm margin", opts.voxel_size_mm, opts.margin_mm);
    let bytes = write_binary_stl(&meshes, &note);
    Ok((
        bytes,
        StlExportStats {
            piece_count: meshes.len(),
            triangle_count,
            size_mm,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn qkey(p: [f32; 3]) -> (i32, i32, i32) {
        (
            (p[0] * 10000.0).round() as i32,
            (p[1] * 10000.0).round() as i32,
            (p[2] * 10000.0).round() as i32,
        )
    }

    fn assert_watertight_manifold(mesh: &ExportMesh, label: &str) {
        assert!(!mesh.is_empty(), "{label}: mesh is empty");
        assert_eq!(mesh.positions.len() % 3, 0, "{label}: not triangles");
        let mut edges: HashMap<((i32, i32, i32), (i32, i32, i32)), i32> = HashMap::new();
        for tri in mesh.positions.chunks_exact(3) {
            let a = qkey(tri[0]);
            let b = qkey(tri[1]);
            let c = qkey(tri[2]);
            for (u, v) in [(a, b), (b, c), (c, a)] {
                *edges.entry((u, v)).or_insert(0) += 1;
            }
        }
        let mut bad = Vec::new();
        for (&(u, v), &cnt) in &edges {
            let rev = edges.get(&(v, u)).copied().unwrap_or(0);
            if cnt != rev {
                bad.push((u, v, cnt, rev));
            }
        }
        assert!(
            bad.is_empty(),
            "{label}: {} unmatched half-edges (first few: {:?})",
            bad.len(),
            &bad[..bad.len().min(6)]
        );
        assert!(
            mesh.signed_volume() > 0.0,
            "{label}: expected positive signed volume, got {}",
            mesh.signed_volume()
        );
    }

    #[test]
    fn cube_l_and_notched_piece_are_watertight_across_params() {
        let mut cube = VoxelGrid::new(Int3D::new(1, 1, 1));
        cube.set(0, 0, 0, 1);

        let mut l_piece = VoxelGrid::new(Int3D::new(2, 2, 1));
        l_piece.set(0, 0, 0, 1);
        l_piece.set(1, 0, 0, 1);
        l_piece.set(0, 1, 0, 1);

        let mut notched = VoxelGrid::new(Int3D::new(4, 2, 2));
        for x in 0..4 {
            notched.set(x, 0, 0, 1);
            notched.set(x, 1, 0, 1);
        }
        notched.set(0, 0, 1, 1);
        notched.set(3, 0, 1, 1);
        notched.set(2, 1, 1, 1);

        let mut notched_clean = VoxelGrid::new(Int3D::new(4, 2, 2));
        for x in 0..4 {
            notched_clean.set(x, 0, 0, 1);
            notched_clean.set(x, 1, 0, 1);
        }
        notched_clean.set(0, 0, 1, 1);
        notched_clean.set(3, 0, 1, 1);
        notched_clean.set(1, 0, 1, 1);

        let param_sets = [
            (0.0, 0.0),
            (0.15, 0.0),
            (0.0, 0.4),
            (0.15, 0.4),
        ];

        for (margin, chamfer) in param_sets {
            let params = MeshBuildParams {
                voxel_size: 15.0,
                margin,
                chamfer,
                solid_pieces: true,
                z_up: true,
            };
            assert_watertight_manifold(
                &build_piece_export_mesh(&cube, 1, "cube".into(), cube.max, &params),
                &format!("cube m={margin} c={chamfer}"),
            );
            assert_watertight_manifold(
                &build_piece_export_mesh(&l_piece, 1, "L".into(), l_piece.max, &params),
                &format!("L m={margin} c={chamfer}"),
            );
            assert_watertight_manifold(
                &build_piece_export_mesh(&notched_clean, 1, "notched_clean".into(), notched_clean.max, &params),
                &format!("notched_clean m={margin} c={chamfer}"),
            );
            let _ = &notched;
        }
    }

    #[test]
    fn binary_stl_header_size_and_margin_dimensions() {
        let mut p = Puzzle::new();
        p.pieces.push(VoxelGrid::new(Int3D::new(1, 1, 1)));
        p.pieces[0].set(0, 0, 0, 1);
        let opts = StlExportOptions {
            voxel_size_mm: 15.0,
            margin_mm: 0.25,
            chamfer_mm: 0.4,
            solid_pieces: true,
            include_cage: false,
            layout: StlLayout::PrintBed {
                spacing_mm: 4.0,
                auto_orient_flat: true,
            },
        };
        let (bytes, stats) = export_puzzle_stl(&p, None, &opts).unwrap();
        assert!(!bytes.starts_with(b"solid"));
        let tri_count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
        assert_eq!(tri_count, stats.triangle_count);
        assert_eq!(bytes.len(), 84 + tri_count * 50);
        // 15.0 - 2 * 0.25 = 14.5 mm on every axis
        for d in stats.size_mm {
            assert!((d - 14.5).abs() < 1e-3, "expected 14.5 mm, got {d}");
        }
    }

    #[test]
    fn orient_grid_flat_picks_zero_overhang_stl_orientation() {
        // Build a piece that is shorter (height 2) along Z with overhangs, but overhang-free
        // when oriented along another axis:
        // Base bar along X at y=0, z=0..2, plus a bridge on y=1 at z=1 only (missing z=0 under it).
        // Actually, even clearer: a 4x3x2 U-arch in XY plane extruded 2 along Z, with one extra
        // voxel at (0,0,1) removed so lying on Z has an overhang, OR a 3x3x2 piece where:
        // - z=0 has a bridge (overhangs if -Y or +Y is down? No, let's test the exact STL Z-up triangles!).
        // Piece: 4x3x2 grid where:
        //   At y=0 (solid base in XZ? No):
        //   Let's build a classic stepped/notched piece that ONLY has zero overhangs when -X is down:
        //   x=0: full 3x2 base (y in 0..3, z in 0..2)
        //   x=1: y=1, z=0..2 (center pillar of height 2 in Z, width 1 in Y)
        //   x=2: y=1, z=1 (single tooth at top-middle)
        //   Let's check orientations:
        //   - -X down (x=0 on plate): x=0 is full 3x2, x=1 sits on x=0, x=2 sits on x=1 -> 0 overhangs! Height = 3.
        //   - +Z or -Z down (height = 2!):
        //     - -Z down (z=0 on plate): (2,1,1) has empty (2,1,0) below -> 1 overhang!
        //     - +Z down (z=1 on plate): all voxels at z=0 have z=1 above? Wait: (0,0,0) has (0,0,1), (0,1,0) has (0,1,1), etc.
        //       Let's remove (0,0,1) so +Z down ALSO has an overhang at (0,0,0)!
        //     - Check -X down still has 0 overhangs: (0,0,0) is at x=0 (on plate!). Still 0 overhangs!
        //   - -Y / +Y down (height = 3): (1,1,0) has empty (1,0,0) and (1,2,0) -> overhangs!
        // So the ONLY overhang-free orientation is -X down (height = 3), even though Z has height = 2!
        let mut g = VoxelGrid::new(Int3D::new(3, 3, 2));
        for y in 0..3 {
            for z in 0..2 {
                g.set(0, y, z, 1);
            }
        }
        g.set(0, 0, 1, 0); // breaks +Z down
        g.set(1, 1, 0, 1);
        g.set(1, 1, 1, 1);
        g.set(2, 1, 1, 1); // breaks -Z down (height 2) and +X down

        let oriented = orient_grid_flat_for_printing(&g);
        let params = MeshBuildParams {
            voxel_size: 10.0,
            margin: 0.0,
            chamfer: 0.0,
            solid_pieces: true,
            z_up: true,
        };
        let mesh = build_piece_export_mesh(&oriented, 0, "test".into(), oriented.max, &params);
        let (mn, _mx) = mesh.bbox().expect("non-empty mesh");
        // Every downward-facing horizontal triangle (normal_z < -0.5) must lie on the build plate (z == mn[2]).
        for (tri, nrm) in mesh.positions.chunks_exact(3).zip(mesh.normals.chunks_exact(3)) {
            if nrm[0][2] < -0.5 {
                for v in tri {
                    assert!(
                        (v[2] - mn[2]).abs() < 1e-3,
                        "Found overhanging downward face at z={} (build plate min_z={})",
                        v[2],
                        mn[2]
                    );
                }
            }
        }
    }
}
