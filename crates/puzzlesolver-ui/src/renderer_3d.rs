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
    Instances, Mat4, Mesh, PhysicalMaterial, RenderStates, RenderTarget, ScissorBox, Srgba,
    Texture2DRef, TextureData, Vec2 as TdVec2, Vec3, Viewport, WriteMask,
};

use crate::palette::piece_color;
use crate::samples::WOOD_TEXTURES;

#[derive(Clone, Debug)]
pub struct VoxelRenderOptions {
    /// `None` = solid piece colors, `Some(i)` = index into `WOOD_TEXTURES`.
    pub wood_texture_idx: Option<usize>,
    pub tint_wood_with_piece_color: bool,
    pub show_edges: bool,
    /// When `true`, edges and chamfers appear only on outer boundaries of each piece.
    pub piece_edges_only: bool,
    /// Cast real-time directional shadows from the fixed world-space key light.
    pub shadows: bool,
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
            wood_texture_idx: Some(1), // Mahogany
            tint_wood_with_piece_color: false,
            show_edges: false,
            piece_edges_only: true,
            shadows: true,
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

#[cfg(not(target_arch = "wasm32"))]
const SHADOW_MAP_SIZE: u32 = 2048;
#[cfg(target_arch = "wasm32")]
const SHADOW_MAP_SIZE: u32 = 1024;

#[derive(Clone, PartialEq, Eq)]
struct PieceCacheKey {
    grid_max: puzzlesolver_core::Int3D,
    center_max: puzzlesolver_core::Int3D,
    grid_data: Vec<u8>,
    piece_edges_only: bool,
    show_edges: bool,
    open_gap: bool,
    checkered: bool,
    highlight_piece: Option<u8>,
    use_piece_colors: bool,
    /// When assembled, include neighboring visible pieces in baked vertex AO for tight contact shadows.
    contact_ao: bool,
    contact_ao_visible: [bool; MAX_PIECES],
}

#[derive(Clone, PartialEq, Eq)]
struct ShadowCacheKey {
    cache_key: PieceCacheKey,
    piece_visible: [bool; MAX_PIECES],
    translations_mm: [[i32; 3]; MAX_PIECES],
    /// Quantized key-light direction so viewer-fixed shadows update smoothly while rotating the puzzle.
    key_dir_mm: [i32; 3],
}

struct CachedPieceMeshes {
    /// Piece index `0..MAX_PIECES`
    piece_idx: usize,
    solid_mesh: Mesh,
    edge_mesh: Option<Mesh>,
    /// Precomputed centroid (in centered world coords) for Exploded View.
    centroid: Vec3,
    /// Representative piece color (for ghost wireframe when hidden).
    color: Srgba,
    /// Voxel-wise ghost wire positions (local world coords, scaled).
    ghost_transforms: Vec<Mat4>,
}

struct PieceMeshCache {
    key: PieceCacheKey,
    pieces: Vec<CachedPieceMeshes>,
}

pub struct ThreeDRenderer {
    context: Context,
    wood_textures: Vec<Texture2DRef>,
    wire_mesh: CpuMesh,
    cache: Option<PieceMeshCache>,
    // Fixed world-space lighting rig (remains stationary when orbiting the puzzle).
    ambient_light: AmbientLight,
    key_light: DirectionalLight,
    fill_light: DirectionalLight,
    rim_light: DirectionalLight,
    shadow_key: Option<ShadowCacheKey>,
}

impl ThreeDRenderer {
    pub fn new(gl: &Arc<glow::Context>) -> Self {
        let context = Context::from_gl_context(gl.clone())
            .expect("failed to initialize three-d context from glow");

        let wood_textures = WOOD_TEXTURES
            .iter()
            .filter_map(|asset| decode_png_to_texture(&context, asset.png_bytes))
            .collect();

        let wire_mesh = build_wire_cube_mesh(0.502);

        // Fixed world-space three-point lighting rig:
        // - Warm key light from upper-left-front casting real-time shadow maps.
        // - Cool fill light from lower-right softening dark faces.
        // - Subtle rim light behind-above separating silhouettes from the background.
        let ambient_light = AmbientLight::new(&context, 0.18, Srgba::new(210, 222, 245, 255));
        let key_light = DirectionalLight::new(
            &context,
            2.10,
            Srgba::new(255, 248, 232, 255),
            vec3(0.35, -0.90, -0.65),
        );
        let fill_light = DirectionalLight::new(
            &context,
            0.36,
            Srgba::new(180, 208, 255, 255),
            vec3(0.80, -0.25, 0.55),
        );
        let rim_light = DirectionalLight::new(
            &context,
            0.50,
            Srgba::new(225, 238, 255, 255),
            vec3(-0.45, 0.40, -0.80),
        );

        Self {
            context,
            wood_textures,
            wire_mesh,
            cache: None,
            ambient_light,
            key_light,
            fill_light,
            rim_light,
            shadow_key: None,
        }
    }

