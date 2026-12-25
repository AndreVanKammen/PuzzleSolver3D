//! Pure-Rust glTF 2.0 Binary (`.glb`) exporter for Blender & Unreal Engine with PBR wood textures
//! and disassembly / movie keyframe animations.

use std::fmt::Write as _;

use puzzlesolver_core::{Int3D, Puzzle, PuzzleSolution, MAX_PIECES, OUT_OF_PUZ_POS};

use crate::mesh_export::{build_piece_export_mesh, ExportMesh, MeshBuildParams};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GltfTargetPreset {
    #[default]
    Blender,
    UnrealEngine,
}

impl GltfTargetPreset {
    pub fn label(self) -> &'static str {
        match self {
            GltfTargetPreset::Blender => "Blender",
            GltfTargetPreset::UnrealEngine => "Unreal Engine",
        }
    }

    pub fn node_prefix(self) -> &'static str {
        match self {
            GltfTargetPreset::Blender => "Piece_",
            GltfTargetPreset::UnrealEngine => "SM_Piece_",
        }
    }

    pub fn root_name(self) -> &'static str {
        match self {
            GltfTargetPreset::Blender => "PuzzleRoot",
            GltfTargetPreset::UnrealEngine => "Root",
        }
    }

    pub fn cage_name(self) -> &'static str {
        match self {
            GltfTargetPreset::Blender => "Cage",
            GltfTargetPreset::UnrealEngine => "SM_Cage",
        }
    }

    pub fn camera_name(self) -> &'static str {
        match self {
            GltfTargetPreset::Blender => "Camera",
            GltfTargetPreset::UnrealEngine => "CineCamera",
        }
    }

    pub fn wood_roughness(self) -> f32 {
        match self {
            GltfTargetPreset::Blender => 0.56,
            GltfTargetPreset::UnrealEngine => 0.48,
        }
    }

    pub fn solid_roughness(self) -> f32 {
        match self {
            GltfTargetPreset::Blender => 0.40,
            GltfTargetPreset::UnrealEngine => 0.36,
        }
    }
}

pub enum GltfMaterialSpec<'a> {
    SolidColors {
        piece_colors: &'a [[u8; 3]],
        cage_color: [u8; 3],
    },
    WoodTextures {
        wood_pngs: &'a [(&'a str, &'a [u8])],
        single_wood_index: Option<usize>,
        tint_amount: f32,
        piece_colors: &'a [[u8; 3]],
        cage_color: [u8; 3],
    },
}

#[derive(Debug, Clone, Copy)]
pub struct GltfCameraSample {
    /// Camera world position in unscaled PuzzleSolver voxel units (exporter multiplies by `voxel_size_m`).
    pub position: [f32; 3],
    /// Camera-to-world unit quaternion `[x, y, z, w]` (glTF convention).
    pub rotation_xyzw: [f32; 4],
}

#[derive(Debug, Clone)]
pub struct GltfTimelineSample {
    pub time: f32,
    pub step_progress: f32,
    pub camera: Option<GltfCameraSample>,
}

#[derive(Debug, Clone)]
pub enum GltfAnimationSpec {
    None,
    Disassembly {
        solution_index: usize,
        seconds_per_step: f32,
        fps: u32,
        smooth_ease: bool,
        hide_removed_pieces: bool,
    },
    Movie {
        solution_index: usize,
        clip_name: String,
        samples: Vec<GltfTimelineSample>,
        include_camera: bool,
        fov_y_rad: f32,
        hide_removed_pieces: bool,
    },
}

pub struct GltfExportOptions<'a> {
    pub preset: GltfTargetPreset,
    pub voxel_size_mm: f32,
    pub margin_mm: f32,
    pub chamfer_mm: f32,
    pub solid_pieces: bool,
    pub include_cage: bool,
    pub solution_index: Option<usize>,
    pub materials: GltfMaterialSpec<'a>,
    pub animation: GltfAnimationSpec,
}

#[derive(Debug, Clone, Copy)]
pub struct GltfExportStats {
    pub mesh_count: usize,
    pub triangle_count: usize,
    pub animation_samples: usize,
    pub has_camera_anim: bool,
    pub bytes_len: usize,
}

