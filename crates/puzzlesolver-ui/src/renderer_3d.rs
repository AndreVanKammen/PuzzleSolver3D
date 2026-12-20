use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Mutex;

use eframe::egui::{self, Sense, Vec2};
use eframe::egui_glow;
use eframe::glow::{self, HasContext};
use puzzlesolver_core::{VoxelGrid, MAX_PIECES};
use three_d::{
    degrees, vec2, vec3, AmbientLight, Blend, Camera, ClearState, ColorMaterial, Context,
    CpuMaterial, CpuMesh, CpuTexture, Cull, DepthTest, DirectionalLight, InnerSpace, InstancedMesh,
    Instances, Mat4, PhysicalMaterial, RenderStates, RenderTarget, ScissorBox, Srgba, Texture2DRef,
    TextureData, Vec3, Viewport, WriteMask,
};

use crate::palette::piece_color;
use crate::samples::WOOD_TEXTURES;

#[derive(Clone, Debug)]
pub struct VoxelRenderOptions {
    /// `None` = solid piece colors, `Some(i)` = index into `WOOD_TEXTURES`.
    pub wood_texture_idx: Option<usize>,
    pub tint_wood_with_piece_color: bool,
    pub show_edges: bool,
    pub show_result_overlay: bool,
    pub open_gap: bool,
    pub exploded: f32,
    pub checkered: bool,
    pub piece_visible: [bool; MAX_PIECES],
    pub highlight_piece: Option<u8>,
}