    pub fn paint(
        &mut self,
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
        &mut self,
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

        let use_tex = scene
            .options
            .wood_texture_idx
            .and_then(|i| self.wood_textures.get(i));
        let use_piece_colors = use_tex.is_none() || scene.options.tint_wood_with_piece_color;

        // Enable cross-piece contact AO when puzzle is assembled (no exploded/animated offset).
        let is_displaced = scene
            .piece_offsets
            .iter()
            .any(|o| o.x.abs() > 0.01 || o.y.abs() > 0.01 || o.z.abs() > 0.01);
        let contact_ao = scene.options.exploded < 0.05 && !is_displaced && !scene.options.open_gap;
        let contact_ao_visible = if contact_ao {
            scene.options.piece_visible
        } else {
            [true; MAX_PIECES]
        };

        let cache_key = PieceCacheKey {
            grid_max: scene.grid.max,
            center_max,
            grid_data: scene.grid.data.clone(),
            piece_edges_only: scene.options.piece_edges_only,
            show_edges: scene.options.show_edges,
            open_gap: scene.options.open_gap,
            checkered: scene.options.checkered,
            highlight_piece: scene.options.highlight_piece,
            use_piece_colors,
            contact_ao,
            contact_ao_visible,
        };

        let needs_rebuild = self.cache.as_ref().is_none_or(|c| c.key != cache_key);
        if needs_rebuild {
            let pieces = build_all_piece_meshes(
                &self.context,
                &scene.grid,
                center_max,
                &scene.options,
                use_piece_colors,
                contact_ao,
            );
            self.cache = Some(PieceMeshCache {
                key: cache_key.clone(),
                pieces,
            });
            self.shadow_key = None;
        }

        let cached_pieces = &mut self.cache.as_mut().unwrap().pieces;
        let max_dim = center_max.x.max(center_max.y).max(center_max.z) as f32;

        // Per-piece world translation (disassembly animation + explode view + optional open gap spread).
        let mut piece_translations = [vec3(0.0, 0.0, 0.0); MAX_PIECES];
        let mut translations_mm = [[0i32; 3]; MAX_PIECES];
        for cp in cached_pieces.iter_mut() {
            let i = cp.piece_idx;
            let o = scene.piece_offsets[i];
            let anim = vec3(o.x, -o.y, -o.z);
            let exited = o.x.abs() >= 30.0 || o.y.abs() >= 30.0 || o.z.abs() >= 30.0;
            let exp = if scene.options.exploded > 0.001 && !exited {
                cp.centroid * (scene.options.exploded * (0.6 + max_dim * 0.06))
            } else {
                vec3(0.0, 0.0, 0.0)
            };
            let gap_spread = if scene.options.open_gap && scene.options.piece_edges_only && !exited {
                cp.centroid * 0.08
            } else {
                vec3(0.0, 0.0, 0.0)
            };
            let t = anim + exp + gap_spread;
            piece_translations[i] = t;
            translations_mm[i] = [
                (t.x * 1000.0).round() as i32,
                (t.y * 1000.0).round() as i32,
                (t.z * 1000.0).round() as i32,
            ];
            cp.solid_mesh.set_transformation(Mat4::from_translation(t));
        }

        // Update studio three-point lighting rig in viewer/camera space so rotating the puzzle
        // makes lights and shadows sweep dynamically across its faces and notches.
        let view_fwd = (camera.target() - camera.position()).normalize();
        let world_up = vec3(0.0, 1.0, 0.0);
        let right_raw = view_fwd.cross(world_up);
        let view_right = if right_raw.magnitude2() > 1e-6 {
            right_raw.normalize()
        } else {
            vec3(1.0, 0.0, 0.0)
        };
        let view_up = view_right.cross(view_fwd).normalize();

        // Warm key light from viewer's upper-left-front, cool fill from lower-right, rim from behind-above.
        let key_dir = (view_fwd * 0.62 + view_right * 0.50 - view_up * 0.68).normalize();
        let fill_dir = (view_fwd * 0.35 - view_right * 0.85 + view_up * 0.25).normalize();
        let rim_dir = (-view_fwd * 0.75 + view_right * 0.25 - view_up * 0.45).normalize();
        self.key_light.direction = key_dir;
        self.fill_light.direction = fill_dir;
        self.rim_light.direction = rim_dir;

        // Update directional shadow map when geometry, visibility, positions, or light direction change.
        if scene.options.shadows {
            let key_dir_mm = [
                (key_dir.x * 1000.0).round() as i32,
                (key_dir.y * 1000.0).round() as i32,
                (key_dir.z * 1000.0).round() as i32,
            ];
            let new_shadow_key = ShadowCacheKey {
                cache_key,
                piece_visible: scene.options.piece_visible,
                translations_mm,
                key_dir_mm,
            };
            if self.shadow_key.as_ref() != Some(&new_shadow_key) {
                let casters: Vec<&Mesh> = cached_pieces
                    .iter()
                    .filter(|cp| scene.options.piece_visible[cp.piece_idx])
                    .map(|cp| &cp.solid_mesh)
                    .collect();
                if casters.is_empty() {
                    self.key_light.clear_shadow_map();
                } else {
                    let _ = self
                        .key_light
                        .generate_shadow_map(SHADOW_MAP_SIZE, casters.iter().copied());
                }
                self.shadow_key = Some(new_shadow_key);
            }
        } else if self.shadow_key.is_some() {
            self.key_light.clear_shadow_map();
            self.shadow_key = None;
        }

        let mut ghost_edge_transforms = Vec::new();
        let mut ghost_edge_colors = Vec::new();

        for cp in cached_pieces.iter() {
            if !scene.options.piece_visible[cp.piece_idx] {
                let t = Mat4::from_translation(piece_translations[cp.piece_idx]);
                for &gt in &cp.ghost_transforms {
                    ghost_edge_transforms.push(t * gt);
                    ghost_edge_colors.push(Srgba::new(cp.color.r, cp.color.g, cp.color.b, 95));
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
                            let wp = vec3(
                                x as f32 - half_x,
                                -(y as f32 - half_y),
                                -(z as f32 - half_z),
                            );
                            ghost_edge_transforms
                                .push(Mat4::from_translation(wp) * Mat4::from_scale(1.0));
                            ghost_edge_colors.push(Srgba::new(120, 200, 140, 70));
                        }
                    }
                }
            }
        }

