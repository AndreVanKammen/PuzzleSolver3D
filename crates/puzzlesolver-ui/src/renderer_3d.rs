use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Mutex;

use eframe::egui::{self, Sense, Vec2};
use eframe::egui_glow;
use eframe::glow::{self, HasContext};
use puzzlesolver_core::{ConstraintColor, Int3D, VoxelGrid, MAX_PIECES};
use three_d::{
    degrees, vec2, vec3, AmbientLight, Blend, Camera, ClearState, ColorMaterial, Context,
    CpuMaterial, CpuMesh, CpuTexture, Cull, DepthTest, DepthTexture2D, DirectionalLight,
    EffectMaterialId, InnerSpace, Light, Mat4, Material, MaterialType, Mesh, PhysicalMaterial,
    Program, Quat, Rad, RenderStates, RenderTarget, Rotation3, ScissorBox, Srgba, Texture2D,
    Texture2DRef, TextureData, Vec2 as TdVec2, Vec3, Viewer, Viewport, WriteMask,
};

use crate::palette::{piece_color, CAGE_COLOR};
use crate::samples::WOOD_TEXTURES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialMode {
    /// Solid untextured per-piece colors.
    SolidColors,
    /// Solid untextured per-voxel restriction/constraint colors (falls back to piece colors if uncolored).
    RestrictionColors,
    /// Single wood texture applied to all pieces (index into `WOOD_TEXTURES`).
    Wood(usize),
    /// Different wood texture assigned per piece (cycling through `WOOD_TEXTURES`).
    WoodPerPiece,
}

impl MaterialMode {
    #[inline]
    pub fn is_solid(self) -> bool {
        matches!(self, Self::SolidColors | Self::RestrictionColors)
    }
}

#[derive(Clone, Debug)]
pub struct VoxelRenderOptions {
    pub material: MaterialMode,
    /// Wood tint strength from `0.0` (no tint / pure wood) to `1.0` (full piece-color tint).
    pub wood_tint_amount: f32,
    /// Wood texture visibility from `0.0` (hidden / solid piece colors) to `1.0` (full wood texture).
    pub texture_amount: f32,
    /// Subtle to bold FDM 3D-printed layer-line visibility: `0.0` (off) to `1.0` (strong).
    pub printed_amount: f32,
    /// Edge outline intensity: `0.0` (off) to `1.0` (solid opaque edge outlines).
    pub edges_amount: f32,
    /// When `true`, adjacent blocks of each piece are merged into solid pieces with chamfers and edges only on outer boundaries.
    pub solid_pieces: bool,
    /// Directional shadow strength: `0.0` (no shadow), `1.0` (default), up to `1.35` (stronger).
    pub shadow_amount: f32,
    pub show_result_overlay: bool,
    /// When `true` and the puzzle defines an immovable cage, render the cage solidly;
    /// when `false`, render the cage as a subtle translucent wireframe ghost.
    pub show_cage: bool,
    /// How open/separated pieces are: `0.0` (closed) to `1.0` (2× more open than the previous Open checkbox).
    pub open_amount: f32,
    /// Edge chamfer/bevel width: `0.0` (sharp 90° edges) to `0.16` (heavy bevel).
    pub chamfer_amount: f32,
    /// Transparency of the "Must be filled" outer shell (`0.0` = solid, `1.0` = hidden so inside shows).
    pub show_inside_amount: f32,
    pub exploded: f32,
    /// Checkerboard voxel contrast: `0.0` (off) to `1.0` (strong alternating darkening).
    pub checkered_amount: f32,
    /// Global piece (and solid cage) opacity: `0.0` (transparent / edges only) to `1.0` (solid).
    pub opacity: f32,
    pub piece_visible: [bool; MAX_PIECES],
    pub highlight_piece: Option<u8>,
    /// When `true`, the shadow-casting key light rotates with the camera (rebuilds shadow map on orbit).
    /// When `false` (default), the key light stays world-fixed so orbiting triggers zero shadow rebuilds.
    pub camera_locked_shadows: bool,
}

impl Default for VoxelRenderOptions {
    fn default() -> Self {
        Self {
            material: MaterialMode::WoodPerPiece, // Mixed Woods
            wood_tint_amount: 0.0,
            texture_amount: 1.0,
            printed_amount: 0.0,
            edges_amount: 0.0,
            solid_pieces: true,
            shadow_amount: 1.0,
            show_result_overlay: false,
            show_cage: true,
            open_amount: 0.03,
            chamfer_amount: 0.03,
            show_inside_amount: 0.0,
            exploded: 0.0,
            checkered_amount: 0.0,
            opacity: 1.0,
            piece_visible: [true; MAX_PIECES],
            highlight_piece: None,
            camera_locked_shadows: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct RenderSceneData {
    pub grid: VoxelGrid,
    /// Optional target Result volume rendered as a subtle outside-only raster using the exact same
    /// centering offset as `grid` (used only when the user enables "Show Target" in Solve/Play).
    pub result_overlay: Option<VoxelGrid>,
    /// Optional immovable cage rendered stationary at `(0, 0, 0)` (never explodes or slides).
    pub cage: Option<VoxelGrid>,
    /// Per-piece (0-based) world offset in voxel units (supports smooth animation interpolation).
    pub piece_offsets: [Vec3; MAX_PIECES],
    /// Per-piece (0-based) opacity (`1.0` = opaque, `0.0` = hidden after exiting puzzle).
    pub piece_opacity: [f32; MAX_PIECES],
    /// Immovable cage opacity (`1.0` = opaque, `0.0` = faded out).
    pub cage_opacity: f32,
    /// Voxel coordinates currently hovered in the 2D editor (previewed in 3D).
    pub hover_cells: Vec<Int3D>,
    /// Active Z-layer slice shown as a subtle frame in 3D while hovering in the 2D editor.
    pub hover_layer: Option<i16>,
    /// True when hovering in erase/clear mode (renders red preview instead of gold).
    pub hover_is_erase: bool,
    /// Optional list of individual pieces to render in a shared-camera grid of sub-viewports.
    pub piece_grid: Option<Vec<VoxelGrid>>,
    /// Opacity (`0.0..=1.0`) of the piece grid when crossfading to/from the solution view.
    pub piece_grid_alpha: f32,
    /// Use a light neutral backdrop matching the Light UI theme.
    pub light_background: bool,
    /// Optional custom RGB background color (`0.0..=1.0` per channel), overriding theme backdrop.
    pub custom_background: Option<[f32; 3]>,
    /// Optional per-voxel 1-based constraint colors aligned with `grid` (overrides piece/result color).
    pub voxel_colors: Option<VoxelGrid>,
    /// Palette for 1-based color indices in `voxel_colors`.
    pub color_palette: Vec<ConstraintColor>,
    /// Optional "Must be filled" mask aligned with `grid`; faded by `options.show_inside_amount`.
    pub must_fill_mask: Option<VoxelGrid>,
    pub options: VoxelRenderOptions,
}

impl Default for RenderSceneData {
    fn default() -> Self {
        Self {
            grid: VoxelGrid::default(),
            result_overlay: None,
            cage: None,
            piece_offsets: [Vec3::new(0.0, 0.0, 0.0); MAX_PIECES],
            piece_opacity: [1.0; MAX_PIECES],
            cage_opacity: 1.0,
            hover_cells: Vec::new(),
            hover_layer: None,
            hover_is_erase: false,
            piece_grid: None,
            piece_grid_alpha: 1.0,
            light_background: false,
            custom_background: None,
            voxel_colors: None,
            color_palette: Vec::new(),
            must_fill_mask: None,
            options: VoxelRenderOptions::default(),
        }
    }
}

/// Compute an optimal `(cols, rows)` grid for `count` cells in a viewport with `aspect = width / height`.
/// Chooses the layout that keeps each cell closest to square while minimizing empty slots.
pub fn compute_grid_dims(count: usize, aspect: f32) -> (usize, usize) {
    if count <= 1 {
        return (1, 1);
    }
    let aspect = aspect.clamp(0.2, 5.0);
    let mut best = (count, 1usize);
    let mut best_score = f32::INFINITY;
    for cols in 1..=count {
        let rows = count.div_ceil(cols);
        let cell_aspect = (aspect / cols as f32) * rows as f32;
        let empty = (cols * rows - count) as f32;
        let score = cell_aspect.ln().abs() + 0.45 * (empty / count as f32);
        if score < best_score {
            best_score = score;
            best = (cols, rows);
        }
    }
    best
}

const CAMERA_FOV_DEG: f32 = 42.0;

/// Compute vertical FOV in degrees for a viewport with `aspect = width / height`.
/// In portrait viewports (`aspect < 1.0`), expands vertical FOV so horizontal FOV stays at least
/// `CAMERA_FOV_DEG` wide—preventing the puzzle from zooming in and clipping out of frame.
#[inline]
fn effective_vertical_fov_deg(aspect: f32) -> f32 {
    if aspect < 1.0 {
        let half_v = (CAMERA_FOV_DEG * 0.5).to_radians().tan();
        let adj_half_v = half_v / aspect.max(0.25);
        (2.0 * adj_half_v.atan().to_degrees()).clamp(CAMERA_FOV_DEG, 105.0)
    } else {
        CAMERA_FOV_DEG
    }
}

#[inline]
pub fn quat_from_yaw_pitch(yaw: f32, pitch: f32) -> Quat {
    let qy = Quat::from_axis_angle(vec3(0.0, 1.0, 0.0), Rad(yaw));
    let qx = Quat::from_axis_angle(vec3(1.0, 0.0, 0.0), Rad(-pitch));
    (qy * qx).normalize()
}

#[derive(Clone, Debug)]
pub struct OrbitCamera {
    /// Camera-to-world orientation (+X = right, +Y = up, +Z = back toward the viewer).
    pub orientation: Quat,
    pub distance: f32,
    pub target: Vec3,
    /// Active world-space pivot point picked under the cursor on drag start.
    pub pivot: Option<Vec3>,
    /// True when the active drag started on empty space rather than on geometry.
    drag_active: bool,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            orientation: quat_from_yaw_pitch(0.65, 0.45),
            distance: 14.0,
            target: vec3(0.0, 0.0, 0.0),
            pivot: None,
            drag_active: false,
        }
    }
}

impl OrbitCamera {
    pub fn reset_for_grid(&mut self, grid: &VoxelGrid) {
        let m = grid.max.x.max(grid.max.y).max(grid.max.z).max(2) as f32;
        self.orientation = quat_from_yaw_pitch(0.65, 0.45);
        self.distance = m * 2.3 + 2.0;
        self.target = vec3(0.0, 0.0, 0.0);
        self.pivot = None;
        self.drag_active = false;
    }

    #[inline]
    pub fn right(&self) -> Vec3 {
        self.orientation * vec3(1.0, 0.0, 0.0)
    }

    #[inline]
    pub fn up(&self) -> Vec3 {
        self.orientation * vec3(0.0, 1.0, 0.0)
    }

    #[inline]
    pub fn back(&self) -> Vec3 {
        self.orientation * vec3(0.0, 0.0, 1.0)
    }

    #[inline]
    pub fn forward(&self) -> Vec3 {
        -self.back()
    }

    #[inline]
    pub fn position(&self) -> Vec3 {
        self.target + self.back() * self.distance
    }

    /// Extract equivalent `(yaw, pitch)` angles for backward-compatible `.puz` camera storage.
    pub fn yaw_pitch(&self) -> (f32, f32) {
        let b = self.back();
        let yaw = b.x.atan2(b.z);
        let pitch = b.y.clamp(-1.0, 1.0).asin();
        (yaw, pitch)
    }

    /// Orbit around `pivot` (or `self.target` if `None`) while keeping world +Y upright (zero roll),
    /// matching Movie mode's camera behavior.
    pub fn orbit_relative(&mut self, drag: Vec2, pivot: Vec3) {
        let sensitivity = 0.008;
        let (yaw, pitch) = self.yaw_pitch();
        let new_yaw = yaw - drag.x * sensitivity;
        let new_pitch = (pitch + drag.y * sensitivity).clamp(-1.54, 1.54);
        let new_orient = quat_from_yaw_pitch(new_yaw, new_pitch);
        let delta_q = (new_orient * self.orientation.conjugate()).normalize();

        let new_target = pivot + delta_q * (self.target - pivot);
        self.orientation = new_orient;
        self.target = new_target;
    }