#[inline]
fn srgb_to_linear(c: u8) -> f32 {
    let s = c as f32 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        2.0 * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(2) * 0.5
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

/// Evaluate world-space piece translations (in voxel units, Y/Z negated to match PuzzleSolver 3D view)
/// and per-piece scale factors (`1.0` visible, shrinking toward `0.0001` as a piece exits if `hide_removed` is true).
///
/// Pieces that exit alone to `±OUT_OF_PUZ_POS` are parked cleanly at `exit_start + unit * slide_dist`
/// so they never fly away to 41 voxels.
pub fn evaluate_solution_step(
    sol: &PuzzleSolution,
    progress: f32,
    hide_removed: bool,
) -> ([[f32; 3]; MAX_PIECES], [f32; MAX_PIECES]) {
    let mut world_offsets = [[0.0_f32; 3]; MAX_PIECES];
    let mut scales = [1.0_f32; MAX_PIECES];

    if sol.positions.len() < 2 {
        return (world_offsets, scales);
    }

    let max_idx = sol.positions.len() - 1;
    let clamped = progress.clamp(0.0, max_idx as f32);
    let i0 = clamped.floor() as usize;
    let i1 = (i0 + 1).min(max_idx);
    let frac = clamped - i0 as f32;

    let max_dim = sol
        .grid
        .max
        .x
        .max(sol.grid.max.y)
        .max(sol.grid.max.z)
        .max(2) as f32;
    let slide_dist = max_dim * 1.9 + 3.5;

    let is_out_pos = |pos: Int3D| -> bool {
        let threshold = OUT_OF_PUZ_POS - 1;
        pos.x.abs() >= threshold || pos.y.abs() >= threshold || pos.z.abs() >= threshold
    };

    // Track each piece's single-piece exit step so removed pieces stay parked smoothly.
    let mut exit_info: [Option<(usize, [f32; 3])>; MAX_PIECES] = [None; MAX_PIECES];
    for s in 1..=max_idx {
        if let (Some(sh), Some(prev_row), Some(cur_row)) = (
            sol.shifts.get(s),
            sol.positions.get(s - 1),
            sol.positions.get(s),
        ) {
            if sh.pieces.len() == 1 {
                let p = sh.pieces[0].saturating_sub(1) as usize;
                if p < MAX_PIECES && exit_info[p].is_none() && is_out_pos(cur_row[p]) {
                    let a = prev_row[p];
                    let b = cur_row[p];
                    let dx = (b.x - a.x) as f32;
                    let dy = (b.y - a.y) as f32;
                    let dz = (b.z - a.z) as f32;
                    let len = (dx * dx + dy * dy + dz * dz).sqrt();
                    let (ux, uy, uz) = if len > 0.001 {
                        (dx / len, dy / len, dz / len)
                    } else {
                        (0.0, 0.0, 0.0)
                    };
                    exit_info[p] = Some((
                        s,
                        [
                            a.x as f32 + ux * slide_dist,
                            a.y as f32 + uy * slide_dist,
                            a.z as f32 + uz * slide_dist,
                        ],
                    ));
                }
            }
        }
    }

    for p in 0..MAX_PIECES {
        let a = sol.positions[i0][p];
        let b = sol.positions[i1][p];

        let grid_off = if let Some((exit_step, parked)) = exit_info[p] {
            if i0 >= exit_step {
                if hide_removed {
                    scales[p] = 0.0001;
                }
                parked
            } else if i1 == exit_step && i1 > i0 {
                if hide_removed {
                    let f = ((frac - 0.55) / 0.45).clamp(0.0, 1.0);
                    scales[p] = (1.0 - f * f).max(0.0001);
                }
                [
                    a.x as f32 + (parked[0] - a.x as f32) * frac,
                    a.y as f32 + (parked[1] - a.y as f32) * frac,
                    a.z as f32 + (parked[2] - a.z as f32) * frac,
                ]
            } else {
                [
                    a.x as f32 + (b.x - a.x) as f32 * frac,
                    a.y as f32 + (b.y - a.y) as f32 * frac,
                    a.z as f32 + (b.z - a.z) as f32 * frac,
                ]
            }
        } else {
            [
                a.x as f32 + (b.x - a.x) as f32 * frac,
                a.y as f32 + (b.y - a.y) as f32 * frac,
                a.z as f32 + (b.z - a.z) as f32 * frac,
            ]
        };

        // Match PuzzleSolver3D's 3D coordinate mapping: (ox, oy, oz) -> (ox, -oy, -oz).
        world_offsets[p] = [grid_off[0], -grid_off[1], -grid_off[2]];
    }

    (world_offsets, scales)
}

struct BinBuilder {
    data: Vec<u8>,
    views: Vec<String>,
    accessors: Vec<String>,
}

impl BinBuilder {
    fn new() -> Self {
        Self {
            data: Vec::new(),
            views: Vec::new(),
            accessors: Vec::new(),
        }
    }

    fn align4(&mut self) {
        while !self.data.len().is_multiple_of(4) {
            self.data.push(0);
        }
    }

    fn push_bytes(&mut self, bytes: &[u8]) -> usize {
        self.align4();
        let offset = self.data.len();
        self.data.extend_from_slice(bytes);
        let view_idx = self.views.len();
        self.views.push(format!(
            "{{\"buffer\":0,\"byteOffset\":{offset},\"byteLength\":{}}}",
            bytes.len()
        ));
        view_idx
    }

    fn push_f32_accessor(
        &mut self,
        values: &[f32],
        accessor_type: &str,
        components: usize,
        target: Option<u32>,
        include_minmax: bool,
    ) -> usize {
        self.align4();
        let offset = self.data.len();
        for &v in values {
            self.data.extend_from_slice(&v.to_le_bytes());
        }
        let byte_len = values.len() * 4;
        let view_idx = self.views.len();
        let target_json = target
            .map(|t| format!(",\"target\":{t}"))
            .unwrap_or_default();
        self.views.push(format!(
            "{{\"buffer\":0,\"byteOffset\":{offset},\"byteLength\":{byte_len}{target_json}}}"
        ));

        let count = values.len() / components;
        let mut minmax_json = String::new();
        if include_minmax && count > 0 {
            let mut mn = vec![f32::INFINITY; components];
            let mut mx = vec![f32::NEG_INFINITY; components];
            for chunk in values.chunks_exact(components) {
                for k in 0..components {
                    mn[k] = mn[k].min(chunk[k]);
                    mx[k] = mx[k].max(chunk[k]);
                }
            }
            let fmt_arr = |a: &[f32]| -> String {
                let mut s = String::from("[");
                for (i, v) in a.iter().enumerate() {
                    if i > 0 {
                        s.push(',');
                    }
                    let _ = write!(s, "{v:.7}");
                }
                s.push(']');
                s
            };
            minmax_json = format!(",\"min\":{},\"max\":{}", fmt_arr(&mn), fmt_arr(&mx));
        }

        let acc_idx = self.accessors.len();
        self.accessors.push(format!(
            "{{\"bufferView\":{view_idx},\"componentType\":5126,\"count\":{count},\"type\":\"{accessor_type}\"{minmax_json}}}"
        ));
        acc_idx
    }
}

/// Export a puzzle to a self-contained glTF 2.0 Binary (`.glb`) file suitable for Blender and Unreal Engine.
pub fn export_puzzle_glb(
    puzzle: &Puzzle,
    opts: &GltfExportOptions<'_>,
) -> Result<(Vec<u8>, GltfExportStats), String> {
    let voxel_m = (opts.voxel_size_mm.max(0.5)) * 0.001;
    let params = MeshBuildParams {
        voxel_size: voxel_m,
        margin: opts.margin_mm.max(0.0) * 0.001,
        chamfer: opts.chamfer_mm.max(0.0) * 0.001,
        solid_pieces: opts.solid_pieces,
        z_up: false,
    };

    let anim_sol_idx = match &opts.animation {
        GltfAnimationSpec::Disassembly { solution_index, .. } => Some(*solution_index),
        GltfAnimationSpec::Movie { solution_index, .. } => Some(*solution_index),
        GltfAnimationSpec::None => opts.solution_index,
    };
    let sol = anim_sol_idx.and_then(|i| puzzle.solutions.get(i));

    let mut meshes: Vec<(Option<usize>, ExportMesh)> = Vec::new();
    let mut cage_mesh: Option<ExportMesh> = None;

    if let Some(sol_ref) = sol {
        let grid = &sol_ref.grid;
        for pid in 1..=MAX_PIECES as u8 {
            let name = format!("{}{:02}", opts.preset.node_prefix(), pid);
            let m = build_piece_export_mesh(grid, pid, name, grid.max, &params);
            if !m.is_empty() {
                meshes.push((Some((pid - 1) as usize), m));
            }
        }
        if opts.include_cage && puzzle.has_cage() {
            if let Some(cg) = puzzle.aligned_cage(grid.max) {
                let m = build_piece_export_mesh(
                    &cg,
                    0,
                    opts.preset.cage_name().to_string(),
                    grid.max,
                    &params,
                );
                if !m.is_empty() {
                    cage_mesh = Some(m);
                }
            }
        }
    } else {
        // Unsolved fallback: export individual pieces arranged side-by-side along X (or result if empty).
        let mut cursor_x = 0.0_f32;
        for (i, piece) in puzzle.pieces.iter().enumerate() {
            if piece.count_nonzero() == 0 {
                continue;
            }
            let name = format!("{}{:02}", opts.preset.node_prefix(), i + 1);
            let mut m = build_piece_export_mesh(piece, 0, name, piece.max, &params);
            if let Some((mn, mx)) = m.bbox() {
                m.translate([cursor_x - mn[0], 0.0, 0.0]);
                cursor_x += (mx[0] - mn[0]) + voxel_m * 1.5;
                meshes.push((Some(i), m));
            }
        }
        if meshes.is_empty() {
            let res = puzzle.effective_result_without_cage();
            if res.count_nonzero() == 0 {
                return Err("Puzzle has no pieces or result geometry to export.".to_string());
            }
            let m = build_piece_export_mesh(&res, 0, "Result".to_string(), res.max, &params);
            meshes.push((None, m));
        }
        if opts.include_cage && puzzle.has_cage() {
            let cg = &puzzle.cage;
            let m = build_piece_export_mesh(
                cg,
                0,
                opts.preset.cage_name().to_string(),
                cg.max,
                &params,
            );
            if !m.is_empty() {
                cage_mesh = Some(m);
            }
        }
    }

    if meshes.is_empty() && cage_mesh.is_none() {
        return Err("No geometry available to export.".to_string());
    }

    let mut bin = BinBuilder::new();
    let mut images_json = Vec::new();
    let mut samplers_json = Vec::new();
    let mut textures_json = Vec::new();
    let mut materials_json = Vec::new();

    let (piece_colors, cage_color, wood_info) = match opts.materials {
        GltfMaterialSpec::SolidColors {
            piece_colors,
            cage_color,
        } => (piece_colors, cage_color, None),
        GltfMaterialSpec::WoodTextures {
            wood_pngs,
            single_wood_index,
            tint_amount,
            piece_colors,
            cage_color,
        } => {
            if wood_pngs.is_empty() {
                (piece_colors, cage_color, None)
            } else {
                samplers_json.push(
                    "{\"magFilter\":9729,\"minFilter\":9987,\"wrapS\":10497,\"wrapT\":10497}"
                        .to_string(),
                );
                let mut tex_indices = Vec::new();
                match single_wood_index {
                    Some(idx) => {
                        let (wname, png_bytes) = wood_pngs[idx % wood_pngs.len()];
                        let bv = bin.push_bytes(png_bytes);
                        let img_idx = images_json.len();
                        images_json.push(format!(
                            "{{\"bufferView\":{bv},\"mimeType\":\"image/png\",\"name\":\"{}\"}}",
                            json_escape(wname)
                        ));
                        let tex_idx = textures_json.len();
                        textures_json.push(format!("{{\"sampler\":0,\"source\":{img_idx}}}"));
                        tex_indices.push(tex_idx);
                    }
                    None => {
                        for &(wname, png_bytes) in wood_pngs {
                            let bv = bin.push_bytes(png_bytes);
                            let img_idx = images_json.len();
                            images_json.push(format!(
                                "{{\"bufferView\":{bv},\"mimeType\":\"image/png\",\"name\":\"{}\"}}",
                                json_escape(wname)
                            ));
                            let tex_idx = textures_json.len();
                            textures_json.push(format!("{{\"sampler\":0,\"source\":{img_idx}}}"));
                            tex_indices.push(tex_idx);
                        }
                    }
                }
                (
                    piece_colors,
                    cage_color,
                    Some((tex_indices, tint_amount.clamp(0.0, 1.0))),
                )
            }
        }
    };

    let mut meshes_json = Vec::new();
    let mut nodes_json = Vec::new();
    let mut root_children: Vec<usize> = Vec::new();
    let mut piece_node_map: [Option<usize>; MAX_PIECES] = [None; MAX_PIECES];
    let mut total_tris = 0usize;

    let push_mesh_node = |bin: &mut BinBuilder,
                          meshes_json: &mut Vec<String>,
                          materials_json: &mut Vec<String>,
                          nodes_json: &mut Vec<String>,
                          m: &ExportMesh,
                          mat_json: String|
     -> usize {
        let mut flat_pos = Vec::with_capacity(m.positions.len() * 3);
        let mut flat_nrm = Vec::with_capacity(m.normals.len() * 3);
        let mut flat_uv = Vec::with_capacity(m.uvs.len() * 2);
        let mut flat_col = Vec::with_capacity(m.ao.len() * 4);
        for i in 0..m.positions.len() {
            flat_pos.extend_from_slice(&m.positions[i]);
            flat_nrm.extend_from_slice(&m.normals[i]);
            flat_uv.extend_from_slice(&m.uvs[i]);
            let a = m.ao[i];
            flat_col.extend_from_slice(&[a, a, a, 1.0]);
        }

        let pos_acc = bin.push_f32_accessor(&flat_pos, "VEC3", 3, Some(34962), true);
        let nrm_acc = bin.push_f32_accessor(&flat_nrm, "VEC3", 3, Some(34962), false);
        let uv_acc = bin.push_f32_accessor(&flat_uv, "VEC2", 2, Some(34962), false);
        let col_acc = bin.push_f32_accessor(&flat_col, "VEC4", 4, Some(34962), false);

        let mat_idx = materials_json.len();
        materials_json.push(mat_json);

        let mesh_idx = meshes_json.len();
        meshes_json.push(format!(
            "{{\"name\":\"{}\",\"primitives\":[{{\"attributes\":{{\"POSITION\":{pos_acc},\"NORMAL\":{nrm_acc},\"TEXCOORD_0\":{uv_acc},\"COLOR_0\":{col_acc}}},\"material\":{mat_idx},\"mode\":4}}]}}",
            json_escape(&m.name)
        ));

        let node_idx = nodes_json.len();
        nodes_json.push(format!(
            "{{\"name\":\"{}\",\"mesh\":{mesh_idx}}}",
            json_escape(&m.name)
        ));
        node_idx
    };

    for (piece_idx_opt, m) in &meshes {
        total_tris += m.triangle_count();
        let pid = piece_idx_opt.unwrap_or(0);
        let rgb = piece_colors.get(pid).copied().unwrap_or([180, 140, 100]);
        let mat_json = if let Some((ref tex_indices, tint)) = wood_info {
            let tex_idx = tex_indices[pid % tex_indices.len()];
            let r = 1.0 + (srgb_to_linear(rgb[0]) - 1.0) * tint;
            let g = 1.0 + (srgb_to_linear(rgb[1]) - 1.0) * tint;
            let b = 1.0 + (srgb_to_linear(rgb[2]) - 1.0) * tint;
            format!(
                "{{\"name\":\"Mat_{}\",\"pbrMetallicRoughness\":{{\"baseColorTexture\":{{\"index\":{tex_idx}}},\"baseColorFactor\":[{r:.4},{g:.4},{b:.4},1.0],\"metallicFactor\":0.0,\"roughnessFactor\":{:.2}}}}}",
                json_escape(&m.name),
                opts.preset.wood_roughness()
            )
        } else {
            let r = srgb_to_linear(rgb[0]);
            let g = srgb_to_linear(rgb[1]);
            let b = srgb_to_linear(rgb[2]);
            format!(
                "{{\"name\":\"Mat_{}\",\"pbrMetallicRoughness\":{{\"baseColorFactor\":[{r:.4},{g:.4},{b:.4},1.0],\"metallicFactor\":0.0,\"roughnessFactor\":{:.2}}}}}",
                json_escape(&m.name),
                opts.preset.solid_roughness()
            )
        };
        let node_idx = push_mesh_node(
            &mut bin,
            &mut meshes_json,
            &mut materials_json,
            &mut nodes_json,
            m,
            mat_json,
        );
        root_children.push(node_idx);
        if let Some(pidx) = *piece_idx_opt {
            if pidx < MAX_PIECES {
                piece_node_map[pidx] = Some(node_idx);
            }
        }
    }

    if let Some(ref cg) = cage_mesh {
        total_tris += cg.triangle_count();
        let r = srgb_to_linear(cage_color[0]);
        let g = srgb_to_linear(cage_color[1]);
        let b = srgb_to_linear(cage_color[2]);
        let mat_json = format!(
            "{{\"name\":\"Mat_{}\",\"pbrMetallicRoughness\":{{\"baseColorFactor\":[{r:.4},{g:.4},{b:.4},1.0],\"metallicFactor\":0.05,\"roughnessFactor\":0.55}}}}",
            json_escape(&cg.name)
        );
        let node_idx = push_mesh_node(
            &mut bin,
            &mut meshes_json,
            &mut materials_json,
            &mut nodes_json,
            cg,
            mat_json,
        );
        root_children.push(node_idx);
    }

    // Build optional animation clip + camera node.
    let mut cameras_json = Vec::new();
    let mut animations_json = Vec::new();
    let mut animation_samples = 0usize;
    let mut has_camera_anim = false;

    let build_clip = |clip_name: &str,
                      samples: &[GltfTimelineSample],
                      sol_ref: &PuzzleSolution,
                      hide_removed: bool,
                      camera_node_idx: Option<usize>,
                      bin: &mut BinBuilder|
     -> Option<String> {
        if samples.len() < 2 {
            return None;
        }
        let mut times: Vec<f32> = Vec::with_capacity(samples.len());
        let mut piece_trans: [Vec<f32>; MAX_PIECES] = std::array::from_fn(|_| Vec::new());
        let mut piece_scale: [Vec<f32>; MAX_PIECES] = std::array::from_fn(|_| Vec::new());
        let mut piece_moved = [false; MAX_PIECES];
        let mut piece_scaled = [false; MAX_PIECES];

        let mut cam_trans: Vec<f32> = Vec::new();
        let mut cam_rot: Vec<f32> = Vec::new();
        let mut prev_q: Option<[f32; 4]> = None;

        for (s_idx, sample) in samples.iter().enumerate() {
            let t = if s_idx > 0 && sample.time <= times[s_idx - 1] {
                times[s_idx - 1] + 0.001
            } else {
                sample.time
            };
            times.push(t);
            let (offs, scs) = evaluate_solution_step(sol_ref, sample.step_progress, hide_removed);
            for p in 0..MAX_PIECES {
                if piece_node_map[p].is_none() {
                    continue;
                }
                let tr = [offs[p][0] * voxel_m, offs[p][1] * voxel_m, offs[p][2] * voxel_m];
                let sc = scs[p];
                if tr[0].abs() > 1e-6 || tr[1].abs() > 1e-6 || tr[2].abs() > 1e-6 {
                    piece_moved[p] = true;
                }
                if (sc - 1.0).abs() > 1e-5 {
                    piece_scaled[p] = true;
                }
                piece_trans[p].extend_from_slice(&tr);
                piece_scale[p].extend_from_slice(&[sc, sc, sc]);
            }
            if camera_node_idx.is_some() {
                if let Some(cam) = sample.camera {
                    cam_trans.extend_from_slice(&[
                        cam.position[0] * voxel_m,
                        cam.position[1] * voxel_m,
                        cam.position[2] * voxel_m,
                    ]);
                    let mut q = cam.rotation_xyzw;
                    let qlen = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
                    if qlen > 1e-6 {
                        for c in &mut q {
                            *c /= qlen;
                        }
                    } else {
                        q = [0.0, 0.0, 0.0, 1.0];
                    }
                    if let Some(pq) = prev_q {
                        let dot = pq[0] * q[0] + pq[1] * q[1] + pq[2] * q[2] + pq[3] * q[3];
                        if dot < 0.0 {
                            q = [-q[0], -q[1], -q[2], -q[3]];
                        }
                    }
                    prev_q = Some(q);
                    cam_rot.extend_from_slice(&q);
                }
            }
        }

        let time_acc = bin.push_f32_accessor(&times, "SCALAR", 1, None, true);
        let mut samplers_arr = Vec::new();
        let mut channels_arr = Vec::new();

        for p in 0..MAX_PIECES {
            let Some(node_idx) = piece_node_map[p] else {
                continue;
            };
            if piece_moved[p] {
                let out_acc = bin.push_f32_accessor(&piece_trans[p], "VEC3", 3, None, false);
                let samp_idx = samplers_arr.len();
                samplers_arr.push(format!(
                    "{{\"input\":{time_acc},\"interpolation\":\"LINEAR\",\"output\":{out_acc}}}"
                ));
                channels_arr.push(format!(
                    "{{\"sampler\":{samp_idx},\"target\":{{\"node\":{node_idx},\"path\":\"translation\"}}}}"
                ));
            }
            if piece_scaled[p] {
                let out_acc = bin.push_f32_accessor(&piece_scale[p], "VEC3", 3, None, false);
                let samp_idx = samplers_arr.len();
                samplers_arr.push(format!(
                    "{{\"input\":{time_acc},\"interpolation\":\"LINEAR\",\"output\":{out_acc}}}"
                ));
                channels_arr.push(format!(
                    "{{\"sampler\":{samp_idx},\"target\":{{\"node\":{node_idx},\"path\":\"scale\"}}}}"
                ));
            }
        }

        if let Some(cam_node) = camera_node_idx {
            if cam_trans.len() == times.len() * 3 && cam_rot.len() == times.len() * 4 {
                let pos_acc = bin.push_f32_accessor(&cam_trans, "VEC3", 3, None, false);
                let s_pos = samplers_arr.len();
                samplers_arr.push(format!(
                    "{{\"input\":{time_acc},\"interpolation\":\"LINEAR\",\"output\":{pos_acc}}}"
                ));
                channels_arr.push(format!(
                    "{{\"sampler\":{s_pos},\"target\":{{\"node\":{cam_node},\"path\":\"translation\"}}}}"
                ));

                let rot_acc = bin.push_f32_accessor(&cam_rot, "VEC4", 4, None, false);
                let s_rot = samplers_arr.len();
                samplers_arr.push(format!(
                    "{{\"input\":{time_acc},\"interpolation\":\"LINEAR\",\"output\":{rot_acc}}}"
                ));
                channels_arr.push(format!(
                    "{{\"sampler\":{s_rot},\"target\":{{\"node\":{cam_node},\"path\":\"rotation\"}}}}"
                ));
            }
        }

        if channels_arr.is_empty() {
            return None;
        }
        Some(format!(
            "{{\"name\":\"{}\",\"channels\":[{}],\"samplers\":[{}]}}",
            json_escape(clip_name),
            channels_arr.join(","),
            samplers_arr.join(",")
        ))
    };

    if let Some(sol_ref) = sol {
        match &opts.animation {
            GltfAnimationSpec::None => {}
            GltfAnimationSpec::Disassembly {
                seconds_per_step,
                fps,
                smooth_ease,
                hide_removed_pieces,
                ..
            } => {
                let max_step = sol_ref.positions.len().saturating_sub(1);
                if max_step >= 1 {
                    let sps = seconds_per_step.clamp(0.1, 10.0);
                    let total_dur = max_step as f32 * sps;
                    let rate = (*fps).clamp(5, 60) as f32;
                    let count = ((total_dur * rate).ceil() as usize).max(2);
                    let mut samples = Vec::with_capacity(count + 1);
                    for i in 0..=count {
                        let t = total_dur * (i as f32 / count as f32);
                        let raw_step = (t / sps).clamp(0.0, max_step as f32);
                        let step_progress = if *smooth_ease {
                            let s0 = raw_step.floor();
                            let f = raw_step - s0;
                            (s0 + ease_in_out(f)).clamp(0.0, max_step as f32)
                        } else {
                            raw_step
                        };
                        samples.push(GltfTimelineSample {
                            time: t,
                            step_progress,
                            camera: None,
                        });
                    }
                    animation_samples = samples.len();
                    if let Some(anim_json) = build_clip(
                        "Disassembly",
                        &samples,
                        sol_ref,
                        *hide_removed_pieces,
                        None,
                        &mut bin,
                    ) {
                        animations_json.push(anim_json);
                    }
                }
            }
            GltfAnimationSpec::Movie {
                clip_name,
                samples,
                include_camera,
                fov_y_rad,
                hide_removed_pieces,
                ..
            } => {
                let cam_node_idx = if *include_camera
                    && samples.iter().all(|s| s.camera.is_some())
                    && !samples.is_empty()
                {
                    let cam_idx = cameras_json.len();
                    cameras_json.push(format!(
                        "{{\"name\":\"{}\",\"type\":\"perspective\",\"perspective\":{{\"yfov\":{:.5},\"znear\":0.005,\"zfar\":1000.0}}}}",
                        json_escape(opts.preset.camera_name()),
                        fov_y_rad.clamp(0.2, 2.2)
                    ));
                    let c0 = samples[0].camera.unwrap();
                    let n_idx = nodes_json.len();
                    nodes_json.push(format!(
                        "{{\"name\":\"{}\",\"camera\":{cam_idx},\"translation\":[{:.6},{:.6},{:.6}],\"rotation\":[{:.6},{:.6},{:.6},{:.6}]}}",
                        json_escape(opts.preset.camera_name()),
                        c0.position[0] * voxel_m,
                        c0.position[1] * voxel_m,
                        c0.position[2] * voxel_m,
                        c0.rotation_xyzw[0],
                        c0.rotation_xyzw[1],
                        c0.rotation_xyzw[2],
                        c0.rotation_xyzw[3],
                    ));
                    root_children.push(n_idx);
                    has_camera_anim = true;
                    Some(n_idx)
                } else {
                    None
                };

                animation_samples = samples.len();
                if let Some(anim_json) = build_clip(
                    clip_name,
                    samples,
                    sol_ref,
                    *hide_removed_pieces,
                    cam_node_idx,
                    &mut bin,
                ) {
                    animations_json.push(anim_json);
                }
            }
        }
    }

    let root_node_idx = nodes_json.len();
    let children_str = root_children
        .iter()
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",");
    nodes_json.push(format!(
        "{{\"name\":\"{}\",\"children\":[{children_str}]}}",
        json_escape(opts.preset.root_name())
    ));

    bin.align4();
    let bin_len = bin.data.len();

    let mut json = String::with_capacity(4096);
    let _ = write!(
        json,
        "{{\"asset\":{{\"version\":\"2.0\",\"generator\":\"PuzzleSolver3D ({})\"}},\
         \"scene\":0,\"scenes\":[{{\"nodes\":[{root_node_idx}]}}],\
         \"nodes\":[{}],\
         \"meshes\":[{}],\
         \"materials\":[{}],\
         \"buffers\":[{{\"byteLength\":{bin_len}}}],\
         \"bufferViews\":[{}],\
         \"accessors\":[{}]",
        opts.preset.label(),
        nodes_json.join(","),
        meshes_json.join(","),
        materials_json.join(","),
        bin.views.join(","),
        bin.accessors.join(","),
    );
    if !images_json.is_empty() {
        let _ = write!(
            json,
            ",\"images\":[{}],\"samplers\":[{}],\"textures\":[{}]",
            images_json.join(","),
            samplers_json.join(","),
            textures_json.join(","),
        );
    }
    if !cameras_json.is_empty() {
        let _ = write!(json, ",\"cameras\":[{}]", cameras_json.join(","));
    }
    if !animations_json.is_empty() {
        let _ = write!(json, ",\"animations\":[{}]", animations_json.join(","));
    }
    json.push('}');

    // Pad JSON chunk with ASCII spaces to 4-byte boundary.
    let mut json_bytes = json.into_bytes();
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.data.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());

    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json_bytes);

    glb.extend_from_slice(&(bin.data.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin.data);

    Ok((
        glb,
        GltfExportStats {
            mesh_count: meshes.len() + cage_mesh.is_some() as usize,
            triangle_count: total_tris,
            animation_samples,
            has_camera_anim,
            bytes_len: total_len,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use puzzlesolver_core::{solve_puzzle, VoxelGrid};

    fn parse_glb_json(glb: &[u8]) -> String {
        assert!(glb.len() >= 20);
        assert_eq!(&glb[0..4], b"glTF");
        assert_eq!(u32::from_le_bytes(glb[4..8].try_into().unwrap()), 2);
        assert_eq!(
            u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize,
            glb.len()
        );
        let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        assert_eq!(json_len % 4, 0);
        assert_eq!(&glb[16..20], b"JSON");
        let bin_hdr = 20 + json_len;
        let bin_len = u32::from_le_bytes(glb[bin_hdr..bin_hdr + 4].try_into().unwrap()) as usize;
        assert_eq!(bin_len % 4, 0);
        assert_eq!(&glb[bin_hdr + 4..bin_hdr + 8], b"BIN\0");
        assert_eq!(bin_hdr + 8 + bin_len, glb.len());
        String::from_utf8(glb[20..20 + json_len].to_vec()).unwrap()
    }

    fn make_simple_solved_puzzle() -> Puzzle {
        let mut p = Puzzle::new();
        p.result = VoxelGrid::new(Int3D::new(2, 1, 1));
        p.result.set(0, 0, 0, 1);
        p.result.set(1, 0, 0, 1);
        let mut a = VoxelGrid::new(Int3D::new(1, 1, 1));
        a.set(0, 0, 0, 1);
        let mut b = VoxelGrid::new(Int3D::new(1, 1, 1));
        b.set(0, 0, 0, 1);
        p.pieces.push(a);
        p.pieces.push(b);
        let report = solve_puzzle(&p).unwrap();
        p.solutions = report.solutions;
        assert!(!p.solutions.is_empty());
        p
    }

    #[test]
    fn glb_exports_valid_blender_disassembly_with_embedded_texture() {
        let p = make_simple_solved_puzzle();
        let fake_png = b"\x89PNG\r\n\x1a\nfake";
        let (glb, stats) = export_puzzle_glb(
            &p,
            &GltfExportOptions {
                preset: GltfTargetPreset::Blender,
                voxel_size_mm: 15.0,
                margin_mm: 0.05,
                chamfer_mm: 0.4,
                solid_pieces: true,
                include_cage: false,
                solution_index: Some(0),
                materials: GltfMaterialSpec::WoodTextures {
                    wood_pngs: &[("Oak", fake_png)],
                    single_wood_index: Some(0),
                    tint_amount: 0.25,
                    piece_colors: &[[200, 80, 80], [80, 180, 80]],
                    cage_color: [160, 160, 160],
                },
                animation: GltfAnimationSpec::Disassembly {
                    solution_index: 0,
                    seconds_per_step: 1.0,
                    fps: 15,
                    smooth_ease: true,
                    hide_removed_pieces: false,
                },
            },
        )
        .unwrap();

        let json = parse_glb_json(&glb);
        assert!(json.contains("\"asset\":{\"version\":\"2.0\""));
        assert!(json.contains("\"images\""));
        assert!(json.contains("\"textures\""));
        assert!(json.contains("\"animations\""));
        assert!(json.contains("\"channels\""));
        assert!(json.contains("\"samplers\""));
        assert_eq!(stats.mesh_count, 2);
        assert!(stats.animation_samples >= 2);
    }

    #[test]
    fn glb_exports_valid_unreal_movie_with_camera_animation() {
        let p = make_simple_solved_puzzle();
        let samples = vec![
            GltfTimelineSample {
                time: 0.0,
                step_progress: 0.0,
                camera: Some(GltfCameraSample {
                    position: [0.0, 2.0, 6.0],
                    rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
                }),
            },
            GltfTimelineSample {
                time: 1.0,
                step_progress: 1.0,
                camera: Some(GltfCameraSample {
                    position: [4.0, 2.0, 4.0],
                    rotation_xyzw: [0.0, 0.3826834, 0.0, 0.9238795],
                }),
            },
        ];
        let (glb, stats) = export_puzzle_glb(
            &p,
            &GltfExportOptions {
                preset: GltfTargetPreset::UnrealEngine,
                voxel_size_mm: 20.0,
                margin_mm: 0.0,
                chamfer_mm: 0.3,
                solid_pieces: true,
                include_cage: false,
                solution_index: Some(0),
                materials: GltfMaterialSpec::SolidColors {
                    piece_colors: &[[200, 80, 80], [80, 180, 80]],
                    cage_color: [160, 160, 160],
                },
                animation: GltfAnimationSpec::Movie {
                    solution_index: 0,
                    clip_name: "Showcase".to_string(),
                    samples,
                    include_camera: true,
                    fov_y_rad: 0.78,
                    hide_removed_pieces: true,
                },
            },
        )
        .unwrap();

        let json = parse_glb_json(&glb);
        assert!(json.contains("\"SM_Piece_01\""));
        assert!(json.contains("\"CineCamera\""));
        assert!(json.contains("\"cameras\""));
        assert!(json.contains("\"Showcase\""));
        assert!(json.contains("\"rotation\""));
        assert!(stats.has_camera_anim);
    }
}