        let opaque_states = RenderStates {
            write_mask: WriteMask::COLOR_AND_DEPTH,
            depth_test: DepthTest::Less,
            cull: Cull::Back,
            blend: Blend::Disabled,
        };

        // Pass 1: Opaque chamfered solid pieces with wood-grain UVs, baked AO, and real-time shadows.
        let mat = CpuMaterial {
            albedo: Srgba::WHITE,
            roughness: 0.44,
            metallic: 0.06,
            ..Default::default()
        };
        let mut phys = PhysicalMaterial::new_opaque(&self.context, &mat);
        if let Some(tex) = use_tex {
            phys.albedo_texture = Some(tex.clone());
        }
        phys.render_states = opaque_states;

        for cp in cached_pieces.iter() {
            if !scene.options.piece_visible[cp.piece_idx] {
                continue;
            }
            target.render_partially_with_material(
                scissor,
                &phys,
                camera,
                [&cp.solid_mesh],
                &[
                    &self.ambient_light,
                    &self.key_light,
                    &self.fill_light,
                    &self.rim_light,
                ],
            );
        }

        // Pass 2: Opaque edge outlines on visible pieces (depth-tested LessOrEqual).
        if scene.options.show_edges {
            let mut cmat = ColorMaterial::new_opaque(
                &self.context,
                &CpuMaterial {
                    albedo: Srgba::new(15, 16, 20, 255),
                    ..Default::default()
                },
            );
            cmat.render_states = RenderStates {
                write_mask: WriteMask::COLOR_AND_DEPTH,
                depth_test: DepthTest::LessOrEqual,
                cull: Cull::Back,
                blend: Blend::Disabled,
            };
            for cp in cached_pieces.iter_mut() {
                if !scene.options.piece_visible[cp.piece_idx] {
                    continue;
                }
                if let Some(ref mut edge_gpu) = cp.edge_mesh {
                    edge_gpu.set_transformation(Mat4::from_translation(
                        piece_translations[cp.piece_idx],
                    ));
                    target.render_partially_with_material(scissor, &cmat, camera, [edge_gpu], &[]);
                }
            }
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
                if let Some(ref mut renderer) = *borrow {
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

    // Multi-touch gestures (2-finger pinch to zoom + 2-finger pan)
    let multi_touch = ui.input(|i| i.multi_touch());
    let mut handled_multitouch = false;
    if let Some(mt) = multi_touch {
        if rect.contains(mt.center_pos) || response.hovered() || response.dragged() {
            handled_multitouch = true;
            if mt.zoom_delta.is_finite() && (mt.zoom_delta - 1.0).abs() > 0.001 {
                let factor = (1.0 / mt.zoom_delta).clamp(0.7, 1.45);
                camera.distance = (camera.distance * factor).clamp(1.5, 120.0);
            }
            if mt.translation_delta.length_sq() > 0.001 {
                pan_camera(camera, mt.translation_delta);
            }
        }
    }

    // Orbit (1-finger touch / LMB), pan (Shift+LMB / MMB / RMB), zoom (wheel)
    if !handled_multitouch {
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
    }

    if response.hovered() && !handled_multitouch {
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
        wrap_s: three_d::Wrapping::MirroredRepeat,
        wrap_t: three_d::Wrapping::MirroredRepeat,
    };
    Some(Texture2DRef::from_cpu_texture(context, &cpu_tex))
}

/// Compute UV coordinates aligned with `grain_axis` (our wood textures have grain running along `V`).
/// Uses piece-local coordinates scaled by `UV_SCALE` so wood grain flows seamlessly across adjacent voxels.
fn grain_uv(local_pos: Vec3, face_axis: usize, grain_axis: usize) -> TdVec2 {
    const UV_SCALE: f32 = 0.38;
    let c = [local_pos.x, local_pos.y, local_pos.z];
    if face_axis != grain_axis {
        // The unique axis perpendicular to both the face normal and the grain direction.
        let u_axis = 3 - face_axis - grain_axis;
        vec2(c[u_axis] * UV_SCALE, c[grain_axis] * UV_SCALE)
    } else {
        // End-grain cap perpendicular to the longest dimension.
        let a = (face_axis + 1) % 3;
        let b = (face_axis + 2) % 3;
        vec2(c[a] * UV_SCALE, c[b] * UV_SCALE)
    }
}

fn basis_vec(axis: usize) -> Vec3 {
    match axis {
        0 => vec3(1.0, 0.0, 0.0),
        1 => vec3(0.0, 1.0, 0.0),
        _ => vec3(0.0, 0.0, 1.0),
    }
}

fn add_edge_bar(positions: &mut Vec<Vec3>, normals: &mut Vec<Vec3>, center: Vec3, ext: Vec3) {
    let (ex, ey, ez) = (ext.x, ext.y, ext.z);
    let c = center;
    let corners = [
        c + vec3(-ex, -ey, -ez),
        c + vec3(ex, -ey, -ez),
        c + vec3(ex, ey, -ez),
        c + vec3(-ex, ey, -ez),
        c + vec3(-ex, -ey, ez),
        c + vec3(ex, -ey, ez),
        c + vec3(ex, ey, ez),
        c + vec3(-ex, ey, ez),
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
}

fn vertex_ao(side1: bool, side2: bool, corner: bool) -> f32 {
    let occ = if side1 && side2 {
        3
    } else {
        side1 as u8 + side2 as u8 + corner as u8
    };
    match occ {
        0 => 1.0,
        1 => 0.80,
        2 => 0.62,
        _ => 0.44,
    }
}

fn scale_rgb_ao(rgb: [u8; 3], ao: f32) -> Srgba {
    let r = (rgb[0] as f32 * ao).clamp(0.0, 255.0) as u8;
    let g = (rgb[1] as f32 * ao).clamp(0.0, 255.0) as u8;
    let b = (rgb[2] as f32 * ao).clamp(0.0, 255.0) as u8;
    Srgba::new(r, g, b, 255)
}

/// Build per-piece solid and edge meshes with wood-grain UVs aligned along each piece's longest axis.
/// When `options.piece_edges_only` is true, internal faces, bevels, and edge bars between touching
/// voxels of the same piece are omitted so only true outer boundaries are chamfered and outlined.
fn build_all_piece_meshes(
    context: &Context,
    grid: &puzzlesolver_core::VoxelGrid,
    center_max: puzzlesolver_core::Int3D,
    options: &VoxelRenderOptions,
    use_piece_colors: bool,
    contact_ao: bool,
) -> Vec<CachedPieceMeshes> {
    let half_x = (center_max.x as f32 - 1.0) * 0.5;
    let half_y = (center_max.y as f32 - 1.0) * 0.5;
    let half_z = (center_max.z as f32 - 1.0) * 0.5;

    // Group voxels by piece id (1..=MAX_PIECES) and track bounding boxes for longest-axis grain.
    let mut piece_voxels: [Vec<(i16, i16, i16)>; MAX_PIECES] = std::array::from_fn(|_| Vec::new());
    let mut bbox_min = [[i16::MAX; 3]; MAX_PIECES];
    let mut bbox_max = [[i16::MIN; 3]; MAX_PIECES];

    for z in 0..grid.max.z {
        for y in 0..grid.max.y {
            for x in 0..grid.max.x {
                let v = grid.get(x, y, z);
                if v == 0 || (v as usize) > MAX_PIECES {
                    continue;
                }
                let idx = (v - 1) as usize;
                piece_voxels[idx].push((x, y, z));
                bbox_min[idx][0] = bbox_min[idx][0].min(x);
                bbox_min[idx][1] = bbox_min[idx][1].min(y);
                bbox_min[idx][2] = bbox_min[idx][2].min(z);
                bbox_max[idx][0] = bbox_max[idx][0].max(x);
                bbox_max[idx][1] = bbox_max[idx][1].max(y);
                bbox_max[idx][2] = bbox_max[idx][2].max(z);
            }
        }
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

    let mut result = Vec::new();
    let per_voxel_scale = if options.open_gap && !options.piece_edges_only {
        0.80
    } else {
        0.995
    };
    // Use exact `h = 0.5` in `piece_edges_only` mode so adjacent voxels of the same piece share
    // bit-identical IEEE 754 `f32` coordinates with zero hairline gaps or dashed seams.
    let h = if options.piece_edges_only {
        0.5
    } else {
        0.5 * per_voxel_scale
    };
    let ch = if options.piece_edges_only {
        0.06
    } else {
        0.06 * per_voxel_scale
    };
    let edge_t = if options.piece_edges_only {
        0.012
    } else {
        0.014 * per_voxel_scale
    };

    for idx in 0..MAX_PIECES {
        let voxels = &piece_voxels[idx];
        if voxels.is_empty() {
            continue;
        }
        let v_id = (idx + 1) as u8;

        // Longest dimension determines wood-grain axis (0=X, 1=Y, 2=Z).
        let ext_x = bbox_max[idx][0] - bbox_min[idx][0] + 1;
        let ext_y = bbox_max[idx][1] - bbox_min[idx][1] + 1;
        let ext_z = bbox_max[idx][2] - bbox_min[idx][2] + 1;
        let grain_axis = if ext_x >= ext_y && ext_x >= ext_z {
            0
        } else if ext_y >= ext_z {
            1
        } else {
            2
        };

        // Piece-local origin for seamless continuous wood-grain UVs across the piece.
        let origin_wp = vec3(
            bbox_min[idx][0] as f32 - half_x,
            -(bbox_min[idx][1] as f32 - half_y),
            -(bbox_min[idx][2] as f32 - half_z),
        );

        let base = piece_color(v_id);
        let mut base_rgb = [base.r(), base.g(), base.b()];
        if let Some(hl) = options.highlight_piece {
            if v_id == hl {
                base_rgb = [
                    base_rgb[0].saturating_add(45),
                    base_rgb[1].saturating_add(45),
                    base_rgb[2].saturating_add(45),
                ];
            }
        }

        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut uvs = Vec::new();
        let mut colors = Vec::new();

        let mut edge_positions = Vec::new();
        let mut edge_normals = Vec::new();

        let mut ghost_transforms = Vec::with_capacity(voxels.len());
        let mut sum_wp = vec3(0.0, 0.0, 0.0);

        for &(x, y, z) in voxels {
            let wp = vec3(x as f32 - half_x, -(y as f32 - half_y), -(z as f32 - half_z));
            sum_wp += wp;
            ghost_transforms.push(Mat4::from_translation(wp) * Mat4::from_scale(per_voxel_scale));

            let mut rgb = base_rgb;
            if options.checkered && ((x + y + z) & 1) == 1 {
                rgb = [
                    rgb[0].saturating_sub(18),
                    rgb[1].saturating_sub(18),
                    rgb[2].saturating_sub(18),
                ];
            }
            // When wood tinting is disabled, encode baked AO as neutral grayscale vertex colors.
            let ao_base_rgb = if use_piece_colors { rgb } else { [255, 255, 255] };

            // World-space same-piece occupancy query (used for merging piece-boundary faces/chamfers).
            let occ_world = |wx: i16, wy: i16, wz: i16| -> bool {
                if !options.piece_edges_only {
                    return false;
                }
                let gx = x + wx;
                let gy = y - wy;
                let gz = z - wz;
                grid.in_bounds(gx, gy, gz) && grid.get(gx, gy, gz) == v_id
            };

            // Occupancy query for Ambient Occlusion (active in ALL modes).
            // When assembled (`contact_ao`), includes visible neighboring pieces for crevice shadows;
            // when exploded/animated, checks same-piece only so shadows never stick in mid-air.
            let ao_occ = |wx: i16, wy: i16, wz: i16| -> bool {
                let gx = x + wx;
                let gy = y - wy;
                let gz = z - wz;
                if !grid.in_bounds(gx, gy, gz) {
                    return false;
                }
                let nv = grid.get(gx, gy, gz);
                if nv == 0 || (nv as usize) > MAX_PIECES {
                    return false;
                }
                if contact_ao {
                    options.piece_visible[(nv - 1) as usize]
                } else {
                    nv == v_id
                }
            };

            {
                let mut push_quad_ao =
                    |p0: Vec3,
                     p1: Vec3,
                     p2: Vec3,
                     p3: Vec3,
                     ao: [f32; 4],
                     n: Vec3,
                     face_axis: usize| {
                        let n = n.normalize();
                        // Flip quad diagonal when needed to avoid asymmetric AO shading creases.
                        let tris = if ao[0] + ao[2] < ao[1] + ao[3] {
                            [(p1, ao[1]), (p2, ao[2]), (p3, ao[3]), (p1, ao[1]), (p3, ao[3]), (p0, ao[0])]
                        } else {
                            [(p0, ao[0]), (p1, ao[1]), (p2, ao[2]), (p0, ao[0]), (p2, ao[2]), (p3, ao[3])]
                        };
                        for (p, a) in tris {
                            positions.push(p);
                            normals.push(n);
                            uvs.push(grain_uv(p - origin_wp, face_axis, grain_axis));
                            colors.push(scale_rgb_ao(ao_base_rgb, a));
                        }
                    };

                for &(face_axis, sign, u_i, v_i) in &FACE_FRAMES {
                    let s_i = sign as i16;
                    let mut n_i = [0i16; 3];
                    n_i[face_axis] = s_i;

                    if occ_world(n_i[0], n_i[1], n_i[2]) {
                        continue;
                    }

                    let n_vec = basis_vec(face_axis) * sign;
                    let u_vec = vec3(u_i[0] as f32, u_i[1] as f32, u_i[2] as f32);
                    let v_vec = vec3(v_i[0] as f32, v_i[1] as f32, v_i[2] as f32);

                    let occ_un = occ_world(-u_i[0], -u_i[1], -u_i[2]);
                    let occ_up = occ_world(u_i[0], u_i[1], u_i[2]);
                    let occ_vn = occ_world(-v_i[0], -v_i[1], -v_i[2]);
                    let occ_vp = occ_world(v_i[0], v_i[1], v_i[2]);

                    let d_un = occ_world(n_i[0] - u_i[0], n_i[1] - u_i[1], n_i[2] - u_i[2]);
                    let d_up = occ_world(n_i[0] + u_i[0], n_i[1] + u_i[1], n_i[2] + u_i[2]);
                    let d_vn = occ_world(n_i[0] - v_i[0], n_i[1] - v_i[1], n_i[2] - v_i[2]);
                    let d_vp = occ_world(n_i[0] + v_i[0], n_i[1] + v_i[1], n_i[2] + v_i[2]);

                    let bev_u_neg = !occ_un && !d_un;
                    let bev_u_pos = !occ_up && !d_up;
                    let bev_v_neg = !occ_vn && !d_vn;
                    let bev_v_pos = !occ_vp && !d_vp;

                    let u0 = if bev_u_neg { -h + ch } else { -h };
                    let u1 = if bev_u_pos { h - ch } else { h };
                    let v0 = if bev_v_neg { -h + ch } else { -h };
                    let v1 = if bev_v_pos { h - ch } else { h };

                    // Per-vertex voxel ambient occlusion from neighbors in front of this face
                    // (works in both normal and Piece Edges modes, with cross-piece contact AO when assembled).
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

                    let ao0 = vertex_ao(ad_un, ad_vn, c_un_vn);
                    let ao1 = vertex_ao(ad_up, ad_vn, c_up_vn);
                    let ao2 = vertex_ao(ad_up, ad_vp, c_up_vp);
                    let ao3 = vertex_ao(ad_un, ad_vp, c_un_vp);

                    // Main exposed flat face quad (CCW outward)
                    let p0 = wp + n_vec * h + u_vec * u0 + v_vec * v0;
                    let p1 = wp + n_vec * h + u_vec * u1 + v_vec * v0;
                    let p2 = wp + n_vec * h + u_vec * u1 + v_vec * v1;
                    let p3 = wp + n_vec * h + u_vec * u0 + v_vec * v1;
                    push_quad_ao(p0, p1, p2, p3, [ao0, ao1, ao2, ao3], n_vec, face_axis);

                    // Bevel strips along convex outer edges only
                    if bev_v_pos {
                        let b0 = wp + n_vec * h + u_vec * u0 + v_vec * (h - ch);
                        let b1 = wp + n_vec * h + u_vec * u1 + v_vec * (h - ch);
                        let b2 = wp + n_vec * (h - ch) + u_vec * u1 + v_vec * h;
                        let b3 = wp + n_vec * (h - ch) + u_vec * u0 + v_vec * h;
                        push_quad_ao(b0, b1, b2, b3, [ao3, ao2, ao2, ao3], n_vec + v_vec, face_axis);
                    }
                    if bev_v_neg {
                        let b0 = wp + n_vec * (h - ch) + u_vec * u0 + v_vec * (-h);
                        let b1 = wp + n_vec * (h - ch) + u_vec * u1 + v_vec * (-h);
                        let b2 = wp + n_vec * h + u_vec * u1 + v_vec * (-h + ch);
                        let b3 = wp + n_vec * h + u_vec * u0 + v_vec * (-h + ch);
                        push_quad_ao(b0, b1, b2, b3, [ao0, ao1, ao1, ao0], n_vec - v_vec, face_axis);
                    }
                    if bev_u_pos {
                        let b0 = wp + n_vec * h + u_vec * (h - ch) + v_vec * v0;
                        let b1 = wp + n_vec * (h - ch) + u_vec * h + v_vec * v0;
                        let b2 = wp + n_vec * (h - ch) + u_vec * h + v_vec * v1;
                        let b3 = wp + n_vec * h + u_vec * (h - ch) + v_vec * v1;
                        push_quad_ao(b0, b1, b2, b3, [ao1, ao1, ao2, ao2], n_vec + u_vec, face_axis);
                    }
                    if bev_u_neg {
                        let b0 = wp + n_vec * (h - ch) + u_vec * (-h) + v_vec * v0;
                        let b1 = wp + n_vec * h + u_vec * (-h + ch) + v_vec * v0;
                        let b2 = wp + n_vec * h + u_vec * (-h + ch) + v_vec * v1;
                        let b3 = wp + n_vec * (h - ch) + u_vec * (-h) + v_vec * v1;
                        push_quad_ao(b0, b1, b2, b3, [ao0, ao0, ao3, ao3], n_vec - u_vec, face_axis);
                    }

                    // Watertight inner-corner miter caps where two adjacent neighbor voxels form an L-corner
                    // around an empty diagonal, closing the tiny `ch × ch` step against adjacent bevels.
                    if options.piece_edges_only {
                        for &(su, sv) in &[(-1.0f32, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                            let su_i = su as i16;
                            let sv_i = sv as i16;
                            let has_u = if su_i > 0 { occ_up } else { occ_un };
                            let has_v = if sv_i > 0 { occ_vp } else { occ_vn };
                            if !has_u || !has_v {
                                continue;
                            }
                            let diag_in = occ_world(
                                su_i * u_i[0] + sv_i * v_i[0],
                                su_i * u_i[1] + sv_i * v_i[1],
                                su_i * u_i[2] + sv_i * v_i[2],
                            );
                            if diag_in {
                                continue;
                            }
                            let p_corner = wp + n_vec * h + u_vec * (su * h) + v_vec * (sv * h);
                            let p_low =
                                wp + n_vec * (h - ch) + u_vec * (su * h) + v_vec * (sv * h);
                            let p_u = wp + n_vec * h + u_vec * (su * (h - ch)) + v_vec * (sv * h);
                            let p_v = wp + n_vec * h + u_vec * (su * h) + v_vec * (sv * (h - ch));
                            let cap_ao = [0.76, 0.76, 0.76];

                            let front_u = if su_i > 0 { d_up } else { d_un };
                            let front_v = if sv_i > 0 { d_vp } else { d_vn };
                            // Degenerate-quad emission reuses `push_quad_ao` without a second closure borrow.
                            if !front_u {
                                let (t0, t1, t2) = if su * sv > 0.0 {
                                    (p_corner, p_v, p_low)
                                } else {
                                    (p_corner, p_low, p_v)
                                };
                                push_quad_ao(t0, t1, t2, t2, [cap_ao[0], cap_ao[1], cap_ao[2], cap_ao[2]], u_vec * su, face_axis);
                            }
                            if !front_v {
                                let (t0, t1, t2) = if su * sv > 0.0 {
                                    (p_corner, p_low, p_u)
                                } else {
                                    (p_corner, p_u, p_low)
                                };
                                push_quad_ao(t0, t1, t2, t2, [cap_ao[0], cap_ao[1], cap_ao[2], cap_ao[2]], v_vec * sv, face_axis);
                            }
                        }
                    }
                }
            }

            // Outer 3-way corner bevel triangles (emitted at most once per corner per voxel).
            {
                let mut push_tri = |p0: Vec3, p1: Vec3, p2: Vec3, n: Vec3, face_axis: usize| {
                    let n = n.normalize();
                    for p in [p0, p1, p2] {
                        positions.push(p);
                        normals.push(n);
                        uvs.push(grain_uv(p - origin_wp, face_axis, grain_axis));
                        colors.push(scale_rgb_ao(ao_base_rgb, 1.0));
                    }
                };
                let b = h - ch;
                for sx in [-1i16, 1] {
                    for sy in [-1i16, 1] {
                        for sz in [-1i16, 1] {
                            let ex = occ_world(sx, 0, 0);
                            let ey = occ_world(0, sy, 0);
                            let ez = occ_world(0, 0, sz);
                            if ex || ey || ez {
                                continue;
                            }
                            if occ_world(sx, sy, 0) || occ_world(sx, 0, sz) || occ_world(0, sy, sz)
                            {
                                continue;
                            }
                            let sxf = sx as f32;
                            let syf = sy as f32;
                            let szf = sz as f32;
                            let px = wp + vec3(sxf * h, syf * b, szf * b);
                            let py = wp + vec3(sxf * b, syf * h, szf * b);
                            let pz = wp + vec3(sxf * b, syf * b, szf * h);
                            let n = vec3(sxf, syf, szf);
                            if sxf * syf * szf > 0.0 {
                                push_tri(px, py, pz, n, grain_axis);
                            } else {
                                push_tri(px, pz, py, n, grain_axis);
                            }
                        }
                    }
                }
            }

            // Edge bars (outer convex edges + concave inner creases when `piece_edges_only`).
            if options.show_edges {
                for e_axis in 0..3usize {
                    let a1 = (e_axis + 1) % 3;
                    let a2 = (e_axis + 2) % 3;
                    for s1 in [-1i16, 1] {
                        for s2 in [-1i16, 1] {
                            let mut d1 = [0i16; 3];
                            let mut d2 = [0i16; 3];
                            d1[a1] = s1;
                            d2[a2] = s2;
                            let o1 = occ_world(d1[0], d1[1], d1[2]);
                            let o2 = occ_world(d2[0], d2[1], d2[2]);
                            let od = occ_world(d1[0] + d2[0], d1[1] + d2[1], d1[2] + d2[2]);

                            let convex_outer = !o1 && !o2 && !od;
                            let concave_inner = options.piece_edges_only
                                && ((!o1 && o2 && od) || (o1 && !o2 && od) || (!o1 && !o2 && od));

                            if convex_outer {
                                let off_d = h - ch * 0.5;
                                let mut c = wp;
                                let mut ext = vec3(edge_t, edge_t, edge_t);
                                c += basis_vec(a1) * (s1 as f32 * off_d);
                                c += basis_vec(a2) * (s2 as f32 * off_d);
                                ext[e_axis] = h + edge_t;
                                add_edge_bar(&mut edge_positions, &mut edge_normals, c, ext);
                            } else if concave_inner {
                                let mut c = wp;
                                let mut ext = vec3(edge_t, edge_t, edge_t);
                                c += basis_vec(a1) * (s1 as f32 * h);
                                c += basis_vec(a2) * (s2 as f32 * h);
                                ext[e_axis] = h + edge_t;
                                add_edge_bar(&mut edge_positions, &mut edge_normals, c, ext);
                            }
                        }
                    }
                }
            }
        }

        let solid_cpu = CpuMesh {
            positions: three_d::Positions::F32(positions),
            normals: Some(normals),
            uvs: Some(uvs),
            colors: Some(colors),
            ..Default::default()
        };
        let solid_mesh = Mesh::new(context, &solid_cpu);

        let edge_mesh = if !edge_positions.is_empty() {
            let edge_cpu = CpuMesh {
                positions: three_d::Positions::F32(edge_positions),
                normals: Some(edge_normals),
                ..Default::default()
            };
            Some(Mesh::new(context, &edge_cpu))
        } else {
            None
        };

        let centroid = sum_wp / (voxels.len() as f32);
        result.push(CachedPieceMeshes {
            piece_idx: idx,
            solid_mesh,
            edge_mesh,
            centroid,
            color: Srgba::new(base_rgb[0], base_rgb[1], base_rgb[2], 255),
            ghost_transforms,
        });
    }

    result
}

/// Build a thin triangulated cube wireframe mesh for cross-platform OpenGL/WebGL2 compatibility
/// (works cleanly even where `glLineWidth` is locked to 1px).
fn build_wire_cube_mesh(half: f32) -> CpuMesh {
    let t = 0.014f32;
    let h = half;
    let mut positions = Vec::new();
    let mut normals = Vec::new();

    for sy in [-h, h] {
        for sz in [-h, h] {
            add_edge_bar(&mut positions, &mut normals, vec3(0.0, sy, sz), vec3(h + t, t, t));
        }
    }
    for sx in [-h, h] {
        for sz in [-h, h] {
            add_edge_bar(&mut positions, &mut normals, vec3(sx, 0.0, sz), vec3(t, h + t, t));
        }
    }
    for sx in [-h, h] {
        for sy in [-h, h] {
            add_edge_bar(&mut positions, &mut normals, vec3(sx, sy, 0.0), vec3(t, t, h + t));
        }
    }

    CpuMesh {
        positions: three_d::Positions::F32(positions),
        normals: Some(normals),
        ..Default::default()
    }
}