impl Default for VoxelRenderOptions {
    fn default() -> Self {
        Self {
            wood_texture_idx: None,
            tint_wood_with_piece_color: true,
            show_edges: true,
            show_result_overlay: false,
            open_gap: false,
            exploded: 0.0,
            checkered: true,
            piece_visible: [true; MAX_PIECES],
            highlight_piece: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct RenderSceneData {
    pub grid: VoxelGrid,
    /// Optional target Result volume rendered as a subtle wireframe ghost using the exact same
    /// centering offset as `grid` (used only when the user enables "Show Target" in Solve/Play).
    pub result_overlay: Option<VoxelGrid>,
    /// Per-piece (0-based) world offset in voxel units (supports smooth animation interpolation).
    pub piece_offsets: [Vec3; MAX_PIECES],
    pub options: VoxelRenderOptions,
}

impl Default for RenderSceneData {
    fn default() -> Self {
        Self {
            grid: VoxelGrid::default(),
            result_overlay: None,
            piece_offsets: [Vec3::new(0.0, 0.0, 0.0); MAX_PIECES],
            options: VoxelRenderOptions::default(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct OrbitCamera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: Vec3,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            yaw: 0.65,
            pitch: 0.45,
            distance: 14.0,
            target: vec3(0.0, 0.0, 0.0),
        }
    }
}

impl OrbitCamera {
    pub fn reset_for_grid(&mut self, grid: &VoxelGrid) {
        let m = grid.max.x.max(grid.max.y).max(grid.max.z).max(2) as f32;
        self.yaw = 0.65;
        self.pitch = 0.45;
        self.distance = m * 2.3 + 2.0;
        self.target = vec3(0.0, 0.0, 0.0);
    }

    pub fn position(&self) -> Vec3 {
        let cp = self.pitch.cos();
        let sp = self.pitch.sin();
        let cy = self.yaw.cos();
        let sy = self.yaw.sin();
        self.target + vec3(cp * sy, sp, cp * cy) * self.distance
    }
}

pub struct ThreeDRenderer {
    context: Context,
    wood_textures: Vec<Texture2DRef>,
    chamfer_mesh: CpuMesh,
    wire_mesh: CpuMesh,
}

impl ThreeDRenderer {
    pub fn new(gl: &Arc<glow::Context>) -> Self {
        let context = Context::from_gl_context(gl.clone())
            .expect("failed to initialize three-d context from glow");

        let wood_textures = WOOD_TEXTURES
            .iter()
            .filter_map(|asset| decode_png_to_texture(&context, asset.png_bytes))
            .collect();

        let chamfer_mesh = build_chamfered_cube_mesh(0.5, 0.06);
        let wire_mesh = build_wire_cube_mesh(0.502);

        Self {
            context,
            wood_textures,
            chamfer_mesh,
            wire_mesh,
        }
    }

    pub fn paint(
        &self,
        gl: &glow::Context,
        screen_size_px: [u32; 2],
        viewport: Viewport,
        scissor: ScissorBox,
        scene: &RenderSceneData,
        cam_state: &OrbitCamera,
    ) {
        // Save/configure critical GL state so three-d renders with CCW winding and proper depth.
        let (prev_depth_test, prev_cull_face, prev_blend, prev_scissor_test) = unsafe {
            let dt = gl.is_enabled(glow::DEPTH_TEST);
            let cf = gl.is_enabled(glow::CULL_FACE);
            let bl = gl.is_enabled(glow::BLEND);
            let st = gl.is_enabled(glow::SCISSOR_TEST);
            gl.front_face(glow::CCW);
            gl.depth_mask(true);
            gl.color_mask(true, true, true, true);
            (dt, cf, bl, st)
        };

        let target = RenderTarget::screen(
            &self.context,
            screen_size_px[0].max(1),
            screen_size_px[1].max(1),
        );

        let camera = Camera::new_perspective(
            viewport,
            cam_state.position(),
            cam_state.target,
            vec3(0.0, 1.0, 0.0),
            degrees(42.0),
            0.1,
            500.0,
        );

        // Explicitly clear BOTH color and depth (depth = 1.0) inside the viewport scissor box.
        if scissor.width == 0 || scissor.height == 0 {
            return;
        }
        let clear = ClearState::color_and_depth(0.075, 0.082, 0.105, 1.0, 1.0);
        target.clear_partially(scissor, clear);

        if scene.grid.max.x > 0 && scene.grid.max.y > 0 && scene.grid.max.z > 0 {
            self.render_scene(&target, scissor, &camera, scene);
        }

        // Restore GL state expected by egui_glow.
        unsafe {
            gl.depth_mask(true);
            gl.color_mask(true, true, true, true);
            gl.front_face(glow::CCW);
            if prev_depth_test {
                gl.enable(glow::DEPTH_TEST);
            } else {
                gl.disable(glow::DEPTH_TEST);
            }
            if prev_cull_face {
                gl.enable(glow::CULL_FACE);
            } else {
                gl.disable(glow::CULL_FACE);
            }
            if prev_blend {
                gl.enable(glow::BLEND);
            } else {
                gl.disable(glow::BLEND);
            }
            if prev_scissor_test {
                gl.enable(glow::SCISSOR_TEST);
            } else {
                gl.disable(glow::SCISSOR_TEST);
            }
        }
    }

    fn render_scene(
        &self,
        target: &RenderTarget<'_>,
        scissor: ScissorBox,
        camera: &Camera,
        scene: &RenderSceneData,
    ) {
        // Use a single shared centering origin for both the solved pieces and any optional
        // target Result overlay so everything sits centered around (0, 0, 0).
        let center_max = if let Some(ref res) = scene.result_overlay {
            if res.max.x > 0 && res.max.y > 0 && res.max.z > 0 {
                res.max
            } else {
                scene.grid.max
            }
        } else {
            scene.grid.max
        };
        let half_x = (center_max.x as f32 - 1.0) * 0.5;
        let half_y = (center_max.y as f32 - 1.0) * 0.5;
        let half_z = (center_max.z as f32 - 1.0) * 0.5;

        // Compute per-piece centroids for Exploded View (ignoring exited pieces at |offset| >= 30).
        let mut piece_sum = [vec3(0.0, 0.0, 0.0); MAX_PIECES];
        let mut piece_cnt = [0usize; MAX_PIECES];

        for z in 0..scene.grid.max.z {
            for y in 0..scene.grid.max.y {
                for x in 0..scene.grid.max.x {
                    let v = scene.grid.get(x, y, z);
                    if v >= 1 && (v as usize) <= MAX_PIECES {
                        let idx = (v - 1) as usize;
                        // Match Section 4.1 axis conversion: (x, -y, -z)
                        let wp = vec3(x as f32 - half_x, -(y as f32 - half_y), -(z as f32 - half_z));
                        piece_sum[idx] += wp;
                        piece_cnt[idx] += 1;
                    }
                }
            }
        }

        let mut explode_offset = [vec3(0.0, 0.0, 0.0); MAX_PIECES];
        if scene.options.exploded > 0.001 {
            let max_dim = center_max.x.max(center_max.y).max(center_max.z) as f32;
            for i in 0..MAX_PIECES {
                let o = scene.piece_offsets[i];
                let exited = o.x.abs() >= 30.0 || o.y.abs() >= 30.0 || o.z.abs() >= 30.0;
                if piece_cnt[i] > 0 && !exited {
                    let c = piece_sum[i] / (piece_cnt[i] as f32);
                    explode_offset[i] = c * (scene.options.exploded * (0.6 + max_dim * 0.06));
                }
            }
        }

        let scale = if scene.options.open_gap { 0.80 } else { 0.995 };
        let scale_mat = Mat4::from_scale(scale);

        let mut solid_transforms = Vec::new();
        let mut solid_colors = Vec::new();
        let mut opaque_edge_transforms = Vec::new();
        let mut opaque_edge_colors = Vec::new();
        let mut ghost_edge_transforms = Vec::new();
        let mut ghost_edge_colors = Vec::new();

        for z in 0..scene.grid.max.z {
            for y in 0..scene.grid.max.y {
                for x in 0..scene.grid.max.x {
                    let v = scene.grid.get(x, y, z);
                    // Only render real piece voxels (1..=MAX_PIECES); skip empty (0),
                    // reachability sentinel (123), and out-of-result sentinel (255).
                    if v == 0 || (v as usize) > MAX_PIECES {
                        continue;
                    }
                    let idx = (v - 1) as usize;
                    let visible = scene.options.piece_visible[idx];

                    let o = scene.piece_offsets[idx];
                    let anim = vec3(o.x, -o.y, -o.z);
                    let exp = explode_offset[idx];

                    let wp = vec3(x as f32 - half_x, -(y as f32 - half_y), -(z as f32 - half_z))
                        + anim
                        + exp;
                    let transform = Mat4::from_translation(wp) * scale_mat;

                    let base = piece_color(v);
                    let mut rgb = [base.r(), base.g(), base.b()];

                    if scene.options.checkered && ((x + y + z) & 1) == 1 {
                        rgb = [
                            rgb[0].saturating_sub(18),
                            rgb[1].saturating_sub(18),
                            rgb[2].saturating_sub(18),
                        ];
                    }

                    if let Some(hl) = scene.options.highlight_piece {
                        if v == hl {
                            rgb = [
                                rgb[0].saturating_add(45),
                                rgb[1].saturating_add(45),
                                rgb[2].saturating_add(45),
                            ];
                        }
                    }

                    if visible {
                        solid_transforms.push(transform);
                        solid_colors.push(Srgba::new(rgb[0], rgb[1], rgb[2], 255));
                        if scene.options.show_edges {
                            opaque_edge_transforms.push(Mat4::from_translation(wp) * Mat4::from_scale(scale));
                            opaque_edge_colors.push(Srgba::new(15, 16, 20, 255));
                        }
                    } else {
                        // Explicitly hidden pieces render as subtle translucent wireframe ghosts.
                        ghost_edge_transforms.push(Mat4::from_translation(wp) * Mat4::from_scale(scale));
                        ghost_edge_colors.push(Srgba::new(rgb[0], rgb[1], rgb[2], 95));
                    }
                }
            }
        }

        // Optional subtle target Result wireframe overlay (shares exact centering offset).
        if scene.options.show_result_overlay {
            if let Some(ref res) = scene.result_overlay {
                for z in 0..res.max.z {
                    for y in 0..res.max.y {
                        for x in 0..res.max.x {
                            if res.get(x, y, z) == 0 {
                                continue;
                            }
                            let wp = vec3(x as f32 - half_x, -(y as f32 - half_y), -(z as f32 - half_z));
                            ghost_edge_transforms.push(Mat4::from_translation(wp) * Mat4::from_scale(1.0));
                            ghost_edge_colors.push(Srgba::new(120, 200, 140, 70));
                        }
                    }
                }
            }
        }

        let ambient = AmbientLight::new(&self.context, 0.42, Srgba::WHITE);
        let key_light = DirectionalLight::new(&self.context, 1.35, Srgba::WHITE, vec3(-0.6, -1.0, -0.7));
        let fill_light = DirectionalLight::new(
            &self.context,
            0.55,
            Srgba::new(220, 232, 255, 255),
            vec3(0.7, 0.3, 0.8),
        );

        let opaque_states = RenderStates {
            write_mask: WriteMask::COLOR_AND_DEPTH,
            depth_test: DepthTest::Less,
            cull: Cull::Back,
            blend: Blend::Disabled,
        };

        // Pass 1: Opaque chamfered solid voxel blocks (writes color + depth).
        if !solid_transforms.is_empty() {
            let mat = CpuMaterial {
                albedo: Srgba::WHITE,
                roughness: 0.58,
                metallic: 0.04,
                ..Default::default()
            };

            let use_tex = scene
                .options
                .wood_texture_idx
                .and_then(|i| self.wood_textures.get(i));

            let instances = Instances {
                transformations: solid_transforms,
                colors: if use_tex.is_some() && !scene.options.tint_wood_with_piece_color {
                    None
                } else {
                    Some(solid_colors)
                },
                ..Default::default()
            };

            let mut phys = PhysicalMaterial::new_opaque(&self.context, &mat);
            if let Some(tex) = use_tex {
                phys.albedo_texture = Some(tex.clone());
            }
            phys.render_states = opaque_states;

            let mesh = InstancedMesh::new(&self.context, &instances, &self.chamfer_mesh);
            target.render_partially_with_material(
                scissor,
                &phys,
                camera,
                [&mesh],
                &[&ambient, &key_light, &fill_light],
            );
        }

        // Pass 2: Opaque edge outlines on visible solid blocks (depth-tested LessOrEqual).
        if !opaque_edge_transforms.is_empty() {
            let instances = Instances {
                transformations: opaque_edge_transforms,
                colors: Some(opaque_edge_colors),
                ..Default::default()
            };
            let mut cmat = ColorMaterial::new_opaque(
                &self.context,
                &CpuMaterial {
                    albedo: Srgba::WHITE,
                    ..Default::default()
                },
            );
            cmat.render_states = RenderStates {
                write_mask: WriteMask::COLOR_AND_DEPTH,
                depth_test: DepthTest::LessOrEqual,
                cull: Cull::Back,
                blend: Blend::Disabled,
            };
            let mesh = InstancedMesh::new(&self.context, &instances, &self.wire_mesh);
            target.render_partially_with_material(scissor, &cmat, camera, [&mesh], &[]);
        }

        // Pass 3: Translucent ghost wireframes (explicitly hidden pieces / optional target overlay).
        if !ghost_edge_transforms.is_empty() {
            let instances = Instances {
                transformations: ghost_edge_transforms,
                colors: Some(ghost_edge_colors),
                ..Default::default()
            };
            let mut cmat = ColorMaterial::new_transparent(
                &self.context,
                &CpuMaterial {
                    albedo: Srgba::WHITE,
                    ..Default::default()
                },
            );
            cmat.render_states = RenderStates {
                write_mask: WriteMask::COLOR,
                depth_test: DepthTest::LessOrEqual,
                cull: Cull::Back,
                blend: Blend::TRANSPARENCY,
            };
            let mesh = InstancedMesh::new(&self.context, &instances, &self.wire_mesh);
            target.render_partially_with_material(scissor, &cmat, camera, [&mesh], &[]);
        }
    }
}

fn intersect_scissor(
    vp: &egui::epaint::ViewportInPixels,
    clip: &egui::epaint::ViewportInPixels,
) -> ScissorBox {
    let x0 = vp.left_px.max(clip.left_px);
    let y0 = vp.from_bottom_px.max(clip.from_bottom_px);
    let x1 = (vp.left_px + vp.width_px).min(clip.left_px + clip.width_px);
    let y1 = (vp.from_bottom_px + vp.height_px).min(clip.from_bottom_px + clip.height_px);
    if x1 <= x0 || y1 <= y0 {
        return ScissorBox {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        };
    }
    ScissorBox {
        x: x0,
        y: y0,
        width: (x1 - x0) as u32,
        height: (y1 - y0) as u32,
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub struct SharedRenderer(Arc<Mutex<ThreeDRenderer>>);

#[cfg(not(target_arch = "wasm32"))]
impl SharedRenderer {
    pub fn new(gl: &Arc<glow::Context>) -> Self {
        Self(Arc::new(Mutex::new(ThreeDRenderer::new(gl))))
    }

    pub fn make_callback(&self, scene: RenderSceneData, cam_snapshot: OrbitCamera) -> egui_glow::CallbackFn {
        let renderer = self.0.clone();
        egui_glow::CallbackFn::new(move |info, painter| {
            let vp = info.viewport_in_pixels();
            let clip = info.clip_rect_in_pixels();
            let viewport = Viewport {
                x: vp.left_px,
                y: vp.from_bottom_px,
                width: vp.width_px.max(1) as u32,
                height: vp.height_px.max(1) as u32,
            };
            // IMPORTANT: intersect viewport with clip_rect so we never clear or draw over
            // sibling widgets in the same CentralPanel (like the 3D option bar at the top).
            let scissor = intersect_scissor(&vp, &clip);
            if scissor.width == 0 || scissor.height == 0 {
                return;
            }
            renderer.lock().unwrap().paint(
                painter.gl(),
                info.screen_size_px,
                viewport,
                scissor,
                &scene,
                &cam_snapshot,
            );
        })
    }
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static WASM_RENDERER: std::cell::RefCell<Option<ThreeDRenderer>> = const { std::cell::RefCell::new(None) };
}

#[cfg(target_arch = "wasm32")]
pub struct SharedRenderer;

#[cfg(target_arch = "wasm32")]
impl SharedRenderer {
    pub fn new(gl: &Arc<glow::Context>) -> Self {
        WASM_RENDERER.with(|cell| {
            *cell.borrow_mut() = Some(ThreeDRenderer::new(gl));
        });
        Self
    }

    pub fn make_callback(&self, scene: RenderSceneData, cam_snapshot: OrbitCamera) -> egui_glow::CallbackFn {
        egui_glow::CallbackFn::new(move |info, painter| {
            let vp = info.viewport_in_pixels();
            let clip = info.clip_rect_in_pixels();
            let viewport = Viewport {
                x: vp.left_px,
                y: vp.from_bottom_px,
                width: vp.width_px.max(1) as u32,
                height: vp.height_px.max(1) as u32,
            };
            let scissor = intersect_scissor(&vp, &clip);
            if scissor.width == 0 || scissor.height == 0 {
                return;
            }
            WASM_RENDERER.with(|cell| {
                let mut borrow = cell.borrow_mut();
                if borrow.is_none() {
                    *borrow = Some(ThreeDRenderer::new(painter.gl()));
                }
                if let Some(ref renderer) = *borrow {
                    renderer.paint(
                        painter.gl(),
                        info.screen_size_px,
                        viewport,
                        scissor,
                        &scene,
                        &cam_snapshot,
                    );
                }
            });
        })
    }
}

pub fn show_3d_viewport(
    ui: &mut egui::Ui,
    renderer: &SharedRenderer,
    scene: RenderSceneData,
    camera: &mut OrbitCamera,
    desired_size: Vec2,
) {
    let (rect, response) = ui.allocate_exact_size(desired_size, Sense::click_and_drag());

    // Orbit, pan, zoom controls
    let drag = response.drag_delta();
    if response.dragged_by(egui::PointerButton::Primary) {
        if ui.input(|i| i.modifiers.shift) {
            pan_camera(camera, drag);
        } else {
            camera.yaw -= drag.x * 0.008;
            camera.pitch = (camera.pitch + drag.y * 0.008).clamp(-1.48, 1.48);
        }
    } else if response.dragged_by(egui::PointerButton::Middle)
        || response.dragged_by(egui::PointerButton::Secondary)
    {
        pan_camera(camera, drag);
    }

    if response.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.1 {
            let factor = (1.0 - scroll * 0.002).clamp(0.75, 1.35);
            camera.distance = (camera.distance * factor).clamp(1.5, 120.0);
        }
    }

    if response.double_clicked() {
        camera.reset_for_grid(&scene.grid);
    }

    let callback = renderer.make_callback(scene, camera.clone());

    ui.painter().add(egui::PaintCallback {
        rect,
        callback: Arc::new(callback),
    });
}

fn pan_camera(camera: &mut OrbitCamera, drag: Vec2) {
    let scale = camera.distance * 0.0018;
    let right = vec3(camera.yaw.cos(), 0.0, -camera.yaw.sin());
    let up = vec3(0.0, 1.0, 0.0);
    camera.target -= right * (drag.x * scale);
    camera.target += up * (drag.y * scale);
}

fn decode_png_to_texture(context: &Context, png_bytes: &[u8]) -> Option<Texture2DRef> {
    let decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let raw = &buf[..info.buffer_size()];

    let data = match info.color_type {
        png::ColorType::Rgb => {
            let pixels = raw
                .chunks_exact(3)
                .map(|c| [c[0], c[1], c[2]])
                .collect::<Vec<_>>();
            TextureData::RgbU8(pixels)
        }
        png::ColorType::Rgba => {
            let pixels = raw
                .chunks_exact(4)
                .map(|c| [c[0], c[1], c[2], c[3]])
                .collect::<Vec<_>>();
            TextureData::RgbaU8(pixels)
        }
        _ => return None,
    };

    let cpu_tex = CpuTexture {
        name: String::new(),
        data,
        width: info.width,
        height: info.height,
        min_filter: three_d::Interpolation::Linear,
        mag_filter: three_d::Interpolation::Linear,
        mipmap: Some(three_d::Mipmap {
            max_levels: 4,
            max_ratio: 4,
            filter: three_d::Interpolation::Linear,
        }),
        wrap_s: three_d::Wrapping::Repeat,
        wrap_t: three_d::Wrapping::Repeat,
    };
    Some(Texture2DRef::from_cpu_texture(context, &cpu_tex))
}

/// Build a unit chamfered/beveled cube (`half = 0.5`, `chamfer = 0.06`) with flat faces,
/// 12 angled edge bevels, 8 corner triangles, outward normals, and wood-grain UVs.
fn build_chamfered_cube_mesh(half: f32, chamfer: f32) -> CpuMesh {
    let h = half;
    let b = half - chamfer;

    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();

    let mut push_quad = |p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, n: Vec3, uv: bool| {
        let n = n.normalize();
        for (p, t) in [
            (p0, vec2(0.0, 0.0)),
            (p1, vec2(1.0, 0.0)),
            (p2, vec2(1.0, 1.0)),
            (p0, vec2(0.0, 0.0)),
            (p2, vec2(1.0, 1.0)),
            (p3, vec2(0.0, 1.0)),
        ] {
            positions.push(p);
            normals.push(n);
            uvs.push(if uv { t } else { vec2(0.5, 0.5) });
        }
    };

    // 6 main flat faces (CCW outward winding)
    push_quad(vec3(-b, -b,  h), vec3( b, -b,  h), vec3( b,  b,  h), vec3(-b,  b,  h), vec3(0.0, 0.0, 1.0), true); // +Z
    push_quad(vec3( b, -b, -h), vec3(-b, -b, -h), vec3(-b,  b, -h), vec3( b,  b, -h), vec3(0.0, 0.0, -1.0), true); // -Z
    push_quad(vec3( h, -b,  b), vec3( h, -b, -b), vec3( h,  b, -b), vec3( h,  b,  b), vec3(1.0, 0.0, 0.0), true); // +X
    push_quad(vec3(-h, -b, -b), vec3(-h, -b,  b), vec3(-h,  b,  b), vec3(-h,  b, -b), vec3(-1.0, 0.0, 0.0), true); // -X
    push_quad(vec3(-b,  h,  b), vec3( b,  h,  b), vec3( b,  h, -b), vec3(-b,  h, -b), vec3(0.0, 1.0, 0.0), true); // +Y
    push_quad(vec3(-b, -h, -b), vec3( b, -h, -b), vec3( b, -h,  b), vec3(-b, -h,  b), vec3(0.0, -1.0, 0.0), true); // -Y

    // 12 edge bevels
    // Along X (±Y, ±Z)
    push_quad(vec3(-b,  b,  h), vec3( b,  b,  h), vec3( b,  h,  b), vec3(-b,  h,  b), vec3(0.0, 1.0, 1.0), false);
    push_quad(vec3(-b, -h,  b), vec3( b, -h,  b), vec3( b, -b,  h), vec3(-b, -b,  h), vec3(0.0, -1.0, 1.0), false);
    push_quad(vec3( b,  b, -h), vec3(-b,  b, -h), vec3(-b,  h, -b), vec3( b,  h, -b), vec3(0.0, 1.0, -1.0), false);
    push_quad(vec3( b, -h, -b), vec3(-b, -h, -b), vec3(-b, -b, -h), vec3( b, -b, -h), vec3(0.0, -1.0, -1.0), false);
    // Along Y (±X, ±Z)
    push_quad(vec3( b, -b,  h), vec3( h, -b,  b), vec3( h,  b,  b), vec3( b,  b,  h), vec3(1.0, 0.0, 1.0), false);
    push_quad(vec3(-h, -b,  b), vec3(-b, -b,  h), vec3(-b,  b,  h), vec3(-h,  b,  b), vec3(-1.0, 0.0, 1.0), false);
    push_quad(vec3( h, -b, -b), vec3( b, -b, -h), vec3( b,  b, -h), vec3( h,  b, -b), vec3(1.0, 0.0, -1.0), false);
    push_quad(vec3(-b, -b, -h), vec3(-h, -b, -b), vec3(-h,  b, -b), vec3(-b,  b, -h), vec3(-1.0, 0.0, -1.0), false);
    // Along Z (±X, ±Y)
    push_quad(vec3( h,  b,  b), vec3( h,  b, -b), vec3( b,  h, -b), vec3( b,  h,  b), vec3(1.0, 1.0, 0.0), false);
    push_quad(vec3(-b,  h,  b), vec3(-b,  h, -b), vec3(-h,  b, -b), vec3(-h,  b,  b), vec3(-1.0, 1.0, 0.0), false);
    push_quad(vec3( b, -h,  b), vec3( b, -h, -b), vec3( h, -b, -b), vec3( h, -b,  b), vec3(1.0, -1.0, 0.0), false);
    push_quad(vec3(-h, -b,  b), vec3(-h, -b, -b), vec3(-b, -h, -b), vec3(-b, -h,  b), vec3(-1.0, -1.0, 0.0), false);

    // 8 corner triangles
    let mut push_tri = |p0: Vec3, p1: Vec3, p2: Vec3, n: Vec3| {
        let n = n.normalize();
        for p in [p0, p1, p2] {
            positions.push(p);
            normals.push(n);
            uvs.push(vec2(0.5, 0.5));
        }
    };
    for sx in [-1.0f32, 1.0] {
        for sy in [-1.0f32, 1.0] {
            for sz in [-1.0f32, 1.0] {
                let px = vec3(sx * h, sy * b, sz * b);
                let py = vec3(sx * b, sy * h, sz * b);
                let pz = vec3(sx * b, sy * b, sz * h);
                let n = vec3(sx, sy, sz);
                if sx * sy * sz > 0.0 {
                    push_tri(px, py, pz, n);
                } else {
                    push_tri(px, pz, py, n);
                }
            }
        }
    }

    CpuMesh {
        positions: three_d::Positions::F32(positions),
        normals: Some(normals),
        uvs: Some(uvs),
        ..Default::default()
    }
}

/// Build a thin triangulated cube wireframe mesh for cross-platform OpenGL/WebGL2 compatibility
/// (works cleanly even where `glLineWidth` is locked to 1px).
fn build_wire_cube_mesh(half: f32) -> CpuMesh {
    let t = 0.014f32;
    let h = half;
    let mut positions = Vec::new();
    let mut normals = Vec::new();

    let mut add_bar = |center: Vec3, ext: Vec3| {
        let (ex, ey, ez) = (ext.x, ext.y, ext.z);
        let c = center;
        let corners = [
            c + vec3(-ex, -ey, -ez),
            c + vec3( ex, -ey, -ez),
            c + vec3( ex,  ey, -ez),
            c + vec3(-ex,  ey, -ez),
            c + vec3(-ex, -ey,  ez),
            c + vec3( ex, -ey,  ez),
            c + vec3( ex,  ey,  ez),
            c + vec3(-ex,  ey,  ez),
        ];
        let faces = [
            (4, 5, 6, 7, vec3(0.0, 0.0, 1.0)),
            (1, 0, 3, 2, vec3(0.0, 0.0, -1.0)),
            (5, 1, 2, 6, vec3(1.0, 0.0, 0.0)),
            (0, 4, 7, 3, vec3(-1.0, 0.0, 0.0)),
            (7, 6, 2, 3, vec3(0.0, 1.0, 0.0)),
            (0, 1, 5, 4, vec3(0.0, -1.0, 0.0)),
        ];
        for (a, b, c2, d, n) in faces {
            for idx in [a, b, c2, a, c2, d] {
                positions.push(corners[idx]);
                normals.push(n);
            }
        }
    };

    // 4 edges along X
    for sy in [-h, h] {
        for sz in [-h, h] {
            add_bar(vec3(0.0, sy, sz), vec3(h + t, t, t));
        }
    }
    // 4 edges along Y
    for sx in [-h, h] {
        for sz in [-h, h] {
            add_bar(vec3(sx, 0.0, sz), vec3(t, h + t, t));
        }
    }
    // 4 edges along Z
    for sx in [-h, h] {
        for sy in [-h, h] {
            add_bar(vec3(sx, sy, 0.0), vec3(t, t, h + t));
        }
    }

    CpuMesh {
        positions: three_d::Positions::F32(positions),
        normals: Some(normals),
        ..Default::default()
    }
}