    /// Translate in the current view plane so `pivot` tracks the pointer 1:1.
    pub fn pan_in_view_plane(&mut self, drag: Vec2, viewport_h: f32) {
        let fov_y = CAMERA_FOV_DEG.to_radians();
        let depth = self
            .pivot
            .map(|p| (p - self.position()).dot(self.forward()).max(0.5))
            .unwrap_or(self.distance);
        let units_per_px = 2.0 * depth * (fov_y * 0.5).tan() / viewport_h.max(1.0);
        let delta = -self.right() * (drag.x * units_per_px) + self.up() * (drag.y * units_per_px);
        self.target += delta;
        if let Some(ref mut p) = self.pivot {
            *p += delta;
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
const SHADOW_MAP_SIZE: u32 = 1024;
#[cfg(target_arch = "wasm32")]
const SHADOW_MAP_SIZE: u32 = 1024;

#[derive(Clone, PartialEq, Eq)]
struct PieceCacheKey {
    grid_max: puzzlesolver_core::Int3D,
    center_max: puzzlesolver_core::Int3D,
    grid_data: Vec<u8>,
    solid_pieces: bool,
    show_edges: bool,
    open_pct: u8,
    chamfer_mm: u16,
    checkered_pct: u8,
    highlight_piece: Option<u8>,
    is_wood: bool,
    wood_tint_pct: u8,
    texture_pct: u8,
    printed_pct: u8,
    /// When assembled, include neighboring visible pieces in baked vertex AO for tight contact shadows.
    contact_ao: bool,
    contact_ao_visible: [bool; MAX_PIECES],
    voxel_colors_data: Option<Vec<u8>>,
    color_palette: Vec<ConstraintColor>,
    must_fill_data: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq, Eq)]
struct ResultRasterKey {
    res_max: puzzlesolver_core::Int3D,
    center_max: puzzlesolver_core::Int3D,
    res_data: Vec<u8>,
}

struct CachedResultRaster {
    key: ResultRasterKey,
    mesh: Mesh,
}

#[derive(Clone, PartialEq, Eq)]
struct HoverCacheKey {
    grid_max: Int3D,
    center_max: Int3D,
    cells: Vec<Int3D>,
    layer: Option<i16>,
}

struct CachedHoverMeshes {
    key: HoverCacheKey,
    fill_mesh: Option<Mesh>,
    wire_mesh: Option<Mesh>,
    layer_mesh: Option<Mesh>,
}

#[derive(Clone, PartialEq, Eq)]
struct CageCacheKey {
    cage_max: puzzlesolver_core::Int3D,
    center_max: puzzlesolver_core::Int3D,
    cage_data: Vec<u8>,
    solid_pieces: bool,
    show_edges: bool,
    open_pct: u8,
    chamfer_mm: u16,
    checkered_pct: u8,
}

struct CachedCageMesh {
    key: CageCacheKey,
    mesh: CachedPieceMeshes,
}

#[derive(Clone, PartialEq, Eq)]
struct ShadowCacheKey {
    cache_key: PieceCacheKey,
    cage_key: Option<CageCacheKey>,
    piece_visible: [bool; MAX_PIECES],
    outer_casts_shadow: bool,
    translations_mm: [[i32; 3]; MAX_PIECES],
    /// Quantized key-light direction so viewer-fixed shadows update smoothly while rotating the puzzle.
    key_dir_mm: [i32; 3],
}

#[derive(Clone, PartialEq, Eq)]
struct TranslucentSortKey {
    cache_key: PieceCacheKey,
    cage_key: Option<CageCacheKey>,
    include_cage: bool,
    piece_visible: [bool; MAX_PIECES],
    piece_alpha_u8: [u8; MAX_PIECES],
    outer_alpha_u8: [u8; MAX_PIECES],
    cage_alpha_u8: u8,
    translations_mm: [[i32; 3]; MAX_PIECES],
    material_tag: u8, // 0 = SolidColors, 1 = WoodPerPiece, 2+idx = Wood(idx)
    cam_dir_q: [i32; 3],
    cam_dist_q: i32,
}

struct TranslucentSortCache {
    key: TranslucentSortKey,
    mesh: Mesh,
}

struct CachedPieceMeshes {
    /// Piece index `0..MAX_PIECES`
    piece_idx: usize,
    /// True when this mesh holds only the "Must be filled" outer voxels faded by `show_inside_amount`.
    is_outer_shell: bool,
    solid_mesh: Mesh,
    /// CPU copy of un-transformed solid triangles (3 vertices per triangle) for back-to-front translucent sorting.
    solid_positions: Vec<Vec3>,
    solid_normals: Vec<Vec3>,
    solid_uvs: Vec<TdVec2>,
    solid_colors: Vec<Srgba>,
    /// World-space center of the owning voxel for each solid triangle (exact L1 back-to-front sorting).
    tri_voxel_centers: Vec<Vec3>,
    edge_mesh: Option<Mesh>,
    /// Outside-only wireframe raster shown when the piece is toggled off.
    ghost_raster_mesh: Option<Mesh>,
    /// Precomputed centroid (in centered world coords) for Exploded View.
    centroid: Vec3,
    /// Representative piece color (for ghost wireframe when hidden).
    color: Srgba,
}

/// Raw sRGB-passthrough alpha-blend material for 2D offscreen crossfading without double gamma.
struct RawCrossfadeMaterial {
    texture: Texture2DRef,
    alpha: f32,
}

impl Material for RawCrossfadeMaterial {
    fn id(&self) -> EffectMaterialId {
        EffectMaterialId(0x0001)
    }

    fn fragment_shader_source(&self, _lights: &[&dyn Light]) -> String {
        r#"
uniform sampler2D tex;
uniform float alpha;
in vec2 uvs;
layout (location = 0) out vec4 outColor;
void main() {
    vec4 c = texture(tex, uvs);
    outColor = vec4(c.rgb, alpha);
}
"#
        .to_string()
    }

    fn use_uniforms(&self, program: &Program, _viewer: &dyn Viewer, _lights: &[&dyn Light]) {
        program.use_texture("tex", &self.texture);
        program.use_uniform("alpha", self.alpha);
    }

    fn render_states(&self) -> RenderStates {
        RenderStates {
            write_mask: WriteMask::COLOR,
            depth_test: DepthTest::Always,
            cull: Cull::None,
            blend: Blend::TRANSPARENCY,
        }
    }

    fn material_type(&self) -> MaterialType {
        MaterialType::Transparent
    }
}

struct PieceMeshCache {
    key: PieceCacheKey,
    pieces: Vec<CachedPieceMeshes>,
}

/// Live 3D viewport rendering performance metrics (CPU time, optional GL GPU time, cache rebuilds).
#[derive(Debug, Clone, Copy, Default)]
pub struct RenderPerfStats {
    pub render_cpu_ms: f32,
    pub render_gpu_ms: Option<f32>,
    pub mesh_rebuilt: bool,
    pub mesh_rebuild_count: u64,
    pub shadow_rebuilt: bool,
    pub shadow_rebuild_count: u64,
}

pub struct ThreeDRenderer {
    context: Context,
    wood_textures_cpu: Vec<(u32, u32, Vec<[u8; 3]>)>,
    wood_textures: Vec<Texture2DRef>,
    wood_textures_pct: u8,
    wood_textures_printed_pct: u8,
    wood_atlas: Option<Texture2DRef>,
    wood_atlas_tile_w: f32,
    wood_atlas_slots: usize,
    print_layer_texture: Texture2DRef,
    print_layer_pct: u8,
    cache: Option<PieceMeshCache>,
    piece_grid_cache: Vec<Option<PieceMeshCache>>,
    cage_cache: Option<CachedCageMesh>,
    translucent_cache: Option<TranslucentSortCache>,
    result_raster: Option<CachedResultRaster>,
    hover_cache: Option<CachedHoverMeshes>,
    // Viewer-fixed three-point lighting rig (directions updated from camera view each frame).
    ambient_light: AmbientLight,
    key_light: DirectionalLight,
    key_light_unshadowed: DirectionalLight,
    fill_light: DirectionalLight,
    rim_light: DirectionalLight,
    shadow_key: Option<ShadowCacheKey>,
    gl_renderer: String,
    perf_stats: RenderPerfStats,
    gpu_timing_enabled: bool,
    #[cfg(not(target_arch = "wasm32"))]
    gpu_queries: [Option<glow::NativeQuery>; 2],
    #[cfg(not(target_arch = "wasm32"))]
    gpu_query_active: [bool; 2],
    #[cfg(not(target_arch = "wasm32"))]
    gpu_query_idx: usize,
}

impl ThreeDRenderer {
    pub fn new(gl: &Arc<glow::Context>) -> Self {
        let context = Context::from_gl_context(gl.clone())
            .expect("failed to initialize three-d context from glow");

        let wood_textures_cpu: Vec<(u32, u32, Vec<[u8; 3]>)> = WOOD_TEXTURES
            .iter()
            .filter_map(|asset| decode_png_to_rgb(asset.png_bytes))
            .collect();
        let wood_textures = build_wood_textures_from_cpu(&context, &wood_textures_cpu, 100, 0);
        let (wood_atlas, wood_atlas_tile_w, wood_atlas_slots) =
            match build_wood_atlas_from_cpu(&context, &wood_textures_cpu, 100, 0) {
                Some((tex, tw, slots)) => (Some(tex), tw, slots),
                None => (None, 128.0, 1),
            };
        let print_layer_texture = build_print_layer_texture(&context, 50);

        // Viewer-fixed three-point lighting rig:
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
        let key_light_unshadowed = DirectionalLight::new(
            &context,
            0.0,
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

        let gl_renderer = unsafe { gl.get_parameter_string(glow::RENDERER) };
        Self {
            context,
            wood_textures_cpu,
            wood_textures,
            wood_textures_pct: 100,
            wood_textures_printed_pct: 0,
            wood_atlas,
            wood_atlas_tile_w,
            wood_atlas_slots,
            print_layer_texture,
            print_layer_pct: 50,
            cache: None,
            piece_grid_cache: Vec::new(),
            cage_cache: None,
            translucent_cache: None,
            result_raster: None,
            hover_cache: None,
            ambient_light,
            key_light,
            key_light_unshadowed,
            fill_light,
            rim_light,
            shadow_key: None,
            gl_renderer,
            perf_stats: RenderPerfStats::default(),
            gpu_timing_enabled: false,
            #[cfg(not(target_arch = "wasm32"))]
            gpu_queries: [None, None],
            #[cfg(not(target_arch = "wasm32"))]
            gpu_query_active: [false, false],
            #[cfg(not(target_arch = "wasm32"))]
            gpu_query_idx: 0,
        }
    }

    pub fn last_perf_stats(&self) -> RenderPerfStats {
        self.perf_stats
    }

    pub fn gl_renderer_name(&self) -> &str {
        &self.gl_renderer
    }

    pub fn set_gpu_timing_enabled(&mut self, enabled: bool) {
        self.gpu_timing_enabled = enabled;
        if !enabled {
            self.perf_stats.render_gpu_ms = None;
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
        #[cfg(not(target_arch = "wasm32"))]
        let paint_start = std::time::Instant::now();
        #[cfg(target_arch = "wasm32")]
        let paint_start_ms = web_sys::window()
            .and_then(|w| w.performance())
            .map(|p| p.now());

        self.perf_stats.mesh_rebuilt = false;
        self.perf_stats.shadow_rebuilt = false;

        // Non-blocking double-buffered OpenGL timer query (`GL_TIME_ELAPSED`) when diagnostics are on.
        #[cfg(not(target_arch = "wasm32"))]
        let mut started_gpu_query = false;
        #[cfg(not(target_arch = "wasm32"))]
        if self.gpu_timing_enabled {
            let cur = self.gpu_query_idx;
            let prev = 1 - cur;
            unsafe {
                if self.gpu_query_active[prev] {
                    if let Some(pq) = self.gpu_queries[prev] {
                        if gl.get_query_parameter_u32(pq, glow::QUERY_RESULT_AVAILABLE) != 0 {
                            let ns = gl.get_query_parameter_u32(pq, glow::QUERY_RESULT);
                            self.perf_stats.render_gpu_ms = Some(ns as f32 / 1_000_000.0);
                            self.gpu_query_active[prev] = false;
                        }
                    }
                }
                if self.gpu_queries[cur].is_none() {
                    self.gpu_queries[cur] = gl.create_query().ok();
                }
                if !self.gpu_query_active[cur] {
                    if let Some(cq) = self.gpu_queries[cur] {
                        gl.begin_query(glow::TIME_ELAPSED, cq);
                        started_gpu_query = true;
                    }
                }
            }
        }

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

        let aspect = viewport.width as f32 / viewport.height.max(1) as f32;
        let camera = Camera::new_perspective(
            viewport,
            cam_state.position(),
            cam_state.target,
            cam_state.up(),
            degrees(effective_vertical_fov_deg(aspect)),
            0.1,
            500.0,
        );

        // Explicitly clear BOTH color and depth (depth = 1.0) inside the viewport scissor box.
        if scissor.width == 0 || scissor.height == 0 {
            #[cfg(not(target_arch = "wasm32"))]
            if started_gpu_query {
                unsafe {
                    gl.end_query(glow::TIME_ELAPSED);
                }
            }
            return;
        }
        let clear = if let Some([r, g, b]) = scene.custom_background {
            ClearState::color_and_depth(r, g, b, 1.0, 1.0)
        } else if scene.light_background {
            ClearState::color_and_depth(0.89, 0.905, 0.93, 1.0, 1.0)
        } else {
            ClearState::color_and_depth(0.075, 0.082, 0.105, 1.0, 1.0)
        };
        target.clear_partially(scissor, clear);

        if let Some(ref pieces) = scene.piece_grid {
            if !pieces.is_empty() {
                let ga = scene.piece_grid_alpha.clamp(0.0, 1.0);
                if ga >= 0.99 {
                    self.render_piece_grid(&target, viewport, scissor, cam_state, scene, pieces);
                } else if ga <= 0.01 {
                    if scene.grid.max.x > 0 && scene.grid.max.y > 0 && scene.grid.max.z > 0 {
                        self.render_scene(&target, scissor, &camera, scene);
                    }
                } else {
                    // True 2D opaque crossfade: render solution fully opaque, render All Pieces
                    // grid fully opaque into an offscreen texture, then alpha-blend the 2D image
                    // so neither the solution nor the pieces ever reveal internal faces.
                    if scene.grid.max.x > 0 && scene.grid.max.y > 0 && scene.grid.max.z > 0 {
                        self.render_scene(&target, scissor, &camera, scene);
                    }
                    self.composite_opaque_piece_grid_crossfade(
                        &target,
                        viewport,
                        scissor,
                        cam_state,
                        scene,
                        pieces,
                        clear,
                        ga,
                    );
                }
            }
        } else if scene.grid.max.x > 0 && scene.grid.max.y > 0 && scene.grid.max.z > 0 {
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
            #[cfg(not(target_arch = "wasm32"))]
            if started_gpu_query {
                gl.end_query(glow::TIME_ELAPSED);
                self.gpu_query_active[self.gpu_query_idx] = true;
                self.gpu_query_idx = 1 - self.gpu_query_idx;
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.perf_stats.render_cpu_ms = paint_start.elapsed().as_secs_f32() * 1000.0;
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(start_ms) = paint_start_ms {
            if let Some(end_ms) = web_sys::window().and_then(|w| w.performance()).map(|p| p.now()) {
                self.perf_stats.render_cpu_ms = (end_ms - start_ms).max(0.0) as f32;
            }
        }
    }

    /// Render a single frame offscreen at exact `(width, height)` and return top-to-bottom RGBA bytes.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn render_to_rgba(
        &mut self,
        gl: &glow::Context,
        width: u32,
        height: u32,
        scene: &RenderSceneData,
        cam_state: &OrbitCamera,
    ) -> Vec<u8> {
        let width = width.max(16);
        let height = height.max(16);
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

        let color_tex = Texture2D::new_empty::<[u8; 4]>(
            &self.context,
            width,
            height,
            three_d::Interpolation::Linear,
            three_d::Interpolation::Linear,
            None,
            three_d::Wrapping::ClampToEdge,
            three_d::Wrapping::ClampToEdge,
        );
        let depth_tex = DepthTexture2D::new::<f32>(
            &self.context,
            width,
            height,
            three_d::Wrapping::ClampToEdge,
            three_d::Wrapping::ClampToEdge,
        );
        let target = RenderTarget::new(color_tex.as_color_target(None), depth_tex.as_depth_target());
        let viewport = Viewport::new_at_origo(width, height);
        let scissor = ScissorBox::new_at_origo(width, height);
        let aspect = viewport.width as f32 / viewport.height.max(1) as f32;
        let camera = Camera::new_perspective(
            viewport,
            cam_state.position(),
            cam_state.target,
            cam_state.up(),
            degrees(effective_vertical_fov_deg(aspect)),
            0.1,
            500.0,
        );
        let clear = if let Some([r, g, b]) = scene.custom_background {
            ClearState::color_and_depth(r, g, b, 1.0, 1.0)
        } else if scene.light_background {
            ClearState::color_and_depth(0.89, 0.905, 0.93, 1.0, 1.0)
        } else {
            ClearState::color_and_depth(0.075, 0.082, 0.105, 1.0, 1.0)
        };
        target.clear_partially(scissor, clear);

        if let Some(ref pieces) = scene.piece_grid {
            if !pieces.is_empty() {
                let ga = scene.piece_grid_alpha.clamp(0.0, 1.0);
                if ga >= 0.99 {
                    self.render_piece_grid(&target, viewport, scissor, cam_state, scene, pieces);
                } else if ga <= 0.01 {
                    if scene.grid.max.x > 0 && scene.grid.max.y > 0 && scene.grid.max.z > 0 {
                        self.render_scene(&target, scissor, &camera, scene);
                    }
                } else {
                    // True 2D opaque crossfade: render solution fully opaque, render All Pieces
                    // grid fully opaque into an offscreen texture, then alpha-blend the 2D image
                    // so neither the solution nor the pieces ever reveal internal faces.
                    if scene.grid.max.x > 0 && scene.grid.max.y > 0 && scene.grid.max.z > 0 {
                        self.render_scene(&target, scissor, &camera, scene);
                    }
                    self.composite_opaque_piece_grid_crossfade(
                        &target,
                        viewport,
                        scissor,
                        cam_state,
                        scene,
                        pieces,
                        clear,
                        ga,
                    );
                }
            }
        } else if scene.grid.max.x > 0 && scene.grid.max.y > 0 && scene.grid.max.z > 0 {
            self.render_scene(&target, scissor, &camera, scene);
        }

        let pixels: Vec<[u8; 4]> = target.read_color();
        // `three_d::RenderTarget::read_color` returns rows top-to-bottom already.
        let mut out = vec![0u8; (width * height * 4) as usize];
        for (i, p) in pixels.iter().enumerate() {
            let o = i * 4;
            out[o] = p[0];
            out[o + 1] = p[1];
            out[o + 2] = p[2];
            out[o + 3] = 255;
        }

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
        out
    }

    fn ensure_wood_texture_amount(&mut self, pct: u8, printed_pct: u8) {
        let pct = pct.min(100);
        let printed_pct = printed_pct.min(100);
        if (pct == self.wood_textures_pct && printed_pct == self.wood_textures_printed_pct)
            || self.wood_textures_cpu.is_empty()
        {
            return;
        }
        self.wood_textures = build_wood_textures_from_cpu(
            &self.context,
            &self.wood_textures_cpu,
            pct,
            printed_pct,
        );
        if let Some((tex, tw, slots)) = build_wood_atlas_from_cpu(
            &self.context,
            &self.wood_textures_cpu,
            pct,
            printed_pct,
        ) {
            self.wood_atlas = Some(tex);
            self.wood_atlas_tile_w = tw;
            self.wood_atlas_slots = slots;
        }
        self.wood_textures_pct = pct;
        self.wood_textures_printed_pct = printed_pct;
    }

    fn ensure_print_layer_texture(&mut self, printed_pct: u8) {
        let printed_pct = printed_pct.clamp(1, 100);
        if printed_pct == self.print_layer_pct {
            return;
        }
        self.print_layer_texture = build_print_layer_texture(&self.context, printed_pct);
        self.print_layer_pct = printed_pct;
    }

    /// Render `pieces` fully opaque into an offscreen texture matching `viewport` and blend that
    /// 2D image onto `target` with opacity `alpha` for a clean crossfade with zero X-ray bleed.
    #[allow(clippy::too_many_arguments)]
    fn composite_opaque_piece_grid_crossfade(
        &mut self,
        target: &RenderTarget<'_>,
        viewport: Viewport,
        scissor: ScissorBox,
        cam_state: &OrbitCamera,
        scene: &RenderSceneData,
        pieces: &[VoxelGrid],
        clear: ClearState,
        alpha: f32,
    ) {
        let w = viewport.width.max(1);
        let h = viewport.height.max(1);
        let color_tex = Texture2D::new_empty::<[u8; 4]>(
            &self.context,
            w,
            h,
            three_d::Interpolation::Linear,
            three_d::Interpolation::Linear,
            None,
            three_d::Wrapping::ClampToEdge,
            three_d::Wrapping::ClampToEdge,
        );
        let depth_tex = DepthTexture2D::new::<f32>(
            &self.context,
            w,
            h,
            three_d::Wrapping::ClampToEdge,
            three_d::Wrapping::ClampToEdge,
        );
        let off_target =
            RenderTarget::new(color_tex.as_color_target(None), depth_tex.as_depth_target());
        let off_vp = Viewport::new_at_origo(w, h);
        let off_sc = ScissorBox::new_at_origo(w, h);
        off_target.clear_partially(off_sc, clear);
        self.render_piece_grid(&off_target, off_vp, off_sc, cam_state, scene, pieces);
        drop(off_target);

        // Composite the offscreen opaque piece-grid image onto `target` with a 2D fullscreen quad.
        let quad_cpu = CpuMesh {
            positions: three_d::Positions::F32(vec![
                vec3(-1.0, -1.0, 0.0),
                vec3(1.0, -1.0, 0.0),
                vec3(1.0, 1.0, 0.0),
                vec3(-1.0, -1.0, 0.0),
                vec3(1.0, 1.0, 0.0),
                vec3(-1.0, 1.0, 0.0),
            ]),
            uvs: Some(vec![
                vec2(0.0, 1.0),
                vec2(1.0, 1.0),
                vec2(1.0, 0.0),
                vec2(0.0, 1.0),
                vec2(1.0, 0.0),
                vec2(0.0, 0.0),
            ]),
            ..Default::default()
        };
        let quad_mesh = Mesh::new(&self.context, &quad_cpu);
        let quad_mat = RawCrossfadeMaterial {
            texture: Texture2DRef::from_texture(color_tex),
            alpha: alpha.clamp(0.0, 1.0),
        };
        let ortho_cam = Camera::new_orthographic(
            viewport,
            vec3(0.0, 0.0, 1.0),
            vec3(0.0, 0.0, 0.0),
            vec3(0.0, 1.0, 0.0),
            2.0,
            0.0,
            2.0,
        );
        // Scale quad X to match viewport aspect so orthographic NDC fills the entire viewport.
        let mut quad = quad_mesh;
        let aspect = w as f32 / h as f32;
        quad.set_transformation(Mat4::from_nonuniform_scale(aspect, 1.0, 1.0));
        target.render_partially_with_material(scissor, &quad_mat, &ortho_cam, [&quad], &[]);
    }

    fn render_piece_grid(
        &mut self,
        target: &RenderTarget<'_>,
        viewport: Viewport,
        scissor: ScissorBox,
        cam_state: &OrbitCamera,
        scene: &RenderSceneData,
        pieces: &[VoxelGrid],
    ) {
        let count = pieces.len();
        if count == 0 {
            return;
        }
        let aspect = viewport.width as f32 / viewport.height.max(1) as f32;
        let (cols, rows) = compute_grid_dims(count, aspect);
        let cell_w = viewport.width as f32 / cols as f32;
        let cell_h = viewport.height as f32 / rows as f32;

        // Update viewer-fixed lighting without shadows so every piece cell renders crisply.
        let cam_offset = cam_state.position() - cam_state.target;
        let cam_pos = if cam_offset.magnitude2() > 1e-6 {
            cam_offset
        } else {
            vec3(0.0, 0.0, cam_state.distance.max(1.5))
        };
        let view_fwd = (-cam_pos).normalize();
        let cam_up = cam_state.up().normalize();
        let right_raw = view_fwd.cross(cam_up);
        let view_right = if right_raw.magnitude2() > 1e-6 {
            right_raw.normalize()
        } else {
            vec3(1.0, 0.0, 0.0)
        };
        let view_up = view_right.cross(view_fwd).normalize();
        let key_dir = (view_fwd * 0.62 + view_right * 0.50 - view_up * 0.68).normalize();
        let fill_dir = (view_fwd * 0.35 - view_right * 0.85 + view_up * 0.25).normalize();
        let rim_dir = (-view_fwd * 0.75 + view_right * 0.25 - view_up * 0.45).normalize();
        self.key_light.direction = key_dir;
        self.key_light_unshadowed.direction = key_dir;
        self.fill_light.direction = fill_dir;
        self.rim_light.direction = rim_dir;
        self.ambient_light.intensity = 0.22;
        self.fill_light.intensity = 0.40;
        self.rim_light.intensity = 0.50;
        self.key_light.intensity = 0.0;
        self.key_light_unshadowed.intensity = 2.05;

        let is_wood = !scene.options.material.is_solid();
        let wood_tint_pct = (scene.options.wood_tint_amount.clamp(0.0, 1.0) * 100.0).round() as u8;
        let texture_pct = if is_wood {
            (scene.options.texture_amount.clamp(0.0, 1.0) * 100.0).round() as u8
        } else {
            0
        };
        let printed_pct = (scene.options.printed_amount.clamp(0.0, 1.0) * 100.0).round() as u8;
        let show_3d_printed = printed_pct > 0;
        if show_3d_printed {
            self.ensure_print_layer_texture(printed_pct);
        }
        if is_wood && texture_pct > 0 {
            self.ensure_wood_texture_amount(texture_pct, printed_pct);
        }
        let open_pct = (scene.options.open_amount.clamp(0.0, 1.0) * 100.0).round() as u8;
        let chamfer_mm = (scene.options.chamfer_amount.clamp(0.0, 0.25) * 1000.0).round() as u16;

        let mut grid_opts = scene.options.clone();
        grid_opts.piece_visible = [true; MAX_PIECES];
        grid_opts.exploded = 0.0;
        grid_opts.highlight_piece = None;

        if self.piece_grid_cache.len() < count {
            self.piece_grid_cache.resize_with(count, || None);
        }

        let opaque_states = RenderStates {
            write_mask: WriteMask::COLOR_AND_DEPTH,
            depth_test: DepthTest::Less,
            cull: Cull::Back,
            blend: Blend::Disabled,
        };
        let mat = CpuMaterial {
            albedo: Srgba::WHITE,
            roughness: 0.44 - 0.10 * scene.options.printed_amount.clamp(0.0, 1.0),
            metallic: 0.06,
            ..Default::default()
        };
        let mut phys = PhysicalMaterial::new_opaque(&self.context, &mat);
        phys.render_states = opaque_states;

        let sx0 = scissor.x;
        let sy0 = scissor.y;
        let sx1 = scissor.x + scissor.width as i32;
        let sy1 = scissor.y + scissor.height as i32;

        for (idx, piece) in pieces.iter().enumerate() {
            if piece.max.x <= 0 || piece.max.y <= 0 || piece.max.z <= 0 {
                continue;
            }
            let col = idx % cols;
            let row = idx / cols;
            let x0 = viewport.x + (col as f32 * cell_w).round() as i32;
            let x1 = viewport.x + ((col + 1) as f32 * cell_w).round() as i32;
            let y_top = (rows - 1 - row) as f32 * cell_h;
            let y0 = viewport.y + y_top.round() as i32;
            let y1 = viewport.y + (y_top + cell_h).round() as i32;

            let sub_vp = Viewport {
                x: x0,
                y: y0,
                width: (x1 - x0).max(1) as u32,
                height: (y1 - y0).max(1) as u32,
            };
            let cx0 = x0.max(sx0);
            let cy0 = y0.max(sy0);
            let cx1 = x1.min(sx1);
            let cy1 = y1.min(sy1);
            if cx1 <= cx0 || cy1 <= cy0 {
                continue;
            }
            let sub_scissor = ScissorBox {
                x: cx0,
                y: cy0,
                width: (cx1 - cx0) as u32,
                height: (cy1 - cy0) as u32,
            };

        let show_edges = grid_opts.edges_amount > 0.005;
        let edges_amount = grid_opts.edges_amount.clamp(0.0, 1.0);
        let checkered_pct = (grid_opts.checkered_amount.clamp(0.0, 1.0) * 100.0).round() as u8;
        let global_opacity = grid_opts.opacity.clamp(0.0, 1.0);

        let cache_key = PieceCacheKey {
                grid_max: piece.max,
                center_max: piece.max,
                grid_data: piece.data.clone(),
                solid_pieces: grid_opts.solid_pieces,
                show_edges,
                open_pct,
                chamfer_mm,
                checkered_pct,
                highlight_piece: None,
                is_wood,
                wood_tint_pct,
                texture_pct,
                printed_pct,
                contact_ao: false,
                contact_ao_visible: [true; MAX_PIECES],
                voxel_colors_data: None,
                color_palette: Vec::new(),
                must_fill_data: None,
            };
            let needs_rebuild = self.piece_grid_cache[idx]
                .as_ref()
                .is_none_or(|c| c.key != cache_key);
            if needs_rebuild {
                let built = build_all_piece_meshes(
                    &self.context,
                    piece,
                    piece.max,
                    &grid_opts,
                    is_wood,
                    false,
                    None,
                    None,
                    &[],
                    None,
                );
                self.piece_grid_cache[idx] = Some(PieceMeshCache {
                    key: cache_key,
                    pieces: built,
                });
            }

            let sub_aspect = sub_vp.width as f32 / sub_vp.height.max(1) as f32;
            let cell_cam = Camera::new_perspective(
                sub_vp,
                cam_pos,
                vec3(0.0, 0.0, 0.0),
                cam_up,
                degrees(effective_vertical_fov_deg(sub_aspect)),
                0.1,
                500.0,
            );

            if let Some(ref cache) = self.piece_grid_cache[idx] {
                if global_opacity >= 0.99 {
                    for cp in &cache.pieces {
                        phys.albedo_texture = if texture_pct == 0 {
                            show_3d_printed.then(|| self.print_layer_texture.clone())
                        } else {
                            match grid_opts.material {
                                MaterialMode::SolidColors | MaterialMode::RestrictionColors => {
                                    show_3d_printed.then(|| self.print_layer_texture.clone())
                                }
                                MaterialMode::Wood(widx) => self.wood_textures.get(widx).cloned(),
                                MaterialMode::WoodPerPiece => {
                                    if self.wood_textures.is_empty() {
                                        None
                                    } else {
                                        Some(
                                            self.wood_textures[idx % self.wood_textures.len()]
                                                .clone(),
                                        )
                                    }
                                }
                            }
                        };
                        target.render_partially_with_material(
                            sub_scissor,
                            &phys,
                            &cell_cam,
                            [&cp.solid_mesh],
                            &[
                                &self.ambient_light,
                                &self.key_light_unshadowed,
                                &self.fill_light,
                                &self.rim_light,
                            ],
                        );
                    }
                } else if global_opacity > 0.01 {
                    let alpha = (global_opacity * 255.0).round().clamp(1.0, 255.0) as u8;
                    let mut tmat = PhysicalMaterial::new_transparent(
                        &self.context,
                        &CpuMaterial {
                            albedo: Srgba::WHITE,
                            roughness: 0.44,
                            metallic: 0.06,
                            ..Default::default()
                        },
                    );
                    tmat.render_states = RenderStates {
                        write_mask: WriteMask::COLOR,
                        depth_test: DepthTest::Less,
                        cull: Cull::Back,
                        blend: Blend::TRANSPARENCY,
                    };
                    for cp in &cache.pieces {
                        tmat.albedo_texture = if texture_pct == 0 {
                            show_3d_printed.then(|| self.print_layer_texture.clone())
                        } else {
                            match grid_opts.material {
                                MaterialMode::SolidColors | MaterialMode::RestrictionColors => {
                                    show_3d_printed.then(|| self.print_layer_texture.clone())
                                }
                                MaterialMode::Wood(widx) => self.wood_textures.get(widx).cloned(),
                                MaterialMode::WoodPerPiece => {
                                    if self.wood_textures.is_empty() {
                                        None
                                    } else {
                                        Some(
                                            self.wood_textures[idx % self.wood_textures.len()]
                                                .clone(),
                                        )
                                    }
                                }
                            }
                        };
                        let sorted = build_sorted_single_piece_mesh(&self.context, cp, cam_pos, alpha);
                        target.render_partially_with_material(
                            sub_scissor,
                            &tmat,
                            &cell_cam,
                            [&sorted],
                            &[
                                &self.ambient_light,
                                &self.key_light_unshadowed,
                                &self.fill_light,
                                &self.rim_light,
                            ],
                        );
                    }
                }

                if show_edges {
                    let edge_alpha = (edges_amount * 255.0).round().clamp(1.0, 255.0) as u8;
                    let mut cmat = if edges_amount >= 0.99 && global_opacity >= 0.99 {
                        let mut m = ColorMaterial::new_opaque(
                            &self.context,
                            &CpuMaterial {
                                albedo: Srgba::new(15, 16, 20, 255),
                                ..Default::default()
                            },
                        );
                        m.render_states = RenderStates {
                            write_mask: WriteMask::COLOR_AND_DEPTH,
                            depth_test: DepthTest::LessOrEqual,
                            cull: Cull::Back,
                            blend: Blend::Disabled,
                        };
                        m
                    } else {
                        let mut m = ColorMaterial::new_transparent(
                            &self.context,
                            &CpuMaterial {
                                albedo: Srgba::new(15, 16, 20, edge_alpha),
                                ..Default::default()
                            },
                        );
                        m.render_states = RenderStates {
                            write_mask: WriteMask::COLOR,
                            depth_test: DepthTest::LessOrEqual,
                            cull: Cull::Back,
                            blend: Blend::TRANSPARENCY,
                        };
                        m
                    };
                    let _ = &mut cmat;
                    for cp in &cache.pieces {
                        if let Some(ref edge_gpu) = cp.edge_mesh {
                            target.render_partially_with_material(
                                sub_scissor,
                                &cmat,
                                &cell_cam,
                                [edge_gpu],
                                &[],
                            );
                        }
                    }
                }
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

        let is_wood = !scene.options.material.is_solid();
        let wood_tint_pct = (scene.options.wood_tint_amount.clamp(0.0, 1.0) * 100.0).round() as u8;
        let texture_pct = if is_wood {
            (scene.options.texture_amount.clamp(0.0, 1.0) * 100.0).round() as u8
        } else {
            0
        };
        let printed_pct = (scene.options.printed_amount.clamp(0.0, 1.0) * 100.0).round() as u8;
        let show_3d_printed = printed_pct > 0;
        if show_3d_printed {
            self.ensure_print_layer_texture(printed_pct);
        }
        if is_wood && texture_pct > 0 {
            self.ensure_wood_texture_amount(texture_pct, printed_pct);
        }

        let open_pct = (scene.options.open_amount.clamp(0.0, 1.0) * 100.0).round() as u8;
        let chamfer_mm = (scene.options.chamfer_amount.clamp(0.0, 0.25) * 1000.0).round() as u16;

        // Enable cross-piece contact AO when puzzle is assembled (no exploded/animated/open offset).
        let is_displaced = scene
            .piece_offsets
            .iter()
            .any(|o| o.x.abs() > 0.01 || o.y.abs() > 0.01 || o.z.abs() > 0.01);
        let contact_ao = scene.options.exploded < 0.05
            && !is_displaced
            && scene.options.open_amount < 0.02;
        let contact_ao_visible = if contact_ao {
            scene.options.piece_visible
        } else {
            [true; MAX_PIECES]
        };

        let edges_amount = scene.options.edges_amount.clamp(0.0, 1.0);
        let show_edges = edges_amount > 0.005;
        let checkered_pct = (scene.options.checkered_amount.clamp(0.0, 1.0) * 100.0).round() as u8;
        let global_opacity = scene.options.opacity.clamp(0.0, 1.0);

        let show_inside_amount = scene.options.show_inside_amount.clamp(0.0, 1.0);
        let active_must_fill = if show_inside_amount > 0.005 {
            scene
                .must_fill_mask
                .as_ref()
                .filter(|m| m.max == scene.grid.max && m.count_nonzero() > 0)
        } else {
            None
        };
        let active_voxel_colors = scene
            .voxel_colors
            .as_ref()
            .filter(|vc| vc.max == scene.grid.max && !scene.color_palette.is_empty());
        let cache_key = PieceCacheKey {
            grid_max: scene.grid.max,
            center_max,
            grid_data: scene.grid.data.clone(),
            solid_pieces: scene.options.solid_pieces,
            show_edges,
            open_pct,
            chamfer_mm,
            checkered_pct,
            highlight_piece: scene.options.highlight_piece,
            is_wood,
            wood_tint_pct,
            texture_pct,
            printed_pct,
            contact_ao,
            contact_ao_visible,
            voxel_colors_data: active_voxel_colors.map(|vc| vc.data.clone()),
            color_palette: if active_voxel_colors.is_some() {
                scene.color_palette.clone()
            } else {
                Vec::new()
            },
            must_fill_data: active_must_fill.map(|m| m.data.clone()),
        };

        let needs_rebuild = self.cache.as_ref().is_none_or(|c| c.key != cache_key);
        if needs_rebuild {
            let pieces = build_all_piece_meshes(
                &self.context,
                &scene.grid,
                center_max,
                &scene.options,
                is_wood,
                contact_ao,
                None,
                active_voxel_colors,
                &scene.color_palette,
                active_must_fill,
            );
            self.cache = Some(PieceMeshCache {
                key: cache_key.clone(),
                pieces,
            });
            self.shadow_key = None;
            self.perf_stats.mesh_rebuilt = true;
            self.perf_stats.mesh_rebuild_count = self.perf_stats.mesh_rebuild_count.saturating_add(1);
        }

        // Build or reuse stationary metallic cage mesh when present.
        let mut active_cage_key: Option<CageCacheKey> = None;
        if let Some(ref cage) = scene.cage {
            if cage.max.x > 0 && cage.max.y > 0 && cage.max.z > 0 && cage.count_nonzero() > 0 {
                let mut norm_data = Vec::with_capacity(cage.data.len());
                for &v in &cage.data {
                    norm_data.push(u8::from(v != 0));
                }
                let ckey = CageCacheKey {
                    cage_max: cage.max,
                    center_max,
                    cage_data: norm_data,
                    solid_pieces: scene.options.solid_pieces,
                    show_edges,
                    open_pct,
                    chamfer_mm,
                    checkered_pct,
                };
                if self.cage_cache.as_ref().is_none_or(|c| c.key != ckey) {
                    let norm_grid = VoxelGrid {
                        max: cage.max,
                        data: ckey.cage_data.clone(),
                    };
                    let mut cage_opts = scene.options.clone();
                    cage_opts.highlight_piece = None;
                    let mut built = build_all_piece_meshes(
                        &self.context,
                        &norm_grid,
                        center_max,
                        &cage_opts,
                        false,
                        false,
                        Some([CAGE_COLOR.r(), CAGE_COLOR.g(), CAGE_COLOR.b()]),
                        None,
                        &[],
                        None,
                    );
                    if let Some(mesh) = built.pop() {
                        self.cage_cache = Some(CachedCageMesh {
                            key: ckey.clone(),
                            mesh,
                        });
                    } else {
                        self.cage_cache = None;
                    }
                    self.shadow_key = None;
                }
                if self.cage_cache.is_some() {
                    active_cage_key = Some(ckey);
                }
            }
        }
        let has_active_cage = active_cage_key.is_some() && self.cage_cache.is_some();

        let cached_pieces = &mut self.cache.as_mut().unwrap().pieces;
        let max_dim = center_max.x.max(center_max.y).max(center_max.z) as f32;

        // Per-piece world translation (disassembly animation + explode view).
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
            let t = anim + exp;
            piece_translations[i] = t;
            translations_mm[i] = [
                (t.x * 1000.0).round() as i32,
                (t.y * 1000.0).round() as i32,
                (t.z * 1000.0).round() as i32,
            ];
            cp.solid_mesh.set_transformation(Mat4::from_translation(t));
        }

        // Update studio three-point lighting rig in viewer/camera space so rotating the puzzle
        // makes lights and shadows sweep dynamically across its faces and notches without flipping.
        let view_fwd = (camera.target() - camera.position()).normalize();
        let cam_up = camera.up().normalize();
        let right_raw = view_fwd.cross(cam_up);
        let view_right = if right_raw.magnitude2() > 1e-6 {
            right_raw.normalize()
        } else {
            vec3(1.0, 0.0, 0.0)
        };
        let view_up = view_right.cross(view_fwd).normalize();

        // Keep fill and rim lights camera-attached so every face stays evenly readable while orbiting.
        // Keep the shadow-casting key light world-fixed by default so orbiting triggers ZERO shadow
        // map rebuilds (avoiding per-frame FBO/texture reallocation and keeping smooth 120+ FPS).
        let key_dir = if scene.options.camera_locked_shadows {
            (view_fwd * 0.62 + view_right * 0.50 - view_up * 0.68).normalize()
        } else {
            vec3(0.35, -0.90, -0.65).normalize()
        };
        let fill_dir = if scene.options.camera_locked_shadows {
            (view_fwd * 0.35 - view_right * 0.85 + view_up * 0.25).normalize()
        } else {
            (view_fwd * 0.72 - view_right * 0.45 - view_up * 0.30).normalize()
        };
        let rim_dir = (-view_fwd * 0.75 + view_right * 0.25 - view_up * 0.45).normalize();
        self.key_light.direction = key_dir;
        self.key_light_unshadowed.direction = key_dir;
        self.fill_light.direction = fill_dir;
        self.rim_light.direction = rim_dir;

        // Smoothly adjust lighting contrast according to shadow_amount (0.0 = none, 1.0 = default, 1.35 = stronger).
        let s = scene.options.shadow_amount.clamp(0.0, 1.35);
        let base_fill = if scene.options.camera_locked_shadows {
            0.36
        } else {
            0.55
        };
        let base_amb = if scene.options.camera_locked_shadows {
            0.18
        } else {
            0.24
        };
        if s <= 1.0 {
            self.ambient_light.intensity = base_amb;
            self.fill_light.intensity = base_fill;
            self.rim_light.intensity = 0.50;
            self.key_light.intensity = 2.10 * s;
            self.key_light_unshadowed.intensity = 2.10 * (1.0 - s);
        } else {
            let u = (s - 1.0) / 0.35;
            self.ambient_light.intensity = base_amb * (1.0 - 0.55 * u);
            self.fill_light.intensity = base_fill * (1.0 - 0.50 * u);
            self.rim_light.intensity = 0.50 * (1.0 - 0.30 * u);
            self.key_light.intensity = 2.10 * (1.0 + 0.18 * u);
            self.key_light_unshadowed.intensity = 0.0;
        }

        // Update directional shadow map when geometry, visibility, positions, or light direction change.
        let mut shadow_casters = [false; MAX_PIECES];
        for i in 0..MAX_PIECES {
            shadow_casters[i] = scene.options.piece_visible[i]
                && (scene.piece_opacity[i].clamp(0.0, 1.0) * global_opacity) >= 0.5;
        }
        let cage_eff_opacity = scene.cage_opacity.clamp(0.0, 1.0) * global_opacity;
        let cage_casts_shadow = has_active_cage && scene.options.show_cage && cage_eff_opacity >= 0.5;
        if s > 0.01 {
            let quant = if scene.options.camera_locked_shadows {
                20.0
            } else {
                1000.0
            };
            let key_dir_mm = [
                (key_dir.x * quant).round() as i32,
                (key_dir.y * quant).round() as i32,
                (key_dir.z * quant).round() as i32,
            ];
            let outer_casts_shadow = show_inside_amount < 0.5;
            let new_shadow_key = ShadowCacheKey {
                cache_key: cache_key.clone(),
                cage_key: if cage_casts_shadow {
                    active_cage_key.clone()
                } else {
                    None
                },
                piece_visible: shadow_casters,
                outer_casts_shadow,
                translations_mm,
                key_dir_mm,
            };
            if self.shadow_key.as_ref() != Some(&new_shadow_key) {
                let mut casters: Vec<&Mesh> = cached_pieces
                    .iter()
                    .filter(|cp| {
                        shadow_casters[cp.piece_idx] && (!cp.is_outer_shell || outer_casts_shadow)
                    })
                    .map(|cp| &cp.solid_mesh)
                    .collect();
                if cage_casts_shadow {
                    if let Some(ref c) = self.cage_cache {
                        casters.push(&c.mesh.solid_mesh);
                    }
                }
                if casters.is_empty() {
                    self.key_light.clear_shadow_map();
                } else {
                    let _ = self
                        .key_light
                        .generate_shadow_map(SHADOW_MAP_SIZE, casters.iter().copied());
                }
                self.shadow_key = Some(new_shadow_key);
                self.perf_stats.shadow_rebuilt = true;
                self.perf_stats.shadow_rebuild_count =
                    self.perf_stats.shadow_rebuild_count.saturating_add(1);
            }
        } else if self.shadow_key.is_some() {
            self.key_light.clear_shadow_map();
            self.shadow_key = None;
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
            roughness: 0.44 - 0.10 * scene.options.printed_amount.clamp(0.0, 1.0),
            metallic: 0.06,
            ..Default::default()
        };
        let mut phys = PhysicalMaterial::new_opaque(&self.context, &mat);
        phys.render_states = opaque_states;

        let mut fading_indices: Vec<(usize, f32, f32)> = Vec::new();
        let cam_pos = camera.position();

        for (ci, cp) in cached_pieces.iter().enumerate() {
            let mut opacity = scene.piece_opacity[cp.piece_idx].clamp(0.0, 1.0) * global_opacity;
            if cp.is_outer_shell {
                opacity *= 1.0 - show_inside_amount;
            }
            if !scene.options.piece_visible[cp.piece_idx] || opacity <= 0.01 {
                continue;
            }
            if opacity < 0.99 {
                let world_c = cp.centroid + piece_translations[cp.piece_idx];
                fading_indices.push((ci, opacity, (world_c - cam_pos).magnitude2()));
                continue;
            }
            phys.albedo_texture = if texture_pct == 0 {
                show_3d_printed.then(|| self.print_layer_texture.clone())
            } else {
                match scene.options.material {
                    MaterialMode::SolidColors | MaterialMode::RestrictionColors => {
                        show_3d_printed.then(|| self.print_layer_texture.clone())
                    }
                    MaterialMode::Wood(idx) => self.wood_textures.get(idx).cloned(),
                    MaterialMode::WoodPerPiece => {
                        if self.wood_textures.is_empty() {
                            None
                        } else {
                            Some(
                                self.wood_textures[cp.piece_idx % self.wood_textures.len()].clone(),
                            )
                        }
                    }
                }
            };
            target.render_partially_with_material(
                scissor,
                &phys,
                camera,
                [&cp.solid_mesh],
                &[
                    &self.ambient_light,
                    &self.key_light,
                    &self.key_light_unshadowed,
                    &self.fill_light,
                    &self.rim_light,
                ],
            );
        }

        // Pass 1b: Stationary brushed-steel immovable cage (never explodes or slides).
        if has_active_cage && scene.options.show_cage && cage_eff_opacity >= 0.99 {
            if let Some(ref c) = self.cage_cache {
                let mut cage_mat = PhysicalMaterial::new_opaque(
                    &self.context,
                    &CpuMaterial {
                        albedo: Srgba::WHITE,
                        roughness: 0.36,
                        metallic: 0.45,
                        ..Default::default()
                    },
                );
                cage_mat.render_states = opaque_states;
                target.render_partially_with_material(
                    scissor,
                    &cage_mat,
                    camera,
                    [&c.mesh.solid_mesh],
                    &[
                        &self.ambient_light,
                        &self.key_light,
                        &self.key_light_unshadowed,
                        &self.fill_light,
                        &self.rim_light,
                    ],
                );
            }
        }

        // Pass 2 (opaque mode): edge outlines right after opaque geometry so hidden back edges are depth-occluded.
        if show_edges && global_opacity >= 0.99 {
            let edge_alpha = (edges_amount * 255.0).round().clamp(1.0, 255.0) as u8;
            let cmat = if edges_amount >= 0.99 {
                let mut m = ColorMaterial::new_opaque(
                    &self.context,
                    &CpuMaterial {
                        albedo: Srgba::new(15, 16, 20, 255),
                        ..Default::default()
                    },
                );
                m.render_states = RenderStates {
                    write_mask: WriteMask::COLOR_AND_DEPTH,
                    depth_test: DepthTest::LessOrEqual,
                    cull: Cull::Back,
                    blend: Blend::Disabled,
                };
                m
            } else {
                let mut m = ColorMaterial::new_transparent(
                    &self.context,
                    &CpuMaterial {
                        albedo: Srgba::new(15, 16, 20, edge_alpha),
                        ..Default::default()
                    },
                );
                m.render_states = RenderStates {
                    write_mask: WriteMask::COLOR,
                    depth_test: DepthTest::LessOrEqual,
                    cull: Cull::Back,
                    blend: Blend::TRANSPARENCY,
                };
                m
            };
            for cp in cached_pieces.iter_mut() {
                let eff_op = scene.piece_opacity[cp.piece_idx].clamp(0.0, 1.0)
                    * if cp.is_outer_shell {
                        1.0 - show_inside_amount
                    } else {
                        1.0
                    };
                if !scene.options.piece_visible[cp.piece_idx] || eff_op < 0.5 {
                    continue;
                }
                if let Some(ref mut edge_gpu) = cp.edge_mesh {
                    edge_gpu.set_transformation(Mat4::from_translation(
                        piece_translations[cp.piece_idx],
                    ));
                    target.render_partially_with_material(scissor, &cmat, camera, [edge_gpu], &[]);
                }
            }
            if has_active_cage && scene.options.show_cage && cage_eff_opacity >= 0.5 {
                if let Some(ref c) = self.cage_cache {
                    if let Some(ref edge_gpu) = c.mesh.edge_mesh {
                        target.render_partially_with_material(
                            scissor,
                            &cmat,
                            camera,
                            [edge_gpu],
                            &[],
                        );
                    }
                }
            }
        }

        // Pass 2b: Exact global back-to-front triangle-sorted translucent pass
        // (covers both global Opacity < 1.0 and disassembly fade-outs, plus translucent solid cage).
        let include_translucent_cage = has_active_cage
            && scene.options.show_cage
            && cage_eff_opacity > 0.01
            && cage_eff_opacity < 0.99;
        if !fading_indices.is_empty() || include_translucent_cage {
            let mut piece_alpha_u8 = [0u8; MAX_PIECES];
            let mut outer_alpha_u8 = [0u8; MAX_PIECES];
            for &(ci, opacity, _) in &fading_indices {
                let cp = &cached_pieces[ci];
                let a = (opacity * 255.0).round().clamp(1.0, 254.0) as u8;
                if cp.is_outer_shell {
                    outer_alpha_u8[cp.piece_idx] = a;
                } else {
                    piece_alpha_u8[cp.piece_idx] = a;
                }
            }
            let cage_alpha_u8 = if include_translucent_cage {
                (cage_eff_opacity * 255.0).round().clamp(1.0, 254.0) as u8
            } else {
                0
            };
            let material_tag = match scene.options.material {
                MaterialMode::SolidColors | MaterialMode::RestrictionColors => 0u8,
                MaterialMode::WoodPerPiece => 1u8,
                MaterialMode::Wood(idx) => 2u8.saturating_add(idx as u8),
            };
            let cam_dir_v = cam_pos - camera.target();
            let cam_dist = cam_dir_v.magnitude();
            let cam_dir_n = if cam_dist > 1e-4 {
                cam_dir_v / cam_dist
            } else {
                vec3(0.0, 0.0, 1.0)
            };
            let sort_key = TranslucentSortKey {
                cache_key: cache_key.clone(),
                cage_key: active_cage_key.clone(),
                include_cage: include_translucent_cage,
                piece_visible: scene.options.piece_visible,
                piece_alpha_u8,
                outer_alpha_u8,
                cage_alpha_u8,
                translations_mm,
                material_tag,
                cam_dir_q: [
                    (cam_dir_n.x * 40.0).round() as i32,
                    (cam_dir_n.y * 40.0).round() as i32,
                    (cam_dir_n.z * 40.0).round() as i32,
                ],
                cam_dist_q: (cam_dist * 4.0).round() as i32,
            };

            let need_resort = self
                .translucent_cache
                .as_ref()
                .is_none_or(|tc| tc.key != sort_key);
            if need_resort {
                let use_atlas = !scene.options.material.is_solid()
                    && texture_pct > 0
                    && self.wood_atlas.is_some();
                let num_slots = self.wood_atlas_slots;
                let tile_w = self.wood_atlas_tile_w;
                let white_slot = num_slots.saturating_sub(1);

                let mut total_tris = 0usize;
                for &(ci, _, _) in &fading_indices {
                    total_tris += cached_pieces[ci].tri_voxel_centers.len();
                }
                if include_translucent_cage {
                    if let Some(ref c) = self.cage_cache {
                        total_tris += c.mesh.tri_voxel_centers.len();
                    }
                }

                // Exact grid-voxel back-to-front painter's order using L1 (Manhattan) distance
                // from the camera to each triangle's owning voxel center. This guarantees that
                // if voxel A occludes voxel B along any ray, A strictly sorts after B, preventing
                // per-triangle sawtooth inversions across adjacent piece seams.
                // `(l1_dist, source_is_cage, cache_piece_idx, tri_idx)`
                let mut order: Vec<(f32, bool, usize, usize)> = Vec::with_capacity(total_tris);
                for &(ci, _, _) in &fading_indices {
                    let cp = &cached_pieces[ci];
                    let t = piece_translations[cp.piece_idx];
                    for (ti, &vc) in cp.tri_voxel_centers.iter().enumerate() {
                        let d1 = voxel_l1_dist(vc + t, cam_pos);
                        order.push((d1, false, ci, ti));
                    }
                }
                if include_translucent_cage {
                    if let Some(ref c) = self.cage_cache {
                        for (ti, &vc) in c.mesh.tri_voxel_centers.iter().enumerate() {
                            let d1 = voxel_l1_dist(vc, cam_pos);
                            order.push((d1, true, 0, ti));
                        }
                    }
                }
                order.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));

                let mut pos_out = Vec::with_capacity(order.len() * 3);
                let mut norm_out = Vec::with_capacity(order.len() * 3);
                let mut uv_out = Vec::with_capacity(order.len() * 3);
                let mut col_out = Vec::with_capacity(order.len() * 3);

                for &(_, is_cage, ci, ti) in &order {
                    let (cp, trans, alpha, slot) = if is_cage {
                        let c = self.cage_cache.as_ref().unwrap();
                        (&c.mesh, vec3(0.0, 0.0, 0.0), cage_alpha_u8, white_slot)
                    } else {
                        let cp = &cached_pieces[ci];
                        let s = match scene.options.material {
                            MaterialMode::SolidColors | MaterialMode::RestrictionColors => white_slot,
                            MaterialMode::Wood(idx) => idx.min(white_slot.saturating_sub(1)),
                            MaterialMode::WoodPerPiece => {
                                if white_slot == 0 {
                                    0
                                } else {
                                    cp.piece_idx % white_slot
                                }
                            }
                        };
                        let a = if cp.is_outer_shell {
                            outer_alpha_u8[cp.piece_idx]
                        } else {
                            piece_alpha_u8[cp.piece_idx]
                        };
                        (
                            cp,
                            piece_translations[cp.piece_idx],
                            a,
                            s,
                        )
                    };
                    let base = ti * 3;
                    let tri_uvs = [
                        cp.solid_uvs[base],
                        cp.solid_uvs[base + 1],
                        cp.solid_uvs[base + 2],
                    ];
                    let mapped_uvs = if use_atlas {
                        map_tri_uvs_to_atlas(tri_uvs, slot, num_slots, tile_w)
                    } else {
                        tri_uvs
                    };
                    for k in 0..3 {
                        let vi = base + k;
                        pos_out.push(cp.solid_positions[vi] + trans);
                        norm_out.push(cp.solid_normals[vi]);
                        uv_out.push(mapped_uvs[k]);
                        let c = cp.solid_colors[vi];
                        col_out.push(Srgba::new(c.r, c.g, c.b, alpha));
                    }
                }

                let cpu = CpuMesh {
                    positions: three_d::Positions::F32(pos_out),
                    normals: Some(norm_out),
                    uvs: Some(uv_out),
                    colors: Some(col_out),
                    ..Default::default()
                };
                self.translucent_cache = Some(TranslucentSortCache {
                    key: sort_key,
                    mesh: Mesh::new(&self.context, &cpu),
                });
            }

            if let Some(ref tc) = self.translucent_cache {
                let mut tmat = PhysicalMaterial::new_transparent(
                    &self.context,
                    &CpuMaterial {
                        albedo: Srgba::WHITE,
                        roughness: 0.44,
                        metallic: 0.06,
                        ..Default::default()
                    },
                );
                tmat.albedo_texture = if scene.options.material.is_solid() || texture_pct == 0 {
                    show_3d_printed.then(|| self.print_layer_texture.clone())
                } else {
                    self.wood_atlas.clone()
                };
                tmat.render_states = RenderStates {
                    write_mask: WriteMask::COLOR,
                    depth_test: DepthTest::Less,
                    cull: Cull::Back,
                    blend: Blend::TRANSPARENCY,
                };
                target.render_partially_with_material(
                    scissor,
                    &tmat,
                    camera,
                    [&tc.mesh],
                    &[
                        &self.ambient_light,
                        &self.key_light,
                        &self.key_light_unshadowed,
                        &self.fill_light,
                        &self.rim_light,
                    ],
                );
            }
        }

        // Pass 2c (translucent / X-ray mode): draw edges AFTER translucent fills so internal edges remain visible.
        if show_edges && global_opacity < 0.99 {
            let edge_alpha = (edges_amount * 255.0).round().clamp(1.0, 255.0) as u8;
            let mut cmat = ColorMaterial::new_transparent(
                &self.context,
                &CpuMaterial {
                    albedo: Srgba::new(15, 16, 20, edge_alpha),
                    ..Default::default()
                },
            );
            cmat.render_states = RenderStates {
                write_mask: WriteMask::COLOR,
                depth_test: DepthTest::LessOrEqual,
                cull: Cull::Back,
                blend: Blend::TRANSPARENCY,
            };
            for cp in cached_pieces.iter_mut() {
                let eff_op = scene.piece_opacity[cp.piece_idx].clamp(0.0, 1.0)
                    * if cp.is_outer_shell {
                        1.0 - show_inside_amount
                    } else {
                        1.0
                    };
                if !scene.options.piece_visible[cp.piece_idx] || eff_op < 0.5 {
                    continue;
                }
                if let Some(ref mut edge_gpu) = cp.edge_mesh {
                    edge_gpu.set_transformation(Mat4::from_translation(
                        piece_translations[cp.piece_idx],
                    ));
                    target.render_partially_with_material(scissor, &cmat, camera, [edge_gpu], &[]);
                }
            }
            if has_active_cage && scene.options.show_cage && cage_eff_opacity >= 0.5 {
                if let Some(ref c) = self.cage_cache {
                    if let Some(ref edge_gpu) = c.mesh.edge_mesh {
                        target.render_partially_with_material(
                            scissor,
                            &cmat,
                            camera,
                            [edge_gpu],
                            &[],
                        );
                    }
                }
            }
        }

        // Pass 3: Translucent outside-only ghost rasters (hidden pieces still inside + optional target).
        let ghost_render_states = RenderStates {
            write_mask: WriteMask::COLOR,
            depth_test: DepthTest::LessOrEqual,
            cull: Cull::Back,
            blend: Blend::TRANSPARENCY,
        };

        for cp in cached_pieces.iter_mut() {
            if cp.is_outer_shell
                || scene.options.piece_visible[cp.piece_idx]
                || scene.piece_opacity[cp.piece_idx] <= 0.01
            {
                continue;
            }
            if let Some(ref mut ghost_gpu) = cp.ghost_raster_mesh {
                ghost_gpu.set_transformation(Mat4::from_translation(
                    piece_translations[cp.piece_idx],
                ));
                let alpha = (105.0 * scene.piece_opacity[cp.piece_idx].clamp(0.0, 1.0)).round() as u8;
                let mut cmat = ColorMaterial::new_transparent(
                    &self.context,
                    &CpuMaterial {
                        albedo: Srgba::new(cp.color.r, cp.color.g, cp.color.b, alpha),
                        ..Default::default()
                    },
                );
                cmat.render_states = ghost_render_states;
                target.render_partially_with_material(scissor, &cmat, camera, [ghost_gpu], &[]);
            }
        }

        if has_active_cage && !scene.options.show_cage && scene.cage_opacity > 0.01 {
            if let Some(ref c) = self.cage_cache {
                if let Some(ref ghost_gpu) = c.mesh.ghost_raster_mesh {
                    let mut cmat = ColorMaterial::new_transparent(
                        &self.context,
                        &CpuMaterial {
                            albedo: Srgba::new(CAGE_COLOR.r(), CAGE_COLOR.g(), CAGE_COLOR.b(), 110),
                            ..Default::default()
                        },
                    );
                    cmat.render_states = ghost_render_states;
                    target.render_partially_with_material(scissor, &cmat, camera, [ghost_gpu], &[]);
                }
            }
        }

        if scene.options.show_result_overlay {
            if let Some(ref res) = scene.result_overlay {
                if res.max.x > 0 && res.max.y > 0 && res.max.z > 0 {
                    let rkey = ResultRasterKey {
                        res_max: res.max,
                        center_max,
                        res_data: res.data.clone(),
                    };
                    let needs_raster = self
                        .result_raster
                        .as_ref()
                        .is_none_or(|c| c.key != rkey);
                    if needs_raster {
                        let mesh = build_outside_raster_mesh(&self.context, res, center_max, None);
                        self.result_raster = Some(CachedResultRaster { key: rkey, mesh });
                    }
                    if let Some(ref cached) = self.result_raster {
                        let mut cmat = ColorMaterial::new_transparent(
                            &self.context,
                            &CpuMaterial {
                                albedo: Srgba::new(125, 220, 150, 130),
                                ..Default::default()
                            },
                        );
                        cmat.render_states = ghost_render_states;
                        target.render_partially_with_material(
                            scissor,
                            &cmat,
                            camera,
                            [&cached.mesh],
                            &[],
                        );
                    }
                }
            }
        }

        // Pass 4: 2D-editor hover preview highlight (active Z-layer frame + preview voxel boxes).
        if !scene.hover_cells.is_empty() || scene.hover_layer.is_some() {
            let hkey = HoverCacheKey {
                grid_max: scene.grid.max,
                center_max,
                cells: scene.hover_cells.clone(),
                layer: scene.hover_layer,
            };
            let needs_hover = self.hover_cache.as_ref().is_none_or(|c| c.key != hkey);
            if needs_hover {
                let (fill_mesh, wire_mesh, layer_mesh) =
                    build_hover_meshes(&self.context, &hkey);
                self.hover_cache = Some(CachedHoverMeshes {
                    key: hkey,
                    fill_mesh,
                    wire_mesh,
                    layer_mesh,
                });
            }
            if let Some(ref cached) = self.hover_cache {
                if let Some(ref layer_mesh) = cached.layer_mesh {
                    let mut lmat = ColorMaterial::new_transparent(
                        &self.context,
                        &CpuMaterial {
                            albedo: Srgba::new(115, 195, 255, 120),
                            ..Default::default()
                        },
                    );
                    lmat.render_states = ghost_render_states;
                    target.render_partially_with_material(
                        scissor,
                        &lmat,
                        camera,
                        [layer_mesh],
                        &[],
                    );
                }
                let (fill_col, wire_col) = if scene.hover_is_erase {
                    (
                        Srgba::new(255, 86, 76, 95),
                        Srgba::new(255, 118, 105, 240),
                    )
                } else {
                    (
                        Srgba::new(255, 224, 96, 85),
                        Srgba::new(255, 236, 120, 240),
                    )
                };
                if let Some(ref fill_mesh) = cached.fill_mesh {
                    let mut fmat = ColorMaterial::new_transparent(
                        &self.context,
                        &CpuMaterial {
                            albedo: fill_col,
                            ..Default::default()
                        },
                    );
                    fmat.render_states = ghost_render_states;
                    target.render_partially_with_material(
                        scissor,
                        &fmat,
                        camera,
                        [fill_mesh],
                        &[],
                    );
                }
                if let Some(ref wire_mesh) = cached.wire_mesh {
                    let mut wmat = ColorMaterial::new_transparent(
                        &self.context,
                        &CpuMaterial {
                            albedo: wire_col,
                            ..Default::default()
                        },
                    );
                    wmat.render_states = ghost_render_states;
                    target.render_partially_with_material(
                        scissor,
                        &wmat,
                        camera,
                        [wire_mesh],
                        &[],
                    );
                }
            }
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

    pub fn last_perf_stats(&self) -> RenderPerfStats {
        self.0
            .lock()
            .map(|r| r.last_perf_stats())
            .unwrap_or_default()
    }

    pub fn gl_renderer_name(&self) -> String {
        self.0
            .lock()
            .map(|r| r.gl_renderer_name().to_string())
            .unwrap_or_default()
    }

    pub fn set_gpu_timing_enabled(&self, enabled: bool) {
        if let Ok(mut r) = self.0.lock() {
            r.set_gpu_timing_enabled(enabled);
        }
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

    pub fn render_offscreen_rgba(
        &self,
        gl: &glow::Context,
        width: u32,
        height: u32,
        scene: &RenderSceneData,
        cam_snapshot: &OrbitCamera,
    ) -> Vec<u8> {
        self.0
            .lock()
            .unwrap()
            .render_to_rgba(gl, width, height, scene, cam_snapshot)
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

    pub fn last_perf_stats(&self) -> RenderPerfStats {
        WASM_RENDERER.with(|cell| {
            cell.borrow()
                .as_ref()
                .map_or_else(RenderPerfStats::default, ThreeDRenderer::last_perf_stats)
        })
    }

    pub fn gl_renderer_name(&self) -> String {
        WASM_RENDERER.with(|cell| {
            cell.borrow()
                .as_ref()
                .map(|r| r.gl_renderer_name().to_string())
                .unwrap_or_default()
        })
    }

    pub fn set_gpu_timing_enabled(&self, enabled: bool) {
        WASM_RENDERER.with(|cell| {
            if let Some(r) = cell.borrow_mut().as_mut() {
                r.set_gpu_timing_enabled(enabled);
            }
        });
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

/// Render the 3D viewport and return `true` if the user actively dragged/zoomed the camera.
pub fn show_3d_viewport(
    ui: &mut egui::Ui,
    renderer: &SharedRenderer,
    scene: RenderSceneData,
    camera: &mut OrbitCamera,
    desired_size: Vec2,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(desired_size, Sense::click_and_drag());
    let mut user_interacted = false;

    // Multi-touch gestures (2-finger pinch to zoom + 2-finger pan)
    let multi_touch = ui.input(|i| i.multi_touch());
    let mut handled_multitouch = false;
    if let Some(mt) = multi_touch {
        if rect.contains(mt.center_pos) || response.hovered() || response.dragged() {
            handled_multitouch = true;
            user_interacted = true;
            if !camera.drag_active {
                camera.pivot = pick_voxel_pivot(&scene, camera, rect, mt.center_pos);
                camera.drag_active = true;
            }
            if mt.zoom_delta.is_finite() && (mt.zoom_delta - 1.0).abs() > 0.001 {
                let factor = (1.0 / mt.zoom_delta).clamp(0.7, 1.45);
                camera.distance = (camera.distance * factor).clamp(1.5, 120.0);
            }
            if mt.translation_delta.length_sq() > 0.001 {
                camera.pan_in_view_plane(mt.translation_delta, rect.height());
            }
        }
    }

    // Orbit (1-finger touch / LMB), pan (Shift+LMB / MMB / RMB), zoom (wheel)
    if !handled_multitouch {
        let is_dragging = response.dragged_by(egui::PointerButton::Primary)
            || response.dragged_by(egui::PointerButton::Middle)
            || response.dragged_by(egui::PointerButton::Secondary);

        if is_dragging && !camera.drag_active {
            let press_pos = ui
                .input(|i| i.pointer.press_origin().or_else(|| i.pointer.interact_pos()))
                .unwrap_or_else(|| rect.center());
            camera.pivot = pick_voxel_pivot(&scene, camera, rect, press_pos);
            camera.drag_active = true;
        }

        let drag = response.drag_delta();
        if response.dragged_by(egui::PointerButton::Primary) {
            user_interacted = true;
            if drag.length_sq() > 0.0 {
                if ui.input(|i| i.modifiers.shift) {
                    camera.pan_in_view_plane(drag, rect.height());
                } else {
                    let pivot = camera.pivot.unwrap_or(camera.target);
                    camera.orbit_relative(drag, pivot);
                }
            }
        } else if response.dragged_by(egui::PointerButton::Middle)
            || response.dragged_by(egui::PointerButton::Secondary)
        {
            user_interacted = true;
            if drag.length_sq() > 0.0 {
                camera.pan_in_view_plane(drag, rect.height());
            }
        } else if !is_dragging {
            camera.drag_active = false;
            camera.pivot = None;
        }
    }

    if response.hovered() && !handled_multitouch {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.1 {
            user_interacted = true;
            let factor = (1.0 - scroll * 0.002).clamp(0.75, 1.35);
            camera.distance = (camera.distance * factor).clamp(1.5, 120.0);
        }
    }

    if response.double_clicked() {
        camera.reset_for_grid(&scene.grid);
    }

    let grid_count = scene
        .piece_grid
        .as_ref()
        .map(Vec::len)
        .filter(|&n| n > 0);
    let callback = renderer.make_callback(scene, camera.clone());

    ui.painter().add(egui::PaintCallback {
        rect,
        callback: Arc::new(callback),
    });

    if let Some(count) = grid_count {
        let aspect = rect.width() / rect.height().max(1.0);
        let (cols, rows) = compute_grid_dims(count, aspect);
        let cell_w = rect.width() / cols as f32;
        let cell_h = rect.height() / rows as f32;
        let painter = ui.painter_at(rect);
        let border_col = if ui.visuals().dark_mode {
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 28)
        } else {
            egui::Color32::from_rgba_unmultiplied(0, 0, 0, 36)
        };
        let border = egui::Stroke::new(1.0, border_col);
        for c in 1..cols {
            let x = rect.left() + c as f32 * cell_w;
            painter.line_segment(
                [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                border,
            );
        }
        for r in 1..rows {
            let y = rect.top() + r as f32 * cell_h;
            painter.line_segment(
                [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
                border,
            );
        }
        let font = egui::FontId::proportional(13.0);
        for idx in 0..count {
            let col = idx % cols;
            let row = idx / cols;
            let x = rect.left() + col as f32 * cell_w + 8.0;
            let y = rect.top() + row as f32 * cell_h + 6.0;
            let color = piece_color((idx + 1) as u8);
            painter.text(
                egui::pos2(x, y),
                egui::Align2::LEFT_TOP,
                format!("#{}", idx + 1),
                font.clone(),
                color,
            );
        }
    }

    user_interacted
}

/// Raycast from `screen_pos` through the perspective camera onto all currently visible voxels.
/// If a piece is hit, returns the world-space center of that piece's bounding box; otherwise
/// returns `None` so orbiting falls back to the viewport center (`camera.target`).
fn pick_voxel_pivot(
    scene: &RenderSceneData,
    camera: &OrbitCamera,
    rect: egui::Rect,
    screen_pos: egui::Pos2,
) -> Option<Vec3> {
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let ndc_x = ((screen_pos.x - rect.center().x) / (w * 0.5)).clamp(-2.0, 2.0);
    let ndc_y = -((screen_pos.y - rect.center().y) / (h * 0.5)).clamp(-2.0, 2.0);
    let aspect = w / h;
    let tan_half_fov = (effective_vertical_fov_deg(aspect).to_radians() * 0.5).tan();

    let ray_origin = camera.position();
    let ray_dir = (camera.forward()
        + camera.right() * (ndc_x * aspect * tan_half_fov)
        + camera.up() * (ndc_y * tan_half_fov))
        .normalize();

    let center_max = match scene.result_overlay {
        Some(ref res) if res.max.x > 0 && res.max.y > 0 && res.max.z > 0 => res.max,
        _ => scene.grid.max,
    };
    if scene.grid.max.x <= 0 || scene.grid.max.y <= 0 || scene.grid.max.z <= 0 {
        return None;
    }

    let half_x = (center_max.x as f32 - 1.0) * 0.5;
    let half_y = (center_max.y as f32 - 1.0) * 0.5;
    let half_z = (center_max.z as f32 - 1.0) * 0.5;
    let max_dim = center_max.x.max(center_max.y).max(center_max.z) as f32;

    // Compute per-piece centroid, bounding box, & translation matching `render_scene`.
    let mut sum_wp = [vec3(0.0, 0.0, 0.0); MAX_PIECES];
    let mut bbox_min = [vec3(f32::INFINITY, f32::INFINITY, f32::INFINITY); MAX_PIECES];
    let mut bbox_max = [vec3(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY); MAX_PIECES];
    let mut counts = [0u32; MAX_PIECES];
    let g = &scene.grid;
    for z in 0..g.max.z {
        for y in 0..g.max.y {
            for x in 0..g.max.x {
                let v = g.get(x, y, z);
                if v >= 1 && (v as usize) <= MAX_PIECES {
                    let i = (v - 1) as usize;
                    let wp = vec3(x as f32 - half_x, -(y as f32 - half_y), -(z as f32 - half_z));
                    sum_wp[i] += wp;
                    bbox_min[i].x = bbox_min[i].x.min(wp.x);
                    bbox_min[i].y = bbox_min[i].y.min(wp.y);
                    bbox_min[i].z = bbox_min[i].z.min(wp.z);
                    bbox_max[i].x = bbox_max[i].x.max(wp.x);
                    bbox_max[i].y = bbox_max[i].y.max(wp.y);
                    bbox_max[i].z = bbox_max[i].z.max(wp.z);
                    counts[i] += 1;
                }
            }
        }
    }

    let mut translations = [vec3(0.0, 0.0, 0.0); MAX_PIECES];
    let mut pickable = [false; MAX_PIECES];
    for i in 0..MAX_PIECES {
        if counts[i] == 0 || !scene.options.piece_visible[i] || scene.piece_opacity[i] < 0.1 {
            continue;
        }
        let o = scene.piece_offsets[i];
        let exited = o.x.abs() >= 30.0 || o.y.abs() >= 30.0 || o.z.abs() >= 30.0;
        if exited {
            continue;
        }
        let anim = vec3(o.x, -o.y, -o.z);
        let exp = if scene.options.exploded > 0.001 {
            (sum_wp[i] / counts[i] as f32) * (scene.options.exploded * (0.6 + max_dim * 0.06))
        } else {
            vec3(0.0, 0.0, 0.0)
        };
        translations[i] = anim + exp;
        pickable[i] = true;
    }

    let inv_dir = vec3(
        if ray_dir.x.abs() > 1e-6 { 1.0 / ray_dir.x } else { f32::INFINITY },
        if ray_dir.y.abs() > 1e-6 { 1.0 / ray_dir.y } else { f32::INFINITY },
        if ray_dir.z.abs() > 1e-6 { 1.0 / ray_dir.z } else { f32::INFINITY },
    );

    let mut best_t = f32::INFINITY;
    let mut best_piece: Option<usize> = None;
    for z in 0..g.max.z {
        for y in 0..g.max.y {
            for x in 0..g.max.x {
                let v = g.get(x, y, z);
                if v == 0 || (v as usize) > MAX_PIECES {
                    continue;
                }
                let i = (v - 1) as usize;
                if !pickable[i] {
                    continue;
                }
                let c = vec3(x as f32 - half_x, -(y as f32 - half_y), -(z as f32 - half_z))
                    + translations[i];
                let min_b = c - vec3(0.5, 0.5, 0.5);
                let max_b = c + vec3(0.5, 0.5, 0.5);

                let tx1 = (min_b.x - ray_origin.x) * inv_dir.x;
                let tx2 = (max_b.x - ray_origin.x) * inv_dir.x;
                let mut tmin = tx1.min(tx2);
                let mut tmax = tx1.max(tx2);

                let ty1 = (min_b.y - ray_origin.y) * inv_dir.y;
                let ty2 = (max_b.y - ray_origin.y) * inv_dir.y;
                tmin = tmin.max(ty1.min(ty2));
                tmax = tmax.min(ty1.max(ty2));

                let tz1 = (min_b.z - ray_origin.z) * inv_dir.z;
                let tz2 = (max_b.z - ray_origin.z) * inv_dir.z;
                tmin = tmin.max(tz1.min(tz2));
                tmax = tmax.min(tz1.max(tz2));

                if tmax >= tmin.max(0.05) {
                    let t = if tmin >= 0.05 { tmin } else { tmax };
                    if t < best_t {
                        best_t = t;
                        best_piece = Some(i);
                    }
                }
            }
        }
    }

    let mut best_pivot = best_piece.map(|i| (bbox_min[i] + bbox_max[i]) * 0.5 + translations[i]);

    if scene.options.show_cage {
        if let Some(ref cage) = scene.cage {
            let mut c_min = vec3(f32::INFINITY, f32::INFINITY, f32::INFINITY);
            let mut c_max = vec3(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
            let mut cage_hit = false;
            for z in 0..cage.max.z {
                for y in 0..cage.max.y {
                    for x in 0..cage.max.x {
                        if cage.get(x, y, z) == 0 {
                            continue;
                        }
                        let c = vec3(
                            x as f32 - half_x,
                            -(y as f32 - half_y),
                            -(z as f32 - half_z),
                        );
                        c_min.x = c_min.x.min(c.x);
                        c_min.y = c_min.y.min(c.y);
                        c_min.z = c_min.z.min(c.z);
                        c_max.x = c_max.x.max(c.x);
                        c_max.y = c_max.y.max(c.y);
                        c_max.z = c_max.z.max(c.z);

                        let min_b = c - vec3(0.5, 0.5, 0.5);
                        let max_b = c + vec3(0.5, 0.5, 0.5);
                        let tx1 = (min_b.x - ray_origin.x) * inv_dir.x;
                        let tx2 = (max_b.x - ray_origin.x) * inv_dir.x;
                        let mut tmin = tx1.min(tx2);
                        let mut tmax = tx1.max(tx2);
                        let ty1 = (min_b.y - ray_origin.y) * inv_dir.y;
                        let ty2 = (max_b.y - ray_origin.y) * inv_dir.y;
                        tmin = tmin.max(ty1.min(ty2));
                        tmax = tmax.min(ty1.max(ty2));
                        let tz1 = (min_b.z - ray_origin.z) * inv_dir.z;
                        let tz2 = (max_b.z - ray_origin.z) * inv_dir.z;
                        tmin = tmin.max(tz1.min(tz2));
                        tmax = tmax.min(tz1.max(tz2));
                        if tmax >= tmin.max(0.05) {
                            let t = if tmin >= 0.05 { tmin } else { tmax };
                            if t < best_t {
                                best_t = t;
                                cage_hit = true;
                            }
                        }
                    }
                }
            }
            if cage_hit {
                best_pivot = Some((c_min + c_max) * 0.5);
            }
        }
    }

    best_pivot
}

fn decode_png_to_rgb(png_bytes: &[u8]) -> Option<(u32, u32, Vec<[u8; 3]>)> {
    let decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let raw = &buf[..info.buffer_size()];
    let pixels: Vec<[u8; 3]> = match info.color_type {
        png::ColorType::Rgb => raw.as_chunks::<3>().0.to_vec(),
        png::ColorType::Rgba => raw
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| [c[0], c[1], c[2]])
            .collect(),
        _ => return None,
    };
    Some((info.width, info.height, pixels))
}

fn print_layer_factor(px: u32, py: u32, w: u32, h: u32, layers: f32, strength: f32) -> f32 {
    let s = strength.clamp(0.0, 1.0);
    if s <= 0.001 {
        return 1.0;
    }
    let v = (py as f32 + 0.5) / h.max(1) as f32;
    let u = (px as f32 + 0.5) / w.max(1) as f32;
    let layer_f = v * layers;
    let layer_idx = layer_f.floor() as u32;
    let frac = layer_f.fract();
    // Rounded filament bead cross-section: groove crease at seams (0, 1), bright crown at 0.5.
    let bead = (frac * std::f32::consts::PI).sin().powf(0.55);
    // Directional highlight on upper slope of each bead.
    let slope = (0.5 - frac) * (0.14 * s);
    // Deterministic per-layer FDM extrusion variation.
    let h1 = layer_idx.wrapping_mul(0x9e37_79b9) ^ (layer_idx >> 16);
    let jitter = (((h1 & 0xff) as f32 / 255.0) - 0.5) * (0.06 * s);
    // Faint horizontal shimmer along the extrusion path.
    let shimmer = ((u * std::f32::consts::TAU * 3.0 + (h1 & 31) as f32).sin()) * (0.015 * s);
    // Scale groove depth from subtle at low slider values (~0.25) to crisp/bold at 1.0.
    let groove_depth = 0.34 * s;
    (1.0 - groove_depth * (1.0 - bead) + slope + jitter + shimmer).clamp(0.58, 1.0)
}

fn build_print_layer_texture(context: &Context, printed_pct: u8) -> Texture2DRef {
    const SIZE: u32 = 256;
    let strength = (printed_pct.min(100) as f32) / 100.0;
    let mut pixels = Vec::with_capacity((SIZE * SIZE) as usize);
    for py in 0..SIZE {
        for px in 0..SIZE {
            let f = print_layer_factor(px, py, SIZE, SIZE, 16.0, strength);
            let v = (f * 255.0).round().clamp(0.0, 255.0) as u8;
            pixels.push([v, v, v]);
        }
    }
    let cpu_tex = CpuTexture {
        name: "print_layers".to_string(),
        data: TextureData::RgbU8(pixels),
        width: SIZE,
        height: SIZE,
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
    Texture2DRef::from_cpu_texture(context, &cpu_tex)
}

fn blend_wood_pixels(pixels: &[[u8; 3]], w: u32, h: u32, pct: u8, printed_pct: u8) -> Vec<[u8; 3]> {
    if pct >= 100 && printed_pct == 0 {
        return pixels.to_vec();
    }
    let t = (pct.min(100) as f32) / 100.0;
    let strength = (printed_pct.min(100) as f32) / 100.0;
    let w_usize = w.max(1) as usize;
    pixels
        .iter()
        .enumerate()
        .map(|(i, &[r, g, b])| {
            let mut rf = 255.0 + (r as f32 - 255.0) * t;
            let mut gf = 255.0 + (g as f32 - 255.0) * t;
            let mut bf = 255.0 + (b as f32 - 255.0) * t;
            if printed_pct > 0 {
                let px = (i % w_usize) as u32;
                let py = (i / w_usize) as u32;
                let f = print_layer_factor(px, py, w, h, 32.0, strength);
                rf *= f;
                gf *= f;
                bf *= f;
            }
            [
                rf.round().clamp(0.0, 255.0) as u8,
                gf.round().clamp(0.0, 255.0) as u8,
                bf.round().clamp(0.0, 255.0) as u8,
            ]
        })
        .collect()
}

fn build_wood_textures_from_cpu(
    context: &Context,
    decoded: &[(u32, u32, Vec<[u8; 3]>)],
    pct: u8,
    printed_pct: u8,
) -> Vec<Texture2DRef> {
    decoded
        .iter()
        .map(|(w, h, pixels)| {
            let cpu_tex = CpuTexture {
                name: String::new(),
                data: TextureData::RgbU8(blend_wood_pixels(pixels, *w, *h, pct, printed_pct)),
                width: *w,
                height: *h,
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
            Texture2DRef::from_cpu_texture(context, &cpu_tex)
        })
        .collect()
}

/// Pack all embedded wood textures horizontally into one texture atlas plus a final solid-white slot
/// (used for translucent cages), disabling mipmaps and clamping horizontally so tiles never bleed.
fn build_wood_atlas_from_cpu(
    context: &Context,
    decoded: &[(u32, u32, Vec<[u8; 3]>)],
    pct: u8,
    printed_pct: u8,
) -> Option<(Texture2DRef, f32, usize)> {
    let (tile_w, tile_h) = (decoded.first()?.0, decoded.first()?.1);
    if tile_w == 0 || tile_h == 0 || decoded.iter().any(|(w, h, _)| *w != tile_w || *h != tile_h) {
        return None;
    }
    let num_slots = decoded.len() + 1;
    let atlas_w = tile_w * num_slots as u32;
    let mut atlas_pixels = vec![[255u8, 255, 255]; (atlas_w * tile_h) as usize];
    for (slot, (_, _, raw_pixels)) in decoded.iter().enumerate() {
        let pixels = blend_wood_pixels(raw_pixels, tile_w, tile_h, pct, printed_pct);
        let x_off = slot as u32 * tile_w;
        for y in 0..tile_h {
            let src_start = (y * tile_w) as usize;
            let dst_start = (y * atlas_w + x_off) as usize;
            atlas_pixels[dst_start..dst_start + tile_w as usize]
                .copy_from_slice(&pixels[src_start..src_start + tile_w as usize]);
        }
    }
    let cpu_tex = CpuTexture {
        name: "wood_atlas".to_string(),
        data: TextureData::RgbU8(atlas_pixels),
        width: atlas_w,
        height: tile_h,
        min_filter: three_d::Interpolation::Linear,
        mag_filter: three_d::Interpolation::Linear,
        mipmap: None,
        wrap_s: three_d::Wrapping::ClampToEdge,
        wrap_t: three_d::Wrapping::MirroredRepeat,
    };
    Some((
        Texture2DRef::from_cpu_texture(context, &cpu_tex),
        tile_w as f32,
        num_slots,
    ))
}

/// Map a triangle's UVs into horizontal atlas slot `slot` of `num_slots` without cross-tile bleeding.
fn map_tri_uvs_to_atlas(uvs: [TdVec2; 3], slot: usize, num_slots: usize, tile_w: f32) -> [TdVec2; 3] {
    if num_slots == 0 {
        return uvs;
    }
    let white_slot = num_slots.saturating_sub(1);
    if slot >= white_slot {
        return [vec2((slot as f32 + 0.5) / num_slots as f32, 0.5); 3];
    }
    let u0 = uvs[0].x;
    let u1 = uvs[1].x;
    let u2 = uvs[2].x;
    let u_min = u0.min(u1).min(u2);
    let base = u_min.floor();
    let mut s = [u0 - base, u1 - base, u2 - base];
    if s[0].max(s[1]).max(s[2]) > 1.0 {
        s = [u0 - u_min, u1 - u_min, u2 - u_min];
    }
    let pad = 0.5 / tile_w.max(1.0);
    let span = (1.0 - 2.0 * pad).max(0.0);
    let inv_n = 1.0 / num_slots as f32;
    [
        vec2((slot as f32 + pad + s[0].clamp(0.0, 1.0) * span) * inv_n, uvs[0].y),
        vec2((slot as f32 + pad + s[1].clamp(0.0, 1.0) * span) * inv_n, uvs[1].y),
        vec2((slot as f32 + pad + s[2].clamp(0.0, 1.0) * span) * inv_n, uvs[2].y),
    ]
}

#[inline]
fn voxel_l1_dist(voxel_world_center: Vec3, cam_pos: Vec3) -> f32 {
    let d = voxel_world_center - cam_pos;
    d.x.abs() + d.y.abs() + d.z.abs()
}

fn build_sorted_single_piece_mesh(
    context: &Context,
    cp: &CachedPieceMeshes,
    cam_pos: Vec3,
    alpha: u8,
) -> Mesh {
    let mut order: Vec<(f32, usize)> = cp
        .tri_voxel_centers
        .iter()
        .enumerate()
        .map(|(ti, &vc)| (voxel_l1_dist(vc, cam_pos), ti))
        .collect();
    order.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));

    let mut pos_out = Vec::with_capacity(order.len() * 3);
    let mut norm_out = Vec::with_capacity(order.len() * 3);
    let mut uv_out = Vec::with_capacity(order.len() * 3);
    let mut col_out = Vec::with_capacity(order.len() * 3);
    for (_, ti) in order {
        let base = ti * 3;
        for k in 0..3 {
            let vi = base + k;
            pos_out.push(cp.solid_positions[vi]);
            norm_out.push(cp.solid_normals[vi]);
            uv_out.push(cp.solid_uvs[vi]);
            let c = cp.solid_colors[vi];
            col_out.push(Srgba::new(c.r, c.g, c.b, alpha));
        }
    }
    let cpu = CpuMesh {
        positions: three_d::Positions::F32(pos_out),
        normals: Some(norm_out),
        uvs: Some(uv_out),
        colors: Some(col_out),
        ..Default::default()
    };
    Mesh::new(context, &cpu)
}

/// Determine the optimal 3D-print build axis `(print_axis, up_sign)` in world space for a single
/// piece, matching `orient_grid_flat_for_printing` (STL export):
/// 1. Minimizes overhanging voxels (0 whenever any overhang-free build-plate orientation exists).
/// 2. Minimizes print height along `print_axis`.
/// 3. Maximizes bottom-layer contact voxels on the build plate.
fn best_print_axis_for_voxels(
    voxels: &[(i16, i16, i16)],
    bmin: [i16; 3],
    bmax: [i16; 3],
) -> (usize, f32) {
    if voxels.is_empty() {
        return (1, 1.0);
    }
    let dx = (bmax[0] - bmin[0] + 1) as usize;
    let dy = (bmax[1] - bmin[1] + 1) as usize;
    let dz = (bmax[2] - bmin[2] + 1) as usize;
    let stride_y = dx;
    let stride_z = dx * dy;
    let mut occ = vec![false; dx * dy * dz];
    for &(x, y, z) in voxels {
        let ox = (x - bmin[0]) as usize;
        let oy = (y - bmin[1]) as usize;
        let oz = (z - bmin[2]) as usize;
        occ[oz * stride_z + oy * stride_y + ox] = true;
    }

    // Evaluate all 6 build-plate downward directions in grid space; check grid +Y (world -Y, resting
    // flat on the table) first so ties naturally prefer upright pieces.
    const DIRS: [(usize, i16); 6] = [
        (1, 1),
        (1, -1),
        (2, 1),
        (2, -1),
        (0, 1),
        (0, -1),
    ];
    let dims = [dx as i32, dy as i32, dz as i32];
    let mut best_key = (i32::MAX, i32::MAX, i32::MIN);
    let mut best_dir = (1usize, 1i16);

    for (axis, down_sign) in DIRS {
        let bed_coord = if down_sign > 0 {
            bmax[axis]
        } else {
            bmin[axis]
        };
        let mut overhangs = 0i32;
        let mut bottom_contact = 0i32;
        for &(x, y, z) in voxels {
            let c = [x, y, z];
            if c[axis] == bed_coord {
                bottom_contact += 1;
            } else {
                let mut below = c;
                below[axis] += down_sign;
                let ox = (below[0] - bmin[0]) as usize;
                let oy = (below[1] - bmin[1]) as usize;
                let oz = (below[2] - bmin[2]) as usize;
                if !occ[oz * stride_z + oy * stride_y + ox] {
                    overhangs += 1;
                }
            }
        }
        let key = (overhangs, dims[axis], -bottom_contact);
        if key < best_key {
            best_key = key;
            best_dir = (axis, down_sign);
        }
    }

    // Convert grid down_sign into world up_sign (grid X -> +X, grid Y -> -Y, grid Z -> -Z).
    let (axis, grid_down) = best_dir;
    let world_up_sign = if axis == 0 {
        -(grid_down as f32)
    } else {
        grid_down as f32
    };
    (axis, world_up_sign)
}

/// Compute UV coordinates for FDM 3D-printed layer lines aligned to a piece's STL print axis:
/// - Side walls (`face_axis != print_axis`): layer lines stacked along `print_axis` (~16 layers/voxel).
/// - Top/bottom faces (`face_axis == print_axis`): 45° diagonal rectilinear infill toolpath lines.
fn print_uv(local_pos: Vec3, face_axis: usize, print_axis: usize, up_sign: f32) -> TdVec2 {
    let c = [local_pos.x, local_pos.y, local_pos.z];
    if face_axis == print_axis {
        const INV_SQRT2: f32 = 0.707_106_77;
        let a = (face_axis + 1) % 3;
        let b = (face_axis + 2) % 3;
        let u = (c[a] + c[b]) * INV_SQRT2 * 0.65;
        let v = (c[a] - c[b]) * INV_SQRT2 * 0.65;
        vec2(u, v)
    } else {
        let horiz_axis = 3 - face_axis - print_axis;
        vec2(c[horiz_axis], c[print_axis] * up_sign)
    }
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

/// Compute the world-relative local coordinate along axis `a` (sign `sa`) for a voxel corner
/// `(sx, sy, sz)` when thinning a piece in `Piece Edges + Open` mode.
/// Keeps internal seams flush, pulls outer boundaries inward by `inset`, and aligns inner L-corners
/// so neighboring voxels meet at identical vertices with zero gaps or bumps.
fn thinned_corner_axis(
    occ_world: &impl Fn(i16, i16, i16) -> bool,
    a: usize,
    sa: i16,
    signs: [i16; 3],
    inset: f32,
) -> f32 {
    let s_f = sa as f32;
    if inset <= 0.0 {
        return s_f * 0.5;
    }
    let mut da = [0i16; 3];
    da[a] = sa;
    if !occ_world(da[0], da[1], da[2]) {
        return s_f * (0.5 - inset);
    }

    let mut pull_in = false;
    let mut push_out = false;
    for b in 0..3 {
        if b == a {
            continue;
        }
        let sb = signs[b];
        let mut db = [0i16; 3];
        db[b] = sb;
        let occ_b = occ_world(db[0], db[1], db[2]);
        let occ_ab = occ_world(da[0] + db[0], da[1] + db[1], da[2] + db[2]);
        if occ_b && !occ_ab {
            pull_in = true;
        } else if !occ_b && occ_ab {
            push_out = true;
        }
    }

    if pull_in && !push_out {
        s_f * (0.5 - inset)
    } else if push_out && !pull_in {
        s_f * (0.5 + inset)
    } else {
        s_f * 0.5
    }
}

/// Build per-piece solid and edge meshes with wood-grain UVs aligned along each piece's longest axis.
/// When `options.piece_edges_only` is true, internal faces, bevels, and edge bars between touching
/// voxels of the same piece are omitted so only true outer boundaries are chamfered and outlined.
/// When `options.open_gap && options.piece_edges_only`, exposed piece faces are inset inward by `0.09`
/// so every piece becomes uniformly thinner while staying watertight.
#[allow(clippy::too_many_arguments)]
fn build_all_piece_meshes(
    context: &Context,
    grid: &puzzlesolver_core::VoxelGrid,
    center_max: puzzlesolver_core::Int3D,
    options: &VoxelRenderOptions,
    is_wood: bool,
    contact_ao: bool,
    override_rgb: Option<[u8; 3]>,
    voxel_colors: Option<&VoxelGrid>,
    color_palette: &[ConstraintColor],
    must_fill_mask: Option<&VoxelGrid>,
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
    let open = options.open_amount.clamp(0.0, 1.0);
    // Open slider goes from closed (0.0) to 2× more open than the old Open checkbox (1.0):
    // - Individual block mode: scale 0.995 -> 0.60 (0.5 => 0.80, matching previous checkbox).
    // - Solid Pieces mode: inset 0.0 -> 0.18 (0.5 => 0.09, matching previous checkbox).
    let per_voxel_scale = if !options.solid_pieces {
        if open < 0.001 {
            0.995
        } else {
            (1.0 - open * 0.40).clamp(0.55, 0.995)
        }
    } else {
        0.995
    };
    let thin_inset = if options.solid_pieces {
        open * 0.18
    } else {
        0.0
    };
    // Use exact `h = 0.5` in `solid_pieces` mode when closed so adjacent voxels share
    // bit-identical IEEE 754 `f32` coordinates with zero hairline gaps.
    let h = if options.solid_pieces {
        0.5 - thin_inset
    } else {
        0.5 * per_voxel_scale
    };
    let raw_chamfer = options.chamfer_amount.clamp(0.0, 0.16);
    let ch = if options.solid_pieces {
        raw_chamfer.min((h - 0.02).max(0.0))
    } else {
        (raw_chamfer * per_voxel_scale).min((h - 0.02).max(0.0))
    };
    let has_chamfer = ch >= 0.001;
    let edge_t = if options.solid_pieces {
        0.012
    } else {
        0.014 * per_voxel_scale
    };
    let tint_amount = options.wood_tint_amount.clamp(0.0, 1.0);
    let tex_amount = if is_wood {
        options.texture_amount.clamp(0.0, 1.0)
    } else {
        0.0
    };

    let use_print_uv = options.printed_amount > 0.005 && (!is_wood || tex_amount < 0.005);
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

        let (print_axis, print_up_sign) = if use_print_uv {
            best_print_axis_for_voxels(voxels, bbox_min[idx], bbox_max[idx])
        } else {
            (1, 1.0)
        };

        // Piece-local origin for seamless continuous wood-grain UVs across the piece.
        let origin_wp = vec3(
            bbox_min[idx][0] as f32 - half_x,
            -(bbox_min[idx][1] as f32 - half_y),
            -(bbox_min[idx][2] as f32 - half_z),
        );

        let base = piece_color(v_id);
        let mut base_rgb = override_rgb.unwrap_or([base.r(), base.g(), base.b()]);
        if let Some(hl) = options.highlight_piece {
            if v_id == hl {
                base_rgb = [
                    base_rgb[0].saturating_add(45),
                    base_rgb[1].saturating_add(45),
                    base_rgb[2].saturating_add(45),
                ];
            }
        }

        let is_voxel_outer = |vx: i16, vy: i16, vz: i16| -> bool {
            must_fill_mask.is_some_and(|m| m.in_bounds(vx, vy, vz) && m.get(vx, vy, vz) != 0)
        };
        let layer_flags: &[bool] = if must_fill_mask.is_some() {
            &[false, true]
        } else {
            &[false]
        };

        for &is_outer_layer in layer_flags {
            let layer_voxels: Vec<(i16, i16, i16)> = if must_fill_mask.is_some() {
                voxels
                    .iter()
                    .copied()
                    .filter(|&(x, y, z)| is_voxel_outer(x, y, z) == is_outer_layer)
                    .collect()
            } else {
                voxels.clone()
            };
            if layer_voxels.is_empty() {
                continue;
            }

            let mut positions = Vec::new();
            let mut normals = Vec::new();
            let mut uvs = Vec::new();
            let mut colors = Vec::new();
            let mut tri_voxel_centers = Vec::new();

            let mut edge_positions = Vec::new();
            let mut edge_normals = Vec::new();

            let mut sum_wp = vec3(0.0, 0.0, 0.0);

            for &(x, y, z) in &layer_voxels {
            let wp = vec3(x as f32 - half_x, -(y as f32 - half_y), -(z as f32 - half_z));
            sum_wp += wp;

            let mut rgb = if let Some(vc) = voxel_colors {
                let ci = vc.get(x, y, z);
                if ci > 0 && (ci as usize) <= color_palette.len() {
                    let cc = color_palette[(ci - 1) as usize];
                    [cc.r, cc.g, cc.b]
                } else {
                    base_rgb
                }
            } else {
                base_rgb
            };
            if is_wood {
                // Blend wood tint smoothly from pure white (0.0 = no tint) to piece color (1.0 = full tint),
                // then blend from solid piece color (texture_amount = 0.0) to wood-tinted color (1.0).
                let wood_rgb = [
                    255.0 + (rgb[0] as f32 - 255.0) * tint_amount,
                    255.0 + (rgb[1] as f32 - 255.0) * tint_amount,
                    255.0 + (rgb[2] as f32 - 255.0) * tint_amount,
                ];
                rgb = [
                    (rgb[0] as f32 + (wood_rgb[0] - rgb[0] as f32) * tex_amount).round() as u8,
                    (rgb[1] as f32 + (wood_rgb[1] - rgb[1] as f32) * tex_amount).round() as u8,
                    (rgb[2] as f32 + (wood_rgb[2] - rgb[2] as f32) * tex_amount).round() as u8,
                ];
            }
            let checker = options.checkered_amount.clamp(0.0, 1.0);
            if checker > 0.005 && ((x + y + z) & 1) == 1 {
                let factor = 1.0 - 0.30 * checker;
                rgb = [
                    (rgb[0] as f32 * factor).round() as u8,
                    (rgb[1] as f32 * factor).round() as u8,
                    (rgb[2] as f32 * factor).round() as u8,
                ];
            }
            let ao_base_rgb = rgb;

            // World-space same-piece occupancy query (used for merging piece-boundary faces/chamfers).
            let occ_world = |wx: i16, wy: i16, wz: i16| -> bool {
                if !options.solid_pieces {
                    return false;
                }
                let gx = x + wx;
                let gy = y - wy;
                let gz = z - wz;
                grid.in_bounds(gx, gy, gz)
                    && grid.get(gx, gy, gz) == v_id
                    && (must_fill_mask.is_none() || is_voxel_outer(gx, gy, gz) == is_outer_layer)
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
                            uvs.push(if use_print_uv {
                                print_uv(p - origin_wp, face_axis, print_axis, print_up_sign)
                            } else {
                                grain_uv(p - origin_wp, face_axis, grain_axis)
                            });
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

                    // Compute exact 4 corner tangent coordinates (accounts for uniform piece thinning
                    // when `open_gap && piece_edges_only` so inner L-corners and seams meet cleanly).
                    let corner_uv = |su: i16, sv: i16| -> (f32, f32) {
                        if thin_inset <= 0.0 {
                            return (su as f32 * h, sv as f32 * h);
                        }
                        let mut signs = [0i16; 3];
                        signs[face_axis] = s_i;
                        let mut u_axis = 0usize;
                        let mut v_axis = 0usize;
                        for ax in 0..3 {
                            if u_i[ax] != 0 {
                                u_axis = ax;
                                signs[ax] = su * u_i[ax];
                            }
                            if v_i[ax] != 0 {
                                v_axis = ax;
                                signs[ax] = sv * v_i[ax];
                            }
                        }
                        let cu = thinned_corner_axis(&occ_world, u_axis, signs[u_axis], signs, thin_inset)
                            * u_i[u_axis] as f32;
                        let cv = thinned_corner_axis(&occ_world, v_axis, signs[v_axis], signs, thin_inset)
                            * v_i[v_axis] as f32;
                        (cu, cv)
                    };

                    let (c0u, c0v) = corner_uv(-1, -1);
                    let (c1u, c1v) = corner_uv(1, -1);
                    let (c2u, c2v) = corner_uv(1, 1);
                    let (c3u, c3v) = corner_uv(-1, 1);

                    let in_u_neg = if bev_u_neg && has_chamfer { ch } else { 0.0 };
                    let in_u_pos = if bev_u_pos && has_chamfer { ch } else { 0.0 };
                    let in_v_neg = if bev_v_neg && has_chamfer { ch } else { 0.0 };
                    let in_v_pos = if bev_v_pos && has_chamfer { ch } else { 0.0 };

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
                    let p0 = wp + n_vec * h + u_vec * (c0u + in_u_neg) + v_vec * (c0v + in_v_neg);
                    let p1 = wp + n_vec * h + u_vec * (c1u - in_u_pos) + v_vec * (c1v + in_v_neg);
                    let p2 = wp + n_vec * h + u_vec * (c2u - in_u_pos) + v_vec * (c2v - in_v_pos);
                    let p3 = wp + n_vec * h + u_vec * (c3u + in_u_neg) + v_vec * (c3v - in_v_pos);
                    push_quad_ao(p0, p1, p2, p3, [ao0, ao1, ao2, ao3], n_vec, face_axis);

                    // Bevel strips along convex outer edges only
                    if has_chamfer && bev_v_pos {
                        let b0 = wp + n_vec * h + u_vec * (c3u + in_u_neg) + v_vec * (c3v - ch);
                        let b1 = wp + n_vec * h + u_vec * (c2u - in_u_pos) + v_vec * (c2v - ch);
                        let b2 = wp + n_vec * (h - ch) + u_vec * (c2u - in_u_pos) + v_vec * c2v;
                        let b3 = wp + n_vec * (h - ch) + u_vec * (c3u + in_u_neg) + v_vec * c3v;
                        push_quad_ao(b0, b1, b2, b3, [ao3, ao2, ao2, ao3], n_vec + v_vec, face_axis);
                    }
                    if has_chamfer && bev_v_neg {
                        let b0 = wp + n_vec * (h - ch) + u_vec * (c0u + in_u_neg) + v_vec * c0v;
                        let b1 = wp + n_vec * (h - ch) + u_vec * (c1u - in_u_pos) + v_vec * c1v;
                        let b2 = wp + n_vec * h + u_vec * (c1u - in_u_pos) + v_vec * (c1v + ch);
                        let b3 = wp + n_vec * h + u_vec * (c0u + in_u_neg) + v_vec * (c0v + ch);
                        push_quad_ao(b0, b1, b2, b3, [ao0, ao1, ao1, ao0], n_vec - v_vec, face_axis);
                    }
                    if has_chamfer && bev_u_pos {
                        let b0 = wp + n_vec * h + u_vec * (c1u - ch) + v_vec * (c1v + in_v_neg);
                        let b1 = wp + n_vec * (h - ch) + u_vec * c1u + v_vec * (c1v + in_v_neg);
                        let b2 = wp + n_vec * (h - ch) + u_vec * c2u + v_vec * (c2v - in_v_pos);
                        let b3 = wp + n_vec * h + u_vec * (c2u - ch) + v_vec * (c2v - in_v_pos);
                        push_quad_ao(b0, b1, b2, b3, [ao1, ao1, ao2, ao2], n_vec + u_vec, face_axis);
                    }
                    if has_chamfer && bev_u_neg {
                        let b0 = wp + n_vec * (h - ch) + u_vec * c0u + v_vec * (c0v + in_v_neg);
                        let b1 = wp + n_vec * h + u_vec * (c0u + ch) + v_vec * (c0v + in_v_neg);
                        let b2 = wp + n_vec * h + u_vec * (c3u + ch) + v_vec * (c3v - in_v_pos);
                        let b3 = wp + n_vec * (h - ch) + u_vec * c3u + v_vec * (c3v - in_v_pos);
                        push_quad_ao(b0, b1, b2, b3, [ao0, ao0, ao3, ao3], n_vec - u_vec, face_axis);
                    }

                    // Watertight inner-corner miter caps where two adjacent neighbor voxels form an L-corner
                    // around an empty diagonal, closing the tiny `ch × ch` step against adjacent bevels.
                    if has_chamfer && options.solid_pieces {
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
                            let (cu, cv) = corner_uv(su_i, sv_i);
                            let p_corner = wp + n_vec * h + u_vec * cu + v_vec * cv;
                            let p_low = wp + n_vec * (h - ch) + u_vec * cu + v_vec * cv;
                            let p_u = wp + n_vec * h + u_vec * (cu - su * ch) + v_vec * cv;
                            let p_v = wp + n_vec * h + u_vec * cu + v_vec * (cv - sv * ch);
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
            if has_chamfer {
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
            if options.edges_amount > 0.005 {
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
                            let concave_inner = options.solid_pieces
                                && ((!o1 && o2 && od) || (o1 && !o2 && od) || (!o1 && !o2 && od));

                            if convex_outer {
                                let off_d = h - ch * 0.5;
                                let mut s_lo = [0i16; 3];
                                let mut s_hi = [0i16; 3];
                                s_lo[a1] = s1;
                                s_lo[a2] = s2;
                                s_lo[e_axis] = -1;
                                s_hi[a1] = s1;
                                s_hi[a2] = s2;
                                s_hi[e_axis] = 1;
                                let e0 = thinned_corner_axis(&occ_world, e_axis, -1, s_lo, thin_inset);
                                let e1 = thinned_corner_axis(&occ_world, e_axis, 1, s_hi, thin_inset);
                                let mut c = wp;
                                let mut ext = vec3(edge_t, edge_t, edge_t);
                                c += basis_vec(a1) * (s1 as f32 * off_d);
                                c += basis_vec(a2) * (s2 as f32 * off_d);
                                c += basis_vec(e_axis) * ((e0 + e1) * 0.5);
                                ext[e_axis] = (e1 - e0) * 0.5 + edge_t;
                                add_edge_bar(&mut edge_positions, &mut edge_normals, c, ext);
                            } else if concave_inner {
                                let mut s_lo = [0i16; 3];
                                let mut s_hi = [0i16; 3];
                                s_lo[a1] = s1;
                                s_lo[a2] = s2;
                                s_lo[e_axis] = -1;
                                s_hi[a1] = s1;
                                s_hi[a2] = s2;
                                s_hi[e_axis] = 1;
                                let c1 = thinned_corner_axis(&occ_world, a1, s1, s_lo, thin_inset);
                                let c2 = thinned_corner_axis(&occ_world, a2, s2, s_lo, thin_inset);
                                let e0 = thinned_corner_axis(&occ_world, e_axis, -1, s_lo, thin_inset);
                                let e1 = thinned_corner_axis(&occ_world, e_axis, 1, s_hi, thin_inset);
                                let mut c = wp;
                                let mut ext = vec3(edge_t, edge_t, edge_t);
                                c += basis_vec(a1) * c1;
                                c += basis_vec(a2) * c2;
                                c += basis_vec(e_axis) * ((e0 + e1) * 0.5);
                                ext[e_axis] = (e1 - e0) * 0.5 + edge_t;
                                add_edge_bar(&mut edge_positions, &mut edge_normals, c, ext);
                            }
                        }
                    }
                }
            }
            tri_voxel_centers.resize(positions.len() / 3, wp);
        }

        let solid_cpu = CpuMesh {
            positions: three_d::Positions::F32(positions.clone()),
            normals: Some(normals.clone()),
            uvs: Some(uvs.clone()),
            colors: Some(colors.clone()),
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

        let ghost_raster_mesh = if !is_outer_layer {
            Some(build_outside_raster_mesh(
                context,
                grid,
                center_max,
                Some(v_id),
            ))
        } else {
            None
        };

        let centroid = sum_wp / (layer_voxels.len() as f32);
        result.push(CachedPieceMeshes {
            piece_idx: idx,
            is_outer_shell: is_outer_layer,
            solid_mesh,
            solid_positions: positions,
            solid_normals: normals,
            solid_uvs: uvs,
            solid_colors: colors,
            tri_voxel_centers,
            edge_mesh,
            ghost_raster_mesh,
            centroid,
            color: Srgba::new(base_rgb[0], base_rgb[1], base_rgb[2], 255),
        });
        }
    }

    result
}

/// Build a wireframe mesh showing ONLY the outside surface raster (grid lines) of either the full
/// target volume (`filter_val == None`) or a single piece (`filter_val == Some(piece_id)`).
/// Skips all interior edges buried inside the solid (`count == 4`) and empty air (`count == 0`).
fn build_outside_raster_mesh(
    context: &Context,
    res: &puzzlesolver_core::VoxelGrid,
    center_max: puzzlesolver_core::Int3D,
    filter_val: Option<u8>,
) -> Mesh {
    let half_x = (center_max.x as f32 - 1.0) * 0.5;
    let half_y = (center_max.y as f32 - 1.0) * 0.5;
    let half_z = (center_max.z as f32 - 1.0) * 0.5;
    let t = 0.013f32;
    let mut positions = Vec::new();
    let mut normals = Vec::new();

    let occ = |x: i16, y: i16, z: i16| -> bool {
        if !res.in_bounds(x, y, z) {
            return false;
        }
        let v = res.get(x, y, z);
        match filter_val {
            Some(target) => v == target,
            None => v != 0,
        }
    };

    // Edges along X
    for gz in 0..=res.max.z {
        for gy in 0..=res.max.y {
            for gx in 0..res.max.x {
                let mut cnt = 0u8;
                for dy in [0, 1] {
                    for dz in [0, 1] {
                        if occ(gx, gy - dy, gz - dz) {
                            cnt += 1;
                        }
                    }
                }
                if cnt > 0 && cnt < 4 {
                    let c = vec3(
                        gx as f32 - half_x,
                        -(gy as f32 - 0.5 - half_y),
                        -(gz as f32 - 0.5 - half_z),
                    );
                    add_edge_bar(&mut positions, &mut normals, c, vec3(0.5 + t, t, t));
                }
            }
        }
    }

    // Edges along Y
    for gz in 0..=res.max.z {
        for gy in 0..res.max.y {
            for gx in 0..=res.max.x {
                let mut cnt = 0u8;
                for dx in [0, 1] {
                    for dz in [0, 1] {
                        if occ(gx - dx, gy, gz - dz) {
                            cnt += 1;
                        }
                    }
                }
                if cnt > 0 && cnt < 4 {
                    let c = vec3(
                        gx as f32 - 0.5 - half_x,
                        -(gy as f32 - half_y),
                        -(gz as f32 - 0.5 - half_z),
                    );
                    add_edge_bar(&mut positions, &mut normals, c, vec3(t, 0.5 + t, t));
                }
            }
        }
    }

    // Edges along Z
    for gz in 0..res.max.z {
        for gy in 0..=res.max.y {
            for gx in 0..=res.max.x {
                let mut cnt = 0u8;
                for dx in [0, 1] {
                    for dy in [0, 1] {
                        if occ(gx - dx, gy - dy, gz) {
                            cnt += 1;
                        }
                    }
                }
                if cnt > 0 && cnt < 4 {
                    let c = vec3(
                        gx as f32 - 0.5 - half_x,
                        -(gy as f32 - 0.5 - half_y),
                        -(gz as f32 - half_z),
                    );
                    add_edge_bar(&mut positions, &mut normals, c, vec3(t, t, 0.5 + t));
                }
            }
        }
    }

    let cpu = CpuMesh {
        positions: three_d::Positions::F32(positions),
        normals: Some(normals),
        ..Default::default()
    };
    Mesh::new(context, &cpu)
}

/// Build translucent preview cubes, crisp wireframe borders, and a subtle active Z-layer frame
/// corresponding to the voxel(s) hovered in the 2D editor.
fn build_hover_meshes(
    context: &Context,
    key: &HoverCacheKey,
) -> (Option<Mesh>, Option<Mesh>, Option<Mesh>) {
    let half_x = (key.center_max.x as f32 - 1.0) * 0.5;
    let half_y = (key.center_max.y as f32 - 1.0) * 0.5;
    let half_z = (key.center_max.z as f32 - 1.0) * 0.5;

    let mut fill_pos = Vec::new();
    let mut fill_nrm = Vec::new();
    let mut wire_pos = Vec::new();
    let mut wire_nrm = Vec::new();

    let h = 0.508f32;
    let wt = 0.022f32;
    let wh = 0.512f32;

    for cell in &key.cells {
        let c = vec3(
            cell.x as f32 - half_x,
            -(cell.y as f32 - half_y),
            -(cell.z as f32 - half_z),
        );
        // 6 outward CCW faces
        let push_quad = |pos: &mut Vec<Vec3>,
                         nrm: &mut Vec<Vec3>,
                         a: Vec3,
                         b: Vec3,
                         d: Vec3,
                         e: Vec3,
                         n: Vec3| {
            pos.extend_from_slice(&[a, b, d, a, d, e]);
            nrm.extend_from_slice(&[n; 6]);
        };
        let p000 = c + vec3(-h, -h, -h);
        let p100 = c + vec3(h, -h, -h);
        let p110 = c + vec3(h, h, -h);
        let p010 = c + vec3(-h, h, -h);
        let p001 = c + vec3(-h, -h, h);
        let p101 = c + vec3(h, -h, h);
        let p111 = c + vec3(h, h, h);
        let p011 = c + vec3(-h, h, h);
        push_quad(&mut fill_pos, &mut fill_nrm, p001, p101, p111, p011, vec3(0.0, 0.0, 1.0));
        push_quad(&mut fill_pos, &mut fill_nrm, p100, p000, p010, p110, vec3(0.0, 0.0, -1.0));
        push_quad(&mut fill_pos, &mut fill_nrm, p101, p100, p110, p111, vec3(1.0, 0.0, 0.0));
        push_quad(&mut fill_pos, &mut fill_nrm, p000, p001, p011, p010, vec3(-1.0, 0.0, 0.0));
        push_quad(&mut fill_pos, &mut fill_nrm, p011, p111, p110, p010, vec3(0.0, 1.0, 0.0));
        push_quad(&mut fill_pos, &mut fill_nrm, p000, p100, p101, p001, vec3(0.0, -1.0, 0.0));

        // 12 wireframe edge bars
        for sy in [-1.0f32, 1.0] {
            for sz in [-1.0f32, 1.0] {
                add_edge_bar(
                    &mut wire_pos,
                    &mut wire_nrm,
                    c + vec3(0.0, sy * wh, sz * wh),
                    vec3(wh + wt, wt, wt),
                );
            }
        }
        for sx in [-1.0f32, 1.0] {
            for sz in [-1.0f32, 1.0] {
                add_edge_bar(
                    &mut wire_pos,
                    &mut wire_nrm,
                    c + vec3(sx * wh, 0.0, sz * wh),
                    vec3(wt, wh + wt, wt),
                );
            }
        }
        for sx in [-1.0f32, 1.0] {
            for sy in [-1.0f32, 1.0] {
                add_edge_bar(
                    &mut wire_pos,
                    &mut wire_nrm,
                    c + vec3(sx * wh, sy * wh, 0.0),
                    vec3(wt, wt, wh + wt),
                );
            }
        }
    }

    let layer_mesh = key.layer.and_then(|z| {
        if key.grid_max.x <= 0 || key.grid_max.y <= 0 || key.grid_max.z <= 0 {
            return None;
        }
        let mut lp = Vec::new();
        let mut ln = Vec::new();
        let lt = 0.015f32;
        let x_min = -0.5 - half_x;
        let x_max = key.grid_max.x as f32 - 0.5 - half_x;
        let y_min = -(key.grid_max.y as f32 - 0.5 - half_y);
        let y_max = -(-0.5 - half_y);
        let z_min = -(z as f32 + 0.5 - half_z);
        let z_max = -(z as f32 - 0.5 - half_z);
        let cx = (x_min + x_max) * 0.5;
        let cy = (y_min + y_max) * 0.5;
        let cz = (z_min + z_max) * 0.5;
        let hx = (x_max - x_min) * 0.5;
        let hy = (y_max - y_min) * 0.5;
        let hz = (z_max - z_min) * 0.5;

        for sy in [-1.0f32, 1.0] {
            for sz in [-1.0f32, 1.0] {
                add_edge_bar(
                    &mut lp,
                    &mut ln,
                    vec3(cx, cy + sy * hy, cz + sz * hz),
                    vec3(hx + lt, lt, lt),
                );
            }
        }
        for sx in [-1.0f32, 1.0] {
            for sz in [-1.0f32, 1.0] {
                add_edge_bar(
                    &mut lp,
                    &mut ln,
                    vec3(cx + sx * hx, cy, cz + sz * hz),
                    vec3(lt, hy + lt, lt),
                );
            }
        }
        for sx in [-1.0f32, 1.0] {
            for sy in [-1.0f32, 1.0] {
                add_edge_bar(
                    &mut lp,
                    &mut ln,
                    vec3(cx + sx * hx, cy + sy * hy, cz),
                    vec3(lt, lt, hz + lt),
                );
            }
        }
        Some(Mesh::new(
            context,
            &CpuMesh {
                positions: three_d::Positions::F32(lp),
                normals: Some(ln),
                ..Default::default()
            },
        ))
    });

    let fill_mesh = (!fill_pos.is_empty()).then(|| {
        Mesh::new(
            context,
            &CpuMesh {
                positions: three_d::Positions::F32(fill_pos),
                normals: Some(fill_nrm),
                ..Default::default()
            },
        )
    });
    let wire_mesh = (!wire_pos.is_empty()).then(|| {
        Mesh::new(
            context,
            &CpuMesh {
                positions: three_d::Positions::F32(wire_pos),
                normals: Some(wire_nrm),
                ..Default::default()
            },
        )
    });

    (fill_mesh, wire_mesh, layer_mesh)
}
