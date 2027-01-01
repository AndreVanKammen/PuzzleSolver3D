use std::path::PathBuf;

use eframe::egui::{self, Color32, RichText, Sense, Stroke, StrokeKind, Vec2};
use puzzlesolver_core::{
    canonical_move_signature, check_generator_workload, checkpoint_fingerprint, disassembly_level,
    disassembly_stage_levels, effective_edge_grid, extract_pieces_from_solution_oriented,
    generate_placements_from_pieces, max_variable_empty_voxels, solution_difficulty_key,
    solution_piece_faces, solution_rank_u64_by, xyz_from_offset, ConstraintColor,
    DisassemblyLevel, GeneratorCheckpointKind, GeneratorOptions, GeneratorSearchMode,
    GeneratorSortBy, GeneratorStats, GeneratorWorkloadWarning, Int3D, Puzzle, PuzzleSolution,
    RefineOptions, SavedCameraPose, VoxelGrid, MAX_PIECES, OUT_OF_PUZ_POS,
};
use puzzlesolver_io::{
    build_pwbp_mailto_url, decode_solution_url, encode_solution_url, export_burrtools_with_report,
    export_puzzle_glb, export_puzzle_stl, format_pwbp_submission_email, generate_cut_sheet_html,
    is_burrtools_bytes, parse_puz_bytes, BurrToolsExportOptions, GltfAnimationSpec,
    GltfCameraSample, GltfExportOptions, GltfMaterialSpec, GltfTimelineSample, PwbpSubmissionInfo,
    StlExportOptions, StlLayout, PWBP_MAINTAINER_EMAIL,
};
#[cfg(not(target_arch = "wasm32"))]
use puzzlesolver_io::serialize_puz_bytes;
#[cfg(target_arch = "wasm32")]
use puzzlesolver_io::{
    decode_solution_payload, encode_cp1252, extract_puzzle_query_param, parse_puz_str,
    serialize_puz,
};
use three_d::{vec3, InnerSpace};

use crate::burrtools_dialog::{
    BurrToolsExportDialog, BurrToolsImportDialog, ExportDialogAction, ImportDialogAction,
};
use crate::editor_2d::{ColorPaintContext, EditorState};
use crate::file_dialog::{FileDialogBridge, FileEvent};
use crate::generator_runner::{GeneratorRunner, RefineRunner};
use crate::icons::{
    checkbox_row_info, checkbox_tile, full_slider,
    full_slider_info, icon_label_button, info_icon, media_button, nav_icon_button,
    nav_icon_toggle_button, nav_tab_button, toggle_button, toolbar_icon_button,
    AppIcons, MediaIcon, NavIcon, ToolbarIcon, MOBILE_BREAKPOINT,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::library::BatchImportDialog;
use crate::library::{LibraryAction, PuzzleLibrary, PuzzleRecord, PuzzleSource};
use crate::maker_panel::{
    show_maker_panel, MakerAction, MakerGltfAnimChoice, MakerGltfMaterial, MakerState,
    MakerStlTarget,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::movie::composite_movie_overlays_rgba;
use crate::movie::{
    draw_easing_preview, format_timecode, paint_movie_overlays_egui, AutoCamStyle, EaseType,
    MovieSelection, MovieTimeline, OverlayFont, OverlayPosition, PuzzleInfoSummary,
    RebuildMovieOptions, RebuildPreset,
};
use crate::movie_export::{
    ffmpeg_available, ExportFormat, ExportQuality, MovieExportSettings, ResolutionPreset,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::movie_export::ActiveMovieExport;
use crate::palette::{contrast_text, piece_color, CAGE_COLOR, CAGE_COLOR_ID};
#[cfg(not(target_arch = "wasm32"))]
use crate::pwbp_browser::{PwbpAction, PwbpBrowser};
use crate::shape_gallery::ShapeGalleryState;
use crate::preferences::{
    AppPreferences, AppearancePreferences, GeneratingPreferences, SolvingPreferences, ThemeMode,
    ViewPreferences, MAX_EMPTY_VOXELS_LIMIT, MAX_EXPLODED_LIMIT, MAX_GEN_SAVED_LIMIT,
    MAX_PIECE_DIFF_LIMIT,
    MAX_NON_NOTCHABLE_VOXELS_LIMIT, MAX_NOTCHABLE_LIMIT, MAX_SAMPLE_ATTEMPTS_LIMIT,
    MAX_SHADOW_AMOUNT, MAX_SOLUTION_LIMIT, MAX_THREADS_LIMIT, MAX_MIN_MOVE_LEVEL_LIMIT,
    MAX_VERIFY_MIN_LEVEL_LIMIT, MAX_UI_SCALE, MIN_UI_SCALE,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::preferences::{
    clear_last_puzzle_ref, load_last_puzzle_ref, save_last_puzzle_ref, LastPuzzleRef,
};
#[cfg(target_arch = "wasm32")]
use crate::preferences::{
    clear_web_autosave, load_web_autosave, save_web_autosave, web_autosave_size_bytes,
};
use crate::renderer_3d::{
    quat_from_yaw_pitch, show_3d_viewport, MaterialMode, OrbitCamera, RenderPerfStats,
    RenderSceneData, SharedRenderer, VoxelRenderOptions,
};
use crate::samples::{SAMPLE_PUZZLES, WOOD_TEXTURES};
use crate::solver_runner::SolverRunner;
use crate::theme::{configure_egui_styles, UiPalette};

const MAX_UNDO_STEPS: usize = 100;

const INFO_SOLVE_KEEP_EASIEST: &str =
    "Maximum number of easiest solutions (fewest moves) to retain per solve. Set to 0 to skip keeping easiest solutions.";
const INFO_SOLVE_KEEP_HARDEST: &str =
    "Maximum number of hardest solutions (most moves) to retain per solve. Set to 0 to skip keeping hardest solutions.";
const INFO_SOLVE_MAX_THREADS: &str =
    "Maximum worker threads used for native parallel solving (clamped to available CPU cores; 1 = single-threaded).";
const INFO_SOLVE_SAVE: &str =
    "Store found solutions so they can be inspected and animated in Play mode. Turn off to count solutions faster with minimal memory.";
const INFO_SOLVE_DISASSEMBLE: &str =
    "Run disassembly analysis on each assembled configuration to filter out locked (non-disassemblable) assemblies and measure move level.";
const INFO_SOLVE_ALLOW_DOUBLES: &str =
    "Include rotated or symmetric equivalent assemblies instead of filtering out duplicates.";

const INFO_GEN_SEARCH_MODE: &str =
    "Auto chooses Exhaustive when slots fit in RAM or Sampled on huge overlaps. Exhaustive checks every valid combination for exact counts. Sampled runs uniform random sampling. Hill-climb mutates high-level discoveries by 1–2 pieces/voxels to climb rapidly toward L10–L15+ puzzles (such as Love's Dozen) in seconds.";
const INFO_GEN_START_FROM_SOLUTION: &str =
    "Start guided Hill-climb evolution from an existing solution instead of from scratch. Anchors the elite pool on the chosen solution and applies both level-raising mutations and face-reducing cleanup edits (filling unwanted holes/dents and trimming protruding bumps) to discover higher-level or cleaner variants.";
const INFO_GEN_SEED: &str =
    "Deterministic random seed ('lucky number') used by Random search order, Sampled, and Hill-climb modes. Re-running with the same seed and settings reproduces the same search; click New for a fresh seed.";
const INFO_GEN_DISASSEMBLE: &str =
    "Only accept assemblies that can be fully disassembled by sliding pieces apart (filters out permanently locked puzzles).";
const INFO_GEN_NOTCHABLE: &str =
    "Restrict generated pieces to saw-cuttable (notchable) shapes with straight transverse cuts along each slot's longest axis. Turn off to allow arbitrary non-notchable shapes (may switch to Sampled mode on large overlaps).";
const INFO_GEN_NO_OVERHANG: &str =
    "Only generate pieces that can be 3D printed flat on a build plate without overhangs or supports (at least one of the 6 axis-aligned orientations has every voxel supported from below).";
const INFO_GEN_BALANCED_PIECES: &str =
    "Require all generated pieces to have a similar number of blocks (within the allowed maximum block difference between the largest and smallest piece).";
const INFO_GEN_MAX_PIECE_DIFF: &str =
    "Maximum allowed difference in block count between the largest and smallest piece (0 means every piece must have the exact same number of blocks).";
const INFO_GEN_PIECE_FILLS_DIM: &str =
    "Require every generated piece to bridge at least one full dimension (X, Y, or Z) of the puzzle from one side to the opposite side.";
const INFO_GEN_EQUAL_PER_DIM: &str =
    "Distribute pieces equally across the puzzle's dimensions (X, Y, and Z) so every dimension gets the same number of bridging pieces (pruned early during generation).";
const INFO_GEN_MAX_NOTCHABLE: &str =
    "Upper limit on precomputed notchable shapes per placement slot in Exhaustive mode. In Auto, Sampled, or Hill-climb mode, slots above this limit (or above 65,536) automatically switch to low-RAM constructive notchable search.";
const INFO_GEN_ALLOW_EMPTY: &str =
    "Allow empty internal voids (holes) inside the assembled puzzle. Enables higher-level burrs (e.g. L4–L10 on a 6-piece burr), at the cost of a much larger search space.";
const INFO_GEN_MIN_EMPTY: &str =
    "Minimum total empty overlap voxels (holes) required across the assembled puzzle. Raise this to skip low-hole assemblies and speed up searching for high-hole burrs.";
const INFO_GEN_MAX_EMPTY: &str =
    "Maximum total empty overlap voxels (holes) allowed across the assembled puzzle.";
const INFO_GEN_DIVERSE_MOVES: &str =
    "Keep at most one puzzle per canonical disassembly move sequence (invariant under 3D rotations/reflections and piece renumbering). Filters out near-identical 1-voxel cousins that share the exact same disassembly moves, both during generation and in the displayed list.";
const INFO_GEN_SORT_BY: &str =
    "Choose how generated puzzles are ranked and sorted: by highest first-separation level first (then total moves), or by highest total disassembly moves first (then level). Applies both during generation (top-N retention and Hill-climb) and live to the displayed list.";
const INFO_GEN_RANDOMIZED: &str =
    "Traverse the search space in randomized order instead of lexicographic order. In Exhaustive mode this also shuffles weighted work shards across threads for smoother, more linear progress and more accurate time-remaining estimates, while helping discover diverse puzzles earlier when stopping early.";
const INFO_GEN_MIN_LEVEL: &str =
    "Minimum official first-separation level (moves until the puzzle first comes apart — either 1 piece or a multi-piece split like L8.3) required for a generated puzzle to be saved.";
const INFO_GEN_MAX_SAVED: &str =
    "Maximum number of highest-level generated puzzles to keep in the results list.";
const INFO_GEN_MAX_SAMPLE_ATTEMPTS: &str =
    "Number of random constructive attempts used when a puzzle is too large for exhaustive enumeration and automatically runs in Sampled mode. Click the number box to type values up to 10 billion.";
const INFO_GEN_VERIFY_UNIQUE: &str =
    "Run the unrestricted assembly solver on high-level discoveries (at or above 'Check from level') to check whether the assembly is unique or has easier alternative solutions.";
const INFO_GEN_VERIFY_MIN_LEVEL: &str =
    "Minimum separation level at which the full assembly solver checks uniqueness (click the number box to type up to 500). Puzzles below this threshold skip the solver and are ignored for saving, while Hill-climb still uses them to climb higher.";
const INFO_GEN_VERIFY_MIN_MOVES: &str =
    "Minimum total disassembly moves at which the full assembly solver checks uniqueness when sorting by highest total moves (click the number box to type up to 500). Puzzles below this threshold skip the solver and are ignored for saving, while Hill-climb still uses them to climb higher.";
const INFO_GEN_REJECT_EASIER: &str =
    "Skip saving puzzles that have an easier alternative assembly. Turn off to keep them tagged with their lowest level so you can inspect or refine them with 'Make unique'.";
const INFO_GEN_AUTO_REFINE: &str =
    "When a high-level candidate has easier assemblies, automatically run critical-path analysis during generation and test small 1–2 voxel edits on non-critical voxels to eliminate easier solutions before saving.";
const INFO_GEN_CHECK_UNIQUE_BTN: &str =
    "Run the unrestricted assembly solver and critical-path analysis on the selected generated puzzle to see if its high-level assembly is unique or has easier solutions.";
const INFO_GEN_MAKE_UNIQUE_BTN: &str =
    "Analyze which voxels are critical to keeping the selected puzzle's high-level disassembly path intact, then search small 1–2 voxel edits on non-critical voxels to eliminate easier assemblies.";
const INFO_GEN_SHOW_PIECES: &str =
    "Show all pieces of the currently selected generated puzzle in a synchronized grid of 3D viewports.";
const INFO_GEN_MAX_THREADS: &str =
    "Maximum worker threads used for native parallel generation (clamped to available CPU cores; 1 = single-threaded).";
const INFO_GEN_MODE: &str =
    "Exhaustive checks every valid combination for exact counts. Sampled runs random constructive attempts. Hill-climb evolves high-level discoveries via 1–2 piece/voxel mutations to reach hard puzzles quickly.";

const INFO_VIEW_MATERIAL: &str =
    "Surface shading mode for pieces: flat solid colors, distinct wood grain per piece, or a single uniform wood species.";
const INFO_VIEW_3D_PRINTED: &str =
    "Render 3D-printed FDM layer lines aligned to each piece's STL print orientation (0% = off, 100% = strong layer lines and diagonal top/bottom toolpaths).";
const INFO_VIEW_WOOD_TINT: &str =
    "Blend each piece's unique color into its wood texture to make individual pieces easier to distinguish.";
const INFO_VIEW_EXPLODE: &str =
    "Push pieces outward from the puzzle center to inspect internal notches and intersections.";
const INFO_VIEW_OPEN: &str =
    "Add a small visual gap between adjacent voxels to make block seams easier to read.";
const INFO_VIEW_CHAMFER: &str =
    "Bevel voxel edges to catch specular highlights and give pieces a realistic wooden block look.";
const INFO_VIEW_EDGES: &str =
    "Edge outline intensity (0%–100%). Increase to draw sharper outlines along piece edges.";
const INFO_VIEW_SOLID: &str =
    "Render pieces as continuous merged solids instead of individual separated unit cubes.";
const INFO_VIEW_CHECKERED: &str =
    "Checkerboard voxel contrast (0%–100%). Alternate shading across adjacent cells to help count dimensions.";
const INFO_VIEW_OPACITY: &str =
    "Control piece transparency (0%–100%). Lower opacity to see internal notches, cavities, and hidden pieces inside the puzzle.";
const INFO_VIEW_SHADOWS: &str =
    "Render soft directional shadows and ambient occlusion between voxels.";
const INFO_VIEW_TARGET: &str =
    "Display a translucent wireframe overlay of the Result target shape in the 3D viewport.";
const INFO_VIEW_CAGE: &str =
    "Toggle the immovable cage between solid and wireframe ghost so you can inspect pieces inside it.";

const INFO_APPEARANCE_THEME: &str =
    "Choose Dark, Light, or Auto to automatically match your operating system or browser theme.";
const INFO_APPEARANCE_SCALE: &str =
    "Scale all text, buttons, and panels up or down. Useful on high-DPI screens. The 3D view always renders at full native resolution.";
#[cfg(not(target_arch = "wasm32"))]
const INFO_APPEARANCE_LOAD_LAST: &str =
    "Automatically reopen the last puzzle file or sample you worked on instead of the default Dnorty example.";
#[cfg(target_arch = "wasm32")]
const INFO_APPEARANCE_LOAD_LAST: &str =
    "Automatically restore the puzzle saved in browser storage on startup instead of the default Dnorty example.";
#[cfg(target_arch = "wasm32")]
const INFO_APPEARANCE_WEB_AUTOSAVE: &str =
    "Automatically save your current puzzle, solutions, and generator progress in browser localStorage so reloading the page does not lose your work. Disabling this clears the saved copy.";

const INFO_PIECE_NAME: &str =
    "Optional label for this piece (for example \"Key rod\" or \"Top bar\"). Preserved in .puz and BurrTools files.";
const INFO_PIECE_GROUP: &str =
    "Disassembly group (G1–G8). Pieces sharing the same non-zero group are allowed to stay interlocked together when separating from the rest.";
const INFO_PIECE_WEIGHT: &str =
    "Relative piece weight (1–100). Heavier pieces are kept stationary when choosing which side of a split moves.";

const INFO_PLAY_STEP: &str =
    "Scrub through the step-by-step disassembly sequence from fully assembled (0) to completely taken apart.";
const INFO_PLAY_LOOP: &str =
    "Continuously play forward and backward between assembled and disassembled states.";
const INFO_PLAY_AUTO_CAM: &str =
    "Smoothly rotate the camera to the best viewing angle for each moving piece.";
const INFO_PLAY_CAM_SEPARATE: &str =
    "Wait for the camera rotation to finish before sliding the next piece out.";
const INFO_PLAY_CAM_SPEED: &str =
    "How fast the automatic camera transitions between viewpoints.";
const INFO_PLAY_SPEED: &str =
    "Animation speed multiplier for sliding pieces during disassembly playback.";

const INFO_MOVIE_LOOP: &str =
    "Restart playback from the beginning when the playhead reaches the end of the timeline.";
const INFO_MOVIE_SPEED: &str =
    "Playback speed multiplier when previewing the movie timeline.";
const INFO_MOVIE_DURATION: &str =
    "Total length of the exported movie in seconds.";
const INFO_MOVIE_START: &str =
    "Start time of the selected clip on the movie timeline (in seconds).";
const INFO_MOVIE_END: &str =
    "End time of the selected clip on the movie timeline (in seconds).";
const INFO_MOVIE_EASING: &str =
    "Motion curve controlling how movement accelerates and decelerates across the clip.";
const INFO_MOVIE_FROM_STEP: &str =
    "Disassembly step position where this clip starts.";
const INFO_MOVIE_TO_STEP: &str =
    "Disassembly step position where this clip ends.";

const INFO_EXPORT_FORMAT: &str =
    "Output file format. MP4, WebM, and GIF require ffmpeg; PNG Sequence exports individual frames.";
const INFO_EXPORT_RES: &str =
    "Output pixel dimensions (width × height) for the rendered movie frames.";
const INFO_EXPORT_FPS: &str =
    "Frames per second. Higher values look smoother but take longer to render and export.";
const INFO_EXPORT_QUALITY: &str =
    "Video encoding quality / compression tradeoff for MP4 and WebM exports.";

const INFO_INFO_AUTO_POPUP: &str =
    "Automatically open this Puzzle Info window whenever this puzzle file is loaded or imported.";

#[derive(Clone, Debug)]
struct EditorSnapshot {
    pieces: Vec<VoxelGrid>,
    piece_names: Vec<String>,
    piece_groups: Vec<u16>,
    piece_weights: Vec<u32>,
    result: VoxelGrid,
    edge: VoxelGrid,
    edge_edited: bool,
    cage: VoxelGrid,
    color_palette: Vec<ConstraintColor>,
    color_rules: Vec<(u8, u8)>,
    result_colors: VoxelGrid,
    piece_colors: Vec<VoxelGrid>,
    placement_volumes: Vec<VoxelGrid>,
    selected_piece: usize,
    selected_placement: usize,
    mode: AppMode,
    result_target: ResultEditTarget,
}

#[derive(Clone, Copy)]
enum UndoSlot {
    Piece(usize),
    Result,
    Edge { prev_edited: bool },
    Cage,
    Placement(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppMode {
    Result,
    Placements,
    Generate,
    Pieces,
    Solutions,
    Movie,
    Maker,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResultEditTarget {
    Result,
    Edge,
    Cage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DiagnosticOverlayOptions {
    enabled: bool,
    show_fps: bool,
    show_cpu: bool,
    show_gpu: bool,
    show_cache: bool,
}

impl Default for DiagnosticOverlayOptions {
    fn default() -> Self {
        Self {
            enabled: false,
            show_fps: true,
            show_cpu: true,
            show_gpu: true,
            show_cache: true,
        }
    }
}

struct PerfMonitor {
    ema_frame_ms: f32,
    ema_ui_ms: f32,
    ema_render_cpu_ms: f32,
    ema_render_gpu_ms: Option<f32>,
    last_perf: RenderPerfStats,
    cpu_load_pct: Option<f32>,
    #[cfg(target_os = "linux")]
    last_proc_ticks: Option<(u64, std::time::Instant)>,
}

impl Default for PerfMonitor {
    fn default() -> Self {
        Self {
            ema_frame_ms: 16.67,
            ema_ui_ms: 0.0,
            ema_render_cpu_ms: 0.0,
            ema_render_gpu_ms: None,
            last_perf: RenderPerfStats::default(),
            cpu_load_pct: None,
            #[cfg(target_os = "linux")]
            last_proc_ticks: None,
        }
    }
}

impl PerfMonitor {
    fn record_frame(&mut self, dt_secs: f32, ui_ms: f32, perf: RenderPerfStats) {
        let frame_ms = (dt_secs * 1000.0).clamp(0.1, 2000.0);
        let alpha = 0.12_f32;
        self.ema_frame_ms = self.ema_frame_ms * (1.0 - alpha) + frame_ms * alpha;
        self.ema_ui_ms = self.ema_ui_ms * (1.0 - alpha) + ui_ms * alpha;
        self.ema_render_cpu_ms =
            self.ema_render_cpu_ms * (1.0 - alpha) + perf.render_cpu_ms * alpha;
        if let Some(gpu_ms) = perf.render_gpu_ms {
            self.ema_render_gpu_ms = Some(match self.ema_render_gpu_ms {
                Some(prev) => prev * (1.0 - alpha) + gpu_ms * alpha,
                None => gpu_ms,
            });
        }
        self.last_perf = perf;

        #[cfg(target_os = "linux")]
        {
            let now = std::time::Instant::now();
            let should_sample = self
                .last_proc_ticks
                .is_none_or(|(_, t)| now.duration_since(t).as_secs_f32() >= 0.5);
            if should_sample {
                if let Some(ticks) = read_linux_proc_cpu_ticks() {
                    if let Some((prev_ticks, prev_t)) = self.last_proc_ticks {
                        let elapsed = now.duration_since(prev_t).as_secs_f32().max(0.05);
                        let delta_ticks = ticks.saturating_sub(prev_ticks) as f32;
                        // Linux USER_HZ is 100 ticks/sec (100% = 1 full CPU core).
                        let pct = (delta_ticks / 100.0) / elapsed * 100.0;
                        self.cpu_load_pct = Some(pct.clamp(0.0, 9999.0));
                    }
                    self.last_proc_ticks = Some((ticks, now));
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn read_linux_proc_cpu_ticks() -> Option<u64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let after_comm = stat.rsplit_once(')')?.1;
    let mut fields = after_comm.split_whitespace();
    // After ')': field 0 is state (field 3), utime is field 14 (index 11), stime is field 15 (index 12).
    let utime: u64 = fields.nth(11)?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    Some(utime.saturating_add(stime))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
enum RightPanelTab {
    #[default]
    View,
    Generated,
}

#[derive(Clone)]
struct GenerationFolder {
    /// Human-readable summary of the generator options used for this run.
    label: String,
    /// Top puzzles ranked by Highest Level (then total moves, fewest faces).
    by_level: Vec<PuzzleSolution>,
    /// Top puzzles ranked by Highest Total Moves (then level, fewest faces).
    by_moves: Vec<PuzzleSolution>,
}

fn format_gen_options_folder_label(opts: &GeneratorOptions) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mode = if opts.start_from_solution {
        "Evolve"
    } else {
        match opts.search_mode {
            GeneratorSearchMode::Auto => "Auto",
            GeneratorSearchMode::Exhaustive => "Exhaustive",
            GeneratorSearchMode::Sampled => "Sampled",
            GeneratorSearchMode::HillClimb => "Hill-climb",
        }
    };
    parts.push(mode.to_string());
    if opts.notchable_only {
        parts.push("Notchable".to_string());
    }
    if opts.no_overhang_only {
        parts.push("Printable".to_string());
    }
    if opts.balanced_pieces {
        parts.push(format!("Bal<={}", opts.max_piece_diff));
    }
    if opts.equal_per_dimension {
        parts.push("EqDim".to_string());
    } else if opts.piece_fills_dimension {
        parts.push("FillsDim".to_string());
    }
    if opts.allow_empty {
        if opts.min_empty_voxels > 0 {
            parts.push(format!("Holey {}..{}", opts.min_empty_voxels, opts.max_empty_voxels));
        } else {
            parts.push(format!("Holey <= {}", opts.max_empty_voxels));
        }
    } else {
        parts.push("Solid".to_string());
    }
    if opts.min_move_level > 1 {
        parts.push(format!("L>={}", opts.min_move_level));
    }
    parts.join(" • ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrefsTab {
    Appearance,
    Solving,
    Generating,
    View,
}

enum PendingOpenAction {
    NewEmpty,
    PuzBytes {
        name: String,
        path: Option<PathBuf>,
        bytes: Vec<u8>,
        check_autosave_recovery: bool,
    },
    Library(PuzzleSource),
    Sample {
        filename: String,
        bytes: &'static [u8],
        mobile_hide_view: bool,
    },
    LoadedPuzzle {
        name: String,
        path: Option<PathBuf>,
        puzzle: Box<Puzzle>,
        status_message: String,
    },
}

#[cfg(not(target_arch = "wasm32"))]
struct PendingAutosaveRecovery {
    name: String,
    puz_path: PathBuf,
    auto_path: PathBuf,
    auto_bytes: Vec<u8>,
    deferred_info_popup: bool,
}

#[cfg(not(target_arch = "wasm32"))]
fn autosave_path_for(puz_path: &std::path::Path) -> PathBuf {
    puz_path.with_extension("puz_auto")
}

#[cfg(not(target_arch = "wasm32"))]
fn check_newer_autosave(puz_path: &std::path::Path) -> Option<(PathBuf, Vec<u8>)> {
    let auto_path = autosave_path_for(puz_path);
    if auto_path == puz_path || !auto_path.is_file() {
        return None;
    }
    let auto_mtime = std::fs::metadata(&auto_path).ok()?.modified().ok()?;
    let is_newer = match std::fs::metadata(puz_path).and_then(|m| m.modified()) {
        Ok(puz_mtime) => auto_mtime > puz_mtime,
        Err(_) => true,
    };
    if !is_newer {
        return None;
    }
    let bytes = std::fs::read(&auto_path).ok()?;
    Some((auto_path, bytes))
}

pub struct PuzzleSolverApp {
    puzzle: Puzzle,
    puzzle_name: String,
    puzzle_path: Option<PathBuf>,
    mode: AppMode,
    result_target: ResultEditTarget,
    selected_piece: usize,
    selected_placement: usize,
    selected_solution: usize,
    show_pieces_grid: bool,
    active_constraint_color: u8,
    show_color_rules_dialog: bool,

    // Playback state (Solutions mode)
    play_progress: f32,
    is_playing: bool,
    play_ping_pong: bool,
    play_dir: f32,
    play_speed: f32,
    play_pause_timer: f32,
    auto_camera: bool,
    camera_separate: bool,
    auto_cam_speed: f32,
    auto_cam_moving: bool,
    auto_cam_settled_step: Option<usize>,

    // Local puzzle library database & batch importer
    library: PuzzleLibrary,
    show_library: bool,
    #[cfg(not(target_arch = "wasm32"))]
    batch_import: BatchImportDialog,
    #[cfg(not(target_arch = "wasm32"))]
    pwbp: PwbpBrowser,
    shape_gallery: ShapeGalleryState,
    show_shape_gallery: bool,

    // Movie editor timeline & export
    movie: MovieTimeline,
    movie_undo_stack: Vec<puzzlesolver_core::SavedMovieData>,
    movie_redo_stack: Vec<puzzlesolver_core::SavedMovieData>,
    movie_last_snapshot: Option<puzzlesolver_core::SavedMovieData>,
    show_movie_rebuild: bool,
    movie_rebuild_opts: RebuildMovieOptions,
    movie_note_dialog_idx: Option<usize>,
    movie_note_draft: String,
    show_movie_export: bool,
    movie_export_settings: MovieExportSettings,
    movie_export_status: Option<(String, bool)>,
    #[cfg(not(target_arch = "wasm32"))]
    active_export: Option<ActiveMovieExport>,

    // Maker section state (Woodworking, STL 3D printing, Blender/Unreal glTF export)
    maker: MakerState,

    // Solver state
    solver_runner: Option<SolverRunner>,
    status_message: String,

    // Burr generator state
    gen_options: GeneratorOptions,
    gen_stats: GeneratorStats,
    gen_active_threads: usize,
    last_auto_max_empty: Option<usize>,
    selected_generated: usize,
    gen_show_pieces: bool,
    gen_seed_from_generated: bool,
    gen_active_seed: Option<VoxelGrid>,
    gen_runner: Option<GeneratorRunner>,
    gen_error: Option<String>,
    pending_gen_warning: Option<GeneratorWorkloadWarning>,
    gen_finished_empty: bool,
    solve_error: Option<String>,
    solve_finished_empty: bool,
    refine_runner: Option<RefineRunner>,
    refine_status: Option<(String, bool)>,

    // Dialogs & Preferences
    show_info_window: bool,
    show_log_window: bool,
    show_about_window: bool,
    show_resize_window: bool,
    show_preferences: bool,
    show_view_panel: bool,
    right_panel_tab: RightPanelTab,
    gen_folders: Vec<GenerationFolder>,
    active_gen_folder: usize,
    selected_gen_tree_loc: Option<(usize, bool)>,
    diag_overlay: DiagnosticOverlayOptions,
    perf_monitor: PerfMonitor,
    prefs: AppPreferences,
    prefs_draft: AppPreferences,
    prefs_tab: PrefsTab,
    resize_draft: [i16; 3],
    info_draft: String,
    burrtools_import_dialog: Option<BurrToolsImportDialog>,
    burrtools_export_dialog: Option<BurrToolsExportDialog>,
    show_share_url_dialog: bool,
    share_url_text: String,
    share_url_source_label: String,
    share_url_copied: bool,
    show_open_url_dialog: bool,
    open_url_input: String,
    open_url_error: Option<String>,
    show_pwbp_submit_dialog: bool,
    pwbp_submit_name: String,
    pwbp_submit_designer: String,
    pwbp_submit_year: String,
    pwbp_submit_notes: String,
    pwbp_submit_include_url: bool,
    pwbp_submit_saved_xmpuzzle: Option<String>,
    pwbp_submit_copied: bool,
    pwbp_submit_error: Option<String>,

    // Mobile navigation state
    mobile_design_submode: bool,
    mobile_show_view: bool,

    // Multi-level editor undo/redo history
    undo_stack: Vec<EditorSnapshot>,
    redo_stack: Vec<EditorSnapshot>,

    // UI helpers
    icons: AppIcons,
    editor: EditorState,
    renderer: Option<SharedRenderer>,
    camera: OrbitCamera,
    render_options: VoxelRenderOptions,
    files: FileDialogBridge,
    last_mode_for_cam: AppMode,
    last_cam_grid_max: Int3D,
    last_dark_mode: bool,

    // Desktop .puz_auto periodic autosave tracking
    #[cfg(not(target_arch = "wasm32"))]
    desktop_autosave_dirty: bool,
    #[cfg(not(target_arch = "wasm32"))]
    desktop_autosave_last_change: f64,
    #[cfg(not(target_arch = "wasm32"))]
    desktop_autosave_last_save: f64,
    #[cfg(not(target_arch = "wasm32"))]
    desktop_autosave_last_fp: u64,
    #[cfg(not(target_arch = "wasm32"))]
    desktop_autosave_last_fp_check: f64,
    #[cfg(not(target_arch = "wasm32"))]
    pending_autosave_recovery: Option<PendingAutosaveRecovery>,
    #[cfg(not(target_arch = "wasm32"))]
    last_window_state: Option<crate::preferences::WindowState>,
    #[cfg(not(target_arch = "wasm32"))]
    saved_window_state: Option<crate::preferences::WindowState>,
    #[cfg(not(target_arch = "wasm32"))]
    window_state_dirty_since: Option<f64>,
    pending_open_action: Option<PendingOpenAction>,

    // Web localStorage autosave tracking
    #[cfg(target_arch = "wasm32")]
    web_autosave_dirty: bool,
    #[cfg(target_arch = "wasm32")]
    web_autosave_immediate: bool,
    #[cfg(target_arch = "wasm32")]
    web_autosave_last_change: f64,
    #[cfg(target_arch = "wasm32")]
    web_autosave_last_save: f64,
    #[cfg(target_arch = "wasm32")]
    web_autosave_last_fp: u64,
    #[cfg(target_arch = "wasm32")]
    web_autosave_last_fp_check: f64,
    #[cfg(target_arch = "wasm32")]
    web_autosave_quota_warned: bool,
    #[cfg(target_arch = "wasm32")]
    web_autosave_cached_bytes: Option<usize>,
}

impl PuzzleSolverApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_egui_styles(&cc.egui_ctx);

        let icons = AppIcons::load(&cc.egui_ctx);
        let renderer = cc.gl.as_ref().map(SharedRenderer::new);
        let prefs = AppPreferences::load();
        cc.egui_ctx.set_theme(prefs.appearance.theme.to_egui());
        cc.egui_ctx
            .set_zoom_factor(prefs.appearance.ui_scale.clamp(MIN_UI_SCALE, MAX_UI_SCALE));
        let last_dark_mode = cc.egui_ctx.theme() == egui::Theme::Dark;
        let mut gen_options = GeneratorOptions::default();
        prefs.generating.apply_to(&mut gen_options);
        let mut render_options = VoxelRenderOptions::default();
        prefs.view.apply_to(&mut render_options);
        let mut initial_puzzle = Puzzle::new();
        initial_puzzle.options = prefs.solving.default_options;

        let mut app = Self {
            puzzle: initial_puzzle,
            puzzle_name: "untitled.puz".to_string(),
            puzzle_path: None,
            mode: AppMode::Pieces,
            result_target: ResultEditTarget::Result,
            selected_piece: 0,
            selected_placement: 0,
            selected_solution: 0,
            show_pieces_grid: false,
            active_constraint_color: 1,
            show_color_rules_dialog: false,
            play_progress: 0.0,
            is_playing: false,
            play_ping_pong: true,
            play_dir: 1.0,
            play_speed: 1.4,
            play_pause_timer: 0.0,
            auto_camera: false,
            camera_separate: true,
            auto_cam_speed: 1.0,
            auto_cam_moving: false,
            auto_cam_settled_step: None,
            library: PuzzleLibrary::load(),
            show_library: false,
            #[cfg(not(target_arch = "wasm32"))]
            batch_import: BatchImportDialog::default(),
            #[cfg(not(target_arch = "wasm32"))]
            pwbp: PwbpBrowser::default(),
            shape_gallery: ShapeGalleryState::default(),
            show_shape_gallery: false,
            movie: MovieTimeline::default(),
            movie_undo_stack: Vec::new(),
            movie_redo_stack: Vec::new(),
            movie_last_snapshot: None,
            show_movie_rebuild: false,
            movie_rebuild_opts: RebuildMovieOptions::default(),
            movie_note_dialog_idx: None,
            movie_note_draft: String::new(),
            show_movie_export: false,
            movie_export_settings: MovieExportSettings::default(),
            movie_export_status: None,
            #[cfg(not(target_arch = "wasm32"))]
            active_export: None,
            maker: MakerState::default(),
            solver_runner: None,
            status_message: "Ready".to_string(),
            gen_options,
            gen_stats: GeneratorStats::default(),
            gen_active_threads: 0,
            last_auto_max_empty: None,
            selected_generated: 0,
            gen_show_pieces: false,
            gen_seed_from_generated: false,
            gen_active_seed: None,
            gen_runner: None,
            gen_error: None,
            pending_gen_warning: None,
            gen_finished_empty: false,
            solve_error: None,
            solve_finished_empty: false,
            refine_runner: None,
            refine_status: None,
            show_info_window: false,
            show_log_window: false,
            show_about_window: false,
            show_resize_window: false,
            show_preferences: false,
            show_view_panel: true,
            right_panel_tab: RightPanelTab::View,
            gen_folders: Vec::new(),
            active_gen_folder: 0,
            selected_gen_tree_loc: None,
            diag_overlay: DiagnosticOverlayOptions::default(),
            perf_monitor: PerfMonitor::default(),
            prefs_draft: prefs.clone(),
            prefs,
            prefs_tab: PrefsTab::Appearance,
            resize_draft: [6, 6, 6],
            info_draft: String::new(),
            mobile_design_submode: false,
            mobile_show_view: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            icons,
            editor: EditorState::default(),
            renderer,
            camera: OrbitCamera::default(),
            render_options,
            files: FileDialogBridge::default(),
            burrtools_import_dialog: None,
            burrtools_export_dialog: None,
            show_share_url_dialog: false,
            share_url_text: String::new(),
            share_url_source_label: String::new(),
            share_url_copied: false,
            show_open_url_dialog: false,
            open_url_input: String::new(),
            open_url_error: None,
            show_pwbp_submit_dialog: false,
            pwbp_submit_name: String::new(),
            pwbp_submit_designer: String::new(),
            pwbp_submit_year: "2026".to_string(),
            pwbp_submit_notes: String::new(),
            pwbp_submit_include_url: true,
            pwbp_submit_saved_xmpuzzle: None,
            pwbp_submit_copied: false,
            pwbp_submit_error: None,
            last_mode_for_cam: AppMode::Pieces,
            last_cam_grid_max: Int3D::ZERO,
            last_dark_mode,
            #[cfg(not(target_arch = "wasm32"))]
            desktop_autosave_dirty: false,
            #[cfg(not(target_arch = "wasm32"))]
            desktop_autosave_last_change: 0.0,
            #[cfg(not(target_arch = "wasm32"))]
            desktop_autosave_last_save: 0.0,
            #[cfg(not(target_arch = "wasm32"))]
            desktop_autosave_last_fp: 0,
            #[cfg(not(target_arch = "wasm32"))]
            desktop_autosave_last_fp_check: 0.0,
            #[cfg(not(target_arch = "wasm32"))]
            pending_autosave_recovery: None,
            #[cfg(not(target_arch = "wasm32"))]
            last_window_state: crate::preferences::load_window_state(),
            #[cfg(not(target_arch = "wasm32"))]
            saved_window_state: crate::preferences::load_window_state(),
            #[cfg(not(target_arch = "wasm32"))]
            window_state_dirty_since: None,
            pending_open_action: None,
            #[cfg(target_arch = "wasm32")]
            web_autosave_dirty: false,
            #[cfg(target_arch = "wasm32")]
            web_autosave_immediate: false,
            #[cfg(target_arch = "wasm32")]
            web_autosave_last_change: 0.0,
            #[cfg(target_arch = "wasm32")]
            web_autosave_last_save: 0.0,
            #[cfg(target_arch = "wasm32")]
            web_autosave_last_fp: 0,
            #[cfg(target_arch = "wasm32")]
            web_autosave_last_fp_check: 0.0,
            #[cfg(target_arch = "wasm32")]
            web_autosave_quota_warned: false,
            #[cfg(target_arch = "wasm32")]
            web_autosave_cached_bytes: web_autosave_size_bytes(),
        };

        let mut restored = false;
        #[allow(unused_mut)]
        let mut fallback_note: Option<String> = None;

        #[cfg(not(target_arch = "wasm32"))]
        if app.prefs.appearance.load_last_puzzle {
            if let Some(last) = load_last_puzzle_ref() {
                match last {
                    LastPuzzleRef::File(path) => {
                        let fname = path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| path.display().to_string());
                        match std::fs::read(&path) {
                            Ok(bytes) => match parse_puz_bytes(&bytes) {
                                Ok(puz) => {
                                    app.apply_loaded_puzzle(fname.clone(), Some(path.clone()), puz);
                                    app.maybe_queue_autosave_recovery(fname, &path);
                                    restored = true;
                                }
                                Err(err) => {
                                    fallback_note = Some(format!(
                                        "Could not parse last puzzle ({fname}: {err}); loaded default example"
                                    ));
                                }
                            },
                            Err(_) => {
                                fallback_note = Some(format!(
                                    "Could not reopen last puzzle ({fname}); loaded default example"
                                ));
                            }
                        }
                    }
                    LastPuzzleRef::Sample(fname) => {
                        if let Some(sample) = SAMPLE_PUZZLES.iter().find(|s| s.filename == fname) {
                            app.load_puz_bytes(sample.filename.to_string(), None, sample.bytes);
                            restored = true;
                        }
                    }
                }
            }
        }

        #[cfg(target_arch = "wasm32")]
        if let Some(url_res) = load_web_url_query_puzzle() {
            match url_res {
                Ok(puz) => {
                    let msg = format_shared_puzzle_status(&puz);
                    app.apply_loaded_puzzle("shared_url.puz".to_string(), None, puz);
                    app.status_message = msg;
                    restored = true;
                }
                Err(err) => {
                    fallback_note = Some(format!(
                        "Could not load shared puzzle URL ({err}); loaded default example"
                    ));
                }
            }
        }

        #[cfg(target_arch = "wasm32")]
        if !restored && app.prefs.appearance.load_last_puzzle && app.prefs.appearance.web_autosave {
            if let Some((name, puz_text)) = load_web_autosave() {
                match parse_puz_str(&puz_text) {
                    Ok(puz) => {
                        app.apply_loaded_puzzle(name.clone(), None, puz);
                        app.status_message = format!("Restored {name} from browser storage");
                        restored = true;
                    }
                    Err(err) => {
                        fallback_note = Some(format!(
                            "Could not restore autosaved puzzle ({name}: {err}); loaded default example"
                        ));
                    }
                }
            }
        }

        // Fall back to Dnorty burr on startup so the 3D viewport immediately showcases a classic puzzle.
        if !restored {
            if let Some(sample) = SAMPLE_PUZZLES.iter().find(|s| s.filename == "dnorty.puz") {
                app.load_puz_bytes(sample.filename.to_string(), None, sample.bytes);
            }
            if let Some(note) = fallback_note {
                app.status_message = note;
            }
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            app.desktop_autosave_last_fp = app.autosave_fingerprint();
            app.desktop_autosave_dirty = false;
        }
        #[cfg(target_arch = "wasm32")]
        {
            app.web_autosave_last_fp = app.autosave_fingerprint();
            app.web_autosave_dirty = false;
            app.web_autosave_immediate = false;
        }
        app
    }

    fn apply_appearance(&self, ctx: &egui::Context, appearance: &AppearancePreferences) {
        ctx.set_theme(appearance.theme.to_egui());
        ctx.set_zoom_factor(appearance.ui_scale.clamp(MIN_UI_SCALE, MAX_UI_SCALE));
    }

    #[cfg(target_arch = "wasm32")]
    fn mark_web_autosave_dirty(&mut self, immediate: bool) {
        self.web_autosave_dirty = true;
        if immediate {
            self.web_autosave_immediate = true;
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn mark_web_autosave_dirty(&mut self, _immediate: bool) {}

    #[cfg(target_arch = "wasm32")]
    fn reset_web_autosave_warning(&mut self) {
        self.web_autosave_quota_warned = false;
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn reset_web_autosave_warning(&mut self) {}

    fn autosave_fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.puzzle_name.hash(&mut h);
        self.puzzle.pieces.len().hash(&mut h);
        for p in &self.puzzle.pieces {
            p.max.x.hash(&mut h);
            p.max.y.hash(&mut h);
            p.max.z.hash(&mut h);
            p.data.hash(&mut h);
        }
        self.puzzle.piece_names.hash(&mut h);
        self.puzzle.piece_groups.hash(&mut h);
        self.puzzle.piece_weights.hash(&mut h);
        self.puzzle.result.max.x.hash(&mut h);
        self.puzzle.result.max.y.hash(&mut h);
        self.puzzle.result.max.z.hash(&mut h);
        self.puzzle.result.data.hash(&mut h);
        self.puzzle.edge_edited.hash(&mut h);
        self.puzzle.edge.data.hash(&mut h);
        self.puzzle.cage.data.hash(&mut h);
        self.puzzle.placement_volumes.len().hash(&mut h);
        for pv in &self.puzzle.placement_volumes {
            pv.data.hash(&mut h);
        }
        self.puzzle.solutions.len().hash(&mut h);
        self.puzzle.generated_solutions.len().hash(&mut h);
        self.puzzle.solve_analyzed.hash(&mut h);
        self.puzzle.solve_finished.hash(&mut h);
        self.puzzle.stats.solutions_assembled.hash(&mut h);
        self.puzzle.stats.solutions_disassembled.hash(&mut h);
        self.gen_stats.checked.hash(&mut h);
        self.gen_stats.progress.hash(&mut h);
        self.puzzle.info.len().hash(&mut h);
        self.puzzle.info_popup.hash(&mut h);
        self.puzzle.options.save_solutions.hash(&mut h);
        self.puzzle.options.disassemble.hash(&mut h);
        self.puzzle.options.allow_doubles.hash(&mut h);
        self.undo_stack.len().hash(&mut h);
        self.redo_stack.len().hash(&mut h);
        self.movie.camera_clips.len().hash(&mut h);
        self.movie.step_clips.len().hash(&mut h);
        self.movie.viewport_keys.len().hash(&mut h);
        self.movie.visibility_keys.len().hash(&mut h);
        self.movie.overlay_clips.len().hash(&mut h);
        self.movie.step_badge.enabled.hash(&mut h);
        self.movie.show_aspect_guide.hash(&mut h);
        self.movie.custom_bg.hash(&mut h);
        self.movie.duration.to_bits().hash(&mut h);
        h.finish()
    }

    #[cfg(target_arch = "wasm32")]
    fn flush_web_autosave(&mut self, now: f64) -> Result<(), String> {
        if !self.prefs.appearance.web_autosave {
            return Ok(());
        }
        let text = self.serialize_current_puzzle_string();
        match save_web_autosave(&self.puzzle_name, &text) {
            Ok(bytes) => {
                self.web_autosave_cached_bytes = Some(bytes);
                self.web_autosave_dirty = false;
                self.web_autosave_immediate = false;
                self.web_autosave_last_save = now;
                self.web_autosave_last_fp = self.autosave_fingerprint();
                Ok(())
            }
            Err(err) => {
                self.web_autosave_dirty = false;
                self.web_autosave_immediate = false;
                self.web_autosave_last_save = now;
                if !self.web_autosave_quota_warned {
                    self.web_autosave_quota_warned = true;
                    self.status_message = format!("Web autosave failed: {err}");
                }
                Err(err)
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn maybe_queue_autosave_recovery(&mut self, name: String, puz_path: &std::path::Path) {
        if let Some((auto_path, auto_bytes)) = check_newer_autosave(puz_path) {
            let deferred_info_popup = self.show_info_window;
            self.show_info_window = false;
            self.pending_autosave_recovery = Some(PendingAutosaveRecovery {
                name,
                puz_path: puz_path.to_path_buf(),
                auto_path,
                auto_bytes,
                deferred_info_popup,
            });
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn flush_desktop_autosave(&mut self, now: f64) {
        if !self.prefs.appearance.desktop_autosave {
            return;
        }
        let Some(puz_path) = self.puzzle_path.clone() else {
            return;
        };
        let auto_path = autosave_path_for(&puz_path);
        if auto_path == puz_path {
            return;
        }
        let bytes = self.serialize_current_puzzle_bytes();
        if std::fs::write(&auto_path, &bytes).is_ok() {
            self.desktop_autosave_dirty = false;
            self.desktop_autosave_last_save = now;
            self.desktop_autosave_last_fp = self.autosave_fingerprint();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn tick_desktop_autosave(&mut self, ctx: &egui::Context) {
        if !self.prefs.appearance.desktop_autosave
            || self.puzzle_path.is_none()
            || self.pending_autosave_recovery.is_some()
        {
            return;
        }
        let now = ctx.input(|i| i.time);
        if !self.desktop_autosave_dirty && now - self.desktop_autosave_last_fp_check >= 1.0 {
            self.desktop_autosave_last_fp_check = now;
            let fp = self.autosave_fingerprint();
            if fp != self.desktop_autosave_last_fp {
                self.desktop_autosave_last_fp = fp;
                self.desktop_autosave_dirty = true;
                self.desktop_autosave_last_change = now;
            }
        }
        if !self.desktop_autosave_dirty {
            return;
        }
        let active_run = self.solver_runner.as_ref().is_some_and(|r| r.is_running())
            || self.gen_runner.as_ref().is_some_and(|r| r.is_running())
            || self.refine_runner.as_ref().is_some_and(|r| r.is_running());
        let should_flush = if active_run {
            now - self.desktop_autosave_last_save >= 15.0
        } else {
            now - self.desktop_autosave_last_change >= 3.0
                || now - self.desktop_autosave_last_save >= 15.0
        };
        if should_flush {
            self.flush_desktop_autosave(now);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn show_autosave_recovery_dialog(&mut self, ctx: &egui::Context) {
        let Some(ref rec) = self.pending_autosave_recovery else {
            return;
        };
        let puz_name = rec.name.clone();
        let auto_name = rec
            .auto_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| rec.auto_path.display().to_string());
        let mut open = true;
        let mut recover_clicked = false;
        let mut keep_orig_clicked = false;

        egui::Window::new("Recover Autosaved Puzzle")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.label(format!(
                    "A newer autosave file ({auto_name}) was found for {puz_name}."
                ));
                ui.weak(format!(
                    "Choosing \"Recover autosave\" will replace {puz_name} with {auto_name} and load the newer version."
                ));
                ui.add_space(6.0);
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new("Keep original (.puz)")
                                .min_size(Vec2::new(142.0, 28.0)),
                        )
                        .on_hover_text("Continue with the original .puz file")
                        .clicked()
                    {
                        keep_orig_clicked = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let recover_btn = egui::Button::new(
                            RichText::new("Recover autosave").color(Color32::WHITE),
                        )
                        .fill(Color32::from_rgb(24, 108, 152))
                        .min_size(Vec2::new(136.0, 28.0));
                        if ui
                            .add(recover_btn)
                            .on_hover_text(
                                "Delete the older .puz file, rename .puz_auto to .puz, and load it",
                            )
                            .clicked()
                        {
                            recover_clicked = true;
                        }
                    });
                });
            });

        if recover_clicked {
            if let Some(rec) = self.pending_autosave_recovery.take() {
                let _ = std::fs::remove_file(&rec.puz_path);
                let rename_res = std::fs::rename(&rec.auto_path, &rec.puz_path);
                self.load_puz_bytes(rec.name.clone(), Some(rec.puz_path), &rec.auto_bytes);
                self.desktop_autosave_dirty = false;
                self.desktop_autosave_last_fp = self.autosave_fingerprint();
                match rename_res {
                    Ok(()) => {
                        self.status_message = format!("Recovered autosave into {}", rec.name);
                    }
                    Err(err) => {
                        self.status_message =
                            format!("Loaded autosave, but could not rename file: {err}");
                    }
                }
            }
        } else if !open || keep_orig_clicked {
            if let Some(rec) = self.pending_autosave_recovery.take() {
                if rec.deferred_info_popup {
                    self.show_info_window = true;
                }
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn tick_web_autosave(&mut self, ctx: &egui::Context) {
        if !self.prefs.appearance.web_autosave {
            return;
        }
        let now = ctx.input(|i| i.time);
        if !self.web_autosave_dirty && now - self.web_autosave_last_fp_check >= 1.0 {
            self.web_autosave_last_fp_check = now;
            let fp = self.autosave_fingerprint();
            if fp != self.web_autosave_last_fp {
                self.web_autosave_last_fp = fp;
                self.web_autosave_dirty = true;
                self.web_autosave_last_change = now;
            }
        }
        if !self.web_autosave_dirty {
            return;
        }
        let active_run = self.solver_runner.as_ref().is_some_and(|r| r.is_running())
            || self.gen_runner.as_ref().is_some_and(|r| r.is_running())
            || self.refine_runner.as_ref().is_some_and(|r| r.is_running());
        let should_flush = if self.web_autosave_immediate {
            true
        } else if active_run {
            now - self.web_autosave_last_save >= 15.0
        } else {
            now - self.web_autosave_last_change >= 1.5
        };
        if should_flush {
            let _ = self.flush_web_autosave(now);
        }
    }

    fn save_puzzle(&mut self, ctx: &egui::Context) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = self.puzzle_path.clone() {
            let bytes = self.serialize_current_puzzle_bytes();
            self.files.save_puz_to_path(ctx, path, bytes);
            return;
        }
        self.save_puzzle_as(ctx);
    }

    fn save_puzzle_as(&mut self, ctx: &egui::Context) {
        let bytes = self.serialize_current_puzzle_bytes();
        self.files
            .save_puz(ctx, self.puzzle_name.clone(), bytes);
    }

    fn flush_movie_into_puzzle(&mut self) {
        if !self.movie.is_empty() {
            self.puzzle.movie = Some(self.movie.to_saved_data());
        } else {
            self.puzzle.movie = None;
        }
    }

    fn active_movie_solution(&self) -> Option<&PuzzleSolution> {
        self.movie
            .source_solution
            .as_ref()
            .or_else(|| self.puzzle.solutions.get(self.selected_solution))
    }

    fn has_unsaved_changes(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.desktop_autosave_dirty
                || self.autosave_fingerprint() != self.desktop_autosave_last_fp
                || self.puzzle_path.as_ref().is_some_and(|p| {
                    let auto_p = autosave_path_for(p);
                    auto_p != *p && auto_p.exists()
                })
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.web_autosave_dirty || self.autosave_fingerprint() != self.web_autosave_last_fp
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn remove_current_autosave_file(&self) {
        if let Some(ref p) = self.puzzle_path {
            let auto_p = autosave_path_for(p);
            if auto_p != *p {
                let _ = std::fs::remove_file(auto_p);
            }
        }
    }

    fn request_open_action(&mut self, action: PendingOpenAction) {
        if self.has_unsaved_changes() {
            self.pending_open_action = Some(action);
        } else {
            self.execute_open_action(action);
        }
    }

    fn execute_open_action(&mut self, action: PendingOpenAction) {
        match action {
            PendingOpenAction::NewEmpty => self.new_empty_puzzle(),
            PendingOpenAction::PuzBytes {
                name,
                path,
                bytes,
                check_autosave_recovery,
            } => {
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(ref p) = path {
                    let _ = save_last_puzzle_ref(&LastPuzzleRef::File(p.clone()));
                }
                self.load_puz_bytes(name.clone(), path.clone(), &bytes);
                #[cfg(not(target_arch = "wasm32"))]
                if check_autosave_recovery {
                    if let Some(ref p) = path {
                        self.maybe_queue_autosave_recovery(name, p);
                    }
                }
                #[cfg(target_arch = "wasm32")]
                let _ = check_autosave_recovery;
                self.reset_web_autosave_warning();
                self.mark_web_autosave_dirty(true);
            }
            PendingOpenAction::Library(src) => self.open_from_library(src),
            PendingOpenAction::Sample {
                filename,
                bytes,
                mobile_hide_view,
            } => {
                #[cfg(not(target_arch = "wasm32"))]
                let _ = save_last_puzzle_ref(&LastPuzzleRef::Sample(filename.clone()));
                self.load_puz_bytes(filename, None, bytes);
                self.reset_web_autosave_warning();
                self.mark_web_autosave_dirty(true);
                if mobile_hide_view {
                    self.mobile_show_view = false;
                }
            }
            PendingOpenAction::LoadedPuzzle {
                name,
                path,
                puzzle,
                status_message,
            } => {
                self.stop_background_runners();
                self.apply_loaded_puzzle(name, path, *puzzle);
                self.reset_web_autosave_warning();
                self.mark_web_autosave_dirty(true);
                self.mobile_show_view = false;
                self.status_message = status_message;
            }
        }
    }

    fn show_unsaved_changes_dialog(&mut self, ctx: &egui::Context) {
        if self.pending_open_action.is_none() {
            return;
        }
        let puzzle_name = self.puzzle_name.clone();
        let has_path = self.puzzle_path.is_some();
        let mut open = true;
        let mut cancel_clicked = false;
        let mut discard_clicked = false;
        let mut apply_clicked = false;

        egui::Window::new("Unsaved Changes")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.label(format!(
                    "You have unsaved changes in {puzzle_name}."
                ));
                ui.weak(
                    "Save your changes before opening the new puzzle, discard them, or close this dialog to keep working. Discarding or saving also removes any .puz_auto backup for this puzzle.",
                );
                ui.add_space(6.0);
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new("Discard changes")
                                .min_size(Vec2::new(124.0, 28.0)),
                        )
                        .on_hover_text(
                            "Discard unsaved changes, delete any .puz_auto backup, and continue",
                        )
                        .clicked()
                    {
                        discard_clicked = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let apply_label = if has_path {
                            "Save & open"
                        } else {
                            "Save As…"
                        };
                        let apply_tip = if has_path {
                            "Save changes to the current .puz file, remove any .puz_auto backup, and continue"
                        } else {
                            "Save the current puzzle to a file before opening another one"
                        };
                        let apply_btn = egui::Button::new(
                            RichText::new(apply_label).color(Color32::WHITE),
                        )
                        .fill(Color32::from_rgb(24, 108, 152))
                        .min_size(Vec2::new(112.0, 28.0));
                        if ui.add(apply_btn).on_hover_text(apply_tip).clicked() {
                            apply_clicked = true;
                        }
                        if ui
                            .add(egui::Button::new("Cancel").min_size(Vec2::new(72.0, 28.0)))
                            .on_hover_text("Close this dialog and keep the current puzzle open")
                            .clicked()
                        {
                            cancel_clicked = true;
                        }
                    });
                });
            });

        if discard_clicked {
            if let Some(action) = self.pending_open_action.take() {
                #[cfg(not(target_arch = "wasm32"))]
                self.remove_current_autosave_file();
                self.execute_open_action(action);
            }
        } else if apply_clicked {
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(puz_path) = self.puzzle_path.clone() {
                let bytes = self.serialize_current_puzzle_bytes();
                match std::fs::write(&puz_path, &bytes) {
                    Ok(()) => {
                        self.remove_current_autosave_file();
                        self.desktop_autosave_dirty = false;
                        self.desktop_autosave_last_fp = self.autosave_fingerprint();
                        self.record_current_puzzle_in_library();
                        if let Some(action) = self.pending_open_action.take() {
                            self.execute_open_action(action);
                        }
                    }
                    Err(err) => {
                        self.pending_open_action = None;
                        self.status_message =
                            format!("Could not save {}: {err}", puz_path.display());
                    }
                }
                return;
            }
            // No file path yet (or wasm32): open Save As dialog and keep the current puzzle.
            self.pending_open_action = None;
            self.save_puzzle_as(ctx);
        } else if !open || cancel_clicked {
            self.pending_open_action = None;
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn serialize_current_puzzle_string(&mut self) -> String {
        self.flush_movie_into_puzzle();
        self.puzzle.generator_options = Some(self.gen_options.clone());
        let has_gen_activity = !self.puzzle.generated_solutions.is_empty()
            || self.gen_stats.checked > 0
            || self.gen_stats.progress > 0
            || self.puzzle.generator_stats.is_some()
            || self.puzzle.generator_state.is_some();
        self.puzzle.generator_stats = has_gen_activity.then(|| self.gen_stats.clone());
        serialize_puz(&self.puzzle)
    }

    fn serialize_current_puzzle_bytes(&mut self) -> Vec<u8> {
        #[cfg(target_arch = "wasm32")]
        {
            encode_cp1252(&self.serialize_current_puzzle_string())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.flush_movie_into_puzzle();
            self.puzzle.generator_options = Some(self.gen_options.clone());
            let has_gen_activity = !self.puzzle.generated_solutions.is_empty()
                || self.gen_stats.checked > 0
                || self.gen_stats.progress > 0
                || self.puzzle.generator_stats.is_some()
                || self.puzzle.generator_state.is_some();
            self.puzzle.generator_stats = has_gen_activity.then(|| self.gen_stats.clone());
            serialize_puz_bytes(&self.puzzle)
        }
    }

    fn open_burrtools_import_dialog(&mut self, name: String, bytes: &[u8]) {
        self.burrtools_import_dialog = Some(BurrToolsImportDialog::from_bytes(name, bytes));
    }

    fn open_burrtools_export_dialog(&mut self) {
        self.flush_movie_into_puzzle();
        self.burrtools_export_dialog = Some(BurrToolsExportDialog::new(
            &self.puzzle_name,
            self.puzzle.clone(),
        ));
    }

    fn active_shareable_solution(&self) -> Option<(&PuzzleSolution, String)> {
        if self.mode == AppMode::Generate && !self.puzzle.generated_solutions.is_empty() {
            let idx = self
                .selected_generated
                .min(self.puzzle.generated_solutions.len() - 1);
            return Some((
                &self.puzzle.generated_solutions[idx],
                format!("Generated puzzle #{}", idx + 1),
            ));
        }
        if !self.puzzle.solutions.is_empty() {
            let idx = self
                .selected_solution
                .min(self.puzzle.solutions.len() - 1);
            return Some((
                &self.puzzle.solutions[idx],
                format!("Solution #{}", idx + 1),
            ));
        }
        if !self.puzzle.generated_solutions.is_empty() {
            let idx = self
                .selected_generated
                .min(self.puzzle.generated_solutions.len() - 1);
            return Some((
                &self.puzzle.generated_solutions[idx],
                format!("Generated puzzle #{}", idx + 1),
            ));
        }
        None
    }

    fn open_share_url_dialog(&mut self) {
        let Some((sol, label)) = self.active_shareable_solution() else {
            self.status_message = "No solution available to share".to_string();
            return;
        };
        match encode_solution_url(&self.puzzle, sol) {
            Ok(url) => {
                self.share_url_text = url;
                self.share_url_source_label = label;
                self.share_url_copied = false;
                self.show_share_url_dialog = true;
            }
            Err(err) => {
                self.status_message = format!("Could not export solution URL: {err}");
            }
        }
    }

    fn open_solution_url_dialog(&mut self) {
        self.open_url_input.clear();
        self.open_url_error = None;
        self.show_open_url_dialog = true;
    }

    fn open_pwbp_submit_dialog(&mut self) {
        let stem = self
            .puzzle_name
            .strip_suffix(".puz")
            .or_else(|| self.puzzle_name.strip_suffix(".PUZ"))
            .or_else(|| self.puzzle_name.strip_suffix(".xmpuzzle"))
            .unwrap_or(&self.puzzle_name)
            .to_string();
        self.pwbp_submit_name = stem;
        self.pwbp_submit_saved_xmpuzzle = None;
        self.pwbp_submit_copied = false;
        self.pwbp_submit_error = None;
        self.show_pwbp_submit_dialog = true;
    }

    fn stop_background_runners(&mut self) {
        if let Some(mut runner) = self.solver_runner.take() {
            runner.stop();
        }
        if let Some(mut runner) = self.gen_runner.take() {
            runner.stop();
        }
        if let Some(mut runner) = self.refine_runner.take() {
            runner.stop();
        }
    }

    fn apply_loaded_puzzle(&mut self, name: String, path: Option<PathBuf>, puz: Puzzle) {
        let has_solutions = !puz.solutions.is_empty();
        let has_generated = !puz.generated_solutions.is_empty();
        let has_gen_state = puz.generator_state.is_some();
        self.puzzle = puz;
        self.puzzle_name = name.clone();
        self.puzzle_path = path;
        self.selected_piece = 0;
        self.selected_placement = 0;
        self.selected_solution = 0;
        self.selected_generated = 0;
        self.show_pieces_grid = false;
        self.gen_show_pieces = false;
        if let Some(opts) = &self.puzzle.generator_options {
            self.gen_options = opts.clone();
            self.gen_options.require_connected = true;
            self.gen_options.deduplicate = true;
            self.gen_options.max_non_notchable_voxels = MAX_NON_NOTCHABLE_VOXELS_LIMIT;
        }
        self.gen_stats = self.puzzle.generator_stats.clone().unwrap_or_default();
        self.gen_active_threads = 0;
        self.last_auto_max_empty = None;
        self.gen_active_seed = None;
        self.gen_error = None;
        self.pending_gen_warning = None;
        self.gen_finished_empty = false;
        self.solve_error = None;
        self.solve_finished_empty = false;
        self.refine_status = None;
        self.play_progress = 0.0;
        self.is_playing = false;
        self.play_pause_timer = 0.0;
        self.movie.clear();
        if let Some(saved) = self.puzzle.movie.clone() {
            self.movie.load_from_saved(0, &saved);
            if self.movie.source_solution.is_none() {
                self.movie.source_solution = self.puzzle.solutions.first().cloned().map(|mut s| {
                    s.movie = None;
                    s
                });
            }
        } else if let Some((idx, saved)) = self
            .puzzle
            .solutions
            .iter()
            .enumerate()
            .find_map(|(i, s)| s.movie.clone().map(|m| (i, m)))
        {
            self.movie.load_from_saved(idx, &saved);
            if self.movie.source_solution.is_none() {
                let mut s = self.puzzle.solutions[idx].clone();
                s.movie = None;
                self.movie.source_solution = Some(s);
            }
        }
        self.render_options.piece_visible = [true; MAX_PIECES];
        self.render_options.show_cage = true;
        self.render_options.exploded = 0.0;
        self.info_draft = self.puzzle.info.join("\n");
        if self.puzzle.info_popup && !self.puzzle.info.is_empty() {
            self.show_info_window = true;
        }
        self.editor.z_layer = 0;
        self.clear_history();
        self.mode = if has_solutions || self.puzzle.solve_analyzed {
            AppMode::Solutions
        } else if has_generated || has_gen_state {
            AppMode::Generate
        } else {
            AppMode::Pieces
        };
        if !matches!(
            self.mode,
            AppMode::Pieces | AppMode::Result | AppMode::Placements
        ) {
            self.mobile_design_submode = false;
        }
        if let Some(sol) = self.puzzle.solutions.first() {
            self.camera.reset_for_grid(&sol.grid);
        } else if let Some(sol) = self.puzzle.generated_solutions.first() {
            self.camera.reset_for_grid(&sol.grid);
        } else if self.puzzle.result.max.x > 0 {
            self.camera.reset_for_grid(&self.puzzle.result);
        }
        let default_dist = self.camera.distance;
        for sol in &mut self.puzzle.solutions {
            populate_default_cameras(sol, default_dist);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.desktop_autosave_dirty = false;
            self.desktop_autosave_last_fp = self.autosave_fingerprint();
        }
        self.record_current_puzzle_in_library();
        self.status_message = if has_gen_state {
            format!(
                "Loaded {name} ({} generated, paused at {:.1}% — ready to Continue)",
                self.puzzle.generated_solutions.len(),
                self.gen_stats.progress as f32 / 1000.0,
            )
        } else if has_generated {
            format!(
                "Loaded {name} ({} pieces, {} solutions, {} generated)",
                self.puzzle.pieces.len(),
                self.puzzle.solutions.len(),
                self.puzzle.generated_solutions.len()
            )
        } else {
            format!(
                "Loaded {name} ({} pieces, {} solutions)",
                self.puzzle.pieces.len(),
                self.puzzle.solutions.len()
            )
        };
    }

    fn load_puz_bytes(&mut self, name: String, path: Option<PathBuf>, bytes: &[u8]) {
        self.stop_background_runners();
        match parse_puz_bytes(bytes) {
            Ok(puz) => self.apply_loaded_puzzle(name, path, puz),
            Err(err) => {
                self.status_message = format!("Error loading {name}: {err}");
            }
        }
    }

    fn new_empty_puzzle(&mut self) {
        if let Some(mut runner) = self.solver_runner.take() {
            runner.stop();
        }
        if let Some(mut runner) = self.gen_runner.take() {
            runner.stop();
        }
        if let Some(mut runner) = self.refine_runner.take() {
            runner.stop();
        }
        let mut p = Puzzle::new();
        p.options = self.prefs.solving.default_options;
        p.pieces.push(VoxelGrid::new(Int3D::new(6, 6, 6)));
        p.result = VoxelGrid::new(Int3D::new(6, 6, 6));
        self.puzzle = p;
        self.puzzle_name = "untitled.puz".to_string();
        self.puzzle_path = None;
        self.selected_piece = 0;
        self.selected_placement = 0;
        self.selected_solution = 0;
        self.selected_generated = 0;
        self.show_pieces_grid = false;
        self.gen_show_pieces = false;
        self.gen_stats = GeneratorStats::default();
        self.gen_error = None;
        self.pending_gen_warning = None;
        self.gen_finished_empty = false;
        self.solve_error = None;
        self.solve_finished_empty = false;
        self.refine_status = None;
        self.play_progress = 0.0;
        self.is_playing = false;
        self.movie.clear();
        self.info_draft.clear();
        self.clear_history();
        self.editor.z_layer = 0;
        self.mode = AppMode::Pieces;
        self.render_options.piece_visible = [true; MAX_PIECES];
        self.render_options.show_cage = true;
        self.render_options.exploded = 0.0;
        self.camera.reset_for_grid(&self.puzzle.result);
        self.reset_web_autosave_warning();
        self.mark_web_autosave_dirty(true);
        self.status_message = "Created new puzzle".to_string();
    }

    fn clear_solutions(&mut self) {
        if let Some(mut runner) = self.solver_runner.take() {
            runner.stop();
        }
        self.puzzle.solutions.clear();
        self.puzzle.solve_analyzed = false;
        self.puzzle.solve_started = false;
        self.puzzle.solve_finished = false;
        self.puzzle.stats = Default::default();
        self.puzzle.solve_log.clear();
        self.puzzle.piece_placements = std::array::from_fn(|_| None);
        self.selected_solution = 0;
        self.solve_error = None;
        self.solve_finished_empty = false;
        self.play_progress = 0.0;
        self.is_playing = false;
        self.mark_web_autosave_dirty(true);
        self.status_message = "Cleared solver results".to_string();
    }

    fn record_current_puzzle_in_library(&mut self) {
        let source = if let Some(ref p) = self.puzzle_path {
            PuzzleSource::File(p.clone())
        } else if SAMPLE_PUZZLES.iter().any(|s| s.filename == self.puzzle_name) {
            PuzzleSource::Sample(self.puzzle_name.clone())
        } else {
            return;
        };
        let rec = PuzzleRecord::from_puzzle(source, self.puzzle_name.clone(), &self.puzzle);
        self.library.upsert(rec);
        self.library.save();
    }

    fn open_from_library(&mut self, source: PuzzleSource) {
        match source {
            PuzzleSource::Sample(fname) => {
                if let Some(sample) = SAMPLE_PUZZLES.iter().find(|s| s.filename == fname) {
                    #[cfg(not(target_arch = "wasm32"))]
                    let _ = save_last_puzzle_ref(&LastPuzzleRef::Sample(fname.clone()));
                    self.load_puz_bytes(sample.filename.to_string(), None, sample.bytes);
                } else {
                    self.status_message = format!("Sample {fname} not found");
                }
            }
            PuzzleSource::File(path) => {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let fname = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| path.display().to_string());
                    match std::fs::read(&path) {
                        Ok(bytes) => {
                            let _ = save_last_puzzle_ref(&LastPuzzleRef::File(path.clone()));
                            self.load_puz_bytes(fname.clone(), Some(path.clone()), &bytes);
                            self.maybe_queue_autosave_recovery(fname, &path);
                        }
                        Err(err) => {
                            self.status_message =
                                format!("Could not open {}: {err}", path.display());
                        }
                    }
                }
                #[cfg(target_arch = "wasm32")]
                {
                    let _ = path;
                    self.status_message =
                        "Opening local file paths is only available in the desktop app".to_string();
                }
            }
            PuzzleSource::BurrTools {
                path,
                problem_index,
                cage_slot,
                use_solution_ranges,
            } => {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let fname = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| path.display().to_string());
                    match std::fs::read(&path)
                        .map_err(|e| e.to_string())
                        .and_then(|bytes| {
                            puzzlesolver_io::parse_burrtools_bytes(&bytes)
                                .map_err(|e| e.to_string())
                        }) {
                        Ok(doc) => {
                            let pi = problem_index.min(doc.problems.len().saturating_sub(1));
                            let mut opts =
                                puzzlesolver_io::BurrToolsImportOptions::default_for_problem(
                                    &doc, pi,
                                );
                            opts.cage_slot = cage_slot;
                            if doc.problems[pi].has_variable_ranges() {
                                opts.range_mode = if use_solution_ranges
                                    && !doc.problems[pi].solutions.is_empty()
                                {
                                    puzzlesolver_io::RangeImportMode::FromSolution(0)
                                } else {
                                    puzzlesolver_io::RangeImportMode::FixedCounts
                                };
                            }
                            match puzzlesolver_io::import_burrtools_problem(&doc, &opts) {
                                Ok((puz, _)) => {
                                    let stem = path
                                        .file_stem()
                                        .map(|s| s.to_string_lossy().to_string())
                                        .unwrap_or(fname);
                                    let name = if doc.problems.len() > 1 {
                                        format!("{stem}_p{}.puz", pi + 1)
                                    } else {
                                        format!("{stem}.puz")
                                    };
                                    self.apply_loaded_puzzle(name.clone(), None, puz);
                                    let rec = PuzzleRecord::from_puzzle(
                                        PuzzleSource::BurrTools {
                                            path,
                                            problem_index: pi,
                                            cage_slot,
                                            use_solution_ranges,
                                        },
                                        name,
                                        &self.puzzle,
                                    );
                                    self.library.upsert(rec);
                                    self.library.save();
                                }
                                Err(err) => {
                                    self.status_message =
                                        format!("BurrTools import failed: {err}");
                                }
                            }
                        }
                        Err(err) => {
                            self.status_message =
                                format!("Could not open {}: {err}", path.display());
                        }
                    }
                }
                #[cfg(target_arch = "wasm32")]
                {
                    let _ = (path, problem_index, cage_slot, use_solution_ranges);
                    self.status_message =
                        "Opening local BurrTools paths is only available in the desktop app"
                            .to_string();
                }
            }
        }
    }

    fn start_solver(&mut self) {
        self.puzzle.solutions.clear();
        self.puzzle.stats = Default::default();
        self.puzzle.solve_started = true;
        self.puzzle.solve_finished = false;
        self.selected_solution = 0;
        self.solve_error = None;
        self.solve_finished_empty = false;
        self.play_progress = 0.0;
        self.is_playing = false;
        self.movie.clear();

        // Trim pieces and result before solving (matching TrimAllObjects in PuzzSolveFrame.pas).
        for (i, piece) in self.puzzle.pieces.iter_mut().enumerate() {
            if !piece.trim() {
                let msg = format!("Piece {} is empty!", i + 1);
                self.solve_error = Some(msg.clone());
                self.status_message = msg;
                return;
            }
            piece.force_color((i + 1) as u8);
        }
        if self.puzzle.has_cage()
            || self.puzzle.edge_edited
            || !self.puzzle.placement_volumes.is_empty()
        {
            if self.puzzle.effective_result_without_cage().count_nonzero() == 0 {
                let msg = "Result volume is empty!".to_string();
                self.solve_error = Some(msg.clone());
                self.status_message = msg;
                return;
            }
        } else if !self.puzzle.result.trim() {
            let msg = "Result volume is empty!".to_string();
            self.solve_error = Some(msg.clone());
            self.status_message = msg;
            return;
        }
        self.puzzle.result.force_color(1);

        let runner = SolverRunner::start(
            self.puzzle.clone(),
            self.prefs.solving.limits(),
            self.prefs.solving.max_threads,
        );
        self.solver_runner = Some(runner);
        self.status_message = "Solving...".to_string();
    }

    fn poll_background_events(&mut self, ctx: &egui::Context) {
        // File dialogs
        for ev in self.files.poll() {
            match ev {
                FileEvent::Opened { name, path, bytes } => {
                    self.request_open_action(PendingOpenAction::PuzBytes {
                        name,
                        path,
                        bytes,
                        check_autosave_recovery: true,
                    });
                }
                FileEvent::Saved { name, path } => {
                    self.puzzle_name = name.clone();
                    if let Some(p) = path {
                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            let _ = save_last_puzzle_ref(&LastPuzzleRef::File(p.clone()));
                            let auto_p = autosave_path_for(&p);
                            if auto_p != p {
                                let _ = std::fs::remove_file(auto_p);
                            }
                            self.desktop_autosave_dirty = false;
                            self.desktop_autosave_last_fp = self.autosave_fingerprint();
                        }
                        self.puzzle_path = Some(p);
                    }
                    self.record_current_puzzle_in_library();
                    self.status_message = format!("Saved {name}");
                }
                FileEvent::BurrToolsOpened { name, bytes } => {
                    self.open_burrtools_import_dialog(name, &bytes);
                }
                FileEvent::BurrToolsExported { name } => {
                    self.status_message = format!("Exported BurrTools file {name}");
                }
                FileEvent::Exported { name } => {
                    self.status_message = format!("Exported {name}");
                }
                FileEvent::Error(msg) => self.status_message = msg,
            }
        }

        // Drag-and-drop .puz / .xmpuzzle files
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for file in dropped {
            let name = file
                .path()
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| file.path().display().to_string());
            let lower = name.to_ascii_lowercase();
            let looks_bt_name = lower.ends_with(".xmpuzzle") || lower.ends_with(".xml");
            #[cfg(not(target_arch = "wasm32"))]
            {
                let path = Some(file.path().to_path_buf());
                let loaded = file
                    .bytes()
                    .ok()
                    .map(|b| b.to_vec())
                    .or_else(|| std::fs::read(file.path()).ok());
                if let Some(bytes) = loaded {
                    if looks_bt_name || is_burrtools_bytes(&bytes) {
                        self.open_burrtools_import_dialog(name, &bytes);
                    } else {
                        self.request_open_action(PendingOpenAction::PuzBytes {
                            name,
                            path,
                            bytes,
                            check_autosave_recovery: true,
                        });
                    }
                }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let files_bridge = self.files.clone();
                let ctx_clone = ctx.clone();
                let file_clone = file.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    match file_clone.bytes_async().await {
                        Ok(bytes) => {
                            if looks_bt_name || is_burrtools_bytes(&bytes) {
                                files_bridge.push_burrtools_opened(name, bytes);
                            } else {
                                files_bridge.push_opened(name, bytes);
                            }
                        }
                        Err(err) => {
                            files_bridge.push_error(format!("Drop read failed: {err}"));
                        }
                    }
                    ctx_clone.request_repaint();
                });
            }
        }

        // Background solver updates
        let mut solver_done = false;
        if let Some(ref mut runner) = self.solver_runner {
            for upd in runner.poll() {
                if upd.analysis.is_some() {
                    self.puzzle.solve_analyzed = true;
                }
                self.puzzle.stats = upd.stats;
                if let Some(sols) = upd.replace_solutions {
                    let default_dist = self.camera.distance;
                    self.puzzle.solutions = sols;
                    for sol in &mut self.puzzle.solutions {
                        populate_default_cameras(sol, default_dist);
                    }
                    if !self.puzzle.solutions.is_empty()
                        && self.selected_solution >= self.puzzle.solutions.len()
                    {
                        self.selected_solution = self.puzzle.solutions.len() - 1;
                    }
                }
                if let Some(err) = upd.error {
                    self.solve_error = Some(err.clone());
                    self.solve_finished_empty = false;
                    self.status_message = format!("Solver error: {err}");
                    solver_done = true;
                } else if upd.finished {
                    self.puzzle.solutions.sort_by_key(solution_difficulty_key);
                    self.solve_error = None;
                    self.solve_finished_empty =
                        !upd.cancelled && self.puzzle.solutions.is_empty();
                    if upd.cancelled {
                        self.status_message = format!(
                            "Stopped ({} assembled, {} solutions)",
                            self.puzzle.stats.solutions_assembled,
                            self.puzzle.solutions.len()
                        );
                    } else {
                        self.puzzle.solve_finished = true;
                        self.status_message = format!(
                            "Finished in {}: {} assembled, {} solutions",
                            format_timespan_ms(self.puzzle.stats.msecs_elapsed as u64),
                            self.puzzle.stats.solutions_assembled,
                            self.puzzle.solutions.len()
                        );
                    }
                    solver_done = true;
                }
            }
            if runner.is_running() {
                ctx.request_repaint();
            }
        }
        if solver_done {
            self.solver_runner = None;
            self.record_current_puzzle_in_library();
            self.mark_web_autosave_dirty(true);
        }

        // Background burr generator updates
        let mut gen_done = false;
        let mut gen_sols_updated = false;
        if let Some(ref mut runner) = self.gen_runner {
            for upd in runner.poll() {
                self.gen_stats = upd.stats;
                self.gen_active_threads = upd.active_threads;
                if let Some(sols) = upd.replace_solutions {
                    self.puzzle.generated_solutions = sols;
                    gen_sols_updated = true;
                    if !self.puzzle.generated_solutions.is_empty()
                        && self.selected_generated >= self.puzzle.generated_solutions.len()
                    {
                        self.selected_generated = self.puzzle.generated_solutions.len() - 1;
                    }
                }
                if let Some(err) = upd.error {
                    self.gen_error = Some(err.clone());
                    self.gen_finished_empty = false;
                    self.gen_active_threads = 0;
                    self.status_message = format!("Generator error: {err}");
                    gen_done = true;
                } else if upd.finished {
                    self.gen_active_threads = 0;
                    self.puzzle.generator_state = upd.checkpoint;
                    self.puzzle.generator_options = Some(self.gen_options.clone());
                    self.puzzle.generator_stats = Some(self.gen_stats.clone());
                    self.gen_finished_empty =
                        !upd.cancelled && self.puzzle.generated_solutions.is_empty();
                    if upd.cancelled {
                        if self.puzzle.generator_state.is_some() {
                            self.status_message = format!(
                                "Generator paused at {:.1}% ({} saved, best level {}) — click Continue or save .puz to resume later",
                                self.gen_stats.progress as f32 / 1000.0,
                                self.puzzle.generated_solutions.len(),
                                self.gen_stats.best_level
                            );
                        } else {
                            self.status_message = format!(
                                "Generator stopped ({} saved, best level {})",
                                self.puzzle.generated_solutions.len(),
                                self.gen_stats.best_level
                            );
                        }
                    } else {
                        self.status_message = format!(
                            "Generator finished in {}: {} disassemblable, {} saved (best level {})",
                            format_timespan_ms(self.gen_stats.elapsed_ms),
                            self.gen_stats.valid_disassemblable,
                            self.puzzle.generated_solutions.len(),
                            self.gen_stats.best_level
                        );
                    }
                    gen_done = true;
                }
            }
            if runner.is_running() {
                ctx.request_repaint();
            }
        }
        if gen_sols_updated {
            self.sync_active_gen_folder();
        }
        if gen_done {
            self.gen_runner = None;
            self.mark_web_autosave_dirty(true);
        }

        // Background uniqueness check / critical-path refinement updates
        let mut refine_done = false;
        if let Some(ref mut rrunner) = self.refine_runner {
            for upd in rrunner.poll() {
                let good = upd.improved
                    || upd
                        .report
                        .is_some_and(|r| r.is_unique_assembly || r.has_no_easier_solution);
                self.refine_status = Some((upd.message.clone(), good));
                self.status_message = upd.message;
                if let Some(rep) = upd.report {
                    if let Some(sol) = self.puzzle.generated_solutions.get_mut(upd.target_index) {
                        sol.uniqueness = Some(rep);
                    }
                }
                if let Some(refined) = upd.refined_solution {
                    let insert_pos = upd.target_index.min(self.puzzle.generated_solutions.len());
                    self.puzzle.generated_solutions.insert(insert_pos, refined);
                    self.selected_generated = insert_pos;
                }
                if upd.finished {
                    refine_done = true;
                }
            }
            if rrunner.is_running() {
                ctx.request_repaint();
            }
        }
        if refine_done {
            self.refine_runner = None;
            self.mark_web_autosave_dirty(true);
        }
    }

    fn update_playback(&mut self, ctx: &egui::Context) {
        if !self.is_playing {
            self.play_pause_timer = 0.0;
            return;
        }
        let Some(sol) = self.puzzle.solutions.get(self.selected_solution) else {
            self.is_playing = false;
            self.play_pause_timer = 0.0;
            return;
        };
        if sol.positions.len() <= 1 {
            self.is_playing = false;
            self.play_pause_timer = 0.0;
            return;
        }
        let max_step = (sol.positions.len() - 1) as f32;
        let dt = ctx.input(|i| i.unstable_dt).min(0.05);

        if self.play_pause_timer > 0.0 {
            self.play_pause_timer = (self.play_pause_timer - dt).max(0.0);
            ctx.request_repaint();
            return;
        }

        // Hold assembly/disassembly animation while Auto Cam is still gliding to this step's angle.
        if self.auto_camera && self.camera_separate && self.auto_cam_moving {
            ctx.request_repaint();
            return;
        }

        let prev_progress = self.play_progress;
        let next_progress = prev_progress + dt * self.play_speed * self.play_dir;

        // When Auto Cam is enabled in separate mode, clamp cleanly to exact integer step boundaries
        // before advancing into the next move so the piece never drifts while the camera glides.
        if self.auto_camera && self.camera_separate {
            if self.play_dir > 0.0 {
                let next_int = (prev_progress.floor() + 1.0).min(max_step);
                if prev_progress < next_int && next_progress > next_int {
                    self.play_progress = next_int;
                    self.auto_cam_settled_step = None;
                    ctx.request_repaint();
                    return;
                }
            } else {
                let prev_int = (prev_progress.ceil() - 1.0).max(0.0);
                if prev_progress > prev_int && next_progress < prev_int {
                    self.play_progress = prev_int;
                    self.auto_cam_settled_step = None;
                    ctx.request_repaint();
                    return;
                }
            }
        }

        self.play_progress = next_progress;

        if self.play_ping_pong {
            if self.play_progress >= max_step {
                self.play_progress = max_step;
                self.play_dir = -1.0;
            } else if self.play_progress <= 0.0 {
                self.play_progress = 0.0;
                self.play_dir = 1.0;
                // Brief pause showing the completed/assembled puzzle before starting the next loop.
                self.play_pause_timer = 1.2;
            }
        } else if self.play_progress >= max_step {
            self.play_progress = max_step;
            self.is_playing = false;
        } else if self.play_progress <= 0.0 {
            self.play_progress = 0.0;
            self.is_playing = false;
        }
        ctx.request_repaint();
    }

    /// Smoothly transition the camera to the saved (or default automatic) angle for the current move.
    /// Sets `self.auto_cam_moving` so assembly/disassembly pauses while the camera is repositioning.
    fn puzzle_info_summary(&self) -> PuzzleInfoSummary {
        let title = self
            .puzzle_name
            .trim_end_matches(".puz")
            .trim_end_matches(".puzzle")
            .trim_end_matches(".xmpuzzle")
            .trim()
            .to_string();
        let title = if title.is_empty() {
            "Untitled Puzzle".to_string()
        } else {
            title
        };
        let (dims, level_str, move_count) =
            if let Some(sol) = self.puzzle.solutions.get(self.selected_solution) {
                (
                    (sol.grid.max.x, sol.grid.max.y, sol.grid.max.z),
                    sol.shift_level_string(),
                    sol.positions.len().saturating_sub(1),
                )
            } else {
                (
                    (
                        self.puzzle.result.max.x,
                        self.puzzle.result.max.y,
                        self.puzzle.result.max.z,
                    ),
                    String::new(),
                    0,
                )
            };
        PuzzleInfoSummary {
            title,
            piece_count: self.puzzle.pieces.len(),
            dims,
            level_str,
            move_count,
            has_cage: self.puzzle.has_cage(),
        }
    }

    fn rebuild_movie_from_solution(&mut self) {
        let sol_opt = self
            .puzzle
            .solutions
            .get(self.selected_solution)
            .cloned()
            .or_else(|| self.movie.source_solution.clone());
        if let Some(sol) = sol_opt {
            let default_dist = {
                let g = &sol.grid;
                let m = g.max.x.max(g.max.y).max(g.max.z).max(2) as f32;
                m * 2.3 + 2.0
            };
            let info = self.puzzle_info_summary();
            self.movie.rebuild_with_options(
                self.selected_solution,
                &sol,
                default_dist,
                &self.camera,
                &self.render_options,
                &info,
                &self.movie_rebuild_opts,
                compute_auto_camera_pose,
            );
            self.movie.apply_camera_to(&mut self.camera);
        } else {
            self.movie.clear();
        }
    }

    fn ensure_movie_populated(&mut self) {
        if !self.movie.is_empty() && self.movie.source_solution.is_some() {
            return;
        }
        if let Some(saved) = self.puzzle.movie.clone() {
            let idx = self.selected_solution.min(self.puzzle.solutions.len().saturating_sub(1));
            self.movie.load_from_saved(idx, &saved);
            if self.movie.source_solution.is_none() {
                self.movie.source_solution = self.puzzle.solutions.get(idx).cloned().map(|mut s| {
                    s.movie = None;
                    s
                });
            }
            self.movie.apply_camera_to(&mut self.camera);
            return;
        }
        if self.puzzle.solutions.is_empty() {
            return;
        }
        if self.selected_solution >= self.puzzle.solutions.len() {
            self.selected_solution = self.puzzle.solutions.len() - 1;
        }
        if self.movie.is_empty() {
            if let Some(saved) = self.puzzle.solutions[self.selected_solution].movie.clone() {
                self.movie.load_from_saved(self.selected_solution, &saved);
                if self.movie.source_solution.is_none() {
                    let mut s = self.puzzle.solutions[self.selected_solution].clone();
                    s.movie = None;
                    self.movie.source_solution = Some(s);
                }
                self.movie.apply_camera_to(&mut self.camera);
            } else {
                self.rebuild_movie_from_solution();
            }
        }
    }

    fn show_movie_panel(&mut self, ui: &mut egui::Ui) {
        let is_mobile = ui.ctx().content_rect().width() < MOBILE_BREAKPOINT;
        let compact = !is_mobile;
        let sol_count = self.puzzle.solutions.len();
        let has_saved_movie_sol = self.movie.source_solution.is_some();
        if sol_count == 0 && !has_saved_movie_sol {
            ui.weak("No solutions available yet. Solve a puzzle or open a solved .puz file to use the Movie Editor.");
            return;
        }
        if sol_count > 0 && self.selected_solution >= sol_count {
            self.selected_solution = sol_count - 1;
        }
        if sol_count > 1 {
            if !self.has_open_modal_dialog() && !ui.ctx().egui_wants_keyboard_input() {
                let cur = self.selected_solution;
                let last = sol_count - 1;
                let nav_delta: Option<isize> = ui.ctx().input(|i| {
                    if i.key_pressed(egui::Key::ArrowDown) || i.key_pressed(egui::Key::ArrowRight) {
                        Some(1)
                    } else if i.key_pressed(egui::Key::ArrowUp)
                        || i.key_pressed(egui::Key::ArrowLeft)
                    {
                        Some(-1)
                    } else if i.key_pressed(egui::Key::PageDown) {
                        Some(10)
                    } else if i.key_pressed(egui::Key::PageUp) {
                        Some(-10)
                    } else if i.key_pressed(egui::Key::Home) {
                        Some(isize::MIN)
                    } else if i.key_pressed(egui::Key::End) {
                        Some(isize::MAX)
                    } else {
                        None
                    }
                });
                if let Some(delta) = nav_delta {
                    let next = match delta {
                        isize::MIN => 0,
                        isize::MAX => last,
                        d => (cur as isize + d).clamp(0, last as isize) as usize,
                    };
                    if next != self.selected_solution {
                        self.selected_solution = next;
                        self.play_progress = 0.0;
                        self.is_playing = false;
                    }
                }
            }
            let mut idx_1based = self.selected_solution + 1;
            let txt = format!("{idx_1based} / {sol_count}");
            if full_slider(ui, "Solution", Some(&txt), &mut idx_1based, 1..=sol_count, compact)
                .changed()
            {
                self.selected_solution = idx_1based - 1;
                self.rebuild_movie_from_solution();
            }
        } else if sol_count == 1 {
            ui.horizontal(|ui| {
                ui.label("Solution");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak("1 / 1");
                });
            });
        } else {
            ui.weak("Using solution saved inside this movie (0 current solver solutions).");
        }

        let max_step = self
            .active_movie_solution()
            .map_or(0, |s| s.positions.len().saturating_sub(1)) as f32;

        ui.add_space(4.0);
        let top_gap = 6.0;
        let top_bw = ((ui.available_width() - top_gap) / 2.0).floor().max(80.0);
        let top_bh = if is_mobile { 36.0 } else { 26.0 };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = top_gap;
            if ui
                .add(egui::Button::new("Rebuild…").min_size(Vec2::new(top_bw, top_bh)))
                .on_hover_text("Open rebuild options (presets, pieces intro, info overlay, spoiler-free mode)")
                .clicked()
            {
                self.show_movie_rebuild = true;
            }
            if ui
                .add(egui::Button::new("Spoiler-Free").min_size(Vec2::new(top_bw, top_bh)))
                .on_hover_text("Quickly build a spoiler-free showcase video (assembled turntable + all pieces, no solution moves)")
                .clicked()
            {
                self.movie_rebuild_opts.preset = RebuildPreset::SpoilerFree;
                self.rebuild_movie_from_solution();
            }
        });
        ui.add_space(4.0);
        let pal_exp = UiPalette::from_ui(ui);
        if ui
            .add(
                egui::Button::new(RichText::new("Export Video…").color(pal_exp.accent_fg))
                    .fill(pal_exp.accent_bg)
                    .min_size(Vec2::new(ui.available_width().max(120.0), top_bh + 2.0)),
            )
            .on_hover_text("Export movie to MP4, WebM, GIF, or PNG sequence (including overlays & piece grid)")
            .clicked()
        {
            self.show_movie_export = true;
        }

        ui.add_space(4.0);
        egui::CollapsingHeader::new(RichText::new("Playback & Frame").strong())
            .id_salt("movie_playback")
            .default_open(true)
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} / {}",
                        format_timecode(self.movie.playhead),
                        format_timecode(self.movie.duration)
                    ))
                    .monospace(),
                );
                checkbox_row_info(ui, &mut self.movie.looping, "Loop", INFO_MOVIE_LOOP, compact);
                checkbox_row_info(
                    ui,
                    &mut self.movie.show_aspect_guide,
                    "Export aspect frame guide",
                    "Resize the 3D viewport to match your selected Export resolution aspect ratio.",
                    compact,
                );
                let spd_txt = format!("{:.2}×", self.movie.speed);
                full_slider_info(
                    ui,
                    "Speed",
                    Some(&spd_txt),
                    INFO_MOVIE_SPEED,
                    &mut self.movie.speed,
                    0.25..=4.0,
                    compact,
                );
                ui.horizontal(|ui| {
                    info_icon(ui, INFO_MOVIE_DURATION);
                    ui.label("Duration (s)").on_hover_text(INFO_MOVIE_DURATION);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let can_crop =
                            self.movie.playhead >= 0.5 && self.movie.playhead < self.movie.duration - 0.02;
                        if ui
                            .add_enabled(can_crop, egui::Button::new("Crop"))
                            .on_hover_text(format!(
                                "Trim the movie duration to the current playhead ({})",
                                format_timecode(self.movie.playhead)
                            ))
                            .on_disabled_hover_text(
                                "Move the playhead inside the timeline (≥ 0.5s) to trim the movie there",
                            )
                            .clicked()
                        {
                            self.movie.crop_to_playhead();
                        }
                        ui.add(
                            egui::DragValue::new(&mut self.movie.duration)
                                .range(1.0..=300.0)
                                .speed(0.1)
                                .max_decimals(2),
                        )
                        .on_hover_text("Drag or click to change total movie length in seconds");
                    });
                });
            });

        ui.add_space(2.0);
        egui::CollapsingHeader::new(RichText::new("Options").strong())
            .id_salt("movie_options")
            .default_open(true)
            .show(ui, |ui| {
                checkbox_row_info(
                    ui,
                    &mut self.movie.step_badge.enabled,
                    "Live move counter badge",
                    "Display a subtle live step counter (e.g. Move 3 / 12) during disassembly.",
                    compact,
                );
                if self.movie.step_badge.enabled {
                    egui::CollapsingHeader::new(RichText::new("Badge settings").strong())
                        .id_salt("movie_badge_settings")
                        .default_open(false)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label("Position");
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        egui::ComboBox::from_id_salt("movie_badge_pos")
                                            .width(120.0)
                                            .selected_text(self.movie.step_badge.position.label())
                                            .show_ui(ui, |ui| {
                                                for pos in OverlayPosition::ALL {
                                                    ui.selectable_value(
                                                        &mut self.movie.step_badge.position,
                                                        pos,
                                                        pos.label(),
                                                    );
                                                }
                                            });
                                    },
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.label("Font");
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        egui::ComboBox::from_id_salt("movie_badge_font")
                                            .width(120.0)
                                            .selected_text(
                                                self.movie.step_badge.font_family.label(),
                                            )
                                            .show_ui(ui, |ui| {
                                                for ff in OverlayFont::ALL {
                                                    ui.selectable_value(
                                                        &mut self.movie.step_badge.font_family,
                                                        ff,
                                                        ff.label(),
                                                    );
                                                }
                                            });
                                    },
                                );
                            });
                            let fs_txt = format!("{:.0} px", self.movie.step_badge.font_size);
                            full_slider(
                                ui,
                                "Font size",
                                Some(&fs_txt),
                                &mut self.movie.step_badge.font_size,
                                12.0..=72.0,
                                compact,
                            );
                            ui.horizontal(|ui| {
                                ui.label("Text color");
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.color_edit_button_srgba_unmultiplied(
                                            &mut self.movie.step_badge.text_color,
                                        );
                                    },
                                );
                            });
                            checkbox_row_info(
                                ui,
                                &mut self.movie.step_badge.show_backdrop,
                                "Backdrop card",
                                "Draw a translucent rounded card behind the move counter badge.",
                                compact,
                            );
                            if self.movie.step_badge.show_backdrop {
                                ui.horizontal(|ui| {
                                    ui.label("Backdrop color");
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.color_edit_button_srgba_unmultiplied(
                                                &mut self.movie.step_badge.bg_color,
                                            );
                                        },
                                    );
                                });
                            }
                        });
                }
                let mut use_custom_bg = self.movie.custom_bg.is_some();
                if checkbox_row_info(
                    ui,
                    &mut use_custom_bg,
                    "Custom background",
                    "Override the theme 3D backdrop with a custom background color for preview and video export.",
                    compact,
                )
                .changed()
                {
                    if use_custom_bg {
                        let def = if self.last_dark_mode {
                            [19, 21, 27]
                        } else {
                            [227, 231, 237]
                        };
                        self.movie.custom_bg = Some(def);
                    } else {
                        self.movie.custom_bg = None;
                    }
                }
                if let Some(ref mut rgb) = self.movie.custom_bg {
                    ui.horizontal(|ui| {
                        ui.label("Background color");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.color_edit_button_srgb(rgb);
                        });
                    });
                }
            });

        ui.add_space(2.0);
        egui::CollapsingHeader::new(RichText::new("Add Keys").strong())
            .id_salt("movie_clips_export")
            .default_open(true)
            .show(ui, |ui| {
                let clip_gap = 6.0;
                let clip_bw = ((ui.available_width() - clip_gap) / 2.0).floor().max(80.0);
                let clip_bh = if is_mobile { 36.0 } else { 25.0 };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = clip_gap;
                    if ui
                        .add(egui::Button::new("+ Cam Clip").min_size(Vec2::new(clip_bw, clip_bh)))
                        .on_hover_text("Add a camera clip at the playhead (or double-click the Camera track)")
                        .clicked()
                    {
                        self.movie
                            .add_camera_clip_at(self.movie.playhead, &self.camera);
                    }
                    if ui
                        .add(egui::Button::new("+ View Key").min_size(Vec2::new(clip_bw, clip_bh)))
                        .on_hover_text("Capture current 3D viewport settings (explode, opacity, edges, texture, material) at the playhead")
                        .clicked()
                    {
                        self.movie
                            .add_viewport_key_at(self.movie.playhead, &self.render_options);
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = clip_gap;
                    if ui
                        .add(egui::Button::new("+ Vis Key").min_size(Vec2::new(clip_bw, clip_bh)))
                        .on_hover_text("Add a visibility keyframe to hide/show pieces, result overlay, or show all pieces grid")
                        .clicked()
                    {
                        self.movie.add_visibility_key_at(
                            self.movie.playhead,
                            &self.render_options,
                            false,
                        );
                    }
                    if ui
                        .add(egui::Button::new("+ Text Overlay").min_size(Vec2::new(clip_bw, clip_bh)))
                        .on_hover_text("Add a puzzle title/info overlay clip with fade-out and font settings")
                        .clicked()
                    {
                        let info = self.puzzle_info_summary();
                        self.movie.add_overlay_clip_at(self.movie.playhead, &info);
                    }
                });
            });

        ui.add_space(2.0);
        let mut jump_cam: Option<(usize, bool)> = None;
        let mut do_delete = false;
        let sel_btn_h = if is_mobile { 36.0 } else { 24.0 };

        egui::CollapsingHeader::new(RichText::new("Selected").strong())
            .id_salt("movie_selected")
            .default_open(true)
            .show(ui, |ui| {
        if self.movie.multi_select_count() > 1 {
            let n = self.movie.multi_select_count();
            let n_cam = self.movie.multi_cam.len();
            let n_step = self.movie.multi_step.len();
            let summary = match (n_cam > 0, n_step > 0) {
                (true, true) => format!("{n} clips selected ({n_cam} camera, {n_step} disassembly)"),
                (true, false) => format!("{n_cam} camera clips selected"),
                (false, true) => format!("{n_step} disassembly clips selected"),
                (false, false) => format!("{n} clips selected"),
            };
            ui.label(RichText::new(summary).strong());
            ui.weak("Shift+Click for range, Ctrl+Click to toggle. Changes apply to all selected.");

            // Shared easing across all selected camera & disassembly clips.
            let mut common_ease: Option<EaseType> = None;
            let mut mixed_ease = false;
            for &ci in &self.movie.multi_cam {
                if let Some(c) = self.movie.camera_clips.get(ci) {
                    match common_ease {
                        None => common_ease = Some(c.ease),
                        Some(prev) if prev != c.ease => mixed_ease = true,
                        _ => {}
                    }
                }
            }
            for &si in &self.movie.multi_step {
                if let Some(c) = self.movie.step_clips.get(si) {
                    match common_ease {
                        None => common_ease = Some(c.ease),
                        Some(prev) if prev != c.ease => mixed_ease = true,
                        _ => {}
                    }
                }
            }
            let ease_label = if mixed_ease {
                "Mixed"
            } else {
                common_ease.map_or("Mixed", EaseType::label)
            };
            let mut chosen_ease: Option<EaseType> = None;
            ui.horizontal(|ui| {
                info_icon(ui, INFO_MOVIE_EASING);
                ui.label("Easing").on_hover_text(INFO_MOVIE_EASING);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    egui::ComboBox::from_id_salt("movie_multi_ease")
                        .width(120.0)
                        .selected_text(ease_label)
                        .show_ui(ui, |ui| {
                            for e in EaseType::ALL {
                                let is_cur = !mixed_ease && common_ease == Some(e);
                                if ui.selectable_label(is_cur, e.label()).clicked() {
                                    chosen_ease = Some(e);
                                }
                            }
                        });
                });
            });
            if let Some(new_ease) = chosen_ease {
                for &ci in &self.movie.multi_cam {
                    if let Some(c) = self.movie.camera_clips.get_mut(ci) {
                        c.ease = new_ease;
                    }
                }
                for &si in &self.movie.multi_step {
                    if let Some(c) = self.movie.step_clips.get_mut(si) {
                        c.ease = new_ease;
                    }
                }
                common_ease = Some(new_ease);
                mixed_ease = false;
            }
            if !mixed_ease {
                if let Some(e) = common_ease {
                    draw_easing_preview(ui, e, Vec2::new(ui.available_width().max(120.0), 40.0));
                }
            }

            // Batch duration editor (sets each selected clip's `end = start + dur`, clamped to neighbors).
            let mut avg_dur = 0.0_f32;
            let mut dur_cnt = 0usize;
            for &ci in &self.movie.multi_cam {
                if let Some(c) = self.movie.camera_clips.get(ci) {
                    avg_dur += (c.end - c.start).max(0.05);
                    dur_cnt += 1;
                }
            }
            for &si in &self.movie.multi_step {
                if let Some(c) = self.movie.step_clips.get(si) {
                    avg_dur += (c.end - c.start).max(0.05);
                    dur_cnt += 1;
                }
            }
            if dur_cnt > 0 {
                let mut target_dur = avg_dur / dur_cnt as f32;
                let mut dur_changed = false;
                ui.horizontal(|ui| {
                    ui.label("Clip duration (s)")
                        .on_hover_text("Set the duration of every selected clip (clamped to neighboring clips)");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        dur_changed = ui
                            .add(
                                egui::DragValue::new(&mut target_dur)
                                    .range(0.05..=self.movie.duration.max(0.1))
                                    .speed(0.05)
                                    .max_decimals(2),
                            )
                            .changed();
                    });
                });
                if dur_changed {
                    let cam_idxs = self.movie.multi_cam.clone();
                    for ci in cam_idxs {
                        if let Some(c) = self.movie.camera_clips.get_mut(ci) {
                            c.end = c.start + target_dur;
                        }
                        self.movie.clamp_camera_clip(ci);
                    }
                    let step_idxs = self.movie.multi_step.clone();
                    for si in step_idxs {
                        if let Some(c) = self.movie.step_clips.get_mut(si) {
                            c.end = c.start + target_dur;
                        }
                        self.movie.clamp_step_clip(si);
                    }
                }
            }

            // Batch time nudge buttons.
            let mut shift_dt = 0.0_f32;
            ui.horizontal(|ui| {
                ui.label("Shift (s)")
                    .on_hover_text("Nudge all selected clips earlier or later on the timeline");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("+0.5").clicked() {
                        shift_dt = 0.5;
                    }
                    if ui.small_button("+0.1").clicked() {
                        shift_dt = 0.1;
                    }
                    if ui.small_button("-0.1").clicked() {
                        shift_dt = -0.1;
                    }
                    if ui.small_button("-0.5").clicked() {
                        shift_dt = -0.5;
                    }
                });
            });
            if shift_dt != 0.0 {
                let mut cam_idxs = self.movie.multi_cam.clone();
                cam_idxs.sort_unstable();
                if shift_dt > 0.0 {
                    cam_idxs.reverse();
                }
                for ci in cam_idxs {
                    if let Some(c) = self.movie.camera_clips.get_mut(ci) {
                        c.start += shift_dt;
                        c.end += shift_dt;
                    }
                    self.movie.clamp_camera_clip(ci);
                }
                let mut step_idxs = self.movie.multi_step.clone();
                step_idxs.sort_unstable();
                if shift_dt > 0.0 {
                    step_idxs.reverse();
                }
                for si in step_idxs {
                    if let Some(c) = self.movie.step_clips.get_mut(si) {
                        c.start += shift_dt;
                        c.end += shift_dt;
                    }
                    self.movie.clamp_step_clip(si);
                }
            }

            ui.add_space(4.0);
            if ui
                .add(
                    egui::Button::new(format!("Delete {n} selected (Del)"))
                        .min_size(Vec2::new(ui.available_width().max(120.0), sel_btn_h)),
                )
                .on_hover_text("Remove all selected clips from the timeline")
                .clicked()
            {
                do_delete = true;
            }
        } else {
        match self.movie.selected {
            Some(sel @ (MovieSelection::CameraStart(i) | MovieSelection::CameraEnd(i) | MovieSelection::CameraBody(i)))
                if i < self.movie.camera_clips.len() =>
            {
                let can_del = self.movie.camera_clips.len() > 1;
                let (min_s, max_e) = self.movie.camera_clip_bounds(i);
                let pal = UiPalette::from_ui(ui);
                let role = match sel {
                    MovieSelection::CameraStart(_) => format!("Camera clip #{} (Start)", i + 1),
                    MovieSelection::CameraEnd(_) => format!("Camera clip #{} (End)", i + 1),
                    _ => format!("Camera clip #{}", i + 1),
                };
                ui.colored_label(pal.cam_accent, role);
                if matches!(sel, MovieSelection::CameraStart(_) | MovieSelection::CameraEnd(_)) {
                    ui.weak("Orbit/zoom the 3D view to update this camera point.");
                }
                let c = &mut self.movie.camera_clips[i];
                let mut changed_bounds = false;
                ui.horizontal(|ui| {
                    info_icon(ui, INFO_MOVIE_START);
                    ui.label("Start (s)").on_hover_text(INFO_MOVIE_START);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        changed_bounds |= ui
                            .add(
                                egui::DragValue::new(&mut c.start)
                                    .range(min_s..=max_e)
                                    .speed(0.05)
                                    .max_decimals(2),
                            )
                            .on_hover_text("Drag or type the clip start time (seconds)")
                            .changed();
                    });
                });
                ui.horizontal(|ui| {
                    info_icon(ui, INFO_MOVIE_END);
                    ui.label("End (s)").on_hover_text(INFO_MOVIE_END);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        changed_bounds |= ui
                            .add(
                                egui::DragValue::new(&mut c.end)
                                    .range(min_s..=max_e)
                                    .speed(0.05)
                                    .max_decimals(2),
                            )
                            .on_hover_text("Drag or type the clip end time (seconds)")
                            .changed();
                    });
                });
                ui.horizontal(|ui| {
                    info_icon(ui, INFO_MOVIE_EASING);
                    ui.label("Easing").on_hover_text(INFO_MOVIE_EASING);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        egui::ComboBox::from_id_salt("movie_cam_ease")
                            .width(120.0)
                            .selected_text(c.ease.label())
                            .show_ui(ui, |ui| {
                                for e in EaseType::ALL {
                                    ui.selectable_value(&mut c.ease, e, e.label());
                                }
                            });
                    });
                });
                draw_easing_preview(ui, c.ease, Vec2::new(ui.available_width().max(120.0), 46.0));
                if let Some((_, is_start)) = sel.is_camera_point() {
                    let pose = if is_start { c.start_pose } else { c.end_pose };
                    ui.weak(format!(
                        "yaw {:.2}  pitch {:.2}  dist {:.1}",
                        pose.yaw(),
                        pose.pitch(),
                        pose.distance()
                    ));
                    if ui
                        .add(
                            egui::Button::new("Jump to point")
                                .min_size(Vec2::new(ui.available_width().max(120.0), sel_btn_h)),
                        )
                        .on_hover_text("Move the playhead and 3D camera to this keyframe")
                        .clicked()
                    {
                        jump_cam = Some((i, is_start));
                    }
                }
                if changed_bounds {
                    self.movie.clamp_camera_clip(i);
                }
                ui.add_space(2.0);
                if ui
                    .add_enabled(
                        can_del,
                        egui::Button::new("Delete clip (Del)")
                            .min_size(Vec2::new(ui.available_width().max(120.0), sel_btn_h)),
                    )
                    .on_hover_text("Remove the selected camera clip from the timeline")
                    .on_disabled_hover_text("At least one camera clip is required")
                    .clicked()
                {
                    do_delete = true;
                }
            }
            Some(sel @ (MovieSelection::StepStart(i) | MovieSelection::StepEnd(i) | MovieSelection::StepBody(i)))
                if i < self.movie.step_clips.len() =>
            {
                let can_del = self.movie.step_clips.len() > 1;
                let (min_s, max_e) = self.movie.step_clip_bounds(i);
                let pal = UiPalette::from_ui(ui);
                let role = match sel {
                    MovieSelection::StepStart(_) => format!("Disassembly #{} (Start)", i + 1),
                    MovieSelection::StepEnd(_) => format!("Disassembly #{} (End)", i + 1),
                    _ => format!("Disassembly #{}", i + 1),
                };
                ui.colored_label(pal.step_accent, role);
                let c = &mut self.movie.step_clips[i];
                let mut changed_bounds = false;
                ui.horizontal(|ui| {
                    info_icon(ui, INFO_MOVIE_START);
                    ui.label("Start (s)").on_hover_text(INFO_MOVIE_START);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        changed_bounds |= ui
                            .add(
                                egui::DragValue::new(&mut c.start)
                                    .range(min_s..=max_e)
                                    .speed(0.05)
                                    .max_decimals(2),
                            )
                            .on_hover_text("Drag or type the clip start time (seconds)")
                            .changed();
                    });
                });
                ui.horizontal(|ui| {
                    info_icon(ui, INFO_MOVIE_END);
                    ui.label("End (s)").on_hover_text(INFO_MOVIE_END);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        changed_bounds |= ui
                            .add(
                                egui::DragValue::new(&mut c.end)
                                    .range(min_s..=max_e)
                                    .speed(0.05)
                                    .max_decimals(2),
                            )
                            .on_hover_text("Drag or type the clip end time (seconds)")
                            .changed();
                    });
                });
                let from_txt = format!("{:.2} / {:.0}", c.from_step, max_step);
                full_slider_info(
                    ui,
                    "From step",
                    Some(&from_txt),
                    INFO_MOVIE_FROM_STEP,
                    &mut c.from_step,
                    0.0..=max_step.max(1.0),
                    compact,
                );
                let to_txt = format!("{:.2} / {:.0}", c.to_step, max_step);
                full_slider_info(
                    ui,
                    "To step",
                    Some(&to_txt),
                    INFO_MOVIE_TO_STEP,
                    &mut c.to_step,
                    0.0..=max_step.max(1.0),
                    compact,
                );
                ui.horizontal(|ui| {
                    info_icon(ui, INFO_MOVIE_EASING);
                    ui.label("Easing").on_hover_text(INFO_MOVIE_EASING);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        egui::ComboBox::from_id_salt("movie_step_ease")
                            .width(120.0)
                            .selected_text(c.ease.label())
                            .show_ui(ui, |ui| {
                                for e in EaseType::ALL {
                                    ui.selectable_value(&mut c.ease, e, e.label());
                                }
                            });
                    });
                });
                draw_easing_preview(ui, c.ease, Vec2::new(ui.available_width().max(120.0), 46.0));
                if changed_bounds {
                    self.movie.clamp_step_clip(i);
                }
                ui.add_space(2.0);
                if ui
                    .add_enabled(
                        can_del,
                        egui::Button::new("Delete clip (Del)")
                            .min_size(Vec2::new(ui.available_width().max(120.0), sel_btn_h)),
                    )
                    .on_hover_text("Remove the selected disassembly clip from the timeline")
                    .on_disabled_hover_text("At least one disassembly clip is required")
                    .clicked()
                {
                    do_delete = true;
                }
            }
            Some(MovieSelection::ViewportKey(i)) if i < self.movie.viewport_keys.len() => {
                let pal = UiPalette::from_ui(ui);
                ui.colored_label(pal.view_accent, format!("Viewport key #{}", i + 1));
                let dur = self.movie.duration;
                let mut sort_needed = false;
                let mut capture_now = false;
                {
                    let k = &mut self.movie.viewport_keys[i];
                    ui.horizontal(|ui| {
                        ui.label("Time (s)");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::DragValue::new(&mut k.time)
                                        .range(0.0..=dur)
                                        .speed(0.05)
                                        .max_decimals(2),
                                )
                                .changed()
                            {
                                sort_needed = true;
                                self.movie.playhead = k.time;
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label("Easing");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            egui::ComboBox::from_id_salt("movie_view_ease")
                                .width(120.0)
                                .selected_text(k.ease.label())
                                .show_ui(ui, |ui| {
                                    for e in EaseType::ALL {
                                        ui.selectable_value(&mut k.ease, e, e.label());
                                    }
                                });
                        });
                    });
                    draw_easing_preview(ui, k.ease, Vec2::new(ui.available_width().max(120.0), 38.0));
                    ui.add_space(4.0);
                    Self::show_view_settings_groups(
                        ui,
                        "movie_view_key",
                        &mut k.material,
                        &mut k.printed_amount,
                        &mut k.wood_tint_amount,
                        &mut k.texture_amount,
                        &mut k.opacity,
                        &mut k.shadow_amount,
                        &mut k.checkered_amount,
                        &mut k.open_amount,
                        &mut k.chamfer_amount,
                        &mut k.edges_amount,
                        Some(&mut k.show_inside_amount),
                        &mut k.solid_pieces,
                        compact,
                        is_mobile,
                    );
                    ui.add_space(4.0);
                    Self::show_explode_control(
                        ui,
                        "Explode",
                        Some(INFO_VIEW_EXPLODE),
                        &mut k.exploded,
                        compact,
                    );
                }
                let mut copy_from_prev = false;
                let mut copy_from_next = false;
                let has_prev = i > 0;
                let has_next = i + 1 < self.movie.viewport_keys.len();
                ui.add_space(2.0);
                ui.label("Copy from");
                let copy_gap = 4.0;
                let copy_bw = ((ui.available_width() - copy_gap * 2.0) / 3.0).floor().max(48.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = copy_gap;
                    if ui
                        .add_enabled(
                            has_prev,
                            egui::Button::new("Previous").min_size(Vec2::new(copy_bw, sel_btn_h)),
                        )
                        .on_hover_text("Copy all visual settings from the previous viewport keyframe")
                        .clicked()
                    {
                        copy_from_prev = true;
                    }
                    if ui
                        .add(
                            egui::Button::new("Current view")
                                .min_size(Vec2::new(copy_bw, sel_btn_h)),
                        )
                        .on_hover_text("Copy all settings from the right View panel into this keyframe")
                        .clicked()
                    {
                        capture_now = true;
                    }
                    if ui
                        .add_enabled(
                            has_next,
                            egui::Button::new("Next").min_size(Vec2::new(copy_bw, sel_btn_h)),
                        )
                        .on_hover_text("Copy all visual settings from the next viewport keyframe")
                        .clicked()
                    {
                        copy_from_next = true;
                    }
                });
                if copy_from_prev && i > 0 {
                    let t = self.movie.viewport_keys[i].time;
                    let ease = self.movie.viewport_keys[i].ease;
                    let mut nk = self.movie.viewport_keys[i - 1];
                    nk.time = t;
                    nk.ease = ease;
                    self.movie.viewport_keys[i] = nk;
                } else if copy_from_next && i + 1 < self.movie.viewport_keys.len() {
                    let t = self.movie.viewport_keys[i].time;
                    let ease = self.movie.viewport_keys[i].ease;
                    let mut nk = self.movie.viewport_keys[i + 1];
                    nk.time = t;
                    nk.ease = ease;
                    self.movie.viewport_keys[i] = nk;
                } else if capture_now {
                    let t = self.movie.viewport_keys[i].time;
                    let ease = self.movie.viewport_keys[i].ease;
                    let mut nk = crate::movie::ViewportKey::from_options(t, &self.render_options);
                    nk.ease = ease;
                    self.movie.viewport_keys[i] = nk;
                }
                if sort_needed {
                    self.movie.sort_viewport_keys();
                }
                ui.add_space(2.0);
                if ui
                    .add(
                        egui::Button::new("Delete key (Del)")
                            .min_size(Vec2::new(ui.available_width().max(120.0), sel_btn_h)),
                    )
                    .on_hover_text("Remove this viewport keyframe")
                    .clicked()
                {
                    do_delete = true;
                }
            }
            Some(MovieSelection::VisibilityKey(i)) if i < self.movie.visibility_keys.len() => {
                let pal = UiPalette::from_ui(ui);
                ui.colored_label(pal.vis_accent, format!("Visibility key #{}", i + 1));
                let dur = self.movie.duration;
                let piece_count = self.puzzle.pieces.len();
                let has_cage = self.puzzle.has_cage();
                let mut sort_needed = false;
                {
                    let k = &mut self.movie.visibility_keys[i];
                    ui.horizontal(|ui| {
                        ui.label("Time (s)");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::DragValue::new(&mut k.time)
                                        .range(0.0..=dur)
                                        .speed(0.05)
                                        .max_decimals(2),
                                )
                                .changed()
                            {
                                sort_needed = true;
                                self.movie.playhead = k.time;
                            }
                        });
                    });
                    let fade_txt = format!("{:.2}s", k.fade_duration);
                    let (fade_lbl, fade_tip) = if k.show_pieces_grid {
                        (
                            "Piece fade",
                            "Crossfade duration (seconds) when fading out of the All Pieces view into the solution view.",
                        )
                    } else {
                        (
                            "Piece fade",
                            "Smooth fade duration (seconds) when showing or hiding individual pieces.",
                        )
                    };
                    full_slider_info(
                        ui,
                        fade_lbl,
                        Some(&fade_txt),
                        fade_tip,
                        &mut k.fade_duration,
                        0.0..=2.0,
                        compact,
                    );
                    checkbox_row_info(
                        ui,
                        &mut k.show_pieces_grid,
                        "Show all pieces (3D grid)",
                        "Display all individual puzzle pieces side-by-side in a synchronized rotating 3D grid.",
                        compact,
                    );
                    if !k.show_pieces_grid {
                        checkbox_row_info(
                            ui,
                            &mut k.show_result_overlay,
                            "Show target result",
                            "Show or hide the target result wireframe outline.",
                            compact,
                        );
                        if has_cage {
                            checkbox_row_info(
                                ui,
                                &mut k.show_cage,
                                "Show cage",
                                "Show or hide the immovable puzzle cage.",
                                compact,
                            );
                        }
                        ui.add_space(2.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let bw = ((ui.available_width() - 8.0) / 3.0).floor().max(48.0);
                            if ui
                                .add_sized([bw, 22.0], egui::Button::new("All"))
                                .on_hover_text("Show all pieces")
                                .clicked()
                            {
                                k.piece_visible = [true; MAX_PIECES];
                            }
                            if ui
                                .add_sized([bw, 22.0], egui::Button::new("None"))
                                .on_hover_text("Hide all pieces")
                                .clicked()
                            {
                                k.piece_visible = [false; MAX_PIECES];
                            }
                            if ui
                                .add_sized([bw, 22.0], egui::Button::new("Invert"))
                                .on_hover_text("Invert visible/hidden pieces")
                                .clicked()
                            {
                                for p in 0..piece_count.min(MAX_PIECES) {
                                    k.piece_visible[p] = !k.piece_visible[p];
                                }
                            }
                        });
                        ui.add_space(2.0);
                        let cols = 3usize;
                        let gap = 4.0;
                        let tile_w = ((ui.available_width() - gap * (cols - 1) as f32) / cols as f32)
                            .floor()
                            .max(50.0);
                        let tile_sz = Vec2::new(tile_w, if is_mobile { 32.0 } else { 24.0 });
                        for row_start in (0..piece_count.min(MAX_PIECES)).step_by(cols) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                let row_end = (row_start + cols).min(piece_count.min(MAX_PIECES));
                                for p in row_start..row_end {
                                    let c = piece_color((p + 1) as u8);
                                    let label = RichText::new(format!("#{}", p + 1)).color(c).strong();
                                    checkbox_tile(
                                        ui,
                                        &mut k.piece_visible[p],
                                        label,
                                        tile_sz,
                                        compact,
                                    );
                                }
                            });
                        }
                    }
                }
                if sort_needed {
                    self.movie.sort_visibility_keys();
                }
                ui.add_space(2.0);
                if ui
                    .add(
                        egui::Button::new("Delete key (Del)")
                            .min_size(Vec2::new(ui.available_width().max(120.0), sel_btn_h)),
                    )
                    .on_hover_text("Remove this visibility keyframe")
                    .clicked()
                {
                    do_delete = true;
                }
            }
            Some(
                MovieSelection::OverlayStart(i)
                | MovieSelection::OverlayEnd(i)
                | MovieSelection::OverlayBody(i),
            ) if i < self.movie.overlay_clips.len() => {
                let pal = UiPalette::from_ui(ui);
                ui.colored_label(pal.overlay_accent, format!("Text Overlay #{}", i + 1));
                let dur = self.movie.duration;
                let mut changed_bounds = false;
                let mut fill_info = false;
                {
                    let c = &mut self.movie.overlay_clips[i];
                    ui.horizontal(|ui| {
                        ui.label("Start (s)");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            changed_bounds |= ui
                                .add(
                                    egui::DragValue::new(&mut c.start)
                                        .range(0.0..=dur)
                                        .speed(0.05)
                                        .max_decimals(2),
                                )
                                .changed();
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label("End (s)");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            changed_bounds |= ui
                                .add(
                                    egui::DragValue::new(&mut c.end)
                                        .range(0.0..=dur)
                                        .speed(0.05)
                                        .max_decimals(2),
                                )
                                .changed();
                        });
                    });
                    let fi_txt = format!("{:.2}s", c.fade_in);
                    full_slider(ui, "Fade in", Some(&fi_txt), &mut c.fade_in, 0.0..=3.0, compact);
                    let fo_txt = format!("{:.2}s", c.fade_out);
                    full_slider(ui, "Fade out", Some(&fo_txt), &mut c.fade_out, 0.0..=3.0, compact);
                    ui.add_space(2.0);
                    ui.label("Title");
                    ui.add(egui::TextEdit::singleline(&mut c.title).desired_width(f32::INFINITY));
                    ui.label("Subtitle / Stats");
                    ui.add(egui::TextEdit::singleline(&mut c.subtitle).desired_width(f32::INFINITY));
                    ui.horizontal(|ui| {
                        ui.label("Extra note");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button("Edit / Puzzle Info…")
                                .on_hover_text("Open a multi-line editor for this note and optionally copy from Puzzle Information")
                                .clicked()
                            {
                                self.movie_note_dialog_idx = Some(i);
                                self.movie_note_draft = c.body.clone();
                            }
                        });
                    });
                    ui.add(egui::TextEdit::singleline(&mut c.body).desired_width(f32::INFINITY));
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.label("Position");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            egui::ComboBox::from_id_salt("movie_ov_pos")
                                .width(120.0)
                                .selected_text(c.position.label())
                                .show_ui(ui, |ui| {
                                    for pos in OverlayPosition::ALL {
                                        ui.selectable_value(&mut c.position, pos, pos.label());
                                    }
                                });
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label("Font");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            egui::ComboBox::from_id_salt("movie_ov_font")
                                .width(120.0)
                                .selected_text(c.font_family.label())
                                .show_ui(ui, |ui| {
                                    for ff in OverlayFont::ALL {
                                        ui.selectable_value(&mut c.font_family, ff, ff.label());
                                    }
                                });
                        });
                    });
                    let fs_txt = format!("{:.0} px", c.font_size);
                    full_slider(ui, "Font size", Some(&fs_txt), &mut c.font_size, 14.0..=72.0, compact);
                    ui.horizontal(|ui| {
                        ui.label("Text color");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.color_edit_button_srgba_unmultiplied(&mut c.text_color);
                        });
                    });
                    checkbox_row_info(
                        ui,
                        &mut c.show_backdrop,
                        "Backdrop card",
                        "Draw a translucent rounded card behind the overlay text for readability.",
                        compact,
                    );
                    if c.show_backdrop {
                        ui.horizontal(|ui| {
                            ui.label("Backdrop color");
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.color_edit_button_srgba_unmultiplied(&mut c.bg_color);
                            });
                        });
                    }
                    if ui
                        .add(
                            egui::Button::new("Fill from puzzle info")
                                .min_size(Vec2::new(ui.available_width().max(120.0), sel_btn_h)),
                        )
                        .on_hover_text("Populate title and subtitle with the current puzzle's name, dimensions, pieces, and level")
                        .clicked()
                    {
                        fill_info = true;
                    }
                }
                if fill_info {
                    let info = self.puzzle_info_summary();
                    let cur = &self.movie.overlay_clips[i];
                    let fresh = crate::movie::OverlayClip::from_puzzle_info(
                        cur.start,
                        cur.end,
                        cur.fade_in,
                        cur.fade_out,
                        &info,
                        self.movie.step_clips.is_empty(),
                        cur.position,
                        cur.font_size,
                    );
                    self.movie.overlay_clips[i].title = fresh.title;
                    self.movie.overlay_clips[i].subtitle = fresh.subtitle;
                }
                if changed_bounds {
                    self.movie.clamp_overlay_clip(i);
                }
                ui.add_space(2.0);
                if ui
                    .add(
                        egui::Button::new("Delete overlay (Del)")
                            .min_size(Vec2::new(ui.available_width().max(120.0), sel_btn_h)),
                    )
                    .on_hover_text("Remove this text overlay clip")
                    .clicked()
                {
                    do_delete = true;
                }
            }
            _ => {
                ui.weak("Click any diamond or clip bar on the timeline to inspect & edit it. Double-click an empty track to add a key/clip, or press Space to play/pause.");
            }
        }
        }
        });

        if let Some((i, is_start)) = jump_cam {
            if let Some(c) = self.movie.camera_clips.get(i) {
                self.movie.playhead = if is_start { c.start } else { c.end };
                self.movie.is_playing = false;
                self.movie.apply_camera_to(&mut self.camera);
            }
        }
        if do_delete {
            self.movie.delete_selected();
        }
    }

    fn show_movie_note_dialog(&mut self, ctx: &egui::Context) {
        let Some(idx) = self.movie_note_dialog_idx else {
            return;
        };
        if idx >= self.movie.overlay_clips.len() {
            self.movie_note_dialog_idx = None;
            return;
        }
        let mut open = true;
        let mut close_clicked = false;
        let mut apply_clicked = false;
        let has_puzzle_info = !self.puzzle.info.is_empty();

        egui::Window::new("Edit Overlay Extra Note")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.weak("Multi-line text shown below the overlay subtitle. You can copy from the puzzle's Info notes and edit freely.");
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .max_height(200.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.movie_note_draft)
                                .desired_rows(6)
                                .desired_width(f32::INFINITY),
                        );
                    });
                ui.add_space(8.0);
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            has_puzzle_info,
                            egui::Button::new("Copy from Puzzle Info")
                                .min_size(Vec2::new(146.0, 28.0)),
                        )
                        .on_hover_text("Copy text from the puzzle's Information dialog into this note")
                        .on_disabled_hover_text("This puzzle has no text in Puzzle Information yet")
                        .clicked()
                    {
                        self.movie_note_draft = self.puzzle.info.join("\n");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let apply_btn = egui::Button::new(
                            RichText::new("Apply").color(Color32::WHITE),
                        )
                        .fill(Color32::from_rgb(24, 108, 152))
                        .min_size(Vec2::new(80.0, 28.0));
                        if ui
                            .add(apply_btn)
                            .on_hover_text("Save this note to the selected text overlay")
                            .clicked()
                        {
                            apply_clicked = true;
                            close_clicked = true;
                        }
                        if ui
                            .add(egui::Button::new("Cancel").min_size(Vec2::new(72.0, 28.0)))
                            .on_hover_text("Discard edits and close")
                            .clicked()
                        {
                            close_clicked = true;
                        }
                    });
                });
            });

        if apply_clicked {
            if let Some(ov) = self.movie.overlay_clips.get_mut(idx) {
                ov.body = self.movie_note_draft.clone();
            }
        }
        if !open || close_clicked {
            self.movie_note_dialog_idx = None;
        }
    }

    fn show_movie_rebuild_dialog(&mut self, ctx: &egui::Context) {
        if !self.show_movie_rebuild {
            return;
        }
        let mut open = self.show_movie_rebuild;
        let mut close_clicked = false;
        let mut do_rebuild = false;
        let is_mobile = ctx.content_rect().width() < MOBILE_BREAKPOINT;
        let compact = !is_mobile;

        egui::Window::new("Rebuild Movie Timeline")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(420.0)
            .show(ctx, |ui| {
                let pal = UiPalette::from_ui(ui);
                ui.spacing_mut().item_spacing.y = 5.0;

                // Preset selector
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Showcase mode").strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        egui::ComboBox::from_id_salt("rebuild_preset")
                            .width(240.0)
                            .selected_text(self.movie_rebuild_opts.preset.label())
                            .show_ui(ui, |ui| {
                                for preset in RebuildPreset::ALL {
                                    ui.selectable_value(
                                        &mut self.movie_rebuild_opts.preset,
                                        preset,
                                        preset.label(),
                                    );
                                }
                            });
                    });
                });

                let banner = if self.movie_rebuild_opts.preset == RebuildPreset::SpoilerFree {
                    pal.banner_success
                } else {
                    pal.banner_info
                };
                egui::Frame::NONE
                    .fill(banner.fill)
                    .stroke(Stroke::new(1.0, banner.stroke))
                    .corner_radius(4.0)
                    .inner_margin(egui::Margin::same(7))
                    .show(ui, |ui| {
                        ui.colored_label(banner.text, self.movie_rebuild_opts.preset.description());
                    });

                if !self.movie.is_empty() {
                    ui.add_space(2.0);
                    checkbox_row_info(
                        ui,
                        &mut self.movie_rebuild_opts.preserve_existing,
                        "Keep as much as possible from current movie",
                        "Preserve existing overlays, viewport keyframes, visibility keys, badge style, custom background, loop/speed, and aspect guide when rebuilding.",
                        compact,
                    );
                    if self.movie_rebuild_opts.preserve_existing {
                        ui.weak(format!(
                            "Will keep: {} overlay(s), {} viewport key(s), {} visibility key(s), badge style, loop/speed & background.",
                            self.movie.overlay_clips.len(),
                            self.movie.viewport_keys.len(),
                            self.movie.visibility_keys.len(),
                        ));
                    }
                }

                let show_intro = matches!(
                    self.movie_rebuild_opts.preset,
                    RebuildPreset::FullShowcase | RebuildPreset::SpoilerFree
                );

                if show_intro {
                    ui.add_space(2.0);
                    egui::CollapsingHeader::new(RichText::new("Intro & Showcase").strong())
                        .id_salt("rebuild_intro")
                        .default_open(true)
                        .show(ui, |ui| {
                            checkbox_row_info(
                                ui,
                                &mut self.movie_rebuild_opts.include_info_overlay,
                                "Show puzzle info overlay intro",
                                "Display puzzle name, piece count, dimensions, and difficulty level with a smooth fade-out.",
                                compact,
                            );
                            if self.movie_rebuild_opts.include_info_overlay {
                                let d_txt = format!("{:.1}s", self.movie_rebuild_opts.info_duration);
                                full_slider(
                                    ui,
                                    "Info duration",
                                    Some(&d_txt),
                                    &mut self.movie_rebuild_opts.info_duration,
                                    1.5..=10.0,
                                    compact,
                                );
                                let f_txt = format!("{:.2}s", self.movie_rebuild_opts.info_fade_out);
                                full_slider(
                                    ui,
                                    "Fade-out length",
                                    Some(&f_txt),
                                    &mut self.movie_rebuild_opts.info_fade_out,
                                    0.0..=2.5,
                                    compact,
                                );
                                let fs_txt = format!("{:.0} px", self.movie_rebuild_opts.overlay_font_size);
                                full_slider(
                                    ui,
                                    "Title font size",
                                    Some(&fs_txt),
                                    &mut self.movie_rebuild_opts.overlay_font_size,
                                    18.0..=60.0,
                                    compact,
                                );
                            }

                            checkbox_row_info(
                                ui,
                                &mut self.movie_rebuild_opts.include_pieces_intro,
                                "Show all pieces showcase",
                                "Display all individual puzzle pieces together in a synchronized 3D grid.",
                                compact,
                            );
                            if self.movie_rebuild_opts.include_pieces_intro {
                                let p_txt = format!("{:.1}s", self.movie_rebuild_opts.pieces_intro_duration);
                                full_slider(
                                    ui,
                                    "Pieces duration",
                                    Some(&p_txt),
                                    &mut self.movie_rebuild_opts.pieces_intro_duration,
                                    1.5..=10.0,
                                    compact,
                                );
                                checkbox_row_info(
                                    ui,
                                    &mut self.movie_rebuild_opts.pieces_intro_turntable,
                                    "Rotate all pieces 360°",
                                    "Smoothly rotate all pieces in sync during the pieces showcase.",
                                    compact,
                                );
                            }

                            checkbox_row_info(
                                ui,
                                &mut self.movie_rebuild_opts.include_assembled_turntable,
                                "Assembled puzzle 360° turntable",
                                "Smoothly orbit around the assembled puzzle before moving on.",
                                compact,
                            );
                            if self.movie_rebuild_opts.include_assembled_turntable {
                                let a_txt = format!("{:.1}s", self.movie_rebuild_opts.assembled_turntable_duration);
                                full_slider(
                                    ui,
                                    "Turntable duration",
                                    Some(&a_txt),
                                    &mut self.movie_rebuild_opts.assembled_turntable_duration,
                                    1.5..=10.0,
                                    compact,
                                );
                                if self.movie_rebuild_opts.preset != RebuildPreset::SpoilerFree {
                                    checkbox_row_info(
                                        ui,
                                        &mut self.movie_rebuild_opts.include_explode_peek,
                                        "Subtle explode peek during turntable",
                                        "Briefly expand and re-close the assembled puzzle to tease internal joints.",
                                        compact,
                                    );
                                }
                            }
                        });
                }

                if self.movie_rebuild_opts.preset.has_solution_moves() {
                    ui.add_space(2.0);
                    egui::CollapsingHeader::new(RichText::new("Solution & Camera").strong())
                        .id_salt("rebuild_solution")
                        .default_open(true)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label("Camera style");
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    egui::ComboBox::from_id_salt("rebuild_cam_style")
                                        .width(200.0)
                                        .selected_text(self.movie_rebuild_opts.cam_style.label())
                                        .show_ui(ui, |ui| {
                                            for st in AutoCamStyle::ALL {
                                                ui.selectable_value(
                                                    &mut self.movie_rebuild_opts.cam_style,
                                                    st,
                                                    st.label(),
                                                );
                                            }
                                        });
                                });
                            });
                            let c_txt = format!("{:.2}s", self.movie_rebuild_opts.cam_duration);
                            full_slider(
                                ui,
                                "Camera glide",
                                Some(&c_txt),
                                &mut self.movie_rebuild_opts.cam_duration,
                                0.3..=2.5,
                                compact,
                            );
                            let m_txt = format!("{:.2}s", self.movie_rebuild_opts.move_duration);
                            full_slider(
                                ui,
                                "Piece move",
                                Some(&m_txt),
                                &mut self.movie_rebuild_opts.move_duration,
                                0.3..=2.5,
                                compact,
                            );
                            let ov_txt = format!("{:.0}%", self.movie_rebuild_opts.cam_move_overlap * 100.0);
                            full_slider_info(
                                ui,
                                "Camera/move overlap",
                                Some(&ov_txt),
                                "Start sliding the piece during the camera glide (0% = sequential, 100% = fully simultaneous).",
                                &mut self.movie_rebuild_opts.cam_move_overlap,
                                0.0..=1.0,
                                compact,
                            );
                            checkbox_row_info(
                                ui,
                                &mut self.movie_rebuild_opts.show_step_badge,
                                "Show live move counter badge",
                                "Show a subtle step counter overlay during disassembly moves.",
                                compact,
                            );
                        });
                }

                ui.add_space(6.0);
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new("Reset defaults").min_size(Vec2::new(100.0, 28.0)))
                        .on_hover_text("Restore default rebuild options")
                        .clicked()
                    {
                        self.movie_rebuild_opts = RebuildMovieOptions::default();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let rebuild_btn = egui::Button::new(
                            RichText::new("Rebuild Timeline").color(Color32::WHITE),
                        )
                        .fill(Color32::from_rgb(24, 108, 152))
                        .min_size(Vec2::new(124.0, 28.0));
                        if ui
                            .add(rebuild_btn)
                            .on_hover_text("Replace the current movie timeline using these options")
                            .clicked()
                        {
                            do_rebuild = true;
                            close_clicked = true;
                        }
                        if ui
                            .add(egui::Button::new("Cancel").min_size(Vec2::new(72.0, 28.0)))
                            .on_hover_text("Close without changing the timeline")
                            .clicked()
                        {
                            close_clicked = true;
                        }
                    });
                });
            });

        self.show_movie_rebuild = open && !close_clicked;
        if do_rebuild {
            self.rebuild_movie_from_solution();
        }
    }

    fn show_movie_export_dialog(&mut self, ctx: &egui::Context) {
        if !self.show_movie_export {
            return;
        }
        let mut open = self.show_movie_export;
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let mut close_clicked = false;
        let has_ffmpeg = ffmpeg_available();
        #[cfg(not(target_arch = "wasm32"))]
        let exporting = self.active_export.is_some();
        #[cfg(target_arch = "wasm32")]
        let exporting = false;

        const DIALOG_W: f32 = 380.0;
        egui::Window::new("Export Movie")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(DIALOG_W);
                ui.add_enabled_ui(!exporting, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    egui::Grid::new("export_movie_settings_grid")
                        .num_columns(2)
                        .spacing([10.0, 6.0])
                        .min_col_width(140.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                info_icon(ui, INFO_EXPORT_FORMAT);
                                ui.label("Format").on_hover_text(INFO_EXPORT_FORMAT);
                            });
                            egui::ComboBox::from_id_salt("export_format")
                                .selected_text(self.movie_export_settings.format.label())
                                .width(200.0)
                                .show_ui(ui, |ui| {
                                    for f in ExportFormat::ALL {
                                        ui.selectable_value(
                                            &mut self.movie_export_settings.format,
                                            f,
                                            f.label(),
                                        );
                                    }
                                });
                            ui.end_row();

                            ui.horizontal(|ui| {
                                info_icon(ui, INFO_EXPORT_RES);
                                ui.label("Resolution").on_hover_text(INFO_EXPORT_RES);
                            });
                            let cur = self.movie_export_settings.preset;
                            egui::ComboBox::from_id_salt("export_res")
                                .selected_text(cur.label())
                                .width(200.0)
                                .show_ui(ui, |ui| {
                                    for p in ResolutionPreset::ALL {
                                        if ui.selectable_label(cur == p, p.label()).clicked() {
                                            self.movie_export_settings.apply_preset(p);
                                        }
                                    }
                                });
                            ui.end_row();

                            if self.movie_export_settings.preset == ResolutionPreset::Custom {
                                ui.horizontal(|ui| {
                                    info_icon(ui, INFO_EXPORT_RES);
                                    ui.label("Width × Height").on_hover_text(INFO_EXPORT_RES);
                                });
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::DragValue::new(&mut self.movie_export_settings.width)
                                            .range(64..=4096)
                                            .speed(2),
                                    )
                                    .on_hover_text("Output width in pixels");
                                    ui.label("×");
                                    ui.add(
                                        egui::DragValue::new(&mut self.movie_export_settings.height)
                                            .range(64..=4096)
                                            .speed(2),
                                    )
                                    .on_hover_text("Output height in pixels");
                                });
                                ui.end_row();
                            }

                            ui.horizontal(|ui| {
                                info_icon(ui, INFO_EXPORT_FPS);
                                ui.label("Frame rate").on_hover_text(INFO_EXPORT_FPS);
                            });
                            ui.horizontal(|ui| {
                                for fps in [24u32, 30, 60] {
                                    ui.selectable_value(
                                        &mut self.movie_export_settings.fps,
                                        fps,
                                        format!("{fps} fps"),
                                    );
                                }
                            });
                            ui.end_row();

                            if self.movie_export_settings.format.uses_ffmpeg()
                                && !matches!(self.movie_export_settings.format, ExportFormat::Gif)
                            {
                                ui.horizontal(|ui| {
                                    info_icon(ui, INFO_EXPORT_QUALITY);
                                    ui.label("Quality").on_hover_text(INFO_EXPORT_QUALITY);
                                });
                                ui.horizontal(|ui| {
                                    for q in ExportQuality::ALL {
                                        ui.selectable_value(
                                            &mut self.movie_export_settings.quality,
                                            q,
                                            q.label(),
                                        );
                                    }
                                });
                                ui.end_row();
                            }
                        });
                    #[cfg(not(target_arch = "wasm32"))]
                    if matches!(self.movie_export_settings.format, ExportFormat::Mp4H264)
                        && has_ffmpeg
                    {
                        let hw_enc = crate::movie_export::detect_hw_h264_encoder();
                        let label = match hw_enc {
                            Some(enc) => format!("Hardware acceleration ({enc})"),
                            None => "Hardware acceleration (unavailable)".to_string(),
                        };
                        ui.add_enabled_ui(hw_enc.is_some(), |ui| {
                            ui.checkbox(&mut self.movie_export_settings.use_hw_accel, label)
                                .on_hover_text(
                                    "Use your GPU H.264 encoder when available for much faster export (falls back to libx264 if disabled or unavailable).",
                                )
                                .on_disabled_hover_text(
                                    "No supported hardware H.264 encoder was detected in ffmpeg; software libx264 will be used.",
                                );
                        });
                    }

                    ui.separator();
                    let (w, h) = self.movie_export_settings.clamped_dims();
                    let frames = self.movie_export_settings.total_frames(self.movie.duration);
                    ui.weak(format!(
                        "{w}×{h} @ {} fps  •  {:.2}s  •  {} frames",
                        self.movie_export_settings.fps, self.movie.duration, frames
                    ));

                    let pal = UiPalette::from_ui(ui);
                    #[cfg(target_arch = "wasm32")]
                    ui.colored_label(
                        pal.warn_text,
                        "Movie export is available in the native desktop build.",
                    );
                    #[cfg(not(target_arch = "wasm32"))]
                    if self.movie_export_settings.format.uses_ffmpeg() && !has_ffmpeg {
                        ui.colored_label(
                            pal.warn_text,
                            "ffmpeg was not found on PATH. Choose PNG Sequence or install ffmpeg.",
                        );
                    }
                    let _ = has_ffmpeg;
                });

                #[cfg(not(target_arch = "wasm32"))]
                if let Some(ref exp) = self.active_export {
                    ui.add_space(6.0);
                    let rendered = exp.rendered_frame();
                    let encoded = exp.encoded_frame();
                    let frac = encoded as f32 / exp.total_frames.max(1) as f32;
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .text(format!(
                                "Rendered {rendered} / {} • Encoded {encoded} / {} ({})",
                                exp.total_frames, exp.total_frames, exp.encoder_name
                            ))
                            .animate(true),
                    );
                    if exp.is_background() {
                        ui.weak("Rendering in background threads — safe to switch desktops or minimize.");
                    }
                    ui.allocate_ui_with_layout(
                        Vec2::new(DIALOG_W, 28.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if ui
                                .button("Cancel export")
                                .on_hover_text("Stop rendering and abort the movie export")
                                .clicked()
                            {
                                if let Some(ex) = self.active_export.take() {
                                    ex.cancel();
                                }
                                self.movie_export_status =
                                    Some(("Export cancelled".to_string(), false));
                            }
                        },
                    );
                } else {
                    ui.add_space(6.0);
                    let can_export = self.active_movie_solution().is_some()
                        && (!self.movie_export_settings.format.uses_ffmpeg() || has_ffmpeg);
                    let pal = UiPalette::from_ui(ui);
                    ui.allocate_ui_with_layout(
                        Vec2::new(DIALOG_W, 28.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let start_btn = egui::Button::new(
                                RichText::new("Start Export…").color(pal.accent_fg),
                            )
                            .fill(pal.accent_bg)
                            .min_size(Vec2::new(104.0, 28.0));
                            if ui
                                .add_enabled(can_export, start_btn)
                                .on_hover_text("Choose a destination and render the movie")
                                .on_disabled_hover_text(
                                    "Requires a solved puzzle and ffmpeg (for MP4/WebM/GIF)",
                                )
                                .clicked()
                            {
                                let stem = self
                                    .puzzle_name
                                    .trim_end_matches(".puz")
                                    .trim_end_matches(".puzzle")
                                    .to_string();
                                let ext = self.movie_export_settings.format.extension();
                                let default_file = format!("{stem}.{ext}");
                                if let Some(path) = rfd::FileDialog::new()
                                    .set_file_name(&default_file)
                                    .add_filter(self.movie_export_settings.format.label(), &[ext])
                                    .save_file()
                                {
                                    let snapshot = crate::movie_export::ExportJobSnapshot {
                                        movie: self.movie.clone(),
                                        puzzle: self.puzzle.clone(),
                                        base_camera: self.camera.clone(),
                                        base_render_options: self.render_options.clone(),
                                        selected_solution: self.selected_solution,
                                        dark_mode: self.last_dark_mode,
                                        egui_ctx: ctx.clone(),
                                    };
                                    match ActiveMovieExport::start(
                                        self.movie_export_settings.clone(),
                                        path,
                                        self.movie.duration,
                                        snapshot,
                                    ) {
                                        Ok(exp) => {
                                            self.movie.is_playing = false;
                                            self.movie_export_status = None;
                                            self.active_export = Some(exp);
                                        }
                                        Err(err) => {
                                            self.movie_export_status = Some((err, false));
                                        }
                                    }
                                }
                            }
                            if ui
                                .add(egui::Button::new("Close").min_size(Vec2::new(72.0, 28.0)))
                                .on_hover_text("Close the export dialog")
                                .clicked()
                            {
                                close_clicked = true;
                            }
                        },
                    );
                }

                if let Some((ref msg, ok)) = self.movie_export_status {
                    let pal = UiPalette::from_ui(ui);
                    ui.add_space(4.0);
                    let col = if ok {
                        pal.success_text
                    } else {
                        pal.error_text
                    };
                    // Truncate long file paths so unbroken tokens cannot push the non-resizable dialog wider on hover.
                    ui.add(egui::Label::new(RichText::new(msg).color(col)).truncate())
                        .on_hover_text(msg);
                }
            });
        self.show_movie_export = open && !close_clicked;
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn step_movie_export(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.active_export.is_none() {
            return;
        }
        // Check completion from the background encoder thread first.
        if let Some(outcome) = self.active_export.as_ref().and_then(|e| e.poll_finished()) {
            let _ = self.active_export.take();
            match outcome {
                Ok(msg) => {
                    self.status_message = msg.clone();
                    self.movie_export_status = Some((msg, true));
                }
                Err(err) => {
                    self.status_message = err.clone();
                    self.movie_export_status = Some((err, false));
                }
            }
            return;
        }
        // When running on the dedicated headless GL render thread, nothing to do on the UI thread!
        if self.active_export.as_ref().is_some_and(|e| e.is_background()) {
            return;
        }

        // Fallback mode (non-headless GL): render batches on the UI thread and feed the encoder thread.
        let Some(gl) = frame.gl().cloned() else {
            let ex = self.active_export.take().unwrap();
            ex.cancel();
            self.movie_export_status =
                Some(("OpenGL context unavailable for export".to_string(), false));
            return;
        };
        if self.renderer.is_none() {
            let ex = self.active_export.take().unwrap();
            ex.cancel();
            self.movie_export_status =
                Some(("3D renderer unavailable for export".to_string(), false));
            return;
        }

        let batch_start = std::time::Instant::now();
        let batch_budget = std::time::Duration::from_millis(120);
        let max_step = self
            .active_movie_solution()
            .map_or(0, |s| s.positions.len().saturating_sub(1));

        loop {
            if let Some(outcome) = self.active_export.as_ref().and_then(|e| e.poll_finished()) {
                let _ = self.active_export.take();
                match outcome {
                    Ok(msg) => {
                        self.status_message = msg.clone();
                        self.movie_export_status = Some((msg, true));
                    }
                    Err(err) => {
                        self.status_message = err.clone();
                        self.movie_export_status = Some((err, false));
                    }
                }
                return;
            }
            let (t, w, h, done_submitting) = {
                let exp = self.active_export.as_ref().unwrap();
                (
                    exp.current_time(),
                    exp.width,
                    exp.height,
                    exp.rendered_frame() >= exp.total_frames,
                )
            };
            if done_submitting {
                break;
            }
            self.movie.playhead = t;
            let mut cam_snap = self.camera.clone();
            self.movie.apply_camera_to(&mut cam_snap);
            let scene = self.build_scene();
            let hide_badge = scene.piece_grid.is_some() || self.movie.step_clips.is_empty();
            let mut rgba = self
                .renderer
                .as_ref()
                .unwrap()
                .render_offscreen_rgba(&gl, w, h, &scene, &cam_snap);
            let cur_step = self.movie.evaluate_step(t);
            composite_movie_overlays_rgba(
                ctx,
                &mut rgba,
                w,
                h,
                &self.movie,
                cur_step,
                max_step,
                hide_badge,
            );

            if let Err(err) = self.active_export.as_mut().unwrap().push_ui_frame(rgba) {
                if let Some(ex) = self.active_export.take() {
                    ex.cancel();
                }
                self.movie_export_status = Some((err, false));
                return;
            }

            if batch_start.elapsed() >= batch_budget {
                break;
            }
        }
        ctx.request_repaint();
    }

    fn update_auto_camera(&mut self, ctx: &egui::Context) {
        self.auto_cam_moving = false;
        if !self.auto_camera || self.mode != AppMode::Solutions || self.show_pieces_grid {
            self.auto_cam_settled_step = None;
            return;
        }
        let Some(sol) = self.puzzle.solutions.get(self.selected_solution) else {
            self.auto_cam_settled_step = None;
            return;
        };
        if sol.shifts.is_empty() {
            self.auto_cam_settled_step = None;
            return;
        }
        let max_idx = sol.shifts.len().saturating_sub(1);
        let clamped = self.play_progress.clamp(0.0, max_idx as f32);
        let i0 = clamped.floor() as usize;
        let frac = clamped - i0 as f32;
        let move_idx = if self.play_pause_timer > 0.0 {
            0
        } else if self.play_dir < 0.0 && frac <= 0.001 && i0 > 0 {
            i0
        } else if frac <= 0.001 && i0 == max_idx {
            max_idx
        } else {
            (i0 + 1).min(max_idx)
        };

        let pose = sol.shifts[move_idx].camera.unwrap_or_else(|| {
            let mut prev: Option<SavedCameraPose> = None;
            let mut p = compute_auto_camera_pose(sol, 0, self.camera.distance, None);
            for idx in 1..=move_idx {
                p = sol.shifts[idx]
                    .camera
                    .unwrap_or_else(|| compute_auto_camera_pose(sol, idx, self.camera.distance, prev));
                prev = Some(p);
            }
            p
        });
        let target_orient = quat_from_yaw_pitch(pose.yaw(), pose.pitch().clamp(-1.48, 1.48));
        let target_dist = pose.distance().clamp(1.5, 120.0);
        let t_arr = pose.target();
        let target_pt = vec3(t_arr[0], t_arr[1], t_arr[2]);

        let dt = ctx.input(|i| i.unstable_dt).min(0.05);
        let speed = self.auto_cam_speed.clamp(0.1, 10.0);
        let k = 1.0 - (-dt * 2.2 * speed).exp();

        let cur_q = self.camera.orientation;
        let dot = cur_q.s * target_orient.s
            + cur_q.v.x * target_orient.v.x
            + cur_q.v.y * target_orient.v.y
            + cur_q.v.z * target_orient.v.z;
        let aligned_target_q = if dot < 0.0 {
            -target_orient
        } else {
            target_orient
        };
        let ang_diff = 2.0 * dot.abs().clamp(0.0, 1.0).acos();
        let ddist = target_dist - self.camera.distance;
        let dtgt = target_pt - self.camera.target;

        let needs_move = ang_diff > 0.008 || ddist.abs() > 0.05 || dtgt.magnitude2() > 0.0009;
        // Release the piece move slightly before the camera finishes its last ease-out (~8.5° left)
        // so separate camera/piece playback feels fluid instead of stop-and-go.
        let still_blocking_piece =
            ang_diff > 0.15 || ddist.abs() > 0.6 || dtgt.magnitude2() > 0.12;

        if self.auto_cam_settled_step != Some(move_idx) {
            self.camera.pivot = None;
            if needs_move {
                self.camera.orientation = cur_q.slerp(aligned_target_q, k).normalize();
                self.camera.distance = (self.camera.distance + ddist * k).clamp(1.5, 120.0);
                self.camera.target += dtgt * k;
                self.auto_cam_moving = still_blocking_piece;
                ctx.request_repaint();
            } else {
                // Snap cleanly on arrival so zero residual drift occurs while the piece slides.
                self.camera.orientation = target_orient;
                self.camera.distance = target_dist;
                self.camera.target = target_pt;
                self.auto_cam_settled_step = Some(move_idx);
                self.auto_cam_moving = false;
            }
        }
    }

    fn build_scene(&self) -> RenderSceneData {
        let mut opts = self.render_options.clone();
        opts.highlight_piece = None;
        let mut offsets = [vec3(0.0, 0.0, 0.0); MAX_PIECES];
        let mut opacity = [1.0f32; MAX_PIECES];
        let mut cage_opacity = 1.0f32;

        let mut result_overlay: Option<VoxelGrid> = None;
        let mut cage_overlay: Option<VoxelGrid> = None;
        let grid = match self.mode {
            AppMode::Pieces => {
                opts.piece_visible = [true; MAX_PIECES];
                opts.exploded = 0.0;
                opts.show_result_overlay = false;
                self.puzzle
                    .pieces
                    .get(self.selected_piece)
                    .cloned()
                    .unwrap_or_default()
            }
            AppMode::Result => {
                opts.piece_visible = [true; MAX_PIECES];
                opts.exploded = 0.0;
                opts.show_result_overlay = false;
                opts.show_cage = true;
                let res_max = if self.puzzle.result.max.x > 0
                    && self.puzzle.result.max.y > 0
                    && self.puzzle.result.max.z > 0
                {
                    self.puzzle.result.max
                } else if self.puzzle.cage.max.x > 0
                    && self.puzzle.cage.max.y > 0
                    && self.puzzle.cage.max.z > 0
                {
                    self.puzzle.cage.max
                } else {
                    Int3D::new(6, 6, 6)
                };
                cage_overlay = self.puzzle.aligned_cage(res_max);
                match self.result_target {
                    ResultEditTarget::Result => self.puzzle.effective_result_without_cage(),
                    ResultEditTarget::Edge => {
                        let mut eg = if self.puzzle.edge_edited {
                            self.puzzle.edge.clone()
                        } else {
                            self.puzzle
                                .effective_result_without_cage()
                                .default_edge_grid(false)
                        };
                        if let Some(ref cg) = cage_overlay {
                            if eg.max == cg.max {
                                for (e, &c) in eg.data.iter_mut().zip(cg.data.iter()) {
                                    if c != 0 {
                                        *e = 0;
                                    }
                                }
                            }
                        }
                        eg
                    }
                    ResultEditTarget::Cage => {
                        if self.puzzle.result.count_nonzero() > 0 {
                            opts.show_result_overlay = true;
                            result_overlay = Some(self.puzzle.effective_result_without_cage());
                        }
                        VoxelGrid::new(res_max)
                    }
                }
            }
            AppMode::Placements => {
                opts.piece_visible = [true; MAX_PIECES];
                opts.exploded = 0.0;
                let res_max = if self.puzzle.result.max.x > 0
                    && self.puzzle.result.max.y > 0
                    && self.puzzle.result.max.z > 0
                {
                    self.puzzle.result.max
                } else {
                    Int3D::new(6, 6, 6)
                };
                cage_overlay = self.puzzle.aligned_cage(res_max);
                if self.puzzle.result.count_nonzero() > 0 {
                    opts.show_result_overlay = true;
                    result_overlay = Some(self.puzzle.effective_result_without_cage());
                } else {
                    opts.show_result_overlay = false;
                }
                self.puzzle
                    .placement_volumes
                    .get(self.selected_placement)
                    .cloned()
                    .unwrap_or_else(|| VoxelGrid::new(res_max))
            }
            AppMode::Generate => {
                if let Some(sol) = self.puzzle.generated_solutions.get(self.selected_generated) {
                    opts.piece_visible = [true; MAX_PIECES];
                    opts.show_result_overlay = false;
                    cage_overlay = self.puzzle.aligned_cage(sol.grid.max);
                    sol.grid.clone()
                } else {
                    opts.piece_visible = [true; MAX_PIECES];
                    opts.exploded = 0.0;
                    let res_max = if self.puzzle.result.max.x > 0
                        && self.puzzle.result.max.y > 0
                        && self.puzzle.result.max.z > 0
                    {
                        self.puzzle.result.max
                    } else {
                        Int3D::new(6, 6, 6)
                    };
                    cage_overlay = self.puzzle.aligned_cage(res_max);
                    let mut union = VoxelGrid::new(res_max);
                    let mut any = false;
                    for pv in &self.puzzle.placement_volumes {
                        if pv.max != res_max {
                            continue;
                        }
                        for (dst, &src) in union.data.iter_mut().zip(pv.data.iter()) {
                            if src != 0 {
                                *dst = 1;
                                any = true;
                            }
                        }
                    }
                    if any {
                        opts.show_result_overlay = true;
                        result_overlay = Some(union);
                        VoxelGrid::new(res_max)
                    } else {
                        opts.show_result_overlay = false;
                        self.puzzle.effective_result_without_cage()
                    }
                }
            }
            AppMode::Solutions | AppMode::Movie => {
                if self.mode == AppMode::Movie && !self.movie.is_empty() {
                    opts = self.movie.evaluate_viewport(self.movie.playhead, &opts);
                    let vis = self.movie.evaluate_visibility(self.movie.playhead, &opts);
                    opts.piece_visible = vis.piece_visible;
                    opts.show_result_overlay = vis.show_result_overlay;
                    opts.show_cage = vis.show_cage;
                    cage_opacity = vis.cage_alpha;
                    for p in 0..MAX_PIECES {
                        opacity[p] *= vis.piece_alpha[p];
                    }
                }
                let active_sol = if self.mode == AppMode::Movie {
                    self.active_movie_solution()
                } else {
                    self.puzzle.solutions.get(self.selected_solution)
                };
                if let Some(sol) = active_sol {
                    if sol.positions.len() >= 2 {
                        let max_idx = sol.positions.len() - 1;
                        let active_progress = if self.mode == AppMode::Movie && !self.movie.is_empty() {
                            self.movie.evaluate_step(self.movie.playhead)
                        } else {
                            self.play_progress
                        };
                        let clamped = active_progress.clamp(0.0, max_idx as f32);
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
                            pos.x.abs() >= threshold
                                || pos.y.abs() >= threshold
                                || pos.z.abs() >= threshold
                        };

                        // Only mark a piece as permanently exited when it leaves alone to
                        // ±OUT_OF_PUZ_POS. Multi-piece sub-assembly splits move by 2× result
                        // size and must stay fully visible while disassembling.
                        let mut removed_a = [false; MAX_PIECES];
                        for s in 1..=i0 {
                            if let (Some(sh), Some(pos_row)) =
                                (sol.shifts.get(s), sol.positions.get(s))
                            {
                                if sh.pieces.len() == 1 {
                                    let p = sh.pieces[0].saturating_sub(1) as usize;
                                    if p < MAX_PIECES && is_out_pos(pos_row[p]) {
                                        removed_a[p] = true;
                                    }
                                }
                            }
                        }
                        let mut removed_b = removed_a;
                        if i1 > i0 {
                            if let (Some(sh), Some(pos_row)) =
                                (sol.shifts.get(i1), sol.positions.get(i1))
                            {
                                if sh.pieces.len() == 1 {
                                    let p = sh.pieces[0].saturating_sub(1) as usize;
                                    if p < MAX_PIECES && is_out_pos(pos_row[p]) {
                                        removed_b[p] = true;
                                    }
                                }
                            }
                        }

                        for p in 0..MAX_PIECES {
                            let a = sol.positions[i0][p];
                            let b = sol.positions[i1][p];
                            let out_a = removed_a[p];
                            let out_b = removed_b[p];

                            if out_a && out_b {
                                // Already exited the puzzle: hide completely.
                                opacity[p] = 0.0;
                                offsets[p] = vec3(a.x as f32, a.y as f32, a.z as f32);
                            } else if !out_a && out_b {
                                // Exiting during this step: slide smoothly further out and fade away late.
                                let dir = vec3(
                                    (b.x - a.x) as f32,
                                    (b.y - a.y) as f32,
                                    (b.z - a.z) as f32,
                                );
                                let len = dir.magnitude();
                                let unit = if len > 0.001 {
                                    dir / len
                                } else {
                                    vec3(0.0, 0.0, 0.0)
                                };
                                offsets[p] =
                                    vec3(a.x as f32, a.y as f32, a.z as f32) + unit * (frac * slide_dist);
                                let f = ((frac - 0.55) / 0.45).clamp(0.0, 1.0);
                                opacity[p] *= 1.0 - f * f;
                            } else if out_a && !out_b {
                                // Re-entering during reverse playback: fade in early while sliding back.
                                let dir = vec3(
                                    (a.x - b.x) as f32,
                                    (a.y - b.y) as f32,
                                    (a.z - b.z) as f32,
                                );
                                let len = dir.magnitude();
                                let unit = if len > 0.001 {
                                    dir / len
                                } else {
                                    vec3(0.0, 0.0, 0.0)
                                };
                                let inv = 1.0 - frac;
                                offsets[p] =
                                    vec3(b.x as f32, b.y as f32, b.z as f32) + unit * (inv * slide_dist);
                                let f = ((inv - 0.55) / 0.45).clamp(0.0, 1.0);
                                opacity[p] *= 1.0 - f * f;
                            } else {
                                offsets[p] = vec3(
                                    a.x as f32 + (b.x - a.x) as f32 * frac,
                                    a.y as f32 + (b.y - a.y) as f32 * frac,
                                    a.z as f32 + (b.z - a.z) as f32 * frac,
                                );
                            }
                        }
                    }
                    cage_overlay = self.puzzle.aligned_cage(sol.grid.max);
                    if opts.show_result_overlay {
                        result_overlay = Some(self.puzzle.effective_result_without_cage());
                    }
                    sol.grid.clone()
                } else {
                    opts.show_result_overlay = false;
                    cage_overlay = self.puzzle.aligned_cage(self.puzzle.result.max);
                    self.puzzle.effective_result_without_cage()
                }
            }
            AppMode::Maker => {
                opts.piece_visible = [true; MAX_PIECES];
                opts.exploded = 0.0;
                opts.show_result_overlay = false;
                if self.maker.isolate_piece {
                    if let Some(pi) = self.maker.selected_piece {
                        if let Some(p) = self.puzzle.pieces.get(pi) {
                            p.clone()
                        } else {
                            self.puzzle.effective_result_without_cage()
                        }
                    } else {
                        self.puzzle.effective_result_without_cage()
                    }
                } else {
                    opts.highlight_piece = self.maker.selected_piece.map(|i| (i + 1) as u8);
                    let active_sol = if self.mode == AppMode::Movie {
                        self.active_movie_solution()
                    } else {
                        self.puzzle.solutions.get(self.selected_solution)
                    };
                    if let Some(sol) = active_sol {
                        cage_overlay = self.puzzle.aligned_cage(sol.grid.max);
                        sol.grid.clone()
                    } else if self.puzzle.result.count_nonzero() > 0 {
                        cage_overlay = self.puzzle.aligned_cage(self.puzzle.result.max);
                        self.puzzle.effective_result_without_cage()
                    } else if let Some(p) = self.puzzle.pieces.first() {
                        p.clone()
                    } else {
                        self.puzzle.effective_result_without_cage()
                    }
                }
            }
        };

        let hover_editable = match self.mode {
            AppMode::Pieces => true,
            AppMode::Result => !self.puzzle.solve_analyzed,
            AppMode::Placements => !self.solver_runner.as_ref().is_some_and(|r| r.is_running()),
            _ => false,
        };
        let (hover_cells, hover_layer, hover_is_erase) = if hover_editable {
            (
                self.editor.hovered_cells.clone(),
                self.editor.hovered_layer,
                self.editor.hovered_is_erase,
            )
        } else {
            (Vec::new(), None, false)
        };

        let (movie_pieces_grid, piece_grid_alpha) = if self.mode == AppMode::Movie
            && !self.movie.is_empty()
        {
            let vis = self
                .movie
                .evaluate_visibility(self.movie.playhead, &self.render_options);
            (vis.show_pieces_grid, vis.pieces_grid_alpha)
        } else {
            (false, 1.0)
        };
        let gen_pieces_grid = self.mode == AppMode::Generate
            && self.gen_show_pieces
            && self
                .puzzle
                .generated_solutions
                .get(self.selected_generated)
                .is_some();
        let piece_grid = if gen_pieces_grid {
            self.puzzle
                .generated_solutions
                .get(self.selected_generated)
                .map(|sol| {
                    extract_pieces_from_solution_oriented(sol, self.gen_options.no_overhang_only)
                })
                .filter(|ps| !ps.is_empty())
        } else if ((self.mode == AppMode::Solutions && self.show_pieces_grid)
            || movie_pieces_grid)
            && !self.puzzle.pieces.is_empty()
        {
            Some(self.puzzle.pieces.clone())
        } else {
            None
        };
        let custom_background = if self.mode == AppMode::Movie {
            self.movie.custom_bg.map(|[r, g, b]| {
                [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
            })
        } else {
            None
        };

        let voxel_colors = if matches!(opts.material, MaterialMode::RestrictionColors)
            && self.puzzle.has_color_constraints()
        {
            match self.mode {
                AppMode::Pieces => self.puzzle.aligned_piece_colors(self.selected_piece),
                AppMode::Result
                    if matches!(
                        self.result_target,
                        ResultEditTarget::Result | ResultEditTarget::Edge
                    ) =>
                {
                    self.puzzle.aligned_result_colors(grid.max)
                }
                AppMode::Solutions | AppMode::Movie => {
                    let active_sol = if self.mode == AppMode::Movie {
                        self.active_movie_solution()
                    } else {
                        self.puzzle.solutions.get(self.selected_solution)
                    };
                    active_sol.and_then(|sol| self.solution_constraint_colors(sol))
                }
                _ => None,
            }
        } else {
            None
        };
        let color_palette = if voxel_colors.is_some() {
            self.puzzle.color_palette.clone()
        } else {
            Vec::new()
        };

        let must_fill_mask = if opts.show_inside_amount > 0.005
            && matches!(
                self.mode,
                AppMode::Solutions | AppMode::Movie | AppMode::Generate | AppMode::Result
            )
            && grid.max.x > 0
            && grid.max.y > 0
            && grid.max.z > 0
        {
            let base_edge = if self.puzzle.edge_edited {
                self.puzzle.edge.clone()
            } else {
                self.puzzle
                    .effective_result_without_cage()
                    .default_edge_grid(false)
            };
            let aligned = if base_edge.max == grid.max {
                base_edge
            } else {
                base_edge.resized(grid.max)
            };
            (aligned.count_nonzero() > 0).then_some(aligned)
        } else {
            None
        };

        RenderSceneData {
            grid,
            result_overlay,
            cage: cage_overlay,
            piece_offsets: offsets,
            piece_opacity: opacity,
            cage_opacity,
            hover_cells,
            hover_layer,
            hover_is_erase,
            piece_grid,
            piece_grid_alpha: if gen_pieces_grid
                || (self.mode == AppMode::Solutions && self.show_pieces_grid)
            {
                1.0
            } else {
                piece_grid_alpha
            },
            light_background: !self.last_dark_mode,
            custom_background,
            voxel_colors,
            color_palette,
            must_fill_mask,
            options: opts,
        }
    }

    fn solution_constraint_colors(&self, sol: &PuzzleSolution) -> Option<VoxelGrid> {
        if !self.puzzle.has_color_constraints() {
            return None;
        }
        if !sol.has_placement_metadata() {
            return self.puzzle.aligned_result_colors(sol.grid.max);
        }
        let mut out = VoxelGrid::new(sol.grid.max);
        let mut any = false;
        for (p_idx, pl) in sol.placements.iter().enumerate() {
            if pl.rotation == 255 {
                continue;
            }
            let Some(pc_grid) = self.puzzle.aligned_piece_colors(p_idx) else {
                continue;
            };
            let rot_colors = if pl.rotation == 0 {
                pc_grid
            } else {
                pc_grid.rotated(pl.rotation)
            };
            let origin = xyz_from_offset(sol.grid.max, pl.offset as usize);
            for z in 0..rot_colors.max.z {
                for y in 0..rot_colors.max.y {
                    for x in 0..rot_colors.max.x {
                        let c = rot_colors.get(x, y, z);
                        if c != 0 {
                            out.set(origin.x + x, origin.y + y, origin.z + z, c);
                            any = true;
                        }
                    }
                }
            }
        }
        if any {
            Some(out)
        } else {
            self.puzzle.aligned_result_colors(sol.grid.max)
        }
    }

    fn capture_snapshot(&self) -> EditorSnapshot {
        EditorSnapshot {
            pieces: self.puzzle.pieces.clone(),
            piece_names: self.puzzle.piece_names.clone(),
            piece_groups: self.puzzle.piece_groups.clone(),
            piece_weights: self.puzzle.piece_weights.clone(),
            result: self.puzzle.result.clone(),
            edge: self.puzzle.edge.clone(),
            edge_edited: self.puzzle.edge_edited,
            cage: self.puzzle.cage.clone(),
            color_palette: self.puzzle.color_palette.clone(),
            color_rules: self.puzzle.color_rules.clone(),
            result_colors: self.puzzle.result_colors.clone(),
            piece_colors: self.puzzle.piece_colors.clone(),
            placement_volumes: self.puzzle.placement_volumes.clone(),
            selected_piece: self.selected_piece,
            selected_placement: self.selected_placement,
            mode: self.mode,
            result_target: self.result_target,
        }
    }

    fn push_snapshot(&mut self, snap: EditorSnapshot) {
        if self.undo_stack.len() >= MAX_UNDO_STEPS {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(snap);
        self.redo_stack.clear();
        self.mark_web_autosave_dirty(false);
    }

    fn commit_editor_undo(&mut self, slot: UndoSlot) {
        let old_colors = self.editor.take_pending_undo_colors();
        if let Some(old_grid) = self.editor.take_pending_undo() {
            let mut snap = self.capture_snapshot();
            match slot {
                UndoSlot::Piece(idx) => {
                    if let Some(g) = snap.pieces.get_mut(idx) {
                        *g = old_grid;
                    }
                    if let Some(oc) = old_colors {
                        if snap.piece_colors.len() <= idx {
                            snap.piece_colors.resize(idx + 1, VoxelGrid::default());
                        }
                        snap.piece_colors[idx] = oc;
                    }
                    snap.mode = AppMode::Pieces;
                    snap.selected_piece = idx;
                }
                UndoSlot::Result => {
                    snap.result = old_grid;
                    if let Some(oc) = old_colors {
                        snap.result_colors = oc;
                    }
                    snap.mode = AppMode::Result;
                    snap.result_target = ResultEditTarget::Result;
                }
                UndoSlot::Edge { prev_edited } => {
                    snap.edge = old_grid;
                    snap.edge_edited = prev_edited;
                    if let Some(oc) = old_colors {
                        snap.result_colors = oc;
                    }
                    snap.mode = AppMode::Result;
                    snap.result_target = ResultEditTarget::Edge;
                }
                UndoSlot::Cage => {
                    snap.cage = old_grid;
                    snap.mode = AppMode::Result;
                    snap.result_target = ResultEditTarget::Cage;
                }
                UndoSlot::Placement(idx) => {
                    if let Some(g) = snap.placement_volumes.get_mut(idx) {
                        *g = old_grid;
                    }
                    snap.mode = AppMode::Placements;
                    snap.selected_placement = idx;
                }
            }
            self.push_snapshot(snap);
        }
    }

    fn restore_snapshot(&mut self, snap: EditorSnapshot) {
        self.puzzle.pieces = snap.pieces;
        self.puzzle.piece_names = snap.piece_names;
        self.puzzle.piece_groups = snap.piece_groups;
        self.puzzle.piece_weights = snap.piece_weights;
        self.puzzle.result = snap.result;
        self.puzzle.edge = snap.edge;
        self.puzzle.edge_edited = snap.edge_edited;
        self.puzzle.cage = snap.cage;
        self.puzzle.color_palette = snap.color_palette;
        self.puzzle.color_rules = snap.color_rules;
        self.puzzle.result_colors = snap.result_colors;
        self.puzzle.piece_colors = snap.piece_colors;
        self.puzzle.placement_volumes = snap.placement_volumes;
        self.selected_piece = snap
            .selected_piece
            .min(self.puzzle.pieces.len().saturating_sub(1));
        self.selected_placement = snap
            .selected_placement
            .min(self.puzzle.placement_volumes.len().saturating_sub(1));
        self.mode = snap.mode;
        self.result_target = snap.result_target;
        let max_z = match self.mode {
            AppMode::Pieces => self
                .puzzle
                .pieces
                .get(self.selected_piece)
                .map_or(1, |g| g.max.z),
            AppMode::Placements => self
                .puzzle
                .placement_volumes
                .get(self.selected_placement)
                .map_or(self.puzzle.result.max.z, |g| g.max.z),
            AppMode::Result => match self.result_target {
                ResultEditTarget::Result => self.puzzle.result.max.z,
                ResultEditTarget::Edge => self.puzzle.edge.max.z,
                ResultEditTarget::Cage => self.puzzle.cage.max.z.max(self.puzzle.result.max.z),
            },
            _ => self.puzzle.result.max.z,
        };
        if max_z > 0 {
            self.editor.z_layer = self.editor.z_layer.min(max_z - 1);
        }
        self.editor.reset_stroke_state();
    }

    fn clear_history(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.movie_undo_stack.clear();
        self.movie_redo_stack.clear();
        self.movie_last_snapshot = None;
        self.editor.reset_stroke_state();
    }

    fn record_movie_undo_if_changed(&mut self, ctx: &egui::Context) {
        if self.mode != AppMode::Movie || self.movie.is_empty() {
            return;
        }
        let pointer_down = ctx.input(|i| i.pointer.any_down());
        if pointer_down || self.movie.is_dragging() {
            return;
        }
        let cur = self.movie.to_saved_data();
        match &self.movie_last_snapshot {
            Some(last) if *last != cur => {
                if self.movie_undo_stack.len() >= MAX_UNDO_STEPS {
                    self.movie_undo_stack.remove(0);
                }
                self.movie_undo_stack.push(last.clone());
                self.movie_redo_stack.clear();
                self.movie_last_snapshot = Some(cur);
            }
            None => {
                self.movie_last_snapshot = Some(cur);
            }
            _ => {}
        }
    }

    fn can_undo_active(&self) -> bool {
        if self.mode == AppMode::Movie {
            return !self.movie_undo_stack.is_empty();
        }
        let locked = self.puzzle.solve_analyzed
            && !matches!(self.mode, AppMode::Placements | AppMode::Pieces);
        !locked && !self.undo_stack.is_empty()
    }

    fn can_redo_active(&self) -> bool {
        if self.mode == AppMode::Movie {
            return !self.movie_redo_stack.is_empty();
        }
        let locked = self.puzzle.solve_analyzed
            && !matches!(self.mode, AppMode::Placements | AppMode::Pieces);
        !locked && !self.redo_stack.is_empty()
    }

    fn apply_undo_active(&mut self) {
        if self.mode == AppMode::Movie {
            if let Some(prev) = self.movie_undo_stack.pop() {
                let current = self.movie.to_saved_data();
                self.movie_redo_stack.push(current);
                let prev_ph = self.movie.playhead;
                let sol_idx = self
                    .movie
                    .source_solution_idx
                    .unwrap_or(self.selected_solution);
                self.movie.load_from_saved(sol_idx, &prev);
                self.movie.playhead = prev_ph.clamp(0.0, self.movie.duration);
                self.movie.apply_camera_to(&mut self.camera);
                self.movie_last_snapshot = Some(self.movie.to_saved_data());
                self.mark_web_autosave_dirty(false);
                self.status_message =
                    format!("Movie Undo ({} remaining)", self.movie_undo_stack.len());
            }
            return;
        }
        if self.puzzle.solve_analyzed
            && !matches!(self.mode, AppMode::Placements | AppMode::Pieces)
        {
            return;
        }
        if let Some(prev) = self.undo_stack.pop() {
            let current = self.capture_snapshot();
            self.redo_stack.push(current);
            self.restore_snapshot(prev);
            self.mark_web_autosave_dirty(false);
            self.status_message = format!("Undo ({} remaining)", self.undo_stack.len());
        }
    }

    fn apply_redo_active(&mut self) {
        if self.mode == AppMode::Movie {
            if let Some(next) = self.movie_redo_stack.pop() {
                let current = self.movie.to_saved_data();
                self.movie_undo_stack.push(current);
                let prev_ph = self.movie.playhead;
                let sol_idx = self
                    .movie
                    .source_solution_idx
                    .unwrap_or(self.selected_solution);
                self.movie.load_from_saved(sol_idx, &next);
                self.movie.playhead = prev_ph.clamp(0.0, self.movie.duration);
                self.movie.apply_camera_to(&mut self.camera);
                self.movie_last_snapshot = Some(self.movie.to_saved_data());
                self.mark_web_autosave_dirty(false);
                self.status_message =
                    format!("Movie Redo ({} remaining)", self.movie_redo_stack.len());
            }
            return;
        }
        if self.puzzle.solve_analyzed
            && !matches!(self.mode, AppMode::Placements | AppMode::Pieces)
        {
            return;
        }
        if let Some(next) = self.redo_stack.pop() {
            let current = self.capture_snapshot();
            self.undo_stack.push(current);
            self.restore_snapshot(next);
            self.mark_web_autosave_dirty(false);
            self.status_message = format!("Redo ({} remaining)", self.redo_stack.len());
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn open_download_page(&self, ctx: &egui::Context) {
        ctx.open_url(egui::OpenUrl::new_tab("./download.html"));
    }

    fn show_top_bars(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::Panel::top("menu_bar").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui.button("New").clicked() {
                        self.request_open_action(PendingOpenAction::NewEmpty);
                        ui.close();
                    }
                    if ui.button("Open .puz…").clicked() {
                        self.files.open_puz(&ctx);
                        ui.close();
                    }
                    if ui.button("Puzzle Library…  (Ctrl+L)").clicked() {
                        self.show_library = true;
                        ui.close();
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    if ui.button("Batch Import…").clicked() {
                        self.batch_import.open_dialog();
                        ui.close();
                    }
                    if ui.button("Save  (Ctrl+S)").clicked() {
                        self.save_puzzle(&ctx);
                        ui.close();
                    }
                    if ui.button("Save As…").clicked() {
                        self.save_puzzle_as(&ctx);
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Import BurrTools (.xmpuzzle)…").clicked() {
                        self.files.open_burrtools(&ctx);
                        ui.close();
                    }
                    if ui.button("Export BurrTools (.xmpuzzle)…").clicked() {
                        self.open_burrtools_export_dialog();
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button("Open Solution URL…")
                        .on_hover_text("Load a puzzle from a shared puzzle.kmn.info?puzzle=... link")
                        .clicked()
                    {
                        self.open_solution_url_dialog();
                        ui.close();
                    }
                    let can_share_url = self.active_shareable_solution().is_some();
                    if ui
                        .add_enabled(can_share_url, egui::Button::new("Share Solution URL…"))
                        .on_hover_text("Export the current solution as a compact shareable URL")
                        .on_disabled_hover_text("Solve or generate a puzzle first to share its solution URL")
                        .clicked()
                    {
                        self.open_share_url_dialog();
                        ui.close();
                    }
                    if ui
                        .button("Submit to Puzzle Will Be Played…")
                        .on_hover_text("Export a BurrTools .xmpuzzle and pre-filled submission email for puzzlewillbeplayed.com")
                        .clicked()
                    {
                        self.open_pwbp_submit_dialog();
                        ui.close();
                    }
                    ui.separator();
                    ui.menu_button("Samples", |ui| {
                        for sample in SAMPLE_PUZZLES {
                            if ui.button(sample.name).clicked() {
                                self.request_open_action(PendingOpenAction::Sample {
                                    filename: sample.filename.to_string(),
                                    bytes: sample.bytes,
                                    mobile_hide_view: false,
                                });
                                ui.close();
                            }
                        }
                    });
                    #[cfg(target_arch = "wasm32")]
                    {
                        ui.separator();
                        if ui.button("Download Desktop App…").clicked() {
                            self.open_download_page(&ctx);
                            ui.close();
                        }
                    }
                });

                ui.menu_button("Edit", |ui| {
                    let can_undo = self.can_undo_active();
                    if ui
                        .add_enabled(can_undo, egui::Button::new("Undo  (Ctrl+Z)"))
                        .clicked()
                    {
                        self.apply_undo_active();
                        ui.close();
                    }
                    let can_redo = self.can_redo_active();
                    if ui
                        .add_enabled(can_redo, egui::Button::new("Redo  (Ctrl+Y)"))
                        .clicked()
                    {
                        self.apply_redo_active();
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Puzzle Info…").clicked() {
                        self.info_draft = self.puzzle.info.join("\n");
                        self.show_info_window = true;
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Preferences…").clicked() {
                        self.open_preferences();
                        ui.close();
                    }
                });

                ui.menu_button("View", |ui| {
                    ui.selectable_value(&mut self.mode, AppMode::Result, "Result");
                    ui.selectable_value(&mut self.mode, AppMode::Placements, "Placements");
                    ui.selectable_value(&mut self.mode, AppMode::Generate, "Generate");
                    ui.selectable_value(&mut self.mode, AppMode::Pieces, "Pieces");
                    ui.selectable_value(&mut self.mode, AppMode::Solutions, "Solutions");
                    ui.selectable_value(&mut self.mode, AppMode::Movie, "Movie");
                    ui.selectable_value(&mut self.mode, AppMode::Maker, "Maker");
                    ui.separator();
                    ui.checkbox(&mut self.show_view_panel, "View Settings Panel");
                    if ui.button("Reset Camera").clicked() {
                        let scene = self.build_scene();
                        self.camera.reset_for_grid(&scene.grid);
                        ui.close();
                    }
                    if ui.button("Solve Engine Log…").clicked() {
                        self.show_log_window = true;
                        ui.close();
                    }
                });

                ui.menu_button("Help", |ui| {
                    #[cfg(target_arch = "wasm32")]
                    {
                        if ui.button("Download Desktop App…").clicked() {
                            self.open_download_page(&ctx);
                            ui.close();
                        }
                        ui.separator();
                    }
                    if ui.button("About PuzzleSolver 3D…").clicked() {
                        self.show_about_window = true;
                        ui.close();
                    }
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let ver_label = format!("v{}", env!("CARGO_PKG_VERSION"));
                    #[cfg(target_arch = "wasm32")]
                    let release_url = "./release-notes.html";
                    #[cfg(not(target_arch = "wasm32"))]
                    let release_url = "https://puzzle.kmn.info/release-notes.html";
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(&ver_label)
                                    .small()
                                    .color(UiPalette::from_ui(ui).text_muted),
                            )
                            .frame(false),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Open release notes")
                        .clicked()
                    {
                        ctx.open_url(egui::OpenUrl::new_tab(release_url));
                    }
                });
            });
        });

        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                if toolbar_icon_button(
                    ui,
                    ToolbarIcon::Result,
                    "Result",
                    self.mode == AppMode::Result,
                    true,
                )
                .on_hover_text("Define the target shape, required voxels (Must contain), and optional Cage")
                .clicked()
                {
                    self.mode = AppMode::Result;
                }
                if toolbar_icon_button(
                    ui,
                    ToolbarIcon::Placements,
                    "Placements",
                    self.mode == AppMode::Placements,
                    true,
                )
                .on_hover_text("Define where each piece may sit inside the Result (for generating or restricting solves)")
                .clicked()
                {
                    self.mode = AppMode::Placements;
                }
                if toolbar_icon_button(
                    ui,
                    ToolbarIcon::Generate,
                    "Generate",
                    self.mode == AppMode::Generate,
                    true,
                )
                .on_hover_text("Automatically design new interlocking puzzles inside your Placements")
                .clicked()
                {
                    self.mode = AppMode::Generate;
                }
                if toolbar_icon_button(
                    ui,
                    ToolbarIcon::Pieces,
                    "Pieces",
                    self.mode == AppMode::Pieces,
                    true,
                )
                .on_hover_text("Create and edit individual puzzle pieces")
                .clicked()
                {
                    self.mode = AppMode::Pieces;
                }
                if toolbar_icon_button(
                    ui,
                    ToolbarIcon::Solutions,
                    "Solutions",
                    self.mode == AppMode::Solutions,
                    true,
                )
                .on_hover_text("Solve assemblies, analyze disassembly, and step through solutions")
                .clicked()
                {
                    self.mode = AppMode::Solutions;
                }
                if toolbar_icon_button(
                    ui,
                    ToolbarIcon::Movie,
                    "Movie",
                    self.mode == AppMode::Movie,
                    true,
                )
                .on_hover_text("Animate camera & disassembly keyframes and export videos")
                .clicked()
                {
                    self.mode = AppMode::Movie;
                    self.ensure_movie_populated();
                }
                if toolbar_icon_button(
                    ui,
                    ToolbarIcon::Maker,
                    "Maker",
                    self.mode == AppMode::Maker,
                    true,
                )
                .on_hover_text("Woodworking cut sheets, watertight 3D printing STL export, and Blender / Unreal Engine glTF export with animation")
                .clicked()
                {
                    self.mode = AppMode::Maker;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    #[cfg(target_arch = "wasm32")]
                    if toolbar_icon_button(ui, ToolbarIcon::Download, "Download", false, true)
                        .on_hover_text("Download the native desktop app for Windows, macOS (Apple Silicon / Intel), or Linux")
                        .clicked()
                    {
                        self.open_download_page(&ctx);
                    }
                    if toolbar_icon_button(ui, ToolbarIcon::Info, "Info", false, true)
                        .on_hover_text("View or edit puzzle notes and description")
                        .clicked()
                    {
                        self.info_draft = self.puzzle.info.join("\n");
                        self.show_info_window = true;
                    }
                    let can_redo = self.can_redo_active();
                    let redo_tip =
                        format!("Redo ({})  [Ctrl+Shift+Z / Ctrl+Y]", self.redo_stack.len());
                    if toolbar_icon_button(ui, ToolbarIcon::Redo, "Redo", false, can_redo)
                        .on_hover_text(redo_tip)
                        .clicked()
                    {
                        self.apply_redo_active();
                    }
                    let can_undo = self.can_undo_active();
                    let undo_tip = format!("Undo ({})  [Ctrl+Z]", self.undo_stack.len());
                    if toolbar_icon_button(ui, ToolbarIcon::Undo, "Undo", false, can_undo)
                        .on_hover_text(undo_tip)
                        .clicked()
                    {
                        self.apply_undo_active();
                    }
                    ui.separator();
                    ui.weak(&self.puzzle_name);
                });
            });
        });

        egui::Panel::bottom("status_bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(&self.status_message);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak("Drag .puz or .xmpuzzle file to open  •  LMB: orbit  RMB/Shift: pan  Wheel: zoom  Dbl-click: reset");
                });
            });
        });
    }

    fn has_open_modal_dialog(&self) -> bool {
        let native_modal = {
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.batch_import.open || self.pending_autosave_recovery.is_some()
            }
            #[cfg(target_arch = "wasm32")]
            {
                false
            }
        };
        native_modal
            || self.show_library
            || self.show_shape_gallery
            || self.show_info_window
            || self.show_log_window
            || self.show_about_window
            || self.show_resize_window
            || self.show_preferences
            || self.show_movie_rebuild
            || self.movie_note_dialog_idx.is_some()
            || self.show_movie_export
            || self.burrtools_import_dialog.is_some()
            || self.burrtools_export_dialog.is_some()
            || self.show_share_url_dialog
            || self.show_open_url_dialog
            || self.show_pwbp_submit_dialog
            || self.pending_open_action.is_some()
    }

    fn show_pieces_panel(&mut self, ui: &mut egui::Ui) {
        let is_mobile = ui.ctx().content_rect().width() < MOBILE_BREAKPOINT;
        let editable = true;
        let gap = if is_mobile { 6.0 } else { 5.0 };
        let avail_w = ui.available_width().max(180.0);
        let action_w = ((avail_w - gap * 2.0) / 3.0).floor().max(56.0);
        let action_sz = Vec2::new(action_w, if is_mobile { 38.0 } else { 26.0 });

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if icon_label_button(
                ui,
                self.icons.piece_new.as_ref(),
                "New",
                action_sz,
                editable && self.puzzle.pieces.len() < MAX_PIECES,
            )
            .on_hover_text("Create a new piece")
            .clicked()
            {
                self.push_snapshot(self.capture_snapshot());
                let color = (self.puzzle.pieces.len() + 1) as u8;
                let mut g = VoxelGrid::new(Int3D::new(6, 6, 6));
                g.set(0, 0, 0, color);
                self.puzzle.pieces.push(g);
                self.puzzle.piece_names.resize(self.puzzle.pieces.len(), String::new());
                self.selected_piece = self.puzzle.pieces.len() - 1;
            }
            if icon_label_button(
                ui,
                self.icons.piece_copy.as_ref(),
                "Copy",
                action_sz,
                editable
                    && !self.puzzle.pieces.is_empty()
                    && self.puzzle.pieces.len() < MAX_PIECES,
            )
            .on_hover_text("Duplicate selected piece")
            .clicked()
            {
                self.push_snapshot(self.capture_snapshot());
                let mut clone = self.puzzle.pieces[self.selected_piece].clone();
                let new_color = (self.puzzle.pieces.len() + 1) as u8;
                clone.force_color(new_color);
                let orig_name = self.puzzle.piece_name(self.selected_piece).to_string();
                let orig_grp = self.puzzle.piece_group(self.selected_piece);
                let orig_wt = self.puzzle.piece_weight(self.selected_piece);
                let orig_colors = self.puzzle.piece_colors.get(self.selected_piece).cloned();
                self.puzzle.pieces.push(clone);
                let new_idx = self.puzzle.pieces.len() - 1;
                if let Some(oc) = orig_colors {
                    if oc.count_nonzero() > 0 {
                        if self.puzzle.piece_colors.len() <= new_idx {
                            self.puzzle.piece_colors.resize(new_idx + 1, VoxelGrid::default());
                        }
                        self.puzzle.piece_colors[new_idx] = oc;
                    }
                }
                if !orig_name.is_empty() {
                    self.puzzle.set_piece_name(new_idx, orig_name);
                }
                if orig_grp != 0 {
                    self.puzzle.set_piece_group(new_idx, orig_grp);
                }
                if orig_wt != 1 {
                    self.puzzle.set_piece_weight(new_idx, orig_wt);
                }
                self.selected_piece = new_idx;
            }
            if icon_label_button(
                ui,
                self.icons.piece_delete.as_ref(),
                "Delete",
                action_sz,
                editable && !self.puzzle.pieces.is_empty(),
            )
            .on_hover_text("Delete selected piece")
            .clicked()
            {
                self.push_snapshot(self.capture_snapshot());
                self.puzzle.pieces.remove(self.selected_piece);
                if self.selected_piece < self.puzzle.piece_names.len() {
                    self.puzzle.piece_names.remove(self.selected_piece);
                }
                if self.selected_piece < self.puzzle.piece_groups.len() {
                    self.puzzle.piece_groups.remove(self.selected_piece);
                }
                if self.selected_piece < self.puzzle.piece_weights.len() {
                    self.puzzle.piece_weights.remove(self.selected_piece);
                }
                if self.selected_piece < self.puzzle.piece_colors.len() {
                    self.puzzle.piece_colors.remove(self.selected_piece);
                }
                self.puzzle.sync_piece_metadata();
                for (i, p) in self.puzzle.pieces.iter_mut().enumerate() {
                    p.force_color((i + 1) as u8);
                }
                if self.selected_piece >= self.puzzle.pieces.len() && self.selected_piece > 0 {
                    self.selected_piece -= 1;
                }
            }
        });

        ui.add_space(4.0);

        // Fixed-size, aligned piece selector grid (never shifts or resizes on hover).
        let cols = 3usize;
        let cell_h = if is_mobile { 36.0 } else { 26.0 };
        let piece_count = self.puzzle.pieces.len();
        let mut scroll_to_piece = false;
        if piece_count > 1
            && !self.has_open_modal_dialog()
            && !ui.ctx().egui_wants_keyboard_input()
        {
            let cur = self.selected_piece.min(piece_count - 1);
            let last = piece_count - 1;
            let next: Option<usize> = ui.ctx().input(|i| {
                if i.key_pressed(egui::Key::ArrowRight) {
                    Some((cur + 1).min(last))
                } else if i.key_pressed(egui::Key::ArrowLeft) {
                    Some(cur.saturating_sub(1))
                } else if i.key_pressed(egui::Key::ArrowDown) {
                    Some((cur + cols).min(last))
                } else if i.key_pressed(egui::Key::ArrowUp) {
                    Some(cur.saturating_sub(cols))
                } else if i.key_pressed(egui::Key::Home) {
                    Some(0)
                } else if i.key_pressed(egui::Key::End) {
                    Some(last)
                } else {
                    None
                }
            });
            if let Some(n) = next {
                if n != self.selected_piece {
                    self.selected_piece = n;
                    scroll_to_piece = true;
                }
            }
        }
        egui::ScrollArea::vertical()
            .id_salt("piece_list")
            .max_height(148.0)
            .show(ui, |ui| {
                let grid_w = ui.available_width().max(180.0);
                let cell_w = ((grid_w - gap * (cols - 1) as f32) / cols as f32)
                    .floor()
                    .max(52.0);
                let mut clicked_piece = None;

                for row_start in (0..piece_count).step_by(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        let row_end = (row_start + cols).min(piece_count);
                        for i in row_start..row_end {
                            let piece = &self.puzzle.pieces[i];
                            let color = piece_color((i + 1) as u8);
                            let selected = i == self.selected_piece;
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(cell_w, cell_h), Sense::click());

                            let pal = UiPalette::from_ui(ui);
                            let p = ui.painter();
                            p.rect_filled(rect, 3.0, color);
                            if resp.hovered() && !selected {
                                p.rect_filled(rect, 3.0, pal.swatch_hover_overlay);
                            }
                            let stroke = if selected {
                                Stroke::new(2.0, pal.swatch_selected_stroke)
                            } else if resp.hovered() {
                                Stroke::new(1.5, pal.swatch_hover_stroke)
                            } else {
                                Stroke::new(1.0, pal.swatch_idle_stroke)
                            };
                            p.rect_stroke(rect, 3.0, stroke, StrokeKind::Inside);

                            let fg = contrast_text(color);
                            let font = egui::TextStyle::Button.resolve(ui.style());
                            let grp = self.puzzle.piece_group(i);
                            let chip_label = if grp != 0 {
                                format!("#{} G{grp}", i + 1)
                            } else {
                                format!("#{}", i + 1)
                            };
                            p.text(
                                egui::Pos2::new(rect.left() + 7.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                chip_label,
                                font.clone(),
                                fg,
                            );
                            let count_font = egui::FontId::proportional((font.size - 1.5).max(10.0));
                            p.text(
                                egui::Pos2::new(rect.right() - 6.0, rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                format!("({})", piece.count_nonzero()),
                                count_font,
                                fg.linear_multiply(0.88),
                            );

                            let tip = if grp != 0 {
                                format!(
                                    "{} — Group {grp} ({} voxels)",
                                    self.puzzle.piece_display_label(i),
                                    piece.count_nonzero()
                                )
                            } else {
                                format!(
                                    "{} ({} voxels)",
                                    self.puzzle.piece_display_label(i),
                                    piece.count_nonzero()
                                )
                            };
                            let resp = resp.on_hover_text(tip);
                            if selected && scroll_to_piece {
                                resp.scroll_to_me(Some(egui::Align::Center));
                            }
                            if resp.clicked() {
                                clicked_piece = Some(i);
                            }
                        }
                    });
                    ui.add_space(4.0);
                }

                if let Some(idx) = clicked_piece {
                    self.selected_piece = idx;
                }
            });

        ui.separator();

        let idx = self.selected_piece;
        if idx < self.puzzle.pieces.len() {
            let mut name_buf = self.puzzle.piece_name(idx).to_string();
            let mut grp_val = self.puzzle.piece_group(idx);
            let mut wt_val = self.puzzle.piece_weight(idx);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.horizontal(|ui| {
                    info_icon(ui, INFO_PIECE_NAME);
                    ui.label("Name").on_hover_text(INFO_PIECE_NAME);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut name_buf)
                                .desired_width(ui.available_width().max(90.0))
                                .hint_text("Optional"),
                        );
                        if resp.changed() {
                            self.puzzle.set_piece_name(idx, name_buf);
                        }
                    });
                });
                ui.horizontal(|ui| {
                    info_icon(ui, INFO_PIECE_GROUP);
                    ui.label("Group").on_hover_text(INFO_PIECE_GROUP);
                    let grp_text = if grp_val == 0 {
                        "–".to_string()
                    } else {
                        format!("G{grp_val}")
                    };
                    egui::ComboBox::from_id_salt("piece_disasm_group")
                        .width(48.0)
                        .selected_text(grp_text)
                        .show_ui(ui, |ui| {
                            if ui.selectable_value(&mut grp_val, 0, "–").changed() {
                                self.puzzle.set_piece_group(idx, 0);
                            }
                            for g in 1..=8u16 {
                                if ui
                                    .selectable_value(&mut grp_val, g, format!("G{g}"))
                                    .changed()
                                {
                                    self.puzzle.set_piece_group(idx, g);
                                }
                            }
                        });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(egui::DragValue::new(&mut wt_val).range(1..=100))
                            .on_hover_text("Drag or type piece weight (1–100)")
                            .changed()
                        {
                            self.puzzle.set_piece_weight(idx, wt_val);
                        }
                        ui.label("Weight").on_hover_text(INFO_PIECE_WEIGHT);
                        info_icon(ui, INFO_PIECE_WEIGHT);
                    });
                });
            });
            ui.add_space(2.0);
        }
        if idx < self.puzzle.pieces.len() {
            let color = (idx + 1) as u8;
            let has_colors = self.puzzle.has_color_constraints();
            if has_colors {
                self.show_color_brush_bar(ui, editable, is_mobile);
                ui.add_space(3.0);
                self.puzzle.ensure_piece_colors_mut(idx);
                let paint_c = self
                    .active_constraint_color
                    .min(self.puzzle.color_palette.len() as u8);
                let palette = &self.puzzle.color_palette;
                let piece = &mut self.puzzle.pieces[idx];
                let p_colors = &mut self.puzzle.piece_colors[idx];
                self.editor.show_with_options(
                    ui,
                    &self.icons,
                    piece,
                    color,
                    editable,
                    true,
                    None,
                    None,
                    Some(ColorPaintContext {
                        colors: p_colors,
                        palette,
                        paint_color: paint_c,
                        show_constraint_colors: true,
                        color_only: false,
                    }),
                );
            } else {
                let piece = &mut self.puzzle.pieces[idx];
                self.editor
                    .show(ui, &self.icons, piece, color, editable, true, None);
            }
            self.commit_editor_undo(UndoSlot::Piece(idx));
            if is_mobile && editable {
                self.show_mobile_undo_redo_row(ui);
            }
        } else {
            ui.weak("Click 'New' to add a piece.");
        }
    }

    fn show_mobile_undo_redo_row(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        let gap = 6.0;
        let bw = ((ui.available_width() - gap) / 2.0).floor().max(80.0);
        let bh = 38.0;
        let can_undo = self.can_undo_active();
        let can_redo = self.can_redo_active();
        let undo_label = if self.undo_stack.is_empty() {
            "Undo".to_string()
        } else {
            format!("Undo ({})", self.undo_stack.len())
        };
        let redo_label = if self.redo_stack.is_empty() {
            "Redo".to_string()
        } else {
            format!("Redo ({})", self.redo_stack.len())
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if ui
                .add_enabled(can_undo, egui::Button::new(undo_label).min_size(Vec2::new(bw, bh)))
                .on_hover_text("Undo the last edit")
                .clicked()
            {
                self.apply_undo_active();
            }
            if ui
                .add_enabled(can_redo, egui::Button::new(redo_label).min_size(Vec2::new(bw, bh)))
                .on_hover_text("Redo the last undone edit")
                .clicked()
            {
                self.apply_redo_active();
            }
        });
    }

    fn show_placements_panel(&mut self, ui: &mut egui::Ui) {
        let is_mobile = ui.ctx().content_rect().width() < MOBILE_BREAKPOINT;
        let running = self.solver_runner.as_ref().is_some_and(|r| r.is_running());
        let editable = !running;
        let gap = if is_mobile { 6.0 } else { 5.0 };
        let avail_w = ui.available_width().max(180.0);
        let action_w = ((avail_w - gap * 2.0) / 3.0).floor().max(56.0);
        let action_sz = Vec2::new(action_w, if is_mobile { 38.0 } else { 26.0 });

        let target_max = if self.puzzle.result.max.x > 0
            && self.puzzle.result.max.y > 0
            && self.puzzle.result.max.z > 0
        {
            self.puzzle.result.max
        } else {
            Int3D::new(6, 6, 6)
        };

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if icon_label_button(
                ui,
                self.icons.piece_new.as_ref(),
                "New",
                action_sz,
                editable && self.puzzle.placement_volumes.len() < MAX_PIECES,
            )
            .on_hover_text("Create a new placement volume")
            .clicked()
            {
                self.push_snapshot(self.capture_snapshot());
                let g = VoxelGrid::new(target_max);
                self.puzzle.placement_volumes.push(g);
                self.selected_placement = self.puzzle.placement_volumes.len() - 1;
            }
            if icon_label_button(
                ui,
                self.icons.piece_copy.as_ref(),
                "Copy",
                action_sz,
                editable
                    && !self.puzzle.placement_volumes.is_empty()
                    && self.puzzle.placement_volumes.len() < MAX_PIECES,
            )
            .on_hover_text("Duplicate selected placement volume")
            .clicked()
            {
                self.push_snapshot(self.capture_snapshot());
                let mut clone = self.puzzle.placement_volumes[self.selected_placement].clone();
                let new_color = (self.puzzle.placement_volumes.len() + 1) as u8;
                clone.force_color(new_color);
                self.puzzle.placement_volumes.push(clone);
                self.selected_placement = self.puzzle.placement_volumes.len() - 1;
            }
            if icon_label_button(
                ui,
                self.icons.piece_delete.as_ref(),
                "Delete",
                action_sz,
                editable && !self.puzzle.placement_volumes.is_empty(),
            )
            .on_hover_text("Delete selected placement volume")
            .clicked()
            {
                self.push_snapshot(self.capture_snapshot());
                self.puzzle.placement_volumes.remove(self.selected_placement);
                for (i, pv) in self.puzzle.placement_volumes.iter_mut().enumerate() {
                    pv.force_color((i + 1) as u8);
                }
                if self.selected_placement >= self.puzzle.placement_volumes.len()
                    && self.selected_placement > 0
                {
                    self.selected_placement -= 1;
                }
            }
        });

        ui.add_space(4.0);
        let cur_sol_grid = self.current_solution_grid().cloned();
        let has_sol = cur_sol_grid.is_some();
        let gen_w = ((avail_w - gap * 2.0) / 3.0).floor().max(56.0);
        let gen_h = if is_mobile { 36.0 } else { 26.0 };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if ui
                .add_enabled(
                    editable && has_sol,
                    egui::Button::new("From solution").min_size(Vec2::new(gen_w, gen_h)),
                )
                .on_hover_text(
                    "Extract one placement volume per piece using its exact voxels in the current solution",
                )
                .on_disabled_hover_text(
                    "Solve or generate a puzzle first to extract placements from a solution",
                )
                .clicked()
            {
                if let Some(ref grid) = cur_sol_grid {
                    let generated = self.puzzle.generate_placements_from_grid(grid, false);
                    if !generated.is_empty() {
                        self.push_snapshot(self.capture_snapshot());
                        self.puzzle.placement_volumes = generated;
                        self.selected_placement = 0;
                        self.status_message = format!(
                            "Extracted {} placement volumes from current solution",
                            self.puzzle.placement_volumes.len()
                        );
                    }
                }
            }
            if ui
                .add_enabled(
                    editable && has_sol,
                    egui::Button::new("From bounds").min_size(Vec2::new(gen_w, gen_h)),
                )
                .on_hover_text(
                    "Extract one placement volume per piece filled to its bounding box in the current solution (clipped to Result)",
                )
                .on_disabled_hover_text(
                    "Solve or generate a puzzle first to extract bounding-box placements",
                )
                .clicked()
            {
                if let Some(ref grid) = cur_sol_grid {
                    let generated = self.puzzle.generate_placements_from_grid(grid, true);
                    if !generated.is_empty() {
                        self.push_snapshot(self.capture_snapshot());
                        self.puzzle.placement_volumes = generated;
                        self.selected_placement = 0;
                        self.status_message = format!(
                            "Generated {} placement volumes from bounds",
                            self.puzzle.placement_volumes.len()
                        );
                    }
                }
            }
            let can_from_pieces = editable
                && !self.puzzle.pieces.is_empty()
                && self.puzzle.result.count_nonzero() > 0;
            if ui
                .add_enabled(
                    can_from_pieces,
                    egui::Button::new("From pieces").min_size(Vec2::new(gen_w, gen_h)),
                )
                .on_hover_text(
                    "Analyze all legal piece placements, group by bounding box, and OR their voxels together",
                )
                .on_disabled_hover_text(
                    "Define Pieces and Result first to compute placements from pieces",
                )
                .clicked()
            {
                match generate_placements_from_pieces(&self.puzzle) {
                    Ok(generated) if !generated.is_empty() => {
                        self.push_snapshot(self.capture_snapshot());
                        self.puzzle.placement_volumes = generated;
                        self.selected_placement = 0;
                        self.status_message = format!(
                            "Generated {} placement volumes from analyzed pieces",
                            self.puzzle.placement_volumes.len()
                        );
                    }
                    Ok(_) => {
                        self.status_message = "No legal piece placements found".to_string();
                    }
                    Err(err) => {
                        self.status_message = format!("Could not generate placements: {err}");
                    }
                }
            }
        });

        ui.add_space(4.0);
        let eff_res = self.puzzle.effective_result_without_cage();
        let has_result = eff_res.count_nonzero() > 0;
        let has_placements = !self.puzzle.placement_volumes.is_empty();
        let ext_w = ((avail_w - gap) / 2.0).floor().max(80.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if ui
                .add_enabled(
                    editable && has_result && has_placements,
                    egui::Button::new("Extend inside").min_size(Vec2::new(ext_w, gen_h)),
                )
                .on_hover_text(
                    "Add all interior Result voxels ('Can contain' and not 'Must contain', excluding cage) to the selected placement volume to allow irregular interlocking pieces",
                )
                .on_disabled_hover_text("Define a Result shape and at least one placement volume first")
                .clicked()
            {
                let edge = effective_edge_grid(&self.puzzle, &eff_res);
                let sel = self
                    .selected_placement
                    .min(self.puzzle.placement_volumes.len() - 1);
                let color = (sel + 1) as u8;
                let mut added = 0usize;
                let mut updated = if self.puzzle.placement_volumes[sel].max == eff_res.max {
                    self.puzzle.placement_volumes[sel].clone()
                } else {
                    self.puzzle.placement_volumes[sel].resized(eff_res.max)
                };
                for (i, (&rv, &ev)) in eff_res.data.iter().zip(edge.data.iter()).enumerate() {
                    if rv != 0 && ev == 0 && updated.data[i] == 0 {
                        updated.data[i] = color;
                        added += 1;
                    }
                }
                if added > 0 {
                    self.push_snapshot(self.capture_snapshot());
                    self.puzzle.placement_volumes[sel] = updated;
                    self.status_message = format!(
                        "Extended placement {} with {added} interior voxel(s)",
                        self.puzzle.piece_display_label(sel)
                    );
                } else {
                    self.status_message =
                        "Selected placement already covers all interior voxels".to_string();
                }
            }
            if ui
                .add_enabled(
                    editable && has_result && has_placements,
                    egui::Button::new("Extend all inside").min_size(Vec2::new(ext_w, gen_h)),
                )
                .on_hover_text(
                    "Add all interior Result voxels ('Can contain' and not 'Must contain', excluding cage) to every placement volume",
                )
                .on_disabled_hover_text("Define a Result shape and at least one placement volume first")
                .clicked()
            {
                let edge = effective_edge_grid(&self.puzzle, &eff_res);
                let mut total_added = 0usize;
                let mut next_pvs = Vec::with_capacity(self.puzzle.placement_volumes.len());
                for (pi, pv) in self.puzzle.placement_volumes.iter().enumerate() {
                    let color = (pi + 1) as u8;
                    let mut updated = if pv.max == eff_res.max {
                        pv.clone()
                    } else {
                        pv.resized(eff_res.max)
                    };
                    for (i, (&rv, &ev)) in eff_res.data.iter().zip(edge.data.iter()).enumerate() {
                        if rv != 0 && ev == 0 && updated.data[i] == 0 {
                            updated.data[i] = color;
                            total_added += 1;
                        }
                    }
                    next_pvs.push(updated);
                }
                if total_added > 0 {
                    self.push_snapshot(self.capture_snapshot());
                    self.puzzle.placement_volumes = next_pvs;
                    self.status_message = format!(
                        "Extended all {} placements with interior voxels ({total_added} voxels added)",
                        self.puzzle.placement_volumes.len()
                    );
                } else {
                    self.status_message =
                        "All placements already cover all interior voxels".to_string();
                }
            }
        });

        ui.add_space(4.0);

        let cols = 3usize;
        let cell_h = if is_mobile { 36.0 } else { 26.0 };
        let count = self.puzzle.placement_volumes.len();
        if count > 0 {
            if self.selected_placement >= count {
                self.selected_placement = count - 1;
            }
            let mut scroll_to_placement = false;
            if count > 1
                && !self.has_open_modal_dialog()
                && !ui.ctx().egui_wants_keyboard_input()
            {
                let cur = self.selected_placement;
                let last = count - 1;
                let next: Option<usize> = ui.ctx().input(|i| {
                    if i.key_pressed(egui::Key::ArrowRight) {
                        Some((cur + 1).min(last))
                    } else if i.key_pressed(egui::Key::ArrowLeft) {
                        Some(cur.saturating_sub(1))
                    } else if i.key_pressed(egui::Key::ArrowDown) {
                        Some((cur + cols).min(last))
                    } else if i.key_pressed(egui::Key::ArrowUp) {
                        Some(cur.saturating_sub(cols))
                    } else if i.key_pressed(egui::Key::Home) {
                        Some(0)
                    } else if i.key_pressed(egui::Key::End) {
                        Some(last)
                    } else {
                        None
                    }
                });
                if let Some(n) = next {
                    if n != self.selected_placement {
                        self.selected_placement = n;
                        scroll_to_placement = true;
                    }
                }
            }
            egui::ScrollArea::vertical()
                .id_salt("placement_list")
                .max_height(148.0)
                .show(ui, |ui| {
                    let grid_w = ui.available_width().max(180.0);
                    let cell_w = ((grid_w - gap * (cols - 1) as f32) / cols as f32)
                        .floor()
                        .max(52.0);
                    let mut clicked_slot = None;

                    for row_start in (0..count).step_by(cols) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            let row_end = (row_start + cols).min(count);
                            for i in row_start..row_end {
                                let pv = &self.puzzle.placement_volumes[i];
                                let color = piece_color((i + 1) as u8);
                                let selected = i == self.selected_placement;
                                let (rect, resp) = ui
                                    .allocate_exact_size(Vec2::new(cell_w, cell_h), Sense::click());

                                let pal = UiPalette::from_ui(ui);
                                let p = ui.painter();
                                p.rect_filled(rect, 3.0, color);
                                if resp.hovered() && !selected {
                                    p.rect_filled(rect, 3.0, pal.swatch_hover_overlay);
                                }
                                let stroke = if selected {
                                    Stroke::new(2.0, pal.swatch_selected_stroke)
                                } else if resp.hovered() {
                                    Stroke::new(1.5, pal.swatch_hover_stroke)
                                } else {
                                    Stroke::new(1.0, pal.swatch_idle_stroke)
                                };
                                p.rect_stroke(rect, 3.0, stroke, StrokeKind::Inside);

                                let fg = contrast_text(color);
                                let font = egui::TextStyle::Button.resolve(ui.style());
                                p.text(
                                    egui::Pos2::new(rect.left() + 7.0, rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    format!("P{}", i + 1),
                                    font.clone(),
                                    fg,
                                );
                                let count_font =
                                    egui::FontId::proportional((font.size - 1.5).max(10.0));
                                p.text(
                                    egui::Pos2::new(rect.right() - 6.0, rect.center().y),
                                    egui::Align2::RIGHT_CENTER,
                                    format!("({})", pv.count_nonzero()),
                                    count_font,
                                    fg.linear_multiply(0.88),
                                );

                                let resp = resp.on_hover_text(format!(
                                    "Placement P{} ({} voxels) — click to edit",
                                    i + 1,
                                    pv.count_nonzero()
                                ));
                                if selected && scroll_to_placement {
                                    resp.scroll_to_me(Some(egui::Align::Center));
                                }
                                if resp.clicked() {
                                    clicked_slot = Some(i);
                                }
                            }
                        });
                        ui.add_space(4.0);
                    }

                    if let Some(idx) = clicked_slot {
                        self.selected_placement = idx;
                    }
                });
        } else {
            ui.weak("Optional: add or generate placement volumes to restrict where pieces may sit inside Result.");
        }

        ui.separator();
        ui.weak(format!(
            "Dimensions locked to Result: {}×{}×{}",
            target_max.x, target_max.y, target_max.z
        ));

        let idx = self.selected_placement;
        let eff_result = (self.puzzle.result.max.x > 0
            && self.puzzle.result.max.y > 0
            && self.puzzle.result.max.z > 0)
            .then(|| self.puzzle.effective_result_without_cage());
        let cage_hint = self.puzzle.aligned_cage(target_max);
        if let Some(pv) = self.puzzle.placement_volumes.get_mut(idx) {
            if pv.max != target_max {
                *pv = pv.resized(target_max);
            }
            let color = (idx + 1) as u8;
            self.editor.show_with_hint(
                ui,
                &self.icons,
                pv,
                color,
                editable,
                false,
                eff_result.as_ref(),
                cage_hint.as_ref().map(|cg| (cg, CAGE_COLOR)),
            );
            self.commit_editor_undo(UndoSlot::Placement(idx));
            if is_mobile && editable {
                self.show_mobile_undo_redo_row(ui);
            }
        }
    }

    fn show_unlock_editor_button(&mut self, ui: &mut egui::Ui, is_mobile: bool) {
        let running = self.solver_runner.as_ref().is_some_and(|r| r.is_running());
        ui.add_space(6.0);
        let btn_sz = if is_mobile {
            Vec2::new(ui.available_width(), 40.0)
        } else {
            Vec2::new(ui.available_width().min(150.0), 26.0)
        };
        if ui
            .add_enabled(!running, egui::Button::new("Clear solutions").min_size(btn_sz))
            .on_hover_text("Clear saved solver results to unlock editing")
            .clicked()
        {
            self.clear_solutions();
        }
    }

    fn show_result_panel(&mut self, ui: &mut egui::Ui) {
        let is_mobile = ui.ctx().content_rect().width() < MOBILE_BREAKPOINT;
        let editable = !self.puzzle.solve_analyzed;

        let gap = 5.0;
        let bw = ((ui.available_width() - gap * 2.0) / 3.0).floor().max(64.0);
        let sz = Vec2::new(bw, if is_mobile { 38.0 } else { 28.0 });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if toggle_button(
                ui,
                "Can contain",
                sz,
                self.result_target == ResultEditTarget::Result,
                true,
            )
            .on_hover_text("Voxels that movable pieces may occupy")
            .clicked()
            {
                self.result_target = ResultEditTarget::Result;
            }
            if toggle_button(
                ui,
                "Must contain",
                sz,
                self.result_target == ResultEditTarget::Edge,
                true,
            )
            .on_hover_text(
                "Voxels that must be filled by movable pieces (defaults to the outer shell of the Result shape; clear to allow exterior holes)",
            )
            .clicked()
            {
                self.result_target = ResultEditTarget::Edge;
                if !self.puzzle.edge_edited {
                    self.puzzle.edge = self
                        .puzzle
                        .effective_result_without_cage()
                        .default_edge_grid(false);
                }
            }
            if toggle_button(
                ui,
                "Cage",
                sz,
                self.result_target == ResultEditTarget::Cage,
                true,
            )
            .on_hover_text(
                "Immovable cage voxels that pieces cannot occupy or pass through during disassembly",
            )
            .clicked()
            {
                self.result_target = ResultEditTarget::Cage;
                let target_max = if self.puzzle.result.max.x > 0
                    && self.puzzle.result.max.y > 0
                    && self.puzzle.result.max.z > 0
                {
                    self.puzzle.result.max
                } else {
                    Int3D::new(6, 6, 6)
                };
                if self.puzzle.cage.max != target_max {
                    self.puzzle.cage = self.puzzle.cage.resized(target_max);
                }
                self.puzzle.cage.force_color(CAGE_COLOR_ID);
            }
        });

        ui.separator();

        match self.result_target {
            ResultEditTarget::Result => {
                if editable {
                    let bh = if is_mobile { 34.0 } else { 24.0 };
                    if ui
                        .add_sized(
                            [ui.available_width(), bh],
                            egui::Button::new("Shape Gallery (Burrs / Cubes / Boxes)…"),
                        )
                        .on_hover_text(
                            "Browse standard burr, cube, and box Result shapes (with automatic matching for your current pieces)",
                        )
                        .clicked()
                    {
                        self.shape_gallery
                            .prepare_for_pieces(&self.puzzle.pieces, None, None);
                        self.show_shape_gallery = true;
                    }
                    ui.add_space(4.0);
                }
                let prev_max = self.puzzle.result.max;
                let cage_hint = self.puzzle.aligned_cage(prev_max);
                self.editor.show_with_hint(
                    ui,
                    &self.icons,
                    &mut self.puzzle.result,
                    1,
                    editable,
                    true,
                    None,
                    cage_hint.as_ref().map(|cg| (cg, CAGE_COLOR)),
                );
                if self.puzzle.result.max != prev_max {
                    self.puzzle.sync_placement_dims();
                }
                self.commit_editor_undo(UndoSlot::Result);
            }
            ResultEditTarget::Edge => {
                let prev_edited = self.puzzle.edge_edited;
                let target_max = self.puzzle.result.max;
                if target_max.x > 0
                    && target_max.y > 0
                    && target_max.z > 0
                    && (!self.puzzle.edge_edited || self.puzzle.edge.max != target_max)
                {
                    self.puzzle.edge = if self.puzzle.edge_edited {
                        self.puzzle.edge.resized(target_max)
                    } else {
                        self.puzzle
                            .effective_result_without_cage()
                            .default_edge_grid(false)
                    };
                }
                if editable {
                    let gap = 5.0;
                    let bw = ((ui.available_width() - gap * 2.0) / 3.0).floor().max(56.0);
                    let bh = if is_mobile { 34.0 } else { 24.0 };
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        if ui
                            .add_sized([bw, bh], egui::Button::new("Outer shell"))
                            .on_hover_text(
                                "Reset Must contain to the outer boundary of the Result shape",
                            )
                            .clicked()
                        {
                            self.push_snapshot(self.capture_snapshot());
                            self.puzzle.edge_edited = false;
                            self.puzzle.edge = self
                                .puzzle
                                .effective_result_without_cage()
                                .default_edge_grid(false);
                        }
                        if ui
                            .add_sized([bw, bh], egui::Button::new("Fill all"))
                            .on_hover_text(
                                "Require every voxel of the effective Result shape to be filled",
                            )
                            .clicked()
                        {
                            self.push_snapshot(self.capture_snapshot());
                            let mut filled = self.puzzle.effective_result_without_cage();
                            filled.force_color(2);
                            self.puzzle.edge = filled;
                            self.puzzle.edge_edited = true;
                        }
                        if ui
                            .add_sized([bw, bh], egui::Button::new("Clear"))
                            .on_hover_text(
                                "Require no specific voxels (allow empty spaces anywhere)",
                            )
                            .clicked()
                        {
                            self.push_snapshot(self.capture_snapshot());
                            self.puzzle.clear_must_contain();
                        }
                    });
                    ui.add_space(4.0);
                }
                let solver_running = self.solver_runner.as_ref().is_some_and(|r| r.is_running());
                let color_editable = !solver_running;
                let cage_hint = self.puzzle.aligned_cage(self.puzzle.edge.max);
                let has_colors = self.puzzle.has_color_constraints();
                if has_colors {
                    self.show_color_brush_bar(ui, color_editable, is_mobile);
                    if !self.puzzle.solutions.is_empty() && color_editable {
                        ui.add_space(4.0);
                        let sol_idx = self
                            .selected_solution
                            .min(self.puzzle.solutions.len().saturating_sub(1));
                        let gap = 5.0;
                        let bw = ((ui.available_width() - gap) / 2.0).floor().max(80.0);
                        let bh = if is_mobile { 36.0 } else { 24.0 };
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            if ui
                                .add_sized(
                                    [bw, bh],
                                    egui::Button::new("Apply to pieces"),
                                )
                                .on_hover_text(format!(
                                    "Project these Must contain colors onto each piece using Solution #{} so that solution satisfies the color constraints",
                                    sol_idx + 1
                                ))
                                .clicked()
                            {
                                self.push_snapshot(self.capture_snapshot());
                                let n = self.puzzle.apply_result_colors_from_solution(sol_idx);
                                self.status_message = format!(
                                    "Applied Must contain colors to {n} piece(s) from Solution #{}",
                                    sol_idx + 1
                                );
                            }
                            if ui
                                .add_sized(
                                    [bw, bh],
                                    egui::Button::new(
                                        RichText::new("Rescan solutions").color(Color32::WHITE),
                                    )
                                    .fill(Color32::from_rgb(24, 108, 152)),
                                )
                                .on_hover_text(
                                    "Re-run the solver with the current color constraints to check if the solution is now unique",
                                )
                                .clicked()
                            {
                                self.mode = AppMode::Solutions;
                                self.start_solver();
                            }
                        });
                    }
                    ui.add_space(3.0);
                    self.puzzle.ensure_result_colors_mut();
                    let paint_c = self
                        .active_constraint_color
                        .min(self.puzzle.color_palette.len() as u8);
                    let palette = &self.puzzle.color_palette;
                    let modified = self.editor.show_with_options(
                        ui,
                        &self.icons,
                        &mut self.puzzle.edge,
                        2,
                        editable,
                        false,
                        None,
                        cage_hint.as_ref().map(|cg| (cg, CAGE_COLOR)),
                        Some(ColorPaintContext {
                            colors: &mut self.puzzle.result_colors,
                            palette,
                            paint_color: paint_c,
                            show_constraint_colors: true,
                            color_only: !editable && color_editable,
                        }),
                    );
                    if modified && editable {
                        self.puzzle.edge_edited = true;
                    }
                } else {
                    if self.editor.show_with_hint(
                        ui,
                        &self.icons,
                        &mut self.puzzle.edge,
                        2,
                        editable,
                        false,
                        None,
                        cage_hint.as_ref().map(|cg| (cg, CAGE_COLOR)),
                    ) {
                        self.puzzle.edge_edited = true;
                    }
                    if color_editable {
                        ui.add_space(4.0);
                        let bh = if is_mobile { 36.0 } else { 24.0 };
                        if ui
                            .add_sized(
                                [ui.available_width(), bh],
                                egui::Button::new("Color constraints..."),
                            )
                            .on_hover_text(
                                "Define constraint colors and placement rules to restrict which piece voxels may occupy which result voxels",
                            )
                            .clicked()
                        {
                            self.show_color_rules_dialog = true;
                        }
                    }
                }
                self.commit_editor_undo(UndoSlot::Edge { prev_edited });
            }
            ResultEditTarget::Cage => {
                let target_max = if self.puzzle.result.max.x > 0
                    && self.puzzle.result.max.y > 0
                    && self.puzzle.result.max.z > 0
                {
                    self.puzzle.result.max
                } else {
                    Int3D::new(6, 6, 6)
                };
                if self.puzzle.cage.max != target_max {
                    self.puzzle.cage = self.puzzle.cage.resized(target_max);
                }
                self.puzzle.cage.force_color(CAGE_COLOR_ID);
                let prev_max = self.puzzle.cage.max;
                let res_hint = (self.puzzle.result.max == prev_max
                    && self.puzzle.result.count_nonzero() > 0)
                    .then(|| self.puzzle.result.clone());
                self.editor.show_with_hint(
                    ui,
                    &self.icons,
                    &mut self.puzzle.cage,
                    CAGE_COLOR_ID,
                    editable,
                    true,
                    None,
                    res_hint.as_ref().map(|rg| (rg, piece_color(1))),
                );
                if self.puzzle.cage.max != prev_max {
                    let new_max = self.puzzle.cage.max;
                    self.puzzle.result = self.puzzle.result.resized(new_max);
                    self.puzzle.sync_placement_dims();
                }
                self.commit_editor_undo(UndoSlot::Cage);
            }
        }
        if is_mobile && editable {
            self.show_mobile_undo_redo_row(ui);
        }
        if !editable {
            self.show_unlock_editor_button(ui, is_mobile);
        }
    }

    /// Compact 1-line constraint color brush bar shown above the 2D editor only when the puzzle
    /// defines constraint colors.
    fn show_color_brush_bar(&mut self, ui: &mut egui::Ui, editable: bool, is_mobile: bool) {
        let pal = UiPalette::from_ui(ui);
        let swatch_h = if is_mobile { 32.0 } else { 22.0 };
        let swatch_w = if is_mobile { 34.0 } else { 24.0 };
        let any_w = if is_mobile { 46.0 } else { 36.0 };

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            // "Any" (uncolored = 0) chip
            let any_sel = self.active_constraint_color == 0;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(any_w, swatch_h), Sense::click());
            let p = ui.painter();
            p.rect_filled(rect, 3.0, pal.editor_empty_cell);
            let stroke = if any_sel {
                Stroke::new(2.0, pal.swatch_selected_stroke)
            } else if resp.hovered() {
                Stroke::new(1.5, pal.swatch_hover_stroke)
            } else {
                Stroke::new(1.0, pal.swatch_idle_stroke)
            };
            p.rect_stroke(rect, 3.0, stroke, StrokeKind::Inside);
            p.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Any",
                egui::FontId::proportional(if is_mobile { 12.0 } else { 11.0 }),
                ui.visuals().text_color(),
            );
            if resp
                .on_hover_text("Paint uncolored (neutral) voxels — allowed to match any color")
                .clicked()
                && editable
            {
                self.active_constraint_color = 0;
            }

            // Palette color swatches (1-based)
            let n = self.puzzle.color_palette.len();
            for idx in 0..n {
                let c_id = (idx + 1) as u8;
                let cc = self.puzzle.color_palette[idx];
                let col = Color32::from_rgb(cc.r, cc.g, cc.b);
                let sel = self.active_constraint_color == c_id;
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(swatch_w, swatch_h), Sense::click());
                let p = ui.painter();
                p.rect_filled(rect, 3.0, col);
                let stroke = if sel {
                    Stroke::new(2.0, pal.swatch_selected_stroke)
                } else if resp.hovered() {
                    Stroke::new(1.5, pal.swatch_hover_stroke)
                } else {
                    Stroke::new(1.0, pal.swatch_idle_stroke)
                };
                p.rect_stroke(rect, 3.0, stroke, StrokeKind::Inside);
                p.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{c_id}"),
                    egui::FontId::proportional(if is_mobile { 12.0 } else { 10.5 }),
                    contrast_text(col),
                );
                if resp
                    .on_hover_text(format!("Paint with constraint color #{c_id}"))
                    .clicked()
                    && editable
                {
                    self.active_constraint_color = c_id;
                }
            }

            if ui
                .add_sized(
                    [if is_mobile { 68.0 } else { 54.0 }, swatch_h],
                    egui::Button::new("Rules..."),
                )
                .on_hover_text("Edit constraint color palette and Piece → Result placement rules")
                .clicked()
            {
                self.show_color_rules_dialog = true;
            }
        });
    }

    /// Centered modal dialog displaying the compact shareable URL for the current solution.
    fn show_share_url_modal(&mut self, ctx: &egui::Context) {
        if !self.show_share_url_dialog {
            return;
        }
        let mut open = self.show_share_url_dialog;
        let mut close_clicked = false;
        let mut copy_clicked = false;
        let avail_w = ctx.content_rect().width();
        let dlg_w = (avail_w - 32.0).clamp(280.0, 480.0);
        let row_h = if avail_w < crate::icons::MOBILE_BREAKPOINT {
            36.0
        } else {
            28.0
        };

        egui::Window::new("Share Solution URL")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_min_width(dlg_w);
                ui.set_max_width(dlg_w);
                let pal = UiPalette::from_ui(ui);

                ui.label(format!(
                    "{} — {} characters",
                    self.share_url_source_label,
                    self.share_url_text.len()
                ));
                ui.add_space(4.0);
                ui.weak("Anyone opening this link on puzzle.kmn.info (or via File → Open Solution URL) can view and play the puzzle.");
                ui.add_space(6.0);

                let mut url_view = self.share_url_text.clone();
                egui::ScrollArea::vertical()
                    .max_height(110.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut url_view)
                                .desired_width(dlg_w)
                                .desired_rows(3)
                                .font(egui::TextStyle::Monospace),
                        );
                    });

                ui.add_space(8.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(dlg_w, row_h),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        if self.share_url_copied {
                            ui.colored_label(pal.banner_success.text, "Copied to clipboard!");
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Copy URL").color(Color32::WHITE),
                                    )
                                    .fill(Color32::from_rgb(24, 108, 152))
                                    .min_size(Vec2::new(92.0, row_h)),
                                )
                                .on_hover_text("Copy the shareable solution URL to the clipboard")
                                .clicked()
                            {
                                copy_clicked = true;
                            }
                            if ui
                                .add(egui::Button::new("Close").min_size(Vec2::new(72.0, row_h)))
                                .on_hover_text("Close this dialog")
                                .clicked()
                            {
                                close_clicked = true;
                            }
                        });
                    },
                );
            });

        if copy_clicked {
            ctx.copy_text(self.share_url_text.clone());
            self.share_url_copied = true;
            self.status_message = "Copied shareable solution URL to clipboard".to_string();
        }
        if close_clicked {
            open = false;
        }
        self.show_share_url_dialog = open;
    }

    /// Centered modal dialog for pasting and opening a shared solution URL (or raw code).
    fn show_open_url_modal(&mut self, ctx: &egui::Context) {
        if !self.show_open_url_dialog {
            return;
        }
        let mut open = self.show_open_url_dialog;
        let mut cancel_clicked = false;
        let mut submit_clicked = false;
        let avail_w = ctx.content_rect().width();
        let dlg_w = (avail_w - 32.0).clamp(280.0, 480.0);
        let row_h = if avail_w < crate::icons::MOBILE_BREAKPOINT {
            36.0
        } else {
            28.0
        };

        egui::Window::new("Open Solution URL")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_min_width(dlg_w);
                ui.set_max_width(dlg_w);
                let pal = UiPalette::from_ui(ui);

                ui.label("Paste a shared PuzzleSolver 3D link (https://puzzle.kmn.info?puzzle=...) or puzzle code:");
                ui.add_space(6.0);

                let resp = ui.add(
                    egui::TextEdit::multiline(&mut self.open_url_input)
                        .desired_width(dlg_w)
                        .desired_rows(3)
                        .hint_text("https://puzzle.kmn.info?puzzle=...")
                        .font(egui::TextStyle::Monospace),
                );
                if resp.changed() {
                    self.open_url_error = None;
                }

                if let Some(ref err) = self.open_url_error {
                    ui.add_space(6.0);
                    egui::Frame::NONE
                        .fill(pal.banner_error.fill)
                        .stroke(Stroke::new(1.0, pal.banner_error.stroke))
                        .corner_radius(4.0)
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            ui.colored_label(pal.banner_error.text, err);
                        });
                }

                ui.add_space(8.0);
                let can_open = !self.open_url_input.trim().is_empty();
                ui.allocate_ui_with_layout(
                    Vec2::new(dlg_w, row_h),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        if ui
                            .add_enabled(
                                can_open,
                                egui::Button::new(RichText::new("Open").color(Color32::WHITE))
                                    .fill(Color32::from_rgb(24, 108, 152))
                                    .min_size(Vec2::new(80.0, row_h)),
                            )
                            .on_hover_text("Decode and open the shared puzzle")
                            .on_disabled_hover_text("Paste a shareable puzzle URL or code first")
                            .clicked()
                        {
                            submit_clicked = true;
                        }
                        if ui
                            .add(egui::Button::new("Cancel").min_size(Vec2::new(72.0, row_h)))
                            .on_hover_text("Close without opening")
                            .clicked()
                        {
                            cancel_clicked = true;
                        }
                    },
                );
            });

        if submit_clicked {
            match decode_solution_url(&self.open_url_input) {
                Ok(puz) => {
                    let status_message = format_shared_puzzle_status(&puz);
                    open = false;
                    self.open_url_error = None;
                    self.request_open_action(PendingOpenAction::LoadedPuzzle {
                        name: "shared_url.puz".to_string(),
                        path: None,
                        puzzle: Box::new(puz),
                        status_message,
                    });
                }
                Err(err) => {
                    self.open_url_error = Some(err.to_string());
                }
            }
        }
        if cancel_clicked {
            open = false;
        }
        self.show_open_url_dialog = open;
    }

    /// Centered modal dialog to prepare a BurrTools `.xmpuzzle` export + pre-filled email
    /// for submitting a puzzle to Keiichiro Ishino (`k16@chiba.email.ne.jp`).
    fn show_pwbp_submit_modal(&mut self, ctx: &egui::Context) {
        if !self.show_pwbp_submit_dialog {
            return;
        }
        let mut open = self.show_pwbp_submit_dialog;
        let mut save_xmpuzzle_clicked = false;
        let mut copy_email_clicked = false;
        let mut open_mail_clicked = false;
        let mut close_clicked = false;

        let avail = ctx.content_rect();
        let dlg_w = (avail.width() - 32.0).clamp(320.0, 540.0);
        let row_h = if avail.width() < crate::icons::MOBILE_BREAKPOINT {
            36.0
        } else {
            26.0
        };

        let active_sol = self.active_shareable_solution().map(|(s, _)| s.clone());
        let has_sol = active_sol.is_some();
        let info = PwbpSubmissionInfo {
            name: self.pwbp_submit_name.clone(),
            designer: self.pwbp_submit_designer.clone(),
            year: self.pwbp_submit_year.clone(),
            favorite_point: self.pwbp_submit_notes.clone(),
            include_share_url: self.pwbp_submit_include_url && has_sol,
            attached_xmpuzzle_name: self.pwbp_submit_saved_xmpuzzle.clone(),
        };
        let (email_subject, email_body) =
            format_pwbp_submission_email(&self.puzzle, active_sol.as_ref(), &info);

        egui::Window::new("Submit to Puzzle Will Be Played")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_min_width(dlg_w);
                ui.set_max_width(dlg_w);
                let pal = UiPalette::from_ui(ui);

                ui.weak(format!(
                    "Prepares a BurrTools (.xmpuzzle) file and submission email for Keiichiro Ishino ({PWBP_MAINTAINER_EMAIL})."
                ));
                ui.add_space(6.0);

                egui::Grid::new("pwbp_submit_form")
                    .num_columns(2)
                    .spacing([8.0, 5.0])
                    .show(ui, |ui| {
                        ui.label("Puzzle name:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.pwbp_submit_name)
                                .desired_width(dlg_w - 135.0),
                        );
                        ui.end_row();

                        ui.label("Designer / Copyright:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.pwbp_submit_designer)
                                .hint_text("Your name")
                                .desired_width(dlg_w - 135.0),
                        );
                        ui.end_row();

                        ui.label("Year:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.pwbp_submit_year)
                                .desired_width(80.0),
                        );
                        ui.end_row();
                    });

                ui.add_space(4.0);
                ui.label("Favorite point / notes (helps with selection on puzzlewillbeplayed.com):");
                ui.add(
                    egui::TextEdit::multiline(&mut self.pwbp_submit_notes)
                        .desired_width(dlg_w)
                        .desired_rows(2)
                        .hint_text("What makes this puzzle special? (e.g. clever rotation, high level, clean notchable pieces)"),
                );

                ui.add_space(4.0);
                ui.add_enabled(
                    has_sol,
                    egui::Checkbox::new(
                        &mut self.pwbp_submit_include_url,
                        "Include interactive puzzle.kmn.info 3D link in email",
                    ),
                )
                .on_disabled_hover_text("Solve or generate a solution first to include a 3D link");

                ui.add_space(6.0);
                ui.label(RichText::new("Email preview:").strong());
                let mut preview = format!(
                    "To: {PWBP_MAINTAINER_EMAIL}\nSubject: {email_subject}\n\n{email_body}"
                );
                egui::ScrollArea::vertical()
                    .id_salt("pwbp_submit_preview_scroll")
                    .max_height(140.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut preview)
                                .desired_width(dlg_w)
                                .desired_rows(7)
                                .font(egui::TextStyle::Monospace),
                        );
                    });

                if let Some(ref saved) = self.pwbp_submit_saved_xmpuzzle {
                    ui.add_space(5.0);
                    egui::Frame::NONE
                        .fill(pal.banner_success.fill)
                        .stroke(Stroke::new(1.0, pal.banner_success.stroke))
                        .corner_radius(4.0)
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            ui.colored_label(
                                pal.banner_success.text,
                                format!("Step 1 ready: saved {saved} — remember to attach it to your email."),
                            );
                        });
                }
                if let Some(ref err) = self.pwbp_submit_error {
                    ui.add_space(5.0);
                    egui::Frame::NONE
                        .fill(pal.banner_error.fill)
                        .stroke(Stroke::new(1.0, pal.banner_error.stroke))
                        .corner_radius(4.0)
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            ui.colored_label(pal.banner_error.text, err);
                        });
                }

                ui.add_space(8.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(dlg_w, row_h),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        if ui
                            .add(
                                egui::Button::new("1. Save .xmpuzzle…")
                                    .min_size(Vec2::new(124.0, row_h)),
                            )
                            .on_hover_text("Export the current puzzle in BurrTools (.xmpuzzle) format to attach to your email")
                            .clicked()
                        {
                            save_xmpuzzle_clicked = true;
                        }
                        if self.pwbp_submit_copied {
                            ui.colored_label(pal.banner_success.text, "Copied!");
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("2. Open Email").color(Color32::WHITE),
                                    )
                                    .fill(Color32::from_rgb(24, 108, 152))
                                    .min_size(Vec2::new(108.0, row_h)),
                                )
                                .on_hover_text(
                                    "Open your default email app pre-filled with recipient, subject, and body (then attach the .xmpuzzle file)",
                                )
                                .clicked()
                            {
                                open_mail_clicked = true;
                            }
                            if ui
                                .add(
                                    egui::Button::new("Copy Email")
                                        .min_size(Vec2::new(82.0, row_h)),
                                )
                                .on_hover_text("Copy the formatted email text to clipboard")
                                .clicked()
                            {
                                copy_email_clicked = true;
                            }
                            if ui
                                .add(egui::Button::new("Close").min_size(Vec2::new(64.0, row_h)))
                                .clicked()
                            {
                                close_clicked = true;
                            }
                        });
                    },
                );
            });

        if save_xmpuzzle_clicked {
            self.pwbp_submit_error = None;
            let safe_stem: String = if self.pwbp_submit_name.trim().is_empty() {
                "puzzle".to_string()
            } else {
                self.pwbp_submit_name
                    .trim()
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect()
            };
            let default_name = format!("{safe_stem}.xmpuzzle");
            let opts = BurrToolsExportOptions {
                problem_name: self.pwbp_submit_name.trim().to_string(),
                ..Default::default()
            };
            match export_burrtools_with_report(&self.puzzle, &opts) {
                Ok((bytes, _report)) => {
                    self.pwbp_submit_saved_xmpuzzle = Some(default_name.clone());
                    self.files.save_burrtools(ctx, default_name, bytes);
                }
                Err(err) => {
                    self.pwbp_submit_error = Some(format!("BurrTools export failed: {err}"));
                }
            }
        }
        if copy_email_clicked {
            let full_txt = format!(
                "To: {PWBP_MAINTAINER_EMAIL}\nSubject: {email_subject}\n\n{email_body}"
            );
            ctx.copy_text(full_txt);
            self.pwbp_submit_copied = true;
            self.status_message = "Copied Puzzle Will Be Played submission email to clipboard".to_string();
        }
        if open_mail_clicked {
            let mailto = build_pwbp_mailto_url(&email_subject, &email_body);
            ctx.open_url(egui::OpenUrl::new_tab(mailto));
            self.status_message = format!(
                "Opened email draft to {PWBP_MAINTAINER_EMAIL} — remember to attach the .xmpuzzle file"
            );
        }
        if close_clicked {
            open = false;
        }
        self.show_pwbp_submit_dialog = open;
    }

    /// Centered modal dialog for editing constraint colors and the Piece × Result placement matrix.
    fn show_color_rules_modal(&mut self, ctx: &egui::Context) {
        if !self.show_color_rules_dialog {
            return;
        }
        const DEFAULT_SWATCHES: [ConstraintColor; 8] = [
            ConstraintColor::new(225, 48, 68),
            ConstraintColor::new(72, 76, 86),
            ConstraintColor::new(42, 132, 224),
            ConstraintColor::new(46, 168, 92),
            ConstraintColor::new(232, 184, 36),
            ConstraintColor::new(158, 86, 212),
            ConstraintColor::new(235, 128, 42),
            ConstraintColor::new(56, 182, 192),
        ];

        let editable = !self.solver_runner.as_ref().is_some_and(|r| r.is_running());
        let mut open = self.show_color_rules_dialog;
        let mut close_clicked = false;

        egui::Window::new("Color Constraints")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_min_width(320.0);
                ui.set_max_width(480.0);

                ui.label(
                    "Restrict which piece voxel colors may occupy which result voxel colors. Uncolored (Any) voxels are always allowed everywhere.",
                );
                ui.add_space(6.0);

                // Palette section
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Palette").strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let can_add = editable && self.puzzle.color_palette.len() < 64;
                        if ui
                            .add_enabled(can_add, egui::Button::new("+ Add color"))
                            .on_hover_text("Add a new constraint color (enabled for same-color matching by default)")
                            .clicked()
                        {
                            self.push_snapshot(self.capture_snapshot());
                            let next_c = DEFAULT_SWATCHES
                                [self.puzzle.color_palette.len() % DEFAULT_SWATCHES.len()];
                            let id = self.puzzle.add_constraint_color(next_c);
                            if id > 0 {
                                self.active_constraint_color = id;
                                self.render_options.material = MaterialMode::RestrictionColors;
                            }
                        }
                    });
                });

                if self.puzzle.color_palette.is_empty() {
                    ui.add_space(4.0);
                    ui.weak("No constraint colors defined yet. Click '+ Add color' to start.");
                } else {
                    ui.add_space(4.0);
                    let mut remove_idx: Option<u8> = None;
                    egui::ScrollArea::vertical()
                        .id_salt("color_palette_scroll")
                        .max_height(150.0)
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                                let n = self.puzzle.color_palette.len();
                                for idx in 0..n {
                                    let c_id = (idx + 1) as u8;
                                    ui.group(|ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            ui.label(RichText::new(format!("#{c_id}")).strong());
                                            let cc = self.puzzle.color_palette[idx];
                                            let mut srgb = [cc.r, cc.g, cc.b];
                                            ui.add_enabled_ui(editable, |ui| {
                                                if ui.color_edit_button_srgb(&mut srgb).changed() {
                                                    self.puzzle.color_palette[idx] =
                                                        ConstraintColor::new(
                                                            srgb[0], srgb[1], srgb[2],
                                                        );
                                                }
                                            });
                                            if editable
                                                && ui
                                                    .small_button("×")
                                                    .on_hover_text(format!("Remove color #{c_id}"))
                                                    .clicked()
                                            {
                                                remove_idx = Some(c_id);
                                            }
                                        });
                                    });
                                }
                            });
                        });
                    if let Some(rm) = remove_idx {
                        self.push_snapshot(self.capture_snapshot());
                        self.puzzle.remove_constraint_color(rm);
                        if self.active_constraint_color == rm {
                            self.active_constraint_color = 0;
                        } else if self.active_constraint_color > rm {
                            self.active_constraint_color -= 1;
                        }
                    }
                }

                // Piece × Result compatibility matrix
                let n = self.puzzle.color_palette.len();
                if n > 0 {
                    ui.add_space(8.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Allowed Placements (Piece → Result)").strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if editable {
                                if ui
                                    .small_button("Allow all")
                                    .on_hover_text("Allow every piece color on every result color")
                                    .clicked()
                                {
                                    self.push_snapshot(self.capture_snapshot());
                                    self.puzzle.color_rules.clear();
                                    for p in 1..=(n as u8) {
                                        for r in 1..=(n as u8) {
                                            self.puzzle.set_color_rule(p, r, true);
                                        }
                                    }
                                }
                                if ui
                                    .small_button("Match same")
                                    .on_hover_text("Allow each piece color only on the matching result color")
                                    .clicked()
                                {
                                    self.push_snapshot(self.capture_snapshot());
                                    self.puzzle.color_rules.clear();
                                    for c in 1..=(n as u8) {
                                        self.puzzle.set_color_rule(c, c, true);
                                    }
                                }
                            }
                        });
                    });
                    ui.add_space(4.0);

                    egui::ScrollArea::both()
                        .id_salt("color_rules_matrix_scroll")
                        .max_height(200.0)
                        .show(ui, |ui| {
                            egui::Grid::new("color_rules_matrix")
                                .spacing([8.0, 4.0])
                                .show(ui, |ui| {
                                    ui.weak("Piece \\ Result");
                                    for r_idx in 0..n {
                                        let rc = self.puzzle.color_palette[r_idx];
                                        let col = Color32::from_rgb(rc.r, rc.g, rc.b);
                                        let (rect, _) = ui.allocate_exact_size(
                                            Vec2::new(22.0, 18.0),
                                            Sense::hover(),
                                        );
                                        ui.painter().rect_filled(rect, 3.0, col);
                                        ui.painter().text(
                                            rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            format!("{}", r_idx + 1),
                                            egui::FontId::proportional(10.5),
                                            contrast_text(col),
                                        );
                                    }
                                    ui.end_row();

                                    for p_idx in 0..n {
                                        let p_id = (p_idx + 1) as u8;
                                        let pc = self.puzzle.color_palette[p_idx];
                                        let col = Color32::from_rgb(pc.r, pc.g, pc.b);
                                        ui.horizontal(|ui| {
                                            let (rect, _) = ui.allocate_exact_size(
                                                Vec2::new(22.0, 18.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().rect_filled(rect, 3.0, col);
                                            ui.painter().text(
                                                rect.center(),
                                                egui::Align2::CENTER_CENTER,
                                                format!("{p_id}"),
                                                egui::FontId::proportional(10.5),
                                                contrast_text(col),
                                            );
                                        });
                                        for r_idx in 0..n {
                                            let r_id = (r_idx + 1) as u8;
                                            let mut allowed =
                                                self.puzzle.color_allowed(p_id, r_id);
                                            ui.add_enabled_ui(editable, |ui| {
                                                if ui
                                                    .checkbox(&mut allowed, "")
                                                    .on_hover_text(format!(
                                                        "Allow Piece color #{p_id} in Result color #{r_id}"
                                                    ))
                                                    .changed()
                                                {
                                                    self.push_snapshot(self.capture_snapshot());
                                                    self.puzzle.set_color_rule(
                                                        p_id, r_id, allowed,
                                                    );
                                                }
                                            });
                                        }
                                        ui.end_row();
                                    }
                                });
                        });
                }

                ui.add_space(8.0);
                ui.separator();
                ui.horizontal(|ui| {
                    if editable && !self.puzzle.color_palette.is_empty() {
                        if ui
                            .button("Clear all")
                            .on_hover_text("Remove all constraint colors and rules from this puzzle")
                            .clicked()
                        {
                            self.push_snapshot(self.capture_snapshot());
                            self.puzzle.clear_color_constraints();
                            self.active_constraint_color = 0;
                            if self.render_options.material == MaterialMode::RestrictionColors {
                                self.render_options.material = MaterialMode::SolidColors;
                            }
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Close").color(Color32::WHITE))
                                    .fill(Color32::from_rgb(24, 108, 152)),
                            )
                            .on_hover_text("Close Color Constraints dialog")
                            .clicked()
                        {
                            close_clicked = true;
                        }
                    });
                });
            });

        if close_clicked {
            open = false;
        }
        self.show_color_rules_dialog = open;
    }

    fn show_solutions_panel(&mut self, ui: &mut egui::Ui) {
        let is_mobile = ui.ctx().content_rect().width() < MOBILE_BREAKPOINT;
        let compact = !is_mobile;
        let running = self.solver_runner.as_ref().is_some_and(|r| r.is_running());
        let stopping = self.solver_runner.as_ref().is_some_and(|r| r.is_stopping());

        let gap = 6.0;
        let bw = ((ui.available_width() - gap) / 2.0).floor().max(100.0);
        let bh = if is_mobile { 40.0 } else { 30.0 };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if running {
                let label = if stopping { "Stopping…" } else { "Stop solving" };
                if media_button(ui, MediaIcon::Stop, Some(label), bw, bh, !stopping)
                    .on_hover_text("Stop the active solver run")
                    .clicked()
                {
                    if let Some(ref mut r) = self.solver_runner {
                        r.stop();
                    }
                }
            } else if media_button(ui, MediaIcon::Play, Some("Start solving"), bw, bh, true)
                .on_hover_text("Search for all valid assemblies and disassembly sequences")
                .clicked()
            {
                self.start_solver();
            }

            if ui
                .add_enabled(
                    !running
                        && (self.puzzle.solve_analyzed || !self.puzzle.solutions.is_empty()),
                    egui::Button::new("Clear solutions").min_size(Vec2::new(bw, bh)),
                )
                .on_hover_text("Discard saved solver results and unlock editing")
                .on_disabled_hover_text("No solver results to clear")
                .clicked()
            {
                self.clear_solutions();
            }
        });

        let prog = (self.puzzle.stats.progress as f32 / 100_000.0).clamp(0.0, 1.0);
        if running {
            ui.add_space(4.0);
            let bar_h = if is_mobile { 22.0 } else { 18.0 };
            ui.add(
                egui::ProgressBar::new(prog)
                    .desired_height(bar_h)
                    .show_percentage()
                    .animate(true),
            );
        }

        if let Some(ref err) = self.solve_error {
            let pal = UiPalette::from_ui(ui);
            ui.add_space(4.0);
            egui::Frame::NONE
                .fill(pal.banner_error.fill)
                .stroke(Stroke::new(1.0, pal.banner_error.stroke))
                .corner_radius(4.0)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.colored_label(pal.banner_error.text, format!("Error: {err}"));
                });
        } else if self.solve_finished_empty && !running {
            ui.add_space(4.0);
            let stats = &self.puzzle.stats;
            let hint = if stats.solutions_assembled == 0 {
                "Checked all piece placements, but no valid assembly fits the result volume. Try clearing 'Must contain' in Result or checking piece and result dimensions."
                    .to_string()
            } else if stats.solutions_disassembled == 0 && self.puzzle.options.disassemble {
                let diag = stats.disasm_diag;
                let total = self.puzzle.pieces.len();
                let locked_list: Vec<String> = (0..total.min(MAX_PIECES))
                    .filter(|&i| (diag.best_locked_mask & (1u64 << i)) != 0)
                    .map(|i| format!("#{}", i + 1))
                    .collect();
                let locked_str = locked_list.join(", ");
                let locked_cnt = locked_list.len();
                let asm = stats.solutions_assembled;
                if diag.partially_locked > 0 {
                    if diag.best_locked_with_cage {
                        format!(
                            "Found {asm} assemblies, but none could be completely disassembled. Up to {} of {total} pieces separated before remaining piece(s) ({locked_str}) could not escape the immovable Cage. Disable 'Solve disassembly' to inspect assembled states.",
                            diag.best_removed_count
                        )
                    } else {
                        format!(
                            "Found {asm} assemblies, but none could be completely disassembled. Up to {} of {total} pieces separated, then {locked_cnt} piece(s) ({locked_str}) remained permanently interlocked. PuzzleSolver3D requires all movable pieces to separate (BurrTools disassembly groups are not supported — use an immovable Cage for fixed frames, or disable 'Solve disassembly' to inspect assemblies).",
                            diag.best_removed_count
                        )
                    }
                } else if diag.immediately_locked > 0 && diag.locked_with_zero_removed == 0 {
                    format!(
                        "Found {asm} assemblies, but every assembly is completely locked (no piece can move in any direction). Disable 'Solve disassembly' to inspect assembled states."
                    )
                } else if diag.locked_with_zero_removed > 0 {
                    format!(
                        "Found {asm} assemblies, but none could be disassembled (pieces can slide internally, but no piece or group can separate). Disable 'Solve disassembly' to inspect assembled states."
                    )
                } else {
                    format!("Found {asm} assemblies, but none could be disassembled.")
                }
            } else if stats.solutions_disassembled > 0 && self.puzzle.solutions.is_empty() {
                format!(
                    "Found {} solutions, but none were saved ('Save solutions' is disabled or retention limits are set to 0 in Preferences).",
                    stats.solutions_disassembled
                )
            } else {
                "Finished with 0 solutions.".to_string()
            };
            let pal = UiPalette::from_ui(ui);
            egui::Frame::NONE
                .fill(pal.banner_warn.fill)
                .stroke(Stroke::new(1.0, pal.banner_warn.stroke))
                .corner_radius(4.0)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.colored_label(pal.banner_warn.text, hint);
                });
        }

        ui.add_space(2.0);
        egui::CollapsingHeader::new(RichText::new("Solve options & Statistics").strong())
            .id_salt("solve_opts_stats")
            .default_open(self.puzzle.solutions.is_empty())
            .show(ui, |ui| {
                ui.add_enabled_ui(!running && !self.puzzle.solve_started, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    checkbox_row_info(
                        ui,
                        &mut self.puzzle.options.save_solutions,
                        "Save solutions",
                        INFO_SOLVE_SAVE,
                        compact,
                    );
                    checkbox_row_info(
                        ui,
                        &mut self.puzzle.options.disassemble,
                        "Solve disassembly",
                        INFO_SOLVE_DISASSEMBLE,
                        compact,
                    );
                    checkbox_row_info(
                        ui,
                        &mut self.puzzle.options.allow_doubles,
                        "Allow symmetric / mirrored solutions",
                        INFO_SOLVE_ALLOW_DOUBLES,
                        compact,
                    );
                });

                if !running {
                    ui.add_space(4.0);
                    let bar_h = if is_mobile { 22.0 } else { 18.0 };
                    ui.add(
                        egui::ProgressBar::new(prog)
                            .desired_height(bar_h)
                            .show_percentage(),
                    );
                }
                ui.add_space(4.0);

                let limits = self.prefs.solving.limits();
                let saved_str = format!(
                    "{} / {} ({} easy + {} hard)",
                    self.puzzle.solutions.len(),
                    limits.total(),
                    limits.easiest,
                    limits.hardest,
                );
                let rows: [(&str, String, bool, Option<&str>); 8] = [
                    (
                        "Assemblies (Fitting):",
                        self.puzzle.stats.solutions_assembled.to_string(),
                        true,
                        None,
                    ),
                    (
                        "Solutions (Not locked):",
                        self.puzzle.stats.solutions_disassembled.to_string(),
                        true,
                        None,
                    ),
                    ("Saved solutions:", saved_str, false, None),
                    (
                        "Pieces checked:",
                        self.puzzle.stats.total_piece_checked.to_string(),
                        false,
                        None,
                    ),
                    (
                        "Pieces placed:",
                        self.puzzle.stats.total_piece_fit.to_string(),
                        false,
                        None,
                    ),
                    (
                        "Backtracks:",
                        self.puzzle.stats.total_piece_backtrack.to_string(),
                        false,
                        None,
                    ),
                    (
                        "Elapsed:",
                        format_timespan_ms(self.puzzle.stats.msecs_elapsed as u64),
                        false,
                        None,
                    ),
                    (
                        "Est. remaining:",
                        estimate_remaining_str(
                            self.puzzle.stats.msecs_elapsed as u64,
                            if self.puzzle.solve_finished && !running {
                                100_000
                            } else {
                                self.puzzle.stats.progress.max(0) as u32
                            },
                            running,
                        ),
                        false,
                        Some("Estimated remaining time at the current progress rate."),
                    ),
                ];
                let row_h = if is_mobile { 28.0 } else { 24.0 };
                for (idx, (label, val, bold, tip)) in rows.iter().enumerate() {
                    let w = ui.available_width().max(120.0);
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::hover());
                    if let Some(t) = tip {
                        resp.on_hover_text(*t);
                    }
                    let pal = UiPalette::from_ui(ui);
                    if idx % 2 == 1 {
                        ui.painter().rect_filled(rect, 3.0, pal.subtle_stripe);
                    }
                    let p = ui.painter();
                    let font = egui::TextStyle::Body.resolve(ui.style());
                    p.text(
                        egui::Pos2::new(rect.left() + 8.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        *label,
                        font.clone(),
                        pal.text_secondary,
                    );
                    let val_fg = if *bold {
                        pal.text_primary
                    } else {
                        pal.list_row_text
                    };
                    p.text(
                        egui::Pos2::new(rect.right() - 8.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        val,
                        font,
                        val_fg,
                    );
                }
            });

        ui.separator();
        self.show_solutions_playback(ui, is_mobile, compact);
    }

    fn show_generate_panel(&mut self, ui: &mut egui::Ui) {
        let is_mobile = ui.ctx().content_rect().width() < MOBILE_BREAKPOINT;
        let compact = !is_mobile;

        let running = self.gen_runner.as_ref().is_some_and(|r| r.is_running());
        let stopping = self.gen_runner.as_ref().is_some_and(|r| r.is_stopping());
        let has_placements = self
            .puzzle
            .placement_volumes
            .iter()
            .any(|pv| pv.count_nonzero() > 0);

        if !has_placements {
            ui.weak("No placement volumes defined yet. Extract placements from a solution or open Placements.");
            ui.add_space(4.0);
            let gap = 5.0;
            let cur_sol_grid = self.current_solution_grid().cloned();
            let has_sol = cur_sol_grid.is_some();
            let bw = ((ui.available_width() - gap * 2.0) / 3.0).floor().max(56.0);
            let bh = if is_mobile { 38.0 } else { 28.0 };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                if ui
                    .add_enabled(
                        has_sol,
                        egui::Button::new("From solution").min_size(Vec2::new(bw, bh)),
                    )
                    .on_hover_text(
                        "Extract exact per-piece voxels from the current solution as placement volumes",
                    )
                    .on_disabled_hover_text(
                        "Solve or generate a puzzle first to extract placements from a solution",
                    )
                    .clicked()
                {
                    if let Some(ref grid) = cur_sol_grid {
                        let generated = self.puzzle.generate_placements_from_grid(grid, false);
                        if !generated.is_empty() {
                            self.push_snapshot(self.capture_snapshot());
                            self.puzzle.placement_volumes = generated;
                            self.selected_placement = 0;
                        }
                    }
                }
                if ui
                    .add_enabled(
                        has_sol,
                        egui::Button::new("From bounds").min_size(Vec2::new(bw, bh)),
                    )
                    .on_hover_text(
                        "Extract bounding-box placement volumes from the current solution (clipped to Result)",
                    )
                    .on_disabled_hover_text(
                        "Solve or generate a puzzle first to extract bounding-box placements",
                    )
                    .clicked()
                {
                    if let Some(ref grid) = cur_sol_grid {
                        let generated = self.puzzle.generate_placements_from_grid(grid, true);
                        if !generated.is_empty() {
                            self.push_snapshot(self.capture_snapshot());
                            self.puzzle.placement_volumes = generated;
                            self.selected_placement = 0;
                        }
                    }
                }
                if ui
                    .add(egui::Button::new("Placements…").min_size(Vec2::new(bw, bh)))
                    .on_hover_text("Switch to the Placements editor to create or edit volumes manually")
                    .clicked()
                {
                    self.mode = AppMode::Placements;
                    if is_mobile {
                        self.mobile_design_submode = true;
                    }
                }
            });
            ui.separator();
        }

        let has_seed_solution =
            self.selected_gen_seed().is_some() || self.gen_active_seed.is_some();
        let can_start_gen =
            has_placements && (!self.gen_options.start_from_solution || has_seed_solution);
        let has_valid_checkpoint = !running
            && can_start_gen
            && self.puzzle.generator_state.as_ref().is_some_and(|cp| {
                if cp.fingerprint != checkpoint_fingerprint(&self.puzzle, &self.gen_options) {
                    return false;
                }
                match &cp.kind {
                    GeneratorCheckpointKind::ExactCover { items } => !items.is_empty(),
                    GeneratorCheckpointKind::FirstMove { items } => !items.is_empty(),
                    GeneratorCheckpointKind::Sampled { attempts_done, .. } => {
                        *attempts_done < self.gen_options.max_sample_attempts
                    }
                }
            });
        let has_clearable = !self.puzzle.generated_solutions.is_empty()
            || self.puzzle.generator_state.is_some()
            || self.gen_stats.checked > 0;

        let gap = 6.0;
        let bh = if is_mobile { 40.0 } else { 30.0 };
        if has_valid_checkpoint {
            let bw3 = ((ui.available_width() - gap * 2.0) / 3.0).floor().max(72.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                if media_button(ui, MediaIcon::Play, Some("Continue"), bw3, bh, true)
                    .on_hover_text("Resume generation from the saved checkpoint")
                    .clicked()
                {
                    self.resume_generation();
                }
                if ui
                    .add(egui::Button::new("Restart").min_size(Vec2::new(bw3, bh)))
                    .on_hover_text("Discard paused state and start generation from the beginning")
                    .clicked()
                {
                    self.gen_options.require_connected = true;
                    self.gen_options.deduplicate = true;
                    self.gen_options.max_non_notchable_voxels = MAX_NON_NOTCHABLE_VOXELS_LIMIT;
                    let warn = check_generator_workload(&self.puzzle, &self.gen_options);
                    self.start_generation();
                    self.pending_gen_warning = warn;
                }
                if ui
                    .add(egui::Button::new("Clear").min_size(Vec2::new(bw3, bh)))
                    .on_hover_text("Clear saved generator checkpoint and generated puzzles")
                    .clicked()
                {
                    self.clear_generation_state();
                }
            });
            ui.add_space(4.0);
            let pal = UiPalette::from_ui(ui);
            egui::Frame::NONE
                .fill(pal.banner_info.fill)
                .stroke(Stroke::new(1.0, pal.banner_info.stroke))
                .corner_radius(4.0)
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.colored_label(
                        pal.banner_info.text,
                        format!(
                            "Paused at {:.1}% — click Continue to resume, or File → Save to keep progress in the .puz file.",
                            self.gen_stats.progress as f32 / 1000.0
                        ),
                    );
                });
        } else {
            let bw = ((ui.available_width() - gap) / 2.0).floor().max(100.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                if running {
                    let stop_label = if stopping { "Stopping…" } else { "Stop" };
                    if media_button(ui, MediaIcon::Stop, Some(stop_label), bw, bh, !stopping)
                        .on_hover_text("Pause generation and keep state so you can Continue or Save")
                        .clicked()
                    {
                        if let Some(ref mut r) = self.gen_runner {
                            r.stop();
                        }
                    }
                } else if media_button(
                    ui,
                    MediaIcon::Play,
                    Some("Generate"),
                    bw,
                    bh,
                    can_start_gen,
                )
                .on_hover_text("Start generating interlocking puzzles within your placement volumes")
                .on_disabled_hover_text("Define Placement volumes (and a starting solution if enabled) first")
                .clicked()
                {
                    self.gen_options.require_connected = true;
                    self.gen_options.deduplicate = true;
                    self.gen_options.max_non_notchable_voxels = MAX_NON_NOTCHABLE_VOXELS_LIMIT;
                    let warn = check_generator_workload(&self.puzzle, &self.gen_options);
                    self.start_generation();
                    self.pending_gen_warning = warn;
                }
                if ui
                    .add_enabled(
                        !running && has_clearable,
                        egui::Button::new("Clear").min_size(Vec2::new(bw, bh)),
                    )
                    .on_hover_text("Clear generated puzzles, statistics, and saved progress")
                    .on_disabled_hover_text("Nothing to clear yet")
                    .clicked()
                {
                    self.clear_generation_state();
                }
            });
        }

        if let Some(warn) = self.pending_gen_warning.clone() {
            ui.add_space(4.0);
            let mut action_continue_exhaustive = false;
            let mut action_hill_climb = false;
            let mut action_dismiss = false;
            let pal = UiPalette::from_ui(ui);
            egui::Frame::NONE
                .fill(pal.banner_warn.fill)
                .stroke(Stroke::new(1.0, pal.banner_warn.stroke))
                .corner_radius(4.0)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("Warning: {}", warn.title))
                            .strong()
                            .color(pal.banner_warn.text),
                    );
                    ui.add_space(3.0);
                    ui.colored_label(pal.banner_warn.text, &warn.explanation);
                    ui.add_space(6.0);
                    let wb_h = if is_mobile { 34.0 } else { 24.0 };
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                        if !warn.force_sampled_if_exhaustive
                            && ui
                                .add(
                                    egui::Button::new("Continue (Exhaustive)")
                                        .min_size(Vec2::new(136.0, wb_h)),
                                )
                                .on_hover_text(
                                    "Dismiss this warning and continue running Exhaustive search",
                                )
                                .clicked()
                        {
                            action_continue_exhaustive = true;
                        }
                        if warn.suggest_hill_climb
                            && ui
                                .add(
                                    egui::Button::new("Use Hill-climb")
                                        .min_size(Vec2::new(104.0, wb_h)),
                                )
                                .on_hover_text(
                                    "Stop current run, switch to fast evolutionary Hill-climb search, and restart",
                                )
                                .clicked()
                        {
                            action_hill_climb = true;
                        }
                        if warn.force_sampled_if_exhaustive
                            && ui
                                .add(egui::Button::new("Dismiss").min_size(Vec2::new(68.0, wb_h)))
                                .on_hover_text("Hide this notice")
                                .clicked()
                        {
                            action_dismiss = true;
                        }
                    });
                });
            if action_continue_exhaustive {
                self.pending_gen_warning = None;
                if !running {
                    self.gen_options.search_mode = GeneratorSearchMode::Exhaustive;
                    self.start_generation();
                }
            } else if action_hill_climb {
                if let Some(ref mut r) = self.gen_runner {
                    r.stop();
                }
                self.gen_runner = None;
                self.gen_options.search_mode = GeneratorSearchMode::HillClimb;
                self.pending_gen_warning = None;
                self.start_generation();
            } else if action_dismiss {
                self.pending_gen_warning = None;
            }
        }

        if let Some(ref err) = self.gen_error {
            let pal = UiPalette::from_ui(ui);
            ui.add_space(4.0);
            egui::Frame::NONE
                .fill(pal.banner_error.fill)
                .stroke(Stroke::new(1.0, pal.banner_error.stroke))
                .corner_radius(4.0)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.colored_label(pal.banner_error.text, format!("Error: {err}"));
                });
        } else if self.gen_finished_empty && !running {
            ui.add_space(4.0);
            let hint = if self.gen_stats.checked == 0 {
                "No valid placement combinations matched these constraints. Try toggling 'Notchable only' or 'Allow empty voxels', or check that pieces can still move."
                    .to_string()
            } else if self.gen_stats.valid_disassemblable == 0 && self.gen_options.disassemble_only {
                format!(
                    "Checked {} assemblies, but none could be disassembled.",
                    self.gen_stats.checked
                )
            } else if self.gen_options.disassemble_only
                && self.gen_stats.best_level < self.gen_options.min_move_level
            {
                format!(
                    "Found {} disassemblable assemblies, but highest level was L{} (below min L{}).",
                    self.gen_stats.valid_disassemblable,
                    self.gen_stats.best_level,
                    self.gen_options.min_move_level
                )
            } else if self.gen_options.disassemble_only
                && self.gen_options.verify_unique
                && match self.gen_options.sort_by {
                    GeneratorSortBy::HighestLevel => {
                        self.gen_stats.best_level < self.gen_options.verify_unique_min_level
                    }
                    GeneratorSortBy::HighestTotalMoves => {
                        self.gen_stats.best_moves < self.gen_options.verify_unique_min_level
                    }
                }
            {
                match self.gen_options.sort_by {
                    GeneratorSortBy::HighestLevel => format!(
                        "Found {} disassemblable assemblies, but highest level was L{} (below 'Check from level' L{}).",
                        self.gen_stats.valid_disassemblable,
                        self.gen_stats.best_level,
                        self.gen_options.verify_unique_min_level
                    ),
                    GeneratorSortBy::HighestTotalMoves => format!(
                        "Found {} disassemblable assemblies, but highest total moves was {}m (below 'Check from moves' {}m).",
                        self.gen_stats.valid_disassemblable,
                        self.gen_stats.best_moves,
                        self.gen_options.verify_unique_min_level
                    ),
                }
            } else {
                "Finished with 0 matching puzzles.".to_string()
            };
            let pal = UiPalette::from_ui(ui);
            egui::Frame::NONE
                .fill(pal.banner_warn.fill)
                .stroke(Stroke::new(1.0, pal.banner_warn.stroke))
                .corner_radius(4.0)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.colored_label(pal.banner_warn.text, hint);
                });
        }

        ui.add_space(4.0);
        ui.separator();

        // Scrollable Generator / Filter / Validation options underneath the fixed top bar.
        let show_options_body = |this: &mut Self, ui: &mut egui::Ui| {
        let max_var_empty = max_variable_empty_voxels(&this.puzzle);
        if this.last_auto_max_empty != Some(max_var_empty) {
            if this.gen_options.max_empty_voxels > max_var_empty
                || this.gen_options.max_empty_voxels == 0
                || this.last_auto_max_empty == Some(this.gen_options.max_empty_voxels)
            {
                this.gen_options.max_empty_voxels = max_var_empty;
            }
            this.last_auto_max_empty = Some(max_var_empty);
        }

        ui.add_space(2.0);
        egui::CollapsingHeader::new(RichText::new("Generator options").strong())
            .id_salt("gen_opts")
            .default_open(true)
            .show(ui, |ui| {
                ui.add_enabled_ui(!running, |ui| {
                    let prev_mode = this.gen_options.search_mode;
                    let prev_start_from_sol = this.gen_options.start_from_solution;
                    let prev_notchable = this.gen_options.notchable_only;
                    let prev_no_overhang = this.gen_options.no_overhang_only;
                    let prev_balanced = this.gen_options.balanced_pieces;
                    let prev_fills_dim = this.gen_options.piece_fills_dimension;
                    let prev_equal_dim = this.gen_options.equal_per_dimension;
                    let prev_allow_empty = this.gen_options.allow_empty;
                    ui.spacing_mut().item_spacing.y = 4.0;
                    Self::show_search_mode_combo(
                        ui,
                        "gen_search_mode_combo",
                        &mut this.gen_options.search_mode,
                        is_mobile,
                    );
                    checkbox_row_info(
                        ui,
                        &mut this.gen_options.start_from_solution,
                        "Start from solution (evolve / clean)",
                        INFO_GEN_START_FROM_SOLUTION,
                        compact,
                    );
                    if this.gen_options.start_from_solution {
                        let has_solved = !this.puzzle.solutions.is_empty();
                        let has_gen = !this.puzzle.generated_solutions.is_empty();
                        if has_solved && has_gen {
                            let gap = 5.0;
                            let tw = ((ui.available_width() - gap) / 2.0).floor().max(80.0);
                            let th = if is_mobile { 32.0 } else { 22.0 };
                            let s_idx = this.selected_solution.min(this.puzzle.solutions.len() - 1);
                            let g_idx = this
                                .selected_generated
                                .min(this.puzzle.generated_solutions.len() - 1);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                if toggle_button(
                                    ui,
                                    &format!("Solved #{}", s_idx + 1),
                                    Vec2::new(tw, th),
                                    !this.gen_seed_from_generated,
                                    true,
                                )
                                .on_hover_text("Use the currently selected solver solution as the starting seed")
                                .clicked()
                                {
                                    this.gen_seed_from_generated = false;
                                }
                                if toggle_button(
                                    ui,
                                    &format!("Generated #{}", g_idx + 1),
                                    Vec2::new(tw, th),
                                    this.gen_seed_from_generated,
                                    true,
                                )
                                .on_hover_text("Use the currently selected generated puzzle as the starting seed")
                                .clicked()
                                {
                                    this.gen_seed_from_generated = true;
                                }
                            });
                        }
                        let pal = UiPalette::from_ui(ui);
                        if let Some((_, seed_label)) = this.selected_gen_seed() {
                            egui::Frame::NONE
                                .fill(pal.banner_info.fill)
                                .stroke(Stroke::new(1.0, pal.banner_info.stroke))
                                .corner_radius(4.0)
                                .inner_margin(egui::Margin::same(6))
                                .show(ui, |ui| {
                                    ui.colored_label(
                                        pal.banner_info.text,
                                        format!("Seed: {seed_label} (guided Hill-climb)"),
                                    );
                                });
                        } else {
                            egui::Frame::NONE
                                .fill(pal.banner_warn.fill)
                                .stroke(Stroke::new(1.0, pal.banner_warn.stroke))
                                .corner_radius(4.0)
                                .inner_margin(egui::Margin::same(6))
                                .show(ui, |ui| {
                                    ui.colored_label(
                                        pal.banner_warn.text,
                                        "No solution available yet — solve the puzzle first (or generate one) to use as a starting seed.",
                                    );
                                });
                        }
                    }
                    checkbox_row_info(
                        ui,
                        &mut this.gen_options.notchable_only,
                        "Notchable only (saw-cut)",
                        INFO_GEN_NOTCHABLE,
                        compact,
                    );
                    if this.gen_options.notchable_only {
                        Self::show_pref_limit_control(
                            ui,
                            "Max notchable pieces",
                            Some(INFO_GEN_MAX_NOTCHABLE),
                            &mut this.gen_options.max_notchable_combinations,
                            1..=MAX_NOTCHABLE_LIMIT,
                            1_000_000,
                            compact,
                        );
                    }
                    checkbox_row_info(
                        ui,
                        &mut this.gen_options.no_overhang_only,
                        "No overhang (3D print)",
                        INFO_GEN_NO_OVERHANG,
                        compact,
                    );
                    checkbox_row_info(
                        ui,
                        &mut this.gen_options.balanced_pieces,
                        "Balanced pieces",
                        INFO_GEN_BALANCED_PIECES,
                        compact,
                    );
                    if this.gen_options.balanced_pieces {
                        Self::show_pref_limit_control(
                            ui,
                            "Max block difference",
                            Some(INFO_GEN_MAX_PIECE_DIFF),
                            &mut this.gen_options.max_piece_diff,
                            0..=MAX_PIECE_DIFF_LIMIT,
                            16,
                            compact,
                        );
                    }
                    checkbox_row_info(
                        ui,
                        &mut this.gen_options.piece_fills_dimension,
                        "Piece fills dimension",
                        INFO_GEN_PIECE_FILLS_DIM,
                        compact,
                    );
                    checkbox_row_info(
                        ui,
                        &mut this.gen_options.equal_per_dimension,
                        "Equal on each dimension",
                        INFO_GEN_EQUAL_PER_DIM,
                        compact,
                    );
                    if this.gen_options.equal_per_dimension && !prev_equal_dim {
                        this.gen_options.piece_fills_dimension = true;
                    }
                    checkbox_row_info(
                        ui,
                        &mut this.gen_options.allow_empty,
                        "Allow empty voxels (holey)",
                        INFO_GEN_ALLOW_EMPTY,
                        compact,
                    );
                    if this.gen_options.allow_empty && !prev_allow_empty && this.gen_options.max_empty_voxels == 0 {
                        this.gen_options.max_empty_voxels = max_var_empty;
                    }
                    if this.gen_options.allow_empty {
                        if max_var_empty == 0 {
                            ui.weak("0 variable overlap voxels available in current Placements.");
                        } else {
                            this.gen_options.max_empty_voxels =
                                this.gen_options.max_empty_voxels.min(max_var_empty);
                            this.gen_options.min_empty_voxels = this
                                .gen_options
                                .min_empty_voxels
                                .min(this.gen_options.max_empty_voxels);
                            let prev_min = this.gen_options.min_empty_voxels;
                            Self::show_pref_limit_control(
                                ui,
                                "Min empty voxels",
                                Some(INFO_GEN_MIN_EMPTY),
                                &mut this.gen_options.min_empty_voxels,
                                0..=max_var_empty,
                                max_var_empty,
                                compact,
                            );
                            if this.gen_options.min_empty_voxels != prev_min
                                && this.gen_options.min_empty_voxels
                                    > this.gen_options.max_empty_voxels
                            {
                                this.gen_options.max_empty_voxels =
                                    this.gen_options.min_empty_voxels;
                            }
                            let prev_max = this.gen_options.max_empty_voxels;
                            Self::show_pref_limit_control(
                                ui,
                                "Max empty voxels",
                                Some(INFO_GEN_MAX_EMPTY),
                                &mut this.gen_options.max_empty_voxels,
                                0..=max_var_empty,
                                max_var_empty,
                                compact,
                            );
                            if this.gen_options.max_empty_voxels != prev_max
                                && this.gen_options.max_empty_voxels
                                    < this.gen_options.min_empty_voxels
                            {
                                this.gen_options.min_empty_voxels =
                                    this.gen_options.max_empty_voxels;
                            }
                        }
                    }
                    checkbox_row_info(
                        ui,
                        &mut this.gen_options.randomized,
                        "Random search order",
                        INFO_GEN_RANDOMIZED,
                        compact,
                    );
                    if let Some(gpu_name) = puzzlesolver_core::gpu_adapter_name() {
                        let label = format!("Use GPU acceleration ({gpu_name})");
                        checkbox_row_info(
                            ui,
                            &mut this.gen_options.use_gpu,
                            &label,
                            "Offload exact-cover overlap, hole, first-move closure, lock, and canonical symmetry pruning to the GPU via wgpu while CPU threads disassemble surviving candidates in parallel.",
                            compact,
                        );
                    }
                    if this.gen_options.deduplicate {
                        checkbox_row_info(
                            ui,
                            &mut this.gen_options.collapse_mirrors,
                            "Collapse mirror twins (2x faster)",
                            "Include mirror reflections (24x symmetry on 6-piece burrs instead of 12x chiral rotations) to skip mirror-image duplicates during search, cutting GPU & CPU work in half.",
                            compact,
                        );
                    }
                    if this.gen_options.search_mode != prev_mode
                        || this.gen_options.start_from_solution != prev_start_from_sol
                        || this.gen_options.notchable_only != prev_notchable
                        || this.gen_options.no_overhang_only != prev_no_overhang
                        || this.gen_options.balanced_pieces != prev_balanced
                        || this.gen_options.piece_fills_dimension != prev_fills_dim
                        || this.gen_options.equal_per_dimension != prev_equal_dim
                        || this.gen_options.allow_empty != prev_allow_empty
                    {
                        this.pending_gen_warning = None;
                    }
                    if this.gen_options.randomized
                        || this.gen_options.start_from_solution
                        || this.gen_options.search_mode != GeneratorSearchMode::Exhaustive
                    {
                        Self::show_seed_control(ui, &mut this.gen_options.seed, compact);
                    }
                    Self::show_pref_limit_control(
                        ui,
                        "Max sample attempts",
                        Some(INFO_GEN_MAX_SAMPLE_ATTEMPTS),
                        &mut this.gen_options.max_sample_attempts,
                        100..=MAX_SAMPLE_ATTEMPTS_LIMIT,
                        10_000_000,
                        compact,
                    );
                });
            });

        egui::CollapsingHeader::new(RichText::new("Filter options").strong())
            .id_salt("gen_filter_opts")
            .default_open(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.add_enabled_ui(!running, |ui| {
                    checkbox_row_info(
                        ui,
                        &mut this.gen_options.disassemble_only,
                        "Disassemblable only",
                        INFO_GEN_DISASSEMBLE,
                        compact,
                    );
                    Self::show_pref_limit_control(
                        ui,
                        "Min separation level",
                        Some(INFO_GEN_MIN_LEVEL),
                        &mut this.gen_options.min_move_level,
                        1..=MAX_MIN_MOVE_LEVEL_LIMIT,
                        20,
                        compact,
                    );
                    Self::show_pref_limit_control(
                        ui,
                        "Max saved puzzles",
                        Some(INFO_GEN_MAX_SAVED),
                        &mut this.gen_options.max_saved,
                        1..=MAX_GEN_SAVED_LIMIT,
                        200,
                        compact,
                    );
                });
                checkbox_row_info(
                    ui,
                    &mut this.gen_options.diverse_moves_only,
                    "Diverse moves only (unique move seq)",
                    INFO_GEN_DIVERSE_MOVES,
                    compact,
                );
                Self::show_sort_by_combo(
                    ui,
                    "gen_sort_by_combo",
                    &mut this.gen_options.sort_by,
                    is_mobile,
                );
            });

        egui::CollapsingHeader::new(RichText::new("Validation options").strong())
            .id_salt("gen_validation_opts")
            .default_open(false)
            .show(ui, |ui| {
                ui.add_enabled_ui(!running, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    checkbox_row_info(
                        ui,
                        &mut this.gen_options.verify_unique,
                        "Check uniqueness (solver)",
                        INFO_GEN_VERIFY_UNIQUE,
                        compact,
                    );
                    if this.gen_options.verify_unique {
                        let (verify_label, verify_info) = match this.gen_options.sort_by {
                            GeneratorSortBy::HighestLevel => {
                                ("Check from level", INFO_GEN_VERIFY_MIN_LEVEL)
                            }
                            GeneratorSortBy::HighestTotalMoves => {
                                ("Check from moves", INFO_GEN_VERIFY_MIN_MOVES)
                            }
                        };
                        Self::show_pref_limit_control(
                            ui,
                            verify_label,
                            Some(verify_info),
                            &mut this.gen_options.verify_unique_min_level,
                            1..=MAX_VERIFY_MIN_LEVEL_LIMIT,
                            20,
                            compact,
                        );
                        checkbox_row_info(
                            ui,
                            &mut this.gen_options.reject_easier_solutions,
                            "Only keep unique / no easier",
                            INFO_GEN_REJECT_EASIER,
                            compact,
                        );
                        checkbox_row_info(
                            ui,
                            &mut this.gen_options.auto_refine_unique,
                            "Auto-refine easier to unique",
                            INFO_GEN_AUTO_REFINE,
                            compact,
                        );
                    }
                });
            });

        if is_mobile {
            ui.add_space(4.0);
            this.show_generate_results_panel(ui, is_mobile, compact);
        }
        };

        if is_mobile {
            show_options_body(self, ui);
        } else {
            egui::ScrollArea::vertical()
                .id_salt("gen_options_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    show_options_body(self, ui);
                });
        }
    }

    fn ensure_active_gen_folder(&mut self) {
        let label = format_gen_options_folder_label(&self.gen_options);
        if let Some(pos) = self.gen_folders.iter().position(|f| f.label == label) {
            self.active_gen_folder = pos;
        } else {
            self.gen_folders.push(GenerationFolder {
                label,
                by_level: Vec::new(),
                by_moves: Vec::new(),
            });
            self.active_gen_folder = self.gen_folders.len() - 1;
        }
    }

    fn sync_active_gen_folder(&mut self) {
        if self.puzzle.generated_solutions.is_empty() {
            return;
        }
        self.ensure_active_gen_folder();
        let cap = self.gen_options.max_saved.max(1);
        let folder = &mut self.gen_folders[self.active_gen_folder];

        // Merge incoming generated solutions into both `by_level` and `by_moves` subfolders
        // (deduplicating by canonical grid data) so both rankings are always preserved.
        let merge_bucket = |bucket: &mut Vec<PuzzleSolution>,
                            incoming: &[PuzzleSolution],
                            sort_by: GeneratorSortBy| {
            for sol in incoming {
                if !bucket.iter().any(|b| b.grid.data == sol.grid.data) {
                    bucket.push(sol.clone());
                } else if let Some(existing) = bucket.iter_mut().find(|b| b.grid.data == sol.grid.data)
                {
                    if sol.uniqueness.is_some() && existing.uniqueness.is_none() {
                        existing.uniqueness = sol.uniqueness;
                    }
                }
            }
            bucket.sort_by(|a, b| {
                let ra = solution_rank_u64_by(a, sort_by);
                let rb = solution_rank_u64_by(b, sort_by);
                rb.cmp(&ra).then_with(|| a.grid.data.cmp(&b.grid.data))
            });
            bucket.truncate(cap);
        };

        merge_bucket(
            &mut folder.by_level,
            &self.puzzle.generated_solutions,
            GeneratorSortBy::HighestLevel,
        );
        merge_bucket(
            &mut folder.by_moves,
            &self.puzzle.generated_solutions,
            GeneratorSortBy::HighestTotalMoves,
        );
    }

    fn show_generate_results_panel(&mut self, ui: &mut egui::Ui, is_mobile: bool, compact: bool) {
        let running = self.gen_runner.as_ref().is_some_and(|r| r.is_running());

        // If a .puz was loaded with generated_solutions, ensure at least one folder mirrors them.
        if !self.puzzle.generated_solutions.is_empty() && self.gen_folders.is_empty() {
            self.sync_active_gen_folder();
        }

        egui::CollapsingHeader::new(RichText::new("Progress & Statistics").strong())
            .id_salt("gen_progress_stats")
            .default_open(true)
            .show(ui, |ui| {
        let prog = if self.gen_stats.progress_ppb > 0 {
            (self.gen_stats.progress_ppb as f64 / 100_000_000_000.0).clamp(0.0, 1.0) as f32
        } else {
            (self.gen_stats.progress as f32 / 100_000.0).clamp(0.0, 1.0)
        };
        let bar_h = if is_mobile { 24.0 } else { 20.0 };
        ui.add(
            egui::ProgressBar::new(prog)
                .desired_height(bar_h)
                .text(format_progress_pct_ppb(
                    self.gen_stats.progress,
                    self.gen_stats.progress_ppb,
                ))
                .animate(running),
        );
        ui.add_space(4.0);
        let thread_suffix = if running && self.gen_active_threads > 0 {
            if self.gen_stats.using_gpu {
                format!(" • GPU + {}t", self.gen_active_threads)
            } else {
                format!(" • {}t", self.gen_active_threads)
            }
        } else if self.gen_stats.using_gpu {
            " • GPU".to_string()
        } else {
            String::new()
        };
        let mode_str = if self.gen_stats.is_hill_climb {
            let label = if self.gen_options.start_from_solution {
                "Evolve from solution"
            } else {
                "Hill-climb"
            };
            format!(
                "{label} ({} max){thread_suffix}",
                self.gen_options.max_sample_attempts
            )
        } else if self.gen_stats.is_sampled {
            format!(
                "Sampled ({} max){thread_suffix}",
                self.gen_options.max_sample_attempts
            )
        } else if running || self.gen_stats.checked > 0 || self.gen_stats.pruned > 0 {
            format!("Exhaustive{thread_suffix}")
        } else {
            "—".to_string()
        };
        let best_dl = DisassemblyLevel {
            first_separation: self.gen_stats.best_level,
            first_split_pieces: self.gen_stats.best_split_pieces,
            total_moves: self.gen_stats.best_moves,
        };
        // (label, value, bold, is_sub_row, tooltip)
        let mut rows: Vec<(&str, String, bool, bool, Option<&str>)> = vec![
            (
                "Mode:",
                mode_str,
                self.gen_stats.is_sampled || self.gen_stats.is_hill_climb,
                false,
                Some(INFO_GEN_MODE),
            ),
            ("Checked:", self.gen_stats.checked.to_string(), false, false, None),
            ("Connected:", self.gen_stats.valid_connected.to_string(), false, false, None),
            (
                "Disassemblable:",
                self.gen_stats.valid_disassemblable.to_string(),
                true,
                false,
                None,
            ),
            (
                "Best level / moves:",
                format!("{} ({}m)", best_dl.format_label(), self.gen_stats.best_moves),
                true,
                false,
                None,
            ),
            (
                "Saved:",
                format!(
                    "{} / {}",
                    self.puzzle.generated_solutions.len(),
                    self.gen_options.max_saved
                ),
                false,
                false,
                None,
            ),
        ];
        if self.gen_options.verify_unique || self.gen_stats.uniqueness_checked > 0 {
            rows.push((
                "Verified unique:",
                self.gen_stats.unique_verified.to_string(),
                self.gen_stats.unique_verified > 0,
                false,
                Some(INFO_GEN_VERIFY_UNIQUE),
            ));
            rows.push((
                "Checked:",
                self.gen_stats.uniqueness_checked.to_string(),
                false,
                true,
                Some("High-level candidates verified with the full assembly solver."),
            ));
            if self.gen_options.auto_refine_unique || self.gen_stats.uniqueness_refined > 0 {
                rows.push((
                    "Refined:",
                    self.gen_stats.uniqueness_refined.to_string(),
                    self.gen_stats.uniqueness_refined > 0,
                    true,
                    Some("Candidates with easier assemblies automatically refined to unique via small non-critical voxel edits."),
                ));
            }
            if self.gen_options.reject_easier_solutions || self.gen_stats.uniqueness_rejected > 0 {
                rows.push((
                    "Rejected (easier):",
                    self.gen_stats.uniqueness_rejected.to_string(),
                    false,
                    true,
                    Some("Candidates skipped because an easier alternative assembly existed."),
                ));
            }
        }
        rows.push((
            "Elapsed:",
            format_timespan_ms(self.gen_stats.elapsed_ms),
            false,
            false,
            None,
        ));
        rows.push((
            "Est. remaining:",
            estimate_remaining_str(
                self.gen_stats.elapsed_ms,
                self.gen_stats.progress.max(0) as u32,
                running,
            ),
            false,
            false,
            Some("Estimated remaining time at the current progress rate."),
        ));
        let row_h = if is_mobile { 28.0 } else { 24.0 };
        let sub_row_h = if is_mobile { 24.0 } else { 20.0 };
        for (idx, (label, val, bold, is_sub, tip)) in rows.iter().enumerate() {
            let w = ui.available_width().max(120.0);
            let h = if *is_sub { sub_row_h } else { row_h };
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
            if let Some(t) = tip {
                resp.on_hover_text(*t);
            }
            let pal = UiPalette::from_ui(ui);
            if idx % 2 == 1 {
                ui.painter().rect_filled(rect, 3.0, pal.subtle_stripe);
            }
            let p = ui.painter();
            let font = if *is_sub {
                egui::TextStyle::Small.resolve(ui.style())
            } else {
                egui::TextStyle::Body.resolve(ui.style())
            };
            let left_pad = if *is_sub { 20.0 } else { 8.0 };
            let label_col = if *is_sub {
                pal.text_muted
            } else {
                pal.text_secondary
            };
            p.text(
                egui::Pos2::new(rect.left() + left_pad, rect.center().y),
                egui::Align2::LEFT_CENTER,
                *label,
                font.clone(),
                label_col,
            );
            p.text(
                egui::Pos2::new(rect.right() - 8.0, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                val,
                font,
                if *bold {
                    pal.text_primary
                } else if *is_sub {
                    pal.text_secondary
                } else {
                    pal.list_row_text
                },
            );
        }

        ui.add_space(4.0);
        ui.weak("Bill Cutler 6-piece burr benchmarks: notchable solid -> 314 (max L2); general solid -> 119,979 (max L3); holey notchable -> 13.7M (max L10).");
        });

        if !self.puzzle.generated_solutions.is_empty() {
            ui.separator();
            let sort_by = self.gen_options.sort_by;
            let mut sorted_indices: Vec<usize> = (0..self.puzzle.generated_solutions.len()).collect();
            sorted_indices.sort_by(|&a, &b| {
                let sa = &self.puzzle.generated_solutions[a];
                let sb = &self.puzzle.generated_solutions[b];
                let ra = solution_rank_u64_by(sa, sort_by);
                let rb = solution_rank_u64_by(sb, sort_by);
                rb.cmp(&ra).then_with(|| sa.grid.data.cmp(&sb.grid.data))
            });
            let visible_indices: Vec<usize> = if self.gen_options.diverse_moves_only {
                let mut seen_moves: std::collections::HashSet<Vec<u8>> =
                    std::collections::HashSet::new();
                sorted_indices
                    .into_iter()
                    .filter(|&i| {
                        let sol = &self.puzzle.generated_solutions[i];
                        sol.shifts.is_empty()
                            || seen_moves.insert(canonical_move_signature(&sol.shifts))
                    })
                    .collect()
            } else {
                sorted_indices
            };
            if !visible_indices.is_empty() && !visible_indices.contains(&self.selected_generated) {
                self.selected_generated = visible_indices[0];
            }
            let total_gen = self.puzzle.generated_solutions.len();
            let list_heading = if visible_indices.len() < total_gen {
                format!(
                    "Generated puzzles ({} diverse of {})",
                    visible_indices.len(),
                    total_gen
                )
            } else {
                match sort_by {
                    GeneratorSortBy::HighestLevel => {
                        "Generated puzzles (highest level first)".to_string()
                    }
                    GeneratorSortBy::HighestTotalMoves => {
                        "Generated puzzles (most moves first)".to_string()
                    }
                }
            };
            ui.label(RichText::new(list_heading).strong());

            let refine_running = self.refine_runner.as_ref().is_some_and(|r| r.is_running());
            let refine_stopping = self.refine_runner.as_ref().is_some_and(|r| r.is_stopping());
            let act_gap = 6.0;
            let act_bw = ((ui.available_width() - act_gap) / 2.0).floor().max(90.0);
            let act_bh = if is_mobile { 36.0 } else { 26.0 };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = act_gap;
                if refine_running {
                    let rlabel = if refine_stopping {
                        "Stopping…"
                    } else {
                        "Stop check / refine"
                    };
                    if media_button(
                        ui,
                        MediaIcon::Stop,
                        Some(rlabel),
                        ui.available_width().max(120.0),
                        act_bh,
                        !refine_stopping,
                    )
                    .on_hover_text("Stop the running uniqueness check or refinement")
                    .clicked()
                    {
                        if let Some(ref mut rr) = self.refine_runner {
                            rr.stop();
                        }
                    }
                } else {
                    let can_act = !running
                        && self
                            .puzzle
                            .generated_solutions
                            .get(self.selected_generated)
                            .is_some();
                    if ui
                        .add_enabled(
                            can_act,
                            egui::Button::new("Check unique").min_size(Vec2::new(act_bw, act_bh)),
                        )
                        .on_hover_text(INFO_GEN_CHECK_UNIQUE_BTN)
                        .on_disabled_hover_text(INFO_GEN_CHECK_UNIQUE_BTN)
                        .clicked()
                    {
                        if let Some(sol) = self
                            .puzzle
                            .generated_solutions
                            .get(self.selected_generated)
                            .cloned()
                        {
                            self.refine_status = Some((
                                format!(
                                    "Checking uniqueness of #{}…",
                                    self.selected_generated + 1
                                ),
                                false,
                            ));
                            let mut refine_puzzle = self.puzzle.clone();
                            refine_puzzle.generated_solutions.clear();
                            self.refine_runner = Some(RefineRunner::start_check(
                                refine_puzzle,
                                sol,
                                self.selected_generated,
                                true,
                            ));
                        }
                    }
                    if ui
                        .add_enabled(
                            can_act,
                            egui::Button::new("Make unique").min_size(Vec2::new(act_bw, act_bh)),
                        )
                        .on_hover_text(INFO_GEN_MAKE_UNIQUE_BTN)
                        .on_disabled_hover_text(INFO_GEN_MAKE_UNIQUE_BTN)
                        .clicked()
                    {
                        if let Some(sol) = self
                            .puzzle
                            .generated_solutions
                            .get(self.selected_generated)
                            .cloned()
                        {
                            let ropts = RefineOptions {
                                require_connected: true,
                                notchable_only: self.gen_options.notchable_only,
                                no_overhang_only: self.gen_options.no_overhang_only,
                                balanced_pieces: self.gen_options.balanced_pieces,
                                max_piece_diff: self.gen_options.max_piece_diff,
                                piece_fills_dimension: self.gen_options.piece_fills_dimension,
                                equal_per_dimension: self.gen_options.equal_per_dimension,
                                allow_empty: self.gen_options.allow_empty,
                                min_empty_voxels: self.gen_options.min_empty_voxels,
                                max_empty_voxels: self.gen_options.max_empty_voxels,
                                max_edits: 3,
                                require_strictly_unique: true,
                                ..Default::default()
                            };
                            self.refine_status = Some((
                                format!(
                                    "Analyzing critical path & searching small fixes for #{}…",
                                    self.selected_generated + 1
                                ),
                                false,
                            ));
                            let mut refine_puzzle = self.puzzle.clone();
                            refine_puzzle.generated_solutions.clear();
                            self.refine_runner = Some(RefineRunner::start_refine(
                                refine_puzzle,
                                sol,
                                self.selected_generated,
                                ropts,
                            ));
                        }
                    }
                }
            });

            if let Some((ref msg, is_good)) = self.refine_status {
                let pal = UiPalette::from_ui(ui);
                ui.add_space(4.0);
                let style = if is_good {
                    pal.banner_success
                } else {
                    pal.banner_neutral
                };
                egui::Frame::NONE
                    .fill(style.fill)
                    .stroke(Stroke::new(1.0, style.stroke))
                    .corner_radius(4.0)
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ui.colored_label(style.text, msg);
                    });
            }
            ui.add_space(4.0);
            checkbox_row_info(
                ui,
                &mut self.gen_show_pieces,
                "Show pieces",
                INFO_GEN_SHOW_PIECES,
                compact,
            );
            ui.add_space(4.0);

            let mut scroll_to_gen = false;
            if visible_indices.len() > 1
                && !self.has_open_modal_dialog()
                && !ui.ctx().egui_wants_keyboard_input()
            {
                let nav_delta: Option<isize> = ui.ctx().input(|i| {
                    if i.key_pressed(egui::Key::ArrowDown) {
                        Some(1)
                    } else if i.key_pressed(egui::Key::ArrowUp) {
                        Some(-1)
                    } else if i.key_pressed(egui::Key::PageDown) {
                        Some(10)
                    } else if i.key_pressed(egui::Key::PageUp) {
                        Some(-10)
                    } else if i.key_pressed(egui::Key::Home) {
                        Some(isize::MIN)
                    } else if i.key_pressed(egui::Key::End) {
                        Some(isize::MAX)
                    } else {
                        None
                    }
                });
                if let Some(delta) = nav_delta {
                    let cur_pos = visible_indices
                        .iter()
                        .position(|&idx| idx == self.selected_generated)
                        .unwrap_or(0);
                    let last = visible_indices.len() - 1;
                    let next_pos = match delta {
                        isize::MIN => 0,
                        isize::MAX => last,
                        d => (cur_pos as isize + d).clamp(0, last as isize) as usize,
                    };
                    let next_idx = visible_indices[next_pos];
                    if next_idx != self.selected_generated {
                        self.selected_generated = next_idx;
                        scroll_to_gen = true;
                    }
                }
            }

            let mut select_sol: Option<(PuzzleSolution, usize, bool)> = None;
            let mut play_sol: Option<PuzzleSolution> = None;
            let mut load_sol: Option<PuzzleSolution> = None;
            let btn_h = if is_mobile { 32.0 } else { 22.0 };
            let btn_w = if is_mobile { 56.0 } else { 44.0 };
            let row_h = if is_mobile { 38.0 } else { 26.0 };
            let gap = 4.0;
            let diverse_only = self.gen_options.diverse_moves_only;
            let selected_grid_data = self
                .puzzle
                .generated_solutions
                .get(self.selected_generated)
                .map(|s| s.grid.data.clone());
            let sort_moves_first = self.gen_options.sort_by == GeneratorSortBy::HighestTotalMoves;
            let active_tree_loc = self
                .selected_gen_tree_loc
                .unwrap_or((self.active_gen_folder, sort_moves_first));

            let render_sol_list = |ui: &mut egui::Ui,
                                   folder_idx: usize,
                                   is_moves_bucket: bool,
                                   sols: &[PuzzleSolution],
                                   select_sol: &mut Option<(PuzzleSolution, usize, bool)>,
                                   play_sol: &mut Option<PuzzleSolution>,
                                   load_sol: &mut Option<PuzzleSolution>| {
                let row_avail = ui.available_width();
                let mut seen_moves: std::collections::HashSet<Vec<u8>> =
                    std::collections::HashSet::new();
                let mut disp_pos = 0usize;
                for sol in sols {
                    if diverse_only
                        && !sol.shifts.is_empty()
                        && !seen_moves.insert(canonical_move_signature(&sol.shifts))
                    {
                        continue;
                    }
                    disp_pos += 1;
                    let dl = disassembly_level(sol);
                    let lvl_label = dl.format_label();
                    let moves = dl.total_moves;
                    let pal = UiPalette::from_ui(ui);
                    let badge: Option<(String, Color32)> = match sol.uniqueness {
                        Some(u) if u.is_unique_assembly => {
                            Some(("Unique".to_string(), pal.success_text))
                        }
                        Some(u) if u.has_no_easier_solution => {
                            Some(("No easier".to_string(), pal.info_text_soft))
                        }
                        Some(u) => Some((
                            format!("min L{}", u.min_level.unwrap_or(0)),
                            pal.warn_text_soft,
                        )),
                        None => None,
                    };
                    let txt = format!("#{disp_pos}: {lvl_label} • {moves}m");
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        let label_w = (row_avail - btn_w * 2.0 - gap * 2.0 - 8.0).max(60.0);
                        let (rrect, rresp) =
                            ui.allocate_exact_size(Vec2::new(label_w, row_h), Sense::click());
                        let selected = active_tree_loc == (folder_idx, is_moves_bucket)
                            && selected_grid_data
                                .as_ref()
                                .is_some_and(|d| *d == sol.grid.data);
                        let p = ui.painter();
                        if selected {
                            p.rect_filled(rrect, 4.0, pal.accent_bg);
                        } else if rresp.hovered() {
                            p.rect_filled(rrect, 4.0, pal.list_row_bg);
                        }
                        p.text(
                            egui::Pos2::new(rrect.left() + 6.0, rrect.center().y),
                            egui::Align2::LEFT_CENTER,
                            txt,
                            egui::TextStyle::Button.resolve(ui.style()),
                            if selected {
                                pal.accent_fg
                            } else {
                                pal.list_row_text
                            },
                        );
                        if let Some((btxt, bcol)) = badge {
                            p.text(
                                egui::Pos2::new(rrect.right() - 4.0, rrect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                btxt,
                                egui::TextStyle::Small.resolve(ui.style()),
                                if selected { pal.accent_fg } else { bcol },
                            );
                        }
                        if rresp.hovered() {
                            let stages = disassembly_stage_levels(&sol.shifts, sol.grid.max);
                            let stage_str: String = stages
                                .iter()
                                .map(ToString::to_string)
                                .collect::<Vec<_>>()
                                .join(".");
                            let split_note = if dl.first_split_pieces > 1 {
                                format!("{}-piece split", dl.first_split_pieces)
                            } else {
                                "single piece exit".to_string()
                            };
                            let faces = solution_piece_faces(&sol.grid);
                            rresp.clone().on_hover_text(format!(
                                "Level {} ({split_note}; stage moves: {stage_str}; {moves} total moves; {faces} piece faces)",
                                dl.first_separation
                            ));
                        }
                        if selected && scroll_to_gen {
                            rresp.scroll_to_me(Some(egui::Align::Center));
                        }
                        if rresp.clicked() {
                            *select_sol = Some((sol.clone(), folder_idx, is_moves_bucket));
                        }
                        if ui
                            .add_sized([btn_w, btn_h], egui::Button::new("Play").truncate())
                            .on_hover_text("Load solution into Play mode to animate disassembly")
                            .clicked()
                        {
                            *play_sol = Some(sol.clone());
                        }
                        if ui
                            .add_sized([btn_w, btn_h], egui::Button::new("Load").truncate())
                            .on_hover_text("Extract pieces from this generated solution into Pieces")
                            .clicked()
                        {
                            *load_sol = Some(sol.clone());
                        }
                    });
                }
            };

            let folders_snapshot = self.gen_folders.clone();
            let active_folder_idx = self.active_gen_folder;
            for (f_idx, folder) in folders_snapshot.iter().enumerate() {
                let folder_title = format!("{} ({})", folder.label, folder.by_level.len());
                egui::CollapsingHeader::new(RichText::new(folder_title).strong())
                    .id_salt(("gen_folder", f_idx, &folder.label))
                    .default_open(f_idx == active_folder_idx || folders_snapshot.len() == 1)
                    .show(ui, |ui| {
                        egui::CollapsingHeader::new(format!(
                            "Highest Level ({})",
                            folder.by_level.len()
                        ))
                        .id_salt(("gen_folder_lvl", f_idx))
                        .default_open(!sort_moves_first)
                        .show(ui, |ui| {
                            render_sol_list(
                                ui,
                                f_idx,
                                false,
                                &folder.by_level,
                                &mut select_sol,
                                &mut play_sol,
                                &mut load_sol,
                            );
                        });
                        egui::CollapsingHeader::new(format!(
                            "Highest Moves ({})",
                            folder.by_moves.len()
                        ))
                        .id_salt(("gen_folder_mov", f_idx))
                        .default_open(sort_moves_first)
                        .show(ui, |ui| {
                            render_sol_list(
                                ui,
                                f_idx,
                                true,
                                &folder.by_moves,
                                &mut select_sol,
                                &mut play_sol,
                                &mut load_sol,
                            );
                        });
                    });
            }

            if let Some((sol, f_idx, is_moves)) = select_sol {
                self.selected_gen_tree_loc = Some((f_idx, is_moves));
                if let Some(pos) = self
                    .puzzle
                    .generated_solutions
                    .iter()
                    .position(|s| s.grid.data == sol.grid.data)
                {
                    self.selected_generated = pos;
                } else {
                    self.puzzle.generated_solutions.push(sol);
                    self.selected_generated = self.puzzle.generated_solutions.len() - 1;
                }
            }
            if let Some(mut sol) = play_sol {
                let pieces = extract_pieces_from_solution_oriented(
                    &sol,
                    self.gen_options.no_overhang_only,
                );
                self.push_snapshot(self.capture_snapshot());
                self.puzzle.pieces = pieces;
                let default_dist = self.camera.distance;
                populate_default_cameras(&mut sol, default_dist);
                self.puzzle.solutions = vec![sol];
                self.puzzle.solve_analyzed = false;
                self.selected_solution = 0;
                self.play_progress = 0.0;
                self.is_playing = true;
                self.play_dir = 1.0;
                self.mode = AppMode::Solutions;
                self.status_message = "Playing generated puzzle".to_string();
            }
            if let Some(mut sol) = load_sol {
                let pieces = extract_pieces_from_solution_oriented(
                    &sol,
                    self.gen_options.no_overhang_only,
                );
                let count = pieces.len();
                self.push_snapshot(self.capture_snapshot());
                self.puzzle.pieces = pieces;
                let default_dist = self.camera.distance;
                populate_default_cameras(&mut sol, default_dist);
                self.puzzle.solutions = vec![sol];
                self.puzzle.solve_analyzed = false;
                self.selected_piece = 0;
                self.selected_solution = 0;
                self.mode = AppMode::Pieces;
                if is_mobile {
                    self.mobile_design_submode = true;
                }
                self.status_message = format!("Extracted {count} pieces from generated puzzle");
            }
        }
    }

    fn clear_generation_state(&mut self) {
        self.puzzle.generated_solutions.clear();
        self.gen_folders.clear();
        self.active_gen_folder = 0;
        self.selected_gen_tree_loc = None;
        self.puzzle.generator_state = None;
        self.puzzle.generator_stats = None;
        self.gen_stats = GeneratorStats::default();
        self.gen_active_threads = 0;
        self.selected_generated = 0;
        self.gen_show_pieces = false;
        self.gen_active_seed = None;
        self.gen_error = None;
        self.pending_gen_warning = None;
        self.gen_finished_empty = false;
        self.ensure_active_gen_folder();
        self.right_panel_tab = RightPanelTab::Generated;
        self.show_view_panel = true;
        if let Some(ref mut rr) = self.refine_runner {
            rr.stop();
        }
        self.refine_runner = None;
        self.refine_status = None;
        self.mark_web_autosave_dirty(true);
    }

    fn current_solution_grid(&self) -> Option<&VoxelGrid> {
        self.puzzle
            .solutions
            .get(self.selected_solution)
            .or_else(|| self.puzzle.solutions.first())
            .or_else(|| self.puzzle.generated_solutions.get(self.selected_generated))
            .or_else(|| self.puzzle.generated_solutions.first())
            .map(|s| &s.grid)
    }

    fn selected_gen_seed(&self) -> Option<(&VoxelGrid, String)> {
        let format_sol = |prefix: &str, idx: usize, sol: &PuzzleSolution| -> String {
            let dl = disassembly_level(sol);
            let faces = solution_piece_faces(&sol.grid);
            format!(
                "{prefix} #{} ({} • {}m • {faces} faces)",
                idx + 1,
                dl.format_label(),
                dl.total_moves
            )
        };
        if self.gen_seed_from_generated && !self.puzzle.generated_solutions.is_empty() {
            let idx = self
                .selected_generated
                .min(self.puzzle.generated_solutions.len() - 1);
            let sol = &self.puzzle.generated_solutions[idx];
            return Some((&sol.grid, format_sol("Generated", idx, sol)));
        }
        if !self.puzzle.solutions.is_empty() {
            let idx = self
                .selected_solution
                .min(self.puzzle.solutions.len() - 1);
            let sol = &self.puzzle.solutions[idx];
            return Some((&sol.grid, format_sol("Solved", idx, sol)));
        }
        if !self.puzzle.generated_solutions.is_empty() {
            let idx = self
                .selected_generated
                .min(self.puzzle.generated_solutions.len() - 1);
            let sol = &self.puzzle.generated_solutions[idx];
            return Some((&sol.grid, format_sol("Generated", idx, sol)));
        }
        None
    }

    fn start_generation(&mut self) {
        self.gen_options.require_connected = true;
        self.gen_options.deduplicate = true;
        self.gen_options.max_non_notchable_voxels = MAX_NON_NOTCHABLE_VOXELS_LIMIT;
        let seed_grid = if self.gen_options.start_from_solution {
            self.selected_gen_seed().map(|(g, _)| g.clone())
        } else {
            None
        };
        self.gen_active_seed = seed_grid.clone();
        self.pending_gen_warning = None;
        self.gen_stats = GeneratorStats::default();
        self.gen_active_threads = 0;
        self.puzzle.generator_state = None;
        self.gen_error = None;
        self.gen_finished_empty = false;
        self.ensure_active_gen_folder();
        self.right_panel_tab = RightPanelTab::Generated;
        self.show_view_panel = true;
        if let Some(ref mut rr) = self.refine_runner {
            rr.stop();
        }
        self.refine_runner = None;
        self.refine_status = None;
        self.gen_runner = Some(GeneratorRunner::start_with_seed(
            self.puzzle.clone(),
            self.gen_options.clone(),
            self.prefs.generating.max_threads,
            seed_grid,
            self.puzzle.generated_solutions.clone(),
        ));
        self.status_message = if self.gen_options.start_from_solution {
            "Evolving from solution…".to_string()
        } else {
            "Generating burrs…".to_string()
        };
    }

    fn resume_generation(&mut self) {
        let Some(cp) = self.puzzle.generator_state.clone() else {
            self.start_generation();
            return;
        };
        self.gen_options.require_connected = true;
        self.gen_options.deduplicate = true;
        self.gen_options.max_non_notchable_voxels = MAX_NON_NOTCHABLE_VOXELS_LIMIT;
        let seed_grid = if self.gen_options.start_from_solution {
            self.gen_active_seed
                .clone()
                .or_else(|| self.selected_gen_seed().map(|(g, _)| g.clone()))
        } else {
            None
        };
        self.pending_gen_warning = None;
        self.gen_error = None;
        self.gen_finished_empty = false;
        self.ensure_active_gen_folder();
        self.right_panel_tab = RightPanelTab::Generated;
        self.show_view_panel = true;
        if let Some(ref mut rr) = self.refine_runner {
            rr.stop();
        }
        self.refine_runner = None;
        self.refine_status = None;
        self.gen_runner = Some(GeneratorRunner::resume_with_seed(
            self.puzzle.clone(),
            self.gen_options.clone(),
            self.prefs.generating.max_threads,
            seed_grid,
            self.gen_stats.clone(),
            self.puzzle.generated_solutions.clone(),
            cp,
        ));
        self.status_message = format!(
            "Resuming generation from {:.1}%…",
            self.gen_stats.progress as f32 / 1000.0
        );
    }

    fn show_solutions_playback(&mut self, ui: &mut egui::Ui, is_mobile: bool, compact: bool) {
        if self.puzzle.solutions.is_empty() {
            ui.weak("No solutions available yet. Click Start solving above or open a solved .puz file.");
            return;
        }

        let sol_count = self.puzzle.solutions.len();
        if self.selected_solution >= sol_count {
            self.selected_solution = sol_count - 1;
        }

        let cur_max_step = self.puzzle.solutions[self.selected_solution]
            .positions
            .len()
            .saturating_sub(1);
        if sol_count > 1 {
            if !self.has_open_modal_dialog() && !ui.ctx().egui_wants_keyboard_input() {
                let cur = self.selected_solution;
                let last = sol_count - 1;
                let nav_delta: Option<isize> = ui.ctx().input(|i| {
                    if i.key_pressed(egui::Key::ArrowRight)
                        || (cur_max_step == 0 && i.key_pressed(egui::Key::ArrowDown))
                    {
                        Some(1)
                    } else if i.key_pressed(egui::Key::ArrowLeft)
                        || (cur_max_step == 0 && i.key_pressed(egui::Key::ArrowUp))
                    {
                        Some(-1)
                    } else if cur_max_step == 0 && i.key_pressed(egui::Key::PageDown) {
                        Some(10)
                    } else if cur_max_step == 0 && i.key_pressed(egui::Key::PageUp) {
                        Some(-10)
                    } else if cur_max_step == 0 && i.key_pressed(egui::Key::Home) {
                        Some(isize::MIN)
                    } else if cur_max_step == 0 && i.key_pressed(egui::Key::End) {
                        Some(isize::MAX)
                    } else {
                        None
                    }
                });
                if let Some(delta) = nav_delta {
                    let next = match delta {
                        isize::MIN => 0,
                        isize::MAX => last,
                        d => (cur as isize + d).clamp(0, last as isize) as usize,
                    };
                    if next != self.selected_solution {
                        self.selected_solution = next;
                        self.play_progress = 0.0;
                        self.is_playing = false;
                    }
                }
            }
            let mut idx_1based = self.selected_solution + 1;
            let txt = format!("{idx_1based} / {sol_count}");
            if full_slider(ui, "Solution", Some(&txt), &mut idx_1based, 1..=sol_count, compact)
                .changed()
            {
                self.selected_solution = idx_1based - 1;
                self.play_progress = 0.0;
                self.is_playing = false;
            }
        } else {
            ui.horizontal(|ui| {
                ui.label("Solution");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak(format!("1 / {sol_count}"));
                });
            });
        }

        let (num_steps, level_str, sep_info, counted_moves, stage_str) = {
            let sol = &self.puzzle.solutions[self.selected_solution];
            let counted = self.prefs.solving.move_count_mode.count_moves(sol);
            let stages = if self.prefs.solving.show_stage_levels && sol.shifts.len() > 1 {
                let st = puzzlesolver_core::disassembly_stage_levels(&sol.shifts, sol.grid.max);
                if st.is_empty() {
                    String::new()
                } else {
                    st.iter()
                        .map(|n| n.to_string())
                        .collect::<Vec<_>>()
                        .join(".")
                }
            } else {
                String::new()
            };
            (
                sol.positions.len(),
                sol.shift_level_string(),
                sol.separation_info.clone(),
                counted,
                stages,
            )
        };
        if !level_str.is_empty() {
            let mut summary = format!("Shift levels: {level_str}  •  {counted_moves} moves");
            if !stage_str.is_empty() {
                summary.push_str(&format!("  (stages: {stage_str})"));
            }
            ui.weak(summary);
        } else if let Some(ref info) = sep_info {
            ui.weak(format!(
                "Separation info: {info} (assembly only — re-solve for moves)"
            ));
        }

        ui.separator();

        // Explode view slider placed right above Disassembly step
        Self::show_explode_control(
            ui,
            "Explode",
            Some(INFO_VIEW_EXPLODE),
            &mut self.render_options.exploded,
            compact,
        );
        ui.add_space(4.0);

        // Step scrubber & playback buttons
        let max_step = num_steps.saturating_sub(1);
        let step_txt = format!("{:.1} / {}", self.play_progress, max_step);
        if max_step > 0 {
            if full_slider_info(
                ui,
                "Disassembly step",
                Some(&step_txt),
                INFO_PLAY_STEP,
                &mut self.play_progress,
                0.0..=(max_step as f32),
                compact,
            )
            .changed()
            {
                self.is_playing = false;
            }
        } else {
            ui.horizontal(|ui| {
                info_icon(ui, INFO_PLAY_STEP);
                ui.label(format!("Disassembly step: {step_txt}"))
                    .on_hover_text(INFO_PLAY_STEP);
            });
        }
        ui.add_space(4.0);

        // Exactly 5 playback controls stretched evenly across full width.
        let gap = 6.0;
        let avail = ui.available_width().max(220.0);
        let play_w = ((avail - gap * 4.0) * 0.30).floor().max(72.0);
        let small_w = ((avail - gap * 4.0 - play_w) / 4.0).floor().max(32.0);
        let btn_h = if is_mobile { 42.0 } else { 30.0 };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if media_button(ui, MediaIcon::First, None, small_w, btn_h, max_step > 0)
                .on_hover_text("Reset to assembled")
                .clicked()
            {
                self.play_progress = 0.0;
                self.is_playing = false;
            }
            if media_button(ui, MediaIcon::Prev, None, small_w, btn_h, max_step > 0)
                .on_hover_text("Previous step")
                .clicked()
            {
                self.play_progress = (self.play_progress.floor() - 1.0).max(0.0);
                self.is_playing = false;
            }
            let (play_icon, play_label, play_tip) = if self.is_playing {
                (MediaIcon::Pause, "Pause", "Pause disassembly animation")
            } else {
                (MediaIcon::Play, "Play", "Animate the disassembly steps")
            };
            if media_button(ui, play_icon, Some(play_label), play_w, btn_h, max_step > 0)
                .on_hover_text(play_tip)
                .clicked()
            {
                self.is_playing = !self.is_playing;
                if self.is_playing && self.play_progress >= max_step as f32 {
                    self.play_progress = 0.0;
                    self.play_dir = 1.0;
                }
            }
            if media_button(ui, MediaIcon::Next, None, small_w, btn_h, max_step > 0)
                .on_hover_text("Next step")
                .clicked()
            {
                self.play_progress = (self.play_progress.floor() + 1.0).min(max_step as f32);
                self.is_playing = false;
            }
            if media_button(ui, MediaIcon::Last, None, small_w, btn_h, max_step > 0)
                .on_hover_text("Jump to end")
                .clicked()
            {
                self.play_progress = max_step as f32;
                self.is_playing = false;
            }
        });

        ui.add_space(4.0);
        egui::CollapsingHeader::new(RichText::new("Playback options").strong())
            .id_salt("play_opts")
            .default_open(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                checkbox_row_info(ui, &mut self.play_ping_pong, "Loop", INFO_PLAY_LOOP, compact);
                checkbox_row_info(ui, &mut self.auto_camera, "Auto Cam", INFO_PLAY_AUTO_CAM, compact);
                ui.add_enabled_ui(self.auto_camera, |ui| {
                    checkbox_row_info(
                        ui,
                        &mut self.camera_separate,
                        "Camera separate",
                        INFO_PLAY_CAM_SEPARATE,
                        compact,
                    );
                    let cam_spd_txt = format!("{:.1}×", self.auto_cam_speed);
                    full_slider_info(
                        ui,
                        "Camera speed",
                        Some(&cam_spd_txt),
                        INFO_PLAY_CAM_SPEED,
                        &mut self.auto_cam_speed,
                        0.2..=4.0,
                        compact,
                    );
                });
                ui.add_space(4.0);
                let spd_txt = format!("{:.1}×", self.play_speed);
                full_slider_info(
                    ui,
                    "Playback speed",
                    Some(&spd_txt),
                    INFO_PLAY_SPEED,
                    &mut self.play_speed,
                    0.3..=6.0,
                    compact,
                );
            });

        // Piece visibility tiles (3 columns, checkbox aligned right)
        egui::CollapsingHeader::new(RichText::new("Pieces").strong())
            .id_salt("play_pieces")
            .default_open(true)
            .show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let btn_sz = if is_mobile {
                    Vec2::new(60.0, 34.0)
                } else {
                    Vec2::new(48.0, 24.0)
                };
                if ui
                    .add_sized(btn_sz, egui::Button::new("None"))
                    .on_hover_text("Hide all pieces in the 3D view")
                    .clicked()
                {
                    self.render_options.piece_visible = [false; MAX_PIECES];
                    self.render_options.show_cage = false;
                }
                if ui
                    .add_sized(btn_sz, egui::Button::new("All"))
                    .on_hover_text("Show all pieces in the 3D view")
                    .clicked()
                {
                    self.render_options.piece_visible = [true; MAX_PIECES];
                    self.render_options.show_cage = true;
                }
                let show_btn_sz = if is_mobile {
                    Vec2::new(64.0, 34.0)
                } else {
                    Vec2::new(50.0, 24.0)
                };
                if toggle_button(ui, "Show", show_btn_sz, self.show_pieces_grid, true)
                    .on_hover_text("Show all pieces in a synchronized grid of 3D viewports")
                    .clicked()
                {
                    self.show_pieces_grid = !self.show_pieces_grid;
                }
            });
        });
        let cols = 3usize;
        let gap = 6.0;
        let piece_count = self.puzzle.pieces.len();
        let tile_w = ((ui.available_width() - gap * (cols - 1) as f32) / cols as f32)
            .floor()
            .max(58.0);
        let tile_sz = Vec2::new(tile_w, if is_mobile { 36.0 } else { 28.0 });
        ui.add_space(2.0);
        for row_start in (0..piece_count).step_by(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let row_end = (row_start + cols).min(piece_count);
                for p in row_start..row_end {
                    let c = piece_color((p + 1) as u8);
                    let label = RichText::new(format!("#{}", p + 1)).color(c).strong();
                    let resp = checkbox_tile(
                        ui,
                        &mut self.render_options.piece_visible[p],
                        label,
                        tile_sz,
                        compact,
                    );
                    let pname = self.puzzle.piece_name(p).trim();
                    if !pname.is_empty() {
                        resp.on_hover_text(format!("#{} {pname}", p + 1));
                    }
                }
            });
        }
        if self.puzzle.has_cage() {
            ui.add_space(2.0);
            let cage_label = RichText::new("Cage").color(CAGE_COLOR).strong();
            checkbox_tile(
                ui,
                &mut self.render_options.show_cage,
                cage_label,
                Vec2::new(ui.available_width().min(tile_w * 2.0 + gap), tile_sz.y),
                compact,
            );
        }
        });

        // Move sequence list (supports ArrowUp/ArrowDown/PageUp/PageDown/Home/End keyboard navigation)
        let mut jump_to = None;
        let mut kbd_scrolled_step: Option<usize> = None;
        let sol_idx = self.selected_solution;
        let step_count = self.puzzle.solutions[sol_idx].shifts.len();
        if step_count > 1 && !self.has_open_modal_dialog() && !ui.ctx().egui_wants_keyboard_input() {
            let cur_step = (self.play_progress.round() as usize).min(step_count - 1);
            let last_step = step_count - 1;
            let step_delta: Option<isize> = ui.ctx().input(|i| {
                if i.key_pressed(egui::Key::ArrowDown) {
                    Some(1)
                } else if i.key_pressed(egui::Key::ArrowUp) {
                    Some(-1)
                } else if i.key_pressed(egui::Key::PageDown) {
                    Some(5)
                } else if i.key_pressed(egui::Key::PageUp) {
                    Some(-5)
                } else if i.key_pressed(egui::Key::Home) {
                    Some(isize::MIN)
                } else if i.key_pressed(egui::Key::End) {
                    Some(isize::MAX)
                } else {
                    None
                }
            });
            if let Some(delta) = step_delta {
                let next = match delta {
                    isize::MIN => 0,
                    isize::MAX => last_step,
                    d => (cur_step as isize + d).clamp(0, last_step as isize) as usize,
                };
                if next != cur_step {
                    jump_to = Some(next as f32);
                    kbd_scrolled_step = Some(next);
                }
            }
        }
        egui::CollapsingHeader::new(RichText::new("Move sequence").strong())
            .id_salt("play_moves")
            .default_open(true)
            .show(ui, |ui| {
        let current_step = kbd_scrolled_step.unwrap_or_else(|| self.play_progress.round() as usize);
        let row_min_h = if is_mobile { 38.0 } else { 22.0 };

        let sol = &self.puzzle.solutions[sol_idx];
        for (i, sh) in sol.shifts.iter().enumerate() {
            let text = if i == 0 {
                "0: Assembled".to_string()
            } else {
                let pcs = sh
                    .pieces
                    .iter()
                    .map(|p| format!("#{p}"))
                    .collect::<Vec<_>>()
                    .join(",");
                format!(
                    "{i}: [{pcs}] Δ({},{},{})",
                    sh.delta.x, sh.delta.y, sh.delta.z
                )
            };

            let label_w = ui.available_width().max(80.0);
            let (row_rect, row_resp) =
                ui.allocate_exact_size(Vec2::new(label_w, row_min_h), Sense::click());
            let pal = UiPalette::from_ui(ui);
            let selected = i == current_step;
            let p = ui.painter();
            if selected {
                p.rect_filled(row_rect, 4.0, pal.accent_bg);
            } else if row_resp.hovered() {
                p.rect_filled(row_rect, 4.0, pal.list_row_bg);
            }
            let text_fg = if selected {
                pal.accent_fg
            } else {
                pal.list_row_text
            };
            p.text(
                egui::Pos2::new(row_rect.left() + 8.0, row_rect.center().y),
                egui::Align2::LEFT_CENTER,
                text,
                egui::TextStyle::Button.resolve(ui.style()),
                text_fg,
            );
            if kbd_scrolled_step == Some(i) {
                row_resp.scroll_to_me(None);
            }
            if row_resp.clicked() {
                jump_to = Some(i as f32);
            }
        }
        });
        if let Some(target) = jump_to {
            self.play_progress = target;
            self.is_playing = false;
            self.auto_cam_settled_step = None;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn show_view_settings_groups(
        ui: &mut egui::Ui,
        id_prefix: &str,
        material: &mut MaterialMode,
        printed_amount: &mut f32,
        wood_tint_amount: &mut f32,
        texture_amount: &mut f32,
        opacity: &mut f32,
        shadow_amount: &mut f32,
        checkered_amount: &mut f32,
        open_amount: &mut f32,
        chamfer_amount: &mut f32,
        edges_amount: &mut f32,
        show_inside_amount: Option<&mut f32>,
        solid_pieces: &mut bool,
        compact: bool,
        is_mobile: bool,
    ) {
        egui::CollapsingHeader::new(RichText::new("Material & shading").strong())
            .id_salt(format!("{id_prefix}_material"))
            .default_open(true)
            .show(ui, |ui| {
                let current_tex_name = match *material {
                    MaterialMode::SolidColors => "Piece Colors",
                    MaterialMode::RestrictionColors => "Restriction Colors",
                    MaterialMode::WoodPerPiece => "Mixed Woods (per piece)",
                    MaterialMode::Wood(i) => WOOD_TEXTURES.get(i).map_or("Piece Colors", |t| t.name),
                };
                ui.horizontal(|ui| {
                    info_icon(ui, INFO_VIEW_MATERIAL);
                    ui.label("Material").on_hover_text(INFO_VIEW_MATERIAL);
                });
                ui.scope(|ui| {
                    if is_mobile {
                        ui.spacing_mut().interact_size.y = 38.0;
                        ui.spacing_mut().button_padding = Vec2::new(12.0, 8.0);
                    }
                    egui::ComboBox::from_id_salt(format!("{id_prefix}_material_combo"))
                        .width(ui.available_width())
                        .selected_text(current_tex_name)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(material, MaterialMode::SolidColors, "Piece Colors");
                            ui.selectable_value(
                                material,
                                MaterialMode::RestrictionColors,
                                "Restriction Colors",
                            );
                            ui.selectable_value(
                                material,
                                MaterialMode::WoodPerPiece,
                                "Mixed Woods (per piece)",
                            );
                            ui.separator();
                            for (i, tex) in WOOD_TEXTURES.iter().enumerate() {
                                ui.selectable_value(material, MaterialMode::Wood(i), tex.name);
                            }
                        });
                });

                ui.add_space(6.0);
                let print_txt = format!("{}%", (*printed_amount * 100.0).round() as i32);
                full_slider_info(
                    ui,
                    "Show 3D printed",
                    Some(&print_txt),
                    INFO_VIEW_3D_PRINTED,
                    printed_amount,
                    0.0..=1.0,
                    compact,
                );

                let show_textured = !material.is_solid() || id_prefix == "movie_view_key";
                if show_textured {
                    let tex_txt = format!("{}%", (*texture_amount * 100.0).round() as i32);
                    full_slider_info(
                        ui,
                        "Textured",
                        Some(&tex_txt),
                        "Gradually blend between pure solid piece colors (0%) and full wood grain texture (100%).",
                        texture_amount,
                        0.0..=1.0,
                        compact,
                    );
                }
                if !material.is_solid() {
                    let tint_txt = format!("{}%", (*wood_tint_amount * 100.0).round() as i32);
                    full_slider_info(
                        ui,
                        "Wood tint",
                        Some(&tint_txt),
                        INFO_VIEW_WOOD_TINT,
                        wood_tint_amount,
                        0.0..=1.0,
                        compact,
                    );
                }
                let opacity_txt = format!("{}%", (*opacity * 100.0).round() as i32);
                full_slider_info(
                    ui,
                    "Opacity",
                    Some(&opacity_txt),
                    INFO_VIEW_OPACITY,
                    opacity,
                    0.0..=1.0,
                    compact,
                );
                let shadow_txt = format!("{}%", (*shadow_amount * 100.0).round() as i32);
                full_slider_info(
                    ui,
                    "Shadows",
                    Some(&shadow_txt),
                    INFO_VIEW_SHADOWS,
                    shadow_amount,
                    0.0..=MAX_SHADOW_AMOUNT,
                    compact,
                );
                let check_txt = format!("{}%", (*checkered_amount * 100.0).round() as i32);
                full_slider_info(
                    ui,
                    "Checkered",
                    Some(&check_txt),
                    INFO_VIEW_CHECKERED,
                    checkered_amount,
                    0.0..=1.0,
                    compact,
                );
            });

        egui::CollapsingHeader::new(RichText::new("Geometry & edges").strong())
            .id_salt(format!("{id_prefix}_geom"))
            .default_open(true)
            .show(ui, |ui| {
                let open_txt = format!("{}%", (*open_amount * 100.0).round() as i32);
                full_slider_info(
                    ui,
                    "Open / gap",
                    Some(&open_txt),
                    INFO_VIEW_OPEN,
                    open_amount,
                    0.0..=1.0,
                    compact,
                );
                let chamf_txt = format!("{:.3}", *chamfer_amount);
                full_slider_info(
                    ui,
                    "Edge chamfer",
                    Some(&chamf_txt),
                    INFO_VIEW_CHAMFER,
                    chamfer_amount,
                    0.0..=0.16,
                    compact,
                );
                let edges_txt = format!("{}%", (*edges_amount * 100.0).round() as i32);
                full_slider_info(
                    ui,
                    "Edges",
                    Some(&edges_txt),
                    INFO_VIEW_EDGES,
                    edges_amount,
                    0.0..=1.0,
                    compact,
                );
                if let Some(show_inside) = show_inside_amount {
                    let inside_txt = format!("{}%", (*show_inside * 100.0).round() as i32);
                    full_slider_info(
                        ui,
                        "Show inside",
                        Some(&inside_txt),
                        "Fade out the \"Must be filled\" outer shell so you can inspect the interlocking blocks inside the puzzle.",
                        show_inside,
                        0.0..=1.0,
                        compact,
                    );
                }

                ui.add_space(6.0);
                ui.spacing_mut().item_spacing.y = 4.0;
                checkbox_row_info(ui, solid_pieces, "Solid Pieces", INFO_VIEW_SOLID, compact);
            });
    }

    fn show_right_view_panel(&mut self, ui: &mut egui::Ui) -> bool {
        let mut reset_cam = false;
        let gen_count = self.puzzle.generated_solutions.len();
        let gen_tab_label = if gen_count > 0 {
            format!("Generated ({gen_count})")
        } else {
            "Generated".to_string()
        };
        if self.show_view_panel {
            egui::Panel::right("right_view_panel")
                .resizable(true)
                .default_size(270.0)
                .min_size(220.0)
                .max_size(420.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if toggle_button(
                            ui,
                            "View",
                            Vec2::new(56.0, 24.0),
                            self.right_panel_tab == RightPanelTab::View,
                            true,
                        )
                        .on_hover_text("3D rendering, material, and overlay settings")
                        .clicked()
                        {
                            self.right_panel_tab = RightPanelTab::View;
                        }
                        if toggle_button(
                            ui,
                            &gen_tab_label,
                            Vec2::new(96.0, 24.0),
                            self.right_panel_tab == RightPanelTab::Generated,
                            true,
                        )
                        .on_hover_text("Generator progress, statistics, and found puzzle folders")
                        .clicked()
                        {
                            self.right_panel_tab = RightPanelTab::Generated;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if ui
                                .add(egui::Button::new("»").min_size(Vec2::new(24.0, 22.0)))
                                .on_hover_text("Collapse right panel")
                                .clicked()
                            {
                                self.show_view_panel = false;
                            }
                            if self.right_panel_tab == RightPanelTab::View
                                && ui
                                    .add(egui::Button::new("Reset").min_size(Vec2::new(48.0, 22.0)))
                                    .on_hover_text("Recenter and reset the 3D camera")
                                    .clicked()
                            {
                                reset_cam = true;
                            }
                        });
                    });
                    ui.separator();

                    egui::ScrollArea::vertical()
                        .id_salt(("right_panel_scroll", self.right_panel_tab))
                        .auto_shrink([false, false])
                        .show(ui, |ui| match self.right_panel_tab {
                            RightPanelTab::View => {
                                Self::show_view_settings_groups(
                                    ui,
                                    "right_view",
                                    &mut self.render_options.material,
                                    &mut self.render_options.printed_amount,
                                    &mut self.render_options.wood_tint_amount,
                                    &mut self.render_options.texture_amount,
                                    &mut self.render_options.opacity,
                                    &mut self.render_options.shadow_amount,
                                    &mut self.render_options.checkered_amount,
                                    &mut self.render_options.open_amount,
                                    &mut self.render_options.chamfer_amount,
                                    &mut self.render_options.edges_amount,
                                    Some(&mut self.render_options.show_inside_amount),
                                    &mut self.render_options.solid_pieces,
                                    true,
                                    false,
                                );

                                let show_target = self.mode == AppMode::Solutions
                                    && !self.puzzle.solutions.is_empty();
                                let show_cage =
                                    self.puzzle.has_cage() && self.mode != AppMode::Pieces;
                                if show_target || show_cage {
                                    egui::CollapsingHeader::new(RichText::new("Overlays").strong())
                                        .id_salt("right_view_overlays")
                                        .default_open(true)
                                        .show(ui, |ui| {
                                            ui.spacing_mut().item_spacing.y = 4.0;
                                            if show_target {
                                                checkbox_row_info(
                                                    ui,
                                                    &mut self.render_options.show_result_overlay,
                                                    "Show Target",
                                                    INFO_VIEW_TARGET,
                                                    true,
                                                );
                                            }
                                            if show_cage {
                                                checkbox_row_info(
                                                    ui,
                                                    &mut self.render_options.show_cage,
                                                    "Show Cage",
                                                    INFO_VIEW_CAGE,
                                                    true,
                                                );
                                            }
                                        });
                                }
                                self.show_view_advanced_group(ui, "right_view", true);
                            }
                            RightPanelTab::Generated => {
                                self.show_generate_results_panel(ui, false, true);
                            }
                        });
                });
        } else {
            egui::Panel::right("right_view_panel_collapsed")
                .resizable(false)
                .exact_size(34.0)
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(2.0);
                        if nav_icon_toggle_button(ui, NavIcon::Eye, Vec2::new(26.0, 26.0), false)
                            .on_hover_text("Expand View settings tab")
                            .clicked()
                        {
                            self.right_panel_tab = RightPanelTab::View;
                            self.show_view_panel = true;
                        }
                        ui.add_space(4.0);
                        if ui
                            .add(egui::Button::new("G").min_size(Vec2::new(26.0, 26.0)))
                            .on_hover_text("Expand Generated progress & results tab")
                            .clicked()
                        {
                            self.right_panel_tab = RightPanelTab::Generated;
                            self.show_view_panel = true;
                        }
                        ui.add_space(4.0);
                        if ui
                            .add(egui::Button::new("«").min_size(Vec2::new(26.0, 24.0)))
                            .on_hover_text("Expand right panel")
                            .clicked()
                        {
                            self.show_view_panel = true;
                        }
                    });
                });
        }
        reset_cam
    }

    fn show_view_advanced_group(&mut self, ui: &mut egui::Ui, id_prefix: &str, compact: bool) {
        egui::CollapsingHeader::new(RichText::new("Advanced").strong())
            .id_salt(format!("{id_prefix}_advanced"))
            .default_open(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                checkbox_row_info(
                    ui,
                    &mut self.render_options.camera_locked_shadows,
                    "Camera-locked shadows (slower)",
                    "Rotate the shadow-casting key light with the camera (rebuilds the shadow map while orbiting). Off by default for smooth 120+ FPS.",
                    compact,
                );
                checkbox_row_info(
                    ui,
                    &mut self.diag_overlay.enabled,
                    "Diagnostic overlay",
                    "Show a live performance HUD over the 3D viewport with FPS, CPU/GPU render times, and cache rebuild counters.",
                    compact,
                );
                if self.diag_overlay.enabled {
                    ui.indent(format!("{id_prefix}_diag_opts"), |ui| {
                        checkbox_row_info(
                            ui,
                            &mut self.diag_overlay.show_fps,
                            "FPS & frame time",
                            "Show smoothed frames per second and total frame interval (ms).",
                            compact,
                        );
                        checkbox_row_info(
                            ui,
                            &mut self.diag_overlay.show_cpu,
                            "CPU load & render times",
                            "Show process CPU utilization (%), UI pass time (ms), and 3D CPU paint time (ms).",
                            compact,
                        );
                        checkbox_row_info(
                            ui,
                            &mut self.diag_overlay.show_gpu,
                            "GPU render time & load",
                            "Measure OpenGL GPU execution time via non-blocking GL_TIME_ELAPSED timer queries and estimate GPU frame load (%).",
                            compact,
                        );
                        checkbox_row_info(
                            ui,
                            &mut self.diag_overlay.show_cache,
                            "Mesh & shadow rebuilds",
                            "Show cumulative mesh and shadow-map rebuild counts to spot unnecessary per-frame rebuilds.",
                            compact,
                        );
                    });
                }
            });
    }

    fn paint_diagnostic_overlay(&self, ui: &egui::Ui, viewport_rect: egui::Rect) {
        if !self.diag_overlay.enabled {
            return;
        }
        let mut lines: Vec<String> = Vec::new();
        let frame_ms = self.perf_monitor.ema_frame_ms.max(0.1);
        let fps = 1000.0 / frame_ms;
        if self.diag_overlay.show_fps {
            lines.push(format!("FPS: {fps:5.1}  ({frame_ms:5.2} ms)"));
        }
        if self.diag_overlay.show_cpu {
            let cpu_pct = match self.perf_monitor.cpu_load_pct {
                Some(p) => format!("{p:4.0}%"),
                None => "N/A".to_string(),
            };
            lines.push(format!(
                "CPU: {cpu_pct}  |  UI: {:4.2} ms  |  3D: {:4.2} ms",
                self.perf_monitor.ema_ui_ms, self.perf_monitor.ema_render_cpu_ms
            ));
        }
        if self.diag_overlay.show_gpu {
            if let Some(ref r) = self.renderer {
                let name = r.gl_renderer_name();
                if !name.is_empty() {
                    let sw = name.to_ascii_lowercase().contains("llvmpipe")
                        || name.to_ascii_lowercase().contains("softpipe")
                        || name.to_ascii_lowercase().contains("swiftshader");
                    if sw {
                        lines.push(format!("GL: {name} [SOFTWARE!]"));
                    } else {
                        lines.push(format!("GL: {name}"));
                    }
                }
            }
            if let Some(gpu_ms) = self.perf_monitor.ema_render_gpu_ms {
                let load_pct = (gpu_ms / frame_ms * 100.0).clamp(0.0, 100.0);
                lines.push(format!("GPU: {gpu_ms:4.2} ms  ({load_pct:4.0}% frame)"));
            } else {
                lines.push("GPU: N/A (waiting / unsupported)".to_string());
            }
        }
        if self.diag_overlay.show_cache {
            let lp = self.perf_monitor.last_perf;
            let m_flag = if lp.mesh_rebuilt { "*" } else { "" };
            let s_flag = if lp.shadow_rebuilt { "*" } else { "" };
            lines.push(format!(
                "Cache: {} mesh{m_flag}  |  {} shadow{s_flag}",
                lp.mesh_rebuild_count, lp.shadow_rebuild_count
            ));
        }
        if lines.is_empty() {
            return;
        }
        let text = lines.join("\n");
        let font = egui::FontId::monospace(11.5);
        let pal = UiPalette::from_ui(ui);
        let bg = if ui.visuals().dark_mode {
            Color32::from_rgba_unmultiplied(14, 18, 26, 210)
        } else {
            Color32::from_rgba_unmultiplied(245, 247, 252, 228)
        };
        let galley = ui.fonts_mut(|f| f.layout_no_wrap(text, font, pal.text_primary));
        let pad = Vec2::new(8.0, 6.0);
        let box_sz = galley.size() + pad * 2.0;
        let box_min = egui::Pos2::new(viewport_rect.left() + 10.0, viewport_rect.top() + 10.0);
        let box_rect = egui::Rect::from_min_size(box_min, box_sz);
        let p = ui.painter_at(viewport_rect);
        p.rect_filled(box_rect, 5.0, bg);
        p.rect_stroke(
            box_rect,
            5.0,
            Stroke::new(1.0, pal.border),
            egui::StrokeKind::Inside,
        );
        p.galley(box_min + pad, galley, pal.text_primary);
    }

    fn show_mobile_view_panel(&mut self, ui: &mut egui::Ui, grid: &VoxelGrid) {
        let show_target = self.mode == AppMode::Solutions && !self.puzzle.solutions.is_empty();
        let show_cage = self.puzzle.has_cage() && self.mode != AppMode::Pieces;

        ui.horizontal(|ui| {
            ui.label(RichText::new("View settings").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_sized([104.0, 34.0], egui::Button::new("Reset View"))
                    .on_hover_text("Recenter and reset the 3D camera")
                    .clicked()
                {
                    self.camera.reset_for_grid(grid);
                }
            });
        });
        ui.separator();

        Self::show_view_settings_groups(
            ui,
            "mobile_view",
            &mut self.render_options.material,
            &mut self.render_options.printed_amount,
            &mut self.render_options.wood_tint_amount,
            &mut self.render_options.texture_amount,
            &mut self.render_options.opacity,
            &mut self.render_options.shadow_amount,
            &mut self.render_options.checkered_amount,
            &mut self.render_options.open_amount,
            &mut self.render_options.chamfer_amount,
            &mut self.render_options.edges_amount,
            Some(&mut self.render_options.show_inside_amount),
            &mut self.render_options.solid_pieces,
            false,
            true,
        );

        ui.add_space(4.0);
        Self::show_explode_control(
            ui,
            "Explode view",
            Some(INFO_VIEW_EXPLODE),
            &mut self.render_options.exploded,
            false,
        );

        if show_target || show_cage {
            egui::CollapsingHeader::new(RichText::new("Overlays").strong())
                .id_salt("mobile_view_overlays")
                .default_open(true)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    if show_target {
                        checkbox_row_info(
                            ui,
                            &mut self.render_options.show_result_overlay,
                            "Show Target",
                            INFO_VIEW_TARGET,
                            false,
                        );
                    }
                    if show_cage {
                        checkbox_row_info(
                            ui,
                            &mut self.render_options.show_cage,
                            "Show Cage",
                            INFO_VIEW_CAGE,
                            false,
                        );
                    }
                });
        }
        self.show_view_advanced_group(ui, "mobile_view", false);
    }

    fn show_maker_section_panel(&mut self, ui: &mut egui::Ui) {
        let has_solution = !self.puzzle.solutions.is_empty();
        let has_movie = !self.movie.is_empty();
        let movie_duration = self.movie.duration;
        let action = show_maker_panel(
            ui,
            &mut self.maker,
            &self.puzzle,
            has_solution,
            has_movie,
            movie_duration,
        );
        if let Some(act) = action {
            let ctx = ui.ctx().clone();
            let base_name = self
                .puzzle_name
                .strip_suffix(".puz")
                .or_else(|| self.puzzle_name.strip_suffix(".xmpuzzle"))
                .unwrap_or(&self.puzzle_name)
                .to_string();
            let colors: Vec<[u8; 3]> = (1..=MAX_PIECES as u8)
                .map(|id| {
                    let c = piece_color(id);
                    [c.r(), c.g(), c.b()]
                })
                .collect();
            let cage_rgb = [CAGE_COLOR.r(), CAGE_COLOR.g(), CAGE_COLOR.b()];

            match act {
                MakerAction::ExportCutSheet => {
                    let html = generate_cut_sheet_html(
                        &self.puzzle,
                        &base_name,
                        self.maker.wood_voxel_size_mm,
                        self.maker.wood_unit,
                        &colors,
                    );
                    self.files.save_exported_file(
                        &ctx,
                        format!("{base_name}_cut_sheet.html"),
                        "HTML Cut Sheet",
                        &["html", "htm"],
                        html.into_bytes(),
                    );
                    self.status_message = "Preparing printable workshop cut sheet…".to_string();
                }
                MakerAction::ExportStl => {
                    let layout = match self.maker.stl_target {
                        MakerStlTarget::PrintBed => StlLayout::PrintBed {
                            spacing_mm: self.maker.stl_bed_spacing_mm,
                            auto_orient_flat: self.maker.stl_auto_orient_flat,
                        },
                        MakerStlTarget::SelectedPiece => StlLayout::SelectedPiece {
                            piece_index: self.maker.selected_piece.unwrap_or(0),
                            auto_orient_flat: self.maker.stl_auto_orient_flat,
                        },
                        MakerStlTarget::Assembled => StlLayout::Assembled,
                    };
                    let sol_idx = if !self.puzzle.solutions.is_empty() {
                        Some(self.selected_solution.min(self.puzzle.solutions.len() - 1))
                    } else {
                        None
                    };
                    let opts = StlExportOptions {
                        voxel_size_mm: self.maker.stl_voxel_size_mm,
                        margin_mm: self.maker.stl_margin_mm,
                        chamfer_mm: self.maker.stl_chamfer_mm,
                        solid_pieces: self.maker.stl_solid_pieces,
                        include_cage: self.maker.stl_include_cage,
                        layout,
                    };
                    match export_puzzle_stl(&self.puzzle, sol_idx, &opts) {
                        Ok((bytes, stats)) => {
                            self.status_message = format!(
                                "STL ready: {} part(s), {} tris ({:.1} × {:.1} × {:.1} mm)",
                                stats.piece_count,
                                stats.triangle_count,
                                stats.size_mm[0],
                                stats.size_mm[1],
                                stats.size_mm[2],
                            );
                            let suffix = match self.maker.stl_target {
                                MakerStlTarget::PrintBed => "print_bed".to_string(),
                                MakerStlTarget::SelectedPiece => {
                                    format!("piece_{}", self.maker.selected_piece.unwrap_or(0) + 1)
                                }
                                MakerStlTarget::Assembled => "assembled".to_string(),
                            };
                            self.files.save_exported_file(
                                &ctx,
                                format!("{base_name}_{suffix}.stl"),
                                "STL 3D Mesh",
                                &["stl"],
                                bytes,
                            );
                        }
                        Err(e) => {
                            self.status_message = format!("STL export failed: {e}");
                        }
                    }
                }
                MakerAction::ExportGltf => {
                    let sol_idx = if !self.puzzle.solutions.is_empty() {
                        Some(self.selected_solution.min(self.puzzle.solutions.len() - 1))
                    } else {
                        None
                    };
                    let wood_assets: Vec<(&str, &[u8])> = WOOD_TEXTURES
                        .iter()
                        .map(|w| (w.name, w.png_bytes))
                        .collect();
                    let materials = match self.maker.gltf_material {
                        MakerGltfMaterial::WoodTextures => GltfMaterialSpec::WoodTextures {
                            wood_pngs: &wood_assets,
                            single_wood_index: if self.maker.gltf_per_piece_wood {
                                None
                            } else {
                                Some(self.maker.gltf_wood_index)
                            },
                            tint_amount: self.maker.gltf_wood_tint,
                            piece_colors: &colors,
                            cage_color: cage_rgb,
                        },
                        MakerGltfMaterial::SolidColors => GltfMaterialSpec::SolidColors {
                            piece_colors: &colors,
                            cage_color: cage_rgb,
                        },
                    };
                    let animation = match self.maker.gltf_anim {
                        MakerGltfAnimChoice::Disassembly if sol_idx.is_some() => {
                            GltfAnimationSpec::Disassembly {
                                solution_index: sol_idx.unwrap(),
                                seconds_per_step: self.maker.gltf_seconds_per_step,
                                fps: self.maker.gltf_fps,
                                smooth_ease: self.maker.gltf_smooth_ease,
                                hide_removed_pieces: self.maker.gltf_hide_removed,
                            }
                        }
                        MakerGltfAnimChoice::Movie if sol_idx.is_some() && !self.movie.is_empty() => {
                            let dur = self.movie.duration.max(0.2);
                            let rate = self.maker.gltf_fps.clamp(10, 60) as f32;
                            let count = ((dur * rate).ceil() as usize).max(2);
                            let mut samples = Vec::with_capacity(count + 1);
                            for i in 0..=count {
                                let t = dur * (i as f32 / count as f32);
                                let step_progress = self.movie.evaluate_step(t);
                                let camera = if self.maker.gltf_include_camera {
                                    self.movie.evaluate_camera(t).map(|(orient, dist, target)| {
                                        let forward_back = orient * vec3(0.0, 0.0, 1.0);
                                        let pos = target + forward_back * dist;
                                        GltfCameraSample {
                                            position: [pos.x, pos.y, pos.z],
                                            rotation_xyzw: [
                                                orient.v.x, orient.v.y, orient.v.z, orient.s,
                                            ],
                                        }
                                    })
                                } else {
                                    None
                                };
                                samples.push(GltfTimelineSample {
                                    time: t,
                                    step_progress,
                                    camera,
                                });
                            }
                            GltfAnimationSpec::Movie {
                                solution_index: sol_idx.unwrap(),
                                clip_name: "Movie".to_string(),
                                samples,
                                include_camera: self.maker.gltf_include_camera,
                                fov_y_rad: 45.0_f32.to_radians(),
                                hide_removed_pieces: self.maker.gltf_hide_removed,
                            }
                        }
                        _ => GltfAnimationSpec::None,
                    };
                    let opts = GltfExportOptions {
                        preset: self.maker.gltf_preset,
                        voxel_size_mm: self.maker.gltf_voxel_size_mm,
                        margin_mm: self.maker.gltf_margin_mm,
                        chamfer_mm: self.maker.gltf_chamfer_mm,
                        solid_pieces: self.maker.gltf_solid_pieces,
                        include_cage: self.maker.gltf_include_cage,
                        solution_index: sol_idx,
                        materials,
                        animation,
                    };
                    match export_puzzle_glb(&self.puzzle, &opts) {
                        Ok((bytes, stats)) => {
                            self.status_message = format!(
                                "glTF ready: {} mesh(es), {} tris, {} anim sample(s), {:.1} KB",
                                stats.mesh_count,
                                stats.triangle_count,
                                stats.animation_samples,
                                stats.bytes_len as f32 / 1024.0,
                            );
                            let tag = match self.maker.gltf_preset {
                                puzzlesolver_io::GltfTargetPreset::Blender => "blender",
                                puzzlesolver_io::GltfTargetPreset::UnrealEngine => "unreal",
                            };
                            self.files.save_exported_file(
                                &ctx,
                                format!("{base_name}_{tag}.glb"),
                                "glTF 2.0 Binary",
                                &["glb"],
                                bytes,
                            );
                        }
                        Err(e) => {
                            self.status_message = format!("glTF export failed: {e}");
                        }
                    }
                }
            }
        }
    }

    fn show_mobile_bottom_nav(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let pal = UiPalette::from_ui(ui);
        egui::Panel::bottom("mobile_nav")
            .exact_size(54.0)
            .frame(
                egui::Frame::NONE
                    .fill(pal.bar_bg)
                    .inner_margin(egui::Margin::symmetric(5, 5))
                    .stroke(Stroke::new(1.0, pal.border)),
            )
            .show(ui, |ui| {
                let gap = 5.0;
                let btn_h = 44.0;
                let icon_w = 42.0;
                let avail_w = ui.available_width().max(260.0);

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;

                    if !self.mobile_design_submode {
                        let menu_resp = nav_icon_button(ui, NavIcon::Hamburger, Vec2::new(icon_w, btn_h))
                            .on_hover_text("Menu");
                        egui::Popup::menu(&menu_resp)
                            .align(egui::RectAlign::TOP_START)
                            .show(|ui| {
                                ui.set_min_width(210.0);
                                ui.spacing_mut().interact_size.y = 38.0;
                                ui.spacing_mut().button_padding = Vec2::new(12.0, 8.0);
                                if ui.button("Open .puz…").clicked() {
                                    self.files.open_puz(ctx);
                                    ui.close();
                                }
                                if ui.button("Puzzle Library…").clicked() {
                                    self.show_library = true;
                                    ui.close();
                                }
                                if ui.button("Save").clicked() {
                                    self.save_puzzle(ctx);
                                    ui.close();
                                }
                                if ui.button("Save As…").clicked() {
                                    self.save_puzzle_as(ctx);
                                    ui.close();
                                }
                                ui.separator();
                                if ui.button("Import BurrTools (.xmpuzzle)…").clicked() {
                                    self.files.open_burrtools(ctx);
                                    ui.close();
                                }
                                if ui.button("Export BurrTools (.xmpuzzle)…").clicked() {
                                    self.open_burrtools_export_dialog();
                                    ui.close();
                                }
                                ui.separator();
                                if ui.button("Open Solution URL…").clicked() {
                                    self.open_solution_url_dialog();
                                    ui.close();
                                }
                                let can_share_url = self.active_shareable_solution().is_some();
                                if ui
                                    .add_enabled(
                                        can_share_url,
                                        egui::Button::new("Share Solution URL…"),
                                    )
                                    .clicked()
                                {
                                    self.open_share_url_dialog();
                                    ui.close();
                                }
                                if ui.button("Submit to Puzzle Will Be Played…").clicked() {
                                    self.open_pwbp_submit_dialog();
                                    ui.close();
                                }
                                ui.separator();
                                ui.menu_button("Samples", |ui| {
                                    ui.set_min_width(180.0);
                                    ui.spacing_mut().interact_size.y = 38.0;
                                    ui.spacing_mut().button_padding = Vec2::new(12.0, 8.0);
                                    for sample in SAMPLE_PUZZLES {
                                        if ui.button(sample.name).clicked() {
                                            self.request_open_action(PendingOpenAction::Sample {
                                                filename: sample.filename.to_string(),
                                                bytes: sample.bytes,
                                                mobile_hide_view: true,
                                            });
                                            ui.close();
                                        }
                                    }
                                });
                                ui.separator();
                                ui.menu_button("Edit", |ui| {
                                    ui.set_min_width(160.0);
                                    ui.spacing_mut().interact_size.y = 38.0;
                                    ui.spacing_mut().button_padding = Vec2::new(12.0, 8.0);
                                    let can_undo = self.can_undo_active();
                                    if ui
                                        .add_enabled(can_undo, egui::Button::new("Undo"))
                                        .clicked()
                                    {
                                        self.apply_undo_active();
                                        ui.close();
                                    }
                                    let can_redo = self.can_redo_active();
                                    if ui
                                        .add_enabled(can_redo, egui::Button::new("Redo"))
                                        .clicked()
                                    {
                                        self.apply_redo_active();
                                        ui.close();
                                    }
                                    let can_resize = if self.mode == AppMode::Pieces {
                                        self.selected_piece < self.puzzle.pieces.len()
                                    } else {
                                        !self.puzzle.solve_analyzed
                                    };
                                    if ui
                                        .add_enabled(can_resize, egui::Button::new("Resize…"))
                                        .clicked()
                                    {
                                        self.open_resize_dialog();
                                        ui.close();
                                    }
                                    let can_clear = self.puzzle.solve_analyzed
                                        || !self.puzzle.solutions.is_empty();
                                    if ui
                                        .add_enabled(can_clear, egui::Button::new("Clear"))
                                        .clicked()
                                    {
                                        self.clear_solutions();
                                        ui.close();
                                    }
                                    ui.separator();
                                    if ui.button("Preferences…").clicked() {
                                        self.open_preferences();
                                        self.mobile_show_view = false;
                                        ui.close();
                                    }
                                });
                                ui.separator();
                                if ui.button("Movie editor").clicked() {
                                    self.mode = AppMode::Movie;
                                    self.ensure_movie_populated();
                                    self.mobile_show_view = false;
                                    ui.close();
                                }
                                if ui.button("Maker (Woodworking / STL / 3D)…").clicked() {
                                    self.mode = AppMode::Maker;
                                    self.mobile_show_view = false;
                                    ui.close();
                                }
                                ui.separator();
                                if ui.button("Info…").clicked() {
                                    self.info_draft = self.puzzle.info.join("\n");
                                    self.show_info_window = true;
                                    ui.close();
                                }
                                if ui.button("Solve Log…").clicked() {
                                    self.show_log_window = true;
                                    ui.close();
                                }
                                if ui.button("About…").clicked() {
                                    self.show_about_window = true;
                                    ui.close();
                                }
                                #[cfg(target_arch = "wasm32")]
                                {
                                    ui.separator();
                                    if ui.button("Download Desktop App…").clicked() {
                                        self.open_download_page(ctx);
                                        ui.close();
                                    }
                                }
                            });

                        if nav_icon_toggle_button(
                            ui,
                            NavIcon::Eye,
                            Vec2::new(icon_w, btn_h),
                            self.mobile_show_view,
                        )
                        .on_hover_text("View settings")
                        .clicked()
                        {
                            self.mobile_show_view = !self.mobile_show_view;
                        }

                        let tab_w = ((avail_w - icon_w * 2.0 - gap * 4.0) / 3.0)
                            .floor()
                            .max(56.0);
                        let design_selected = !self.mobile_show_view
                            && matches!(
                                self.mode,
                                AppMode::Pieces | AppMode::Result | AppMode::Placements
                            );
                        if nav_tab_button(
                            ui,
                            ToolbarIcon::Pieces,
                            "Design",
                            Vec2::new(tab_w, btn_h),
                            design_selected,
                            true,
                        )
                        .clicked()
                        {
                            self.mobile_show_view = false;
                            self.mobile_design_submode = true;
                            if !matches!(
                                self.mode,
                                AppMode::Pieces | AppMode::Result | AppMode::Placements
                            ) {
                                self.mode = AppMode::Pieces;
                            }
                        }
                        if nav_tab_button(
                            ui,
                            ToolbarIcon::Generate,
                            "Generate",
                            Vec2::new(tab_w, btn_h),
                            !self.mobile_show_view && self.mode == AppMode::Generate,
                            true,
                        )
                        .clicked()
                        {
                            self.mobile_show_view = false;
                            self.mode = AppMode::Generate;
                        }
                        if nav_tab_button(
                            ui,
                            ToolbarIcon::Solutions,
                            "Solutions",
                            Vec2::new(tab_w, btn_h),
                            !self.mobile_show_view && self.mode == AppMode::Solutions,
                            true,
                        )
                        .clicked()
                        {
                            self.mobile_show_view = false;
                            self.mode = AppMode::Solutions;
                        }
                    } else {
                        if nav_icon_button(ui, NavIcon::Back, Vec2::new(icon_w, btn_h))
                            .on_hover_text("Back")
                            .clicked()
                        {
                            self.mobile_design_submode = false;
                            self.mobile_show_view = false;
                        }

                        if nav_icon_toggle_button(
                            ui,
                            NavIcon::Eye,
                            Vec2::new(icon_w, btn_h),
                            self.mobile_show_view,
                        )
                        .on_hover_text("View settings")
                        .clicked()
                        {
                            self.mobile_show_view = !self.mobile_show_view;
                        }

                        let tab_w = ((avail_w - icon_w * 2.0 - gap * 4.0) / 3.0)
                            .floor()
                            .max(56.0);
                        if nav_tab_button(
                            ui,
                            ToolbarIcon::Pieces,
                            "Pieces",
                            Vec2::new(tab_w, btn_h),
                            !self.mobile_show_view && self.mode == AppMode::Pieces,
                            true,
                        )
                        .clicked()
                        {
                            self.mobile_show_view = false;
                            self.mode = AppMode::Pieces;
                        }
                        if nav_tab_button(
                            ui,
                            ToolbarIcon::Result,
                            "Result",
                            Vec2::new(tab_w, btn_h),
                            !self.mobile_show_view && self.mode == AppMode::Result,
                            true,
                        )
                        .clicked()
                        {
                            self.mobile_show_view = false;
                            self.mode = AppMode::Result;
                        }
                        if nav_tab_button(
                            ui,
                            ToolbarIcon::Placements,
                            "Places",
                            Vec2::new(tab_w, btn_h),
                            !self.mobile_show_view && self.mode == AppMode::Placements,
                            true,
                        )
                        .clicked()
                        {
                            self.mobile_show_view = false;
                            self.mode = AppMode::Placements;
                        }
                    }
                });
            });
    }

    fn open_preferences(&mut self) {
        self.prefs_draft = self.prefs.clone();
        self.show_preferences = true;
    }

    fn save_preferences(&mut self, ctx: &egui::Context) {
        self.prefs_draft.clamp_values();
        let gen_changed = self.prefs_draft.generating != self.prefs.generating;
        #[cfg(target_arch = "wasm32")]
        let old_web_autosave = self.prefs.appearance.web_autosave;
        self.prefs = self.prefs_draft.clone();
        self.apply_appearance(ctx, &self.prefs.appearance);
        if gen_changed && !self.gen_runner.as_ref().is_some_and(|r| r.is_running()) {
            self.prefs.generating.apply_to(&mut self.gen_options);
        }
        #[cfg(target_arch = "wasm32")]
        {
            if old_web_autosave && !self.prefs.appearance.web_autosave {
                clear_web_autosave();
                self.web_autosave_cached_bytes = None;
                self.web_autosave_dirty = false;
                self.web_autosave_immediate = false;
            } else if !old_web_autosave && self.prefs.appearance.web_autosave {
                let now = ctx.input(|i| i.time);
                let _ = self.flush_web_autosave(now);
            }
        }
        match self.prefs.save() {
            Ok(()) => {
                self.status_message = "Saved preferences".to_string();
            }
            Err(err) => {
                self.status_message = format!("Preferences updated (could not save locally: {err})");
            }
        }
        self.show_preferences = false;
    }

    fn cancel_preferences(&mut self, ctx: &egui::Context) {
        self.show_preferences = false;
        self.apply_appearance(ctx, &self.prefs.appearance);
    }

    fn reset_current_prefs_tab(&mut self, ctx: &egui::Context) {
        match self.prefs_tab {
            PrefsTab::Appearance => {
                self.prefs_draft.appearance = AppearancePreferences::default();
                self.apply_appearance(ctx, &self.prefs_draft.appearance);
            }
            PrefsTab::Solving => self.prefs_draft.solving = SolvingPreferences::default(),
            PrefsTab::Generating => self.prefs_draft.generating = GeneratingPreferences::default(),
            PrefsTab::View => self.prefs_draft.view = ViewPreferences::default(),
        }
    }

    fn show_preferences_tabs(&mut self, ui: &mut egui::Ui, is_mobile: bool) {
        let gap = 6.0;
        let avail = ui.available_width().max(220.0);
        if is_mobile {
            let tab_w = ((avail - gap) / 2.0).floor().max(80.0);
            let sz = Vec2::new(tab_w, 38.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = gap;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    if toggle_button(
                        ui,
                        "Appearance",
                        sz,
                        self.prefs_tab == PrefsTab::Appearance,
                        true,
                    )
                    .clicked()
                    {
                        self.prefs_tab = PrefsTab::Appearance;
                    }
                    if toggle_button(
                        ui,
                        "Solving",
                        sz,
                        self.prefs_tab == PrefsTab::Solving,
                        true,
                    )
                    .clicked()
                    {
                        self.prefs_tab = PrefsTab::Solving;
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    if toggle_button(
                        ui,
                        "Generating",
                        sz,
                        self.prefs_tab == PrefsTab::Generating,
                        true,
                    )
                    .clicked()
                    {
                        self.prefs_tab = PrefsTab::Generating;
                    }
                    if toggle_button(ui, "View", sz, self.prefs_tab == PrefsTab::View, true)
                        .clicked()
                    {
                        self.prefs_tab = PrefsTab::View;
                    }
                });
            });
        } else {
            let tab_w = ((avail - gap * 3.0) / 4.0).floor().max(70.0);
            let sz = Vec2::new(tab_w, 28.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                if toggle_button(
                    ui,
                    "Appearance",
                    sz,
                    self.prefs_tab == PrefsTab::Appearance,
                    true,
                )
                .clicked()
                {
                    self.prefs_tab = PrefsTab::Appearance;
                }
                if toggle_button(
                    ui,
                    "Solving",
                    sz,
                    self.prefs_tab == PrefsTab::Solving,
                    true,
                )
                .clicked()
                {
                    self.prefs_tab = PrefsTab::Solving;
                }
                if toggle_button(
                    ui,
                    "Generating",
                    sz,
                    self.prefs_tab == PrefsTab::Generating,
                    true,
                )
                .clicked()
                {
                    self.prefs_tab = PrefsTab::Generating;
                }
                if toggle_button(ui, "View", sz, self.prefs_tab == PrefsTab::View, true).clicked()
                {
                    self.prefs_tab = PrefsTab::View;
                }
            });
        }
    }

    fn show_sort_by_combo(
        ui: &mut egui::Ui,
        id_salt: &str,
        sort_by: &mut GeneratorSortBy,
        is_mobile: bool,
    ) {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.horizontal(|ui| {
                info_icon(ui, INFO_GEN_SORT_BY);
                ui.label("Sort by")
                    .on_hover_text(INFO_GEN_SORT_BY)
                    .on_disabled_hover_text(INFO_GEN_SORT_BY);
            });
            ui.scope(|ui| {
                if is_mobile {
                    ui.spacing_mut().interact_size.y = 36.0;
                    ui.spacing_mut().button_padding = Vec2::new(10.0, 6.0);
                }
                egui::ComboBox::from_id_salt(id_salt)
                    .width(ui.available_width())
                    .selected_text(sort_by.display_name())
                    .show_ui(ui, |ui| {
                        for s in [
                            GeneratorSortBy::HighestLevel,
                            GeneratorSortBy::HighestTotalMoves,
                        ] {
                            ui.selectable_value(sort_by, s, s.display_name());
                        }
                    });
            });
        });
    }

    fn show_search_mode_combo(
        ui: &mut egui::Ui,
        id_salt: &str,
        mode: &mut GeneratorSearchMode,
        is_mobile: bool,
    ) {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.horizontal(|ui| {
                info_icon(ui, INFO_GEN_SEARCH_MODE);
                ui.label("Search mode")
                    .on_hover_text(INFO_GEN_SEARCH_MODE)
                    .on_disabled_hover_text(INFO_GEN_SEARCH_MODE);
            });
            ui.scope(|ui| {
                if is_mobile {
                    ui.spacing_mut().interact_size.y = 36.0;
                    ui.spacing_mut().button_padding = Vec2::new(10.0, 6.0);
                }
                egui::ComboBox::from_id_salt(id_salt)
                    .width(ui.available_width())
                    .selected_text(mode.display_name())
                    .show_ui(ui, |ui| {
                        for m in [
                            GeneratorSearchMode::Auto,
                            GeneratorSearchMode::Exhaustive,
                            GeneratorSearchMode::Sampled,
                            GeneratorSearchMode::HillClimb,
                        ] {
                            ui.selectable_value(mode, m, m.display_name());
                        }
                    });
            });
        });
    }

    fn show_seed_control(ui: &mut egui::Ui, seed: &mut u64, compact: bool) {
        ui.horizontal(|ui| {
            info_icon(ui, INFO_GEN_SEED);
            ui.label("Random seed")
                .on_hover_text(INFO_GEN_SEED)
                .on_disabled_hover_text(INFO_GEN_SEED);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let bh = if compact { 20.0 } else { 30.0 };
                if ui
                    .add(egui::Button::new("New").min_size(Vec2::new(40.0, bh)))
                    .on_hover_text("Pick a new random seed")
                    .clicked()
                {
                    let t_bits = ui.input(|i| i.time.to_bits());
                    let mut x = (*seed ^ t_bits ^ 0x9e37_79b9_7f4a_7c15).wrapping_add(1);
                    x ^= x >> 12;
                    x ^= x << 25;
                    x ^= x >> 27;
                    *seed = x.wrapping_mul(0x2545_f491_4f6c_dd1d) % 1_000_000_000;
                }
                ui.add(egui::DragValue::new(seed).range(0..=u64::MAX).speed(1.0))
                    .on_hover_text("Type your lucky seed number for reproducible random runs");
            });
        });
    }

    fn show_pref_limit_control<Num: egui::emath::Numeric + Ord + Copy>(
        ui: &mut egui::Ui,
        label: &str,
        info: Option<&str>,
        value: &mut Num,
        range: std::ops::RangeInclusive<Num>,
        slider_default_max: Num,
        compact: bool,
    ) {
        let min_val = *range.start();
        let max_val = *range.end();
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.horizontal(|ui| {
                if let Some(tip) = info {
                    info_icon(ui, tip);
                    ui.label(label)
                        .on_hover_text(tip)
                        .on_disabled_hover_text(tip);
                } else {
                    ui.label(label);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let max_f = max_val.to_f64();
                    let speed = if max_f >= 100_000_000.0 {
                        100_000.0
                    } else if max_f >= 100_000.0 {
                        1_000.0
                    } else {
                        1.0
                    };
                    ui.add(
                        egui::DragValue::new(value)
                            .range(min_val..=max_val)
                            .speed(speed),
                    )
                    .on_hover_text("Click to type a custom value, or drag to adjust");
                });
            });
            ui.scope(|ui| {
                let w = ui.available_width().max(80.0);
                ui.spacing_mut().slider_width = w;
                ui.spacing_mut().interact_size.y = if compact { 22.0 } else { 32.0 };
                ui.spacing_mut().slider_rail_height = if compact { 7.0 } else { 10.0 };
                let slider_hi = slider_default_max.max(*value).min(max_val);
                ui.add(egui::Slider::new(value, min_val..=slider_hi).show_value(false));
            });
        });
    }

    fn show_explode_control(
        ui: &mut egui::Ui,
        label: &str,
        info: Option<&str>,
        value: &mut f32,
        compact: bool,
    ) {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.horizontal(|ui| {
                if let Some(tip) = info {
                    info_icon(ui, tip);
                    ui.label(label)
                        .on_hover_text(tip)
                        .on_disabled_hover_text(tip);
                } else {
                    ui.label(label);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(
                        egui::DragValue::new(value)
                            .range(0.0..=MAX_EXPLODED_LIMIT)
                            .speed(0.05)
                            .max_decimals(2),
                    )
                    .on_hover_text("Click to type a higher value (up to 20), or drag to adjust");
                });
            });
            ui.scope(|ui| {
                let w = ui.available_width().max(80.0);
                ui.spacing_mut().slider_width = w;
                ui.spacing_mut().interact_size.y = if compact { 22.0 } else { 32.0 };
                ui.spacing_mut().slider_rail_height = if compact { 7.0 } else { 10.0 };
                let slider_hi = 6.0_f32.max(*value).min(MAX_EXPLODED_LIMIT);
                ui.add(egui::Slider::new(value, 0.0..=slider_hi).show_value(false));
            });
        });
    }

    fn show_preferences_body(&mut self, ui: &mut egui::Ui, is_mobile: bool) {
        let compact = !is_mobile;
        let btn_h = if is_mobile { 36.0 } else { 24.0 };

        match self.prefs_tab {
            PrefsTab::Appearance => {
                let ctx = ui.ctx().clone();
                egui::CollapsingHeader::new(RichText::new("Theme & Scaling").strong())
                    .id_salt("prefs_appearance_theme")
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            info_icon(ui, INFO_APPEARANCE_THEME);
                            ui.label("Theme").on_hover_text(INFO_APPEARANCE_THEME);
                        });
                        ui.add_space(2.0);
                        let gap = 6.0;
                        let avail = ui.available_width().max(180.0);
                        let tb_w = ((avail - gap * 2.0) / 3.0).floor().max(54.0);
                        let tb_h = if is_mobile { 36.0 } else { 26.0 };
                        let sz = Vec2::new(tb_w, tb_h);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for (mode, tip) in [
                                (
                                    ThemeMode::Auto,
                                    "Automatically match your OS or browser light/dark theme",
                                ),
                                (ThemeMode::Dark, "Always use the dark interface theme"),
                                (ThemeMode::Light, "Always use the light interface theme"),
                            ] {
                                if toggle_button(
                                    ui,
                                    mode.display_name(),
                                    sz,
                                    self.prefs_draft.appearance.theme == mode,
                                    true,
                                )
                                .on_hover_text(tip)
                                .clicked()
                                {
                                    self.prefs_draft.appearance.theme = mode;
                                    ctx.set_theme(mode.to_egui());
                                }
                            }
                        });
                        if self.prefs_draft.appearance.theme == ThemeMode::Auto {
                            let cur = if ctx.theme() == egui::Theme::Dark {
                                "Dark"
                            } else {
                                "Light"
                            };
                            ui.weak(format!("Following system theme (currently {cur})"));
                        }

                        ui.add_space(8.0);
                        let pct_txt = format!(
                            "{}%",
                            (self.prefs_draft.appearance.ui_scale * 100.0).round() as i32
                        );
                        let mut apply_scale: Option<f32> = None;
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.horizontal(|ui| {
                                info_icon(ui, INFO_APPEARANCE_SCALE);
                                ui.label("Interface scale")
                                    .on_hover_text(INFO_APPEARANCE_SCALE);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.weak(&pct_txt);
                                    },
                                );
                            });
                            ui.scope(|ui| {
                                let w = ui.available_width().max(80.0);
                                ui.spacing_mut().slider_width = w;
                                ui.spacing_mut().interact_size.y = if compact { 22.0 } else { 32.0 };
                                ui.spacing_mut().slider_rail_height =
                                    if compact { 7.0 } else { 10.0 };
                                let resp = ui.add(
                                    egui::Slider::new(
                                        &mut self.prefs_draft.appearance.ui_scale,
                                        MIN_UI_SCALE..=MAX_UI_SCALE,
                                    )
                                    .step_by(0.05)
                                    .show_value(false),
                                );
                                // Only apply zoom on release/click so the slider never shifts under the pointer.
                                if resp.drag_stopped() || (resp.changed() && !resp.dragged()) {
                                    apply_scale = Some(self.prefs_draft.appearance.ui_scale);
                                }
                            });
                        });

                        ui.add_space(4.0);
                        let presets = [1.00_f32, 1.25, 1.50, 1.75, 2.00];
                        let pb_w = ((avail - gap * 4.0) / 5.0).floor().max(40.0);
                        let pb_h = if is_mobile { 34.0 } else { 24.0 };
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for preset in presets {
                                let lbl = format!("{}%", (preset * 100.0).round() as i32);
                                let selected =
                                    (self.prefs_draft.appearance.ui_scale - preset).abs() < 0.01;
                                if toggle_button(ui, &lbl, Vec2::new(pb_w, pb_h), selected, true)
                                    .on_hover_text(format!("Set interface scale to {lbl}"))
                                    .clicked()
                                {
                                    self.prefs_draft.appearance.ui_scale = preset;
                                    apply_scale = Some(preset);
                                }
                            }
                        });
                        if let Some(scale) = apply_scale {
                            ctx.set_zoom_factor(scale.clamp(MIN_UI_SCALE, MAX_UI_SCALE));
                        }
                        let native_ppp = ctx.native_pixels_per_point().unwrap_or(1.0);
                        let eff_ppp = native_ppp * ctx.zoom_factor();
                        ui.weak(format!(
                            "Display scale: {native_ppp:.2}×  •  Effective: {eff_ppp:.2}×"
                        ));
                    });

                egui::CollapsingHeader::new(RichText::new("Startup & Session").strong())
                    .id_salt("prefs_appearance_startup")
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        checkbox_row_info(
                            ui,
                            &mut self.prefs_draft.appearance.load_last_puzzle,
                            "Load last puzzle on startup",
                            INFO_APPEARANCE_LOAD_LAST,
                            compact,
                        );

                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            let remembered = load_last_puzzle_ref();
                            ui.horizontal(|ui| {
                                let text = match &remembered {
                                    Some(r) => format!("Last puzzle: {}", r.display_name()),
                                    None => "Last puzzle: none remembered yet".to_string(),
                                };
                                ui.weak(text);
                                if remembered.is_some() {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new("Forget")
                                                        .min_size(Vec2::new(58.0, btn_h)),
                                                )
                                                .on_hover_text(
                                                    "Clear the remembered puzzle so startup loads the default example",
                                                )
                                                .clicked()
                                            {
                                                clear_last_puzzle_ref();
                                                self.status_message =
                                                    "Cleared remembered last puzzle".to_string();
                                            }
                                        },
                                    );
                                }
                            });
                            checkbox_row_info(
                                ui,
                                &mut self.prefs_draft.appearance.desktop_autosave,
                                "Automatically save backup copy (.puz_auto)",
                                "Periodically saves unsaved changes to a .puz_auto file alongside your .puz file. Automatically deleted when you save normally (Ctrl+S).",
                                compact,
                            );
                        }

                        #[cfg(target_arch = "wasm32")]
                        {
                            checkbox_row_info(
                                ui,
                                &mut self.prefs_draft.appearance.web_autosave,
                                "Keep current puzzle in browser storage (autosave)",
                                INFO_APPEARANCE_WEB_AUTOSAVE,
                                compact,
                            );
                            let stored_txt = match self.web_autosave_cached_bytes {
                                Some(b) => format!("Stored in browser: {}", format_bytes(b)),
                                None => "Nothing saved in browser storage yet".to_string(),
                            };
                            ui.horizontal(|ui| {
                                ui.weak(stored_txt);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        if ui
                                            .add_enabled(
                                                self.web_autosave_cached_bytes.is_some(),
                                                egui::Button::new("Clear")
                                                    .min_size(Vec2::new(52.0, btn_h)),
                                            )
                                            .on_hover_text(
                                                "Delete the autosaved puzzle from browser localStorage",
                                            )
                                            .on_disabled_hover_text("No autosaved puzzle stored")
                                            .clicked()
                                        {
                                            clear_web_autosave();
                                            self.web_autosave_cached_bytes = None;
                                            self.status_message =
                                                "Cleared autosaved puzzle from browser storage"
                                                    .to_string();
                                        }
                                        if ui
                                            .add_enabled(
                                                self.prefs_draft.appearance.web_autosave,
                                                egui::Button::new("Save now")
                                                    .min_size(Vec2::new(72.0, btn_h)),
                                            )
                                            .on_hover_text(
                                                "Immediately save the current puzzle to browser localStorage",
                                            )
                                            .on_disabled_hover_text(
                                                "Enable browser storage autosave first",
                                            )
                                            .clicked()
                                        {
                                            let prev = self.prefs.appearance.web_autosave;
                                            self.prefs.appearance.web_autosave = true;
                                            let now = ui.ctx().input(|i| i.time);
                                            let res = self.flush_web_autosave(now);
                                            self.prefs.appearance.web_autosave = prev;
                                            if res.is_ok() {
                                                self.status_message =
                                                    "Saved current puzzle to browser storage"
                                                        .to_string();
                                            }
                                        }
                                    },
                                );
                            });
                        }
                    });
            }
            PrefsTab::Solving => {
                egui::CollapsingHeader::new(RichText::new("Solution retention & threading").strong())
                    .id_salt("prefs_solve_limits")
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.weak("Keep both the easiest (fewest moves) and hardest (most moves) unique solutions during solving.");
                        ui.add_space(6.0);

                        Self::show_pref_limit_control(
                            ui,
                            "Keep easiest solutions",
                            Some(INFO_SOLVE_KEEP_EASIEST),
                            &mut self.prefs_draft.solving.keep_easiest_solutions,
                            0..=MAX_SOLUTION_LIMIT,
                            500,
                            compact,
                        );
                        ui.add_space(4.0);
                        Self::show_pref_limit_control(
                            ui,
                            "Keep hardest solutions",
                            Some(INFO_SOLVE_KEEP_HARDEST),
                            &mut self.prefs_draft.solving.keep_hardest_solutions,
                            0..=MAX_SOLUTION_LIMIT,
                            500,
                            compact,
                        );
                        ui.add_space(4.0);
                        let total = self.prefs_draft.solving.limits().total();
                        if total == 0 {
                            ui.weak("0 retained: all solutions are counted without storing them.");
                        } else {
                            ui.weak(format!(
                                "Max retained per solve: {} ({} easiest + {} hardest)",
                                total,
                                self.prefs_draft.solving.keep_easiest_solutions,
                                self.prefs_draft.solving.keep_hardest_solutions,
                            ));
                        }

                        ui.add_space(6.0);
                        Self::show_pref_limit_control(
                            ui,
                            "Max threads",
                            Some(INFO_SOLVE_MAX_THREADS),
                            &mut self.prefs_draft.solving.max_threads,
                            1..=MAX_THREADS_LIMIT,
                            64,
                            compact,
                        );
                        ui.weak("Native multi-threading cap (clamped to available CPU cores; 1 = single-threaded).");
                    });

                egui::CollapsingHeader::new(RichText::new("Default solve options (new puzzles)").strong())
                    .id_salt("prefs_solve_defaults")
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        checkbox_row_info(
                            ui,
                            &mut self.prefs_draft.solving.default_options.save_solutions,
                            "Save solutions",
                            INFO_SOLVE_SAVE,
                            compact,
                        );
                        checkbox_row_info(
                            ui,
                            &mut self.prefs_draft.solving.default_options.disassemble,
                            "Solve disassembly",
                            INFO_SOLVE_DISASSEMBLE,
                            compact,
                        );
                        checkbox_row_info(
                            ui,
                            &mut self.prefs_draft.solving.default_options.allow_doubles,
                            "Allow symmetric / mirrored solutions",
                            INFO_SOLVE_ALLOW_DOUBLES,
                            compact,
                        );
                    });

                egui::CollapsingHeader::new(RichText::new("Move counting").strong())
                    .id_salt("prefs_solve_move_counting")
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.horizontal(|ui| {
                            ui.label("Move count mode")
                                .on_hover_text("Choose how total disassembly moves are counted in solution lists.");
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                egui::ComboBox::from_id_salt("prefs_move_count_mode")
                                    .selected_text(self.prefs_draft.solving.move_count_mode.display_name())
                                    .show_ui(ui, |ui| {
                                        for m in [
                                            crate::preferences::MoveCountMode::Standard,
                                            crate::preferences::MoveCountMode::UnitSteps,
                                            crate::preferences::MoveCountMode::ExcludeFinalExits,
                                        ] {
                                            ui.selectable_value(
                                                &mut self.prefs_draft.solving.move_count_mode,
                                                m,
                                                m.display_name(),
                                            );
                                        }
                                    });
                            });
                        });
                        checkbox_row_info(
                            ui,
                            &mut self.prefs_draft.solving.show_stage_levels,
                            "Show BurrTools stage breakdown (e.g. 8.3.1)",
                            "Show the full per-stage separation move counts (BurrTools style) alongside each solution's level and total moves.",
                            compact,
                        );
                    });
            }
            PrefsTab::Generating => {
                let gen_running = self.gen_runner.as_ref().is_some_and(|r| r.is_running());
                if is_mobile {
                    ui.label(RichText::new("Default generator settings").strong());
                    ui.add_space(4.0);
                    let gap = 6.0;
                    let bw = ((ui.available_width() - gap) / 2.0).floor().max(80.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        if ui
                            .add(egui::Button::new("Use current").min_size(Vec2::new(bw, btn_h)))
                            .on_hover_text("Copy settings from the current Generator panel")
                            .clicked()
                        {
                            let keep_threads = self.prefs_draft.generating.max_threads;
                            self.prefs_draft.generating =
                                GeneratingPreferences::from_options(&self.gen_options);
                            self.prefs_draft.generating.max_threads = keep_threads;
                        }
                        if ui
                            .add_enabled(
                                !gen_running,
                                egui::Button::new("Apply now").min_size(Vec2::new(bw, btn_h)),
                            )
                            .on_hover_text("Apply these defaults to the current Generator panel")
                            .clicked()
                        {
                            self.prefs_draft.generating.apply_to(&mut self.gen_options);
                        }
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Default generator settings").strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if ui
                                .add_enabled(
                                    !gen_running,
                                    egui::Button::new("Apply now").min_size(Vec2::new(82.0, btn_h)),
                                )
                                .on_hover_text("Apply these defaults to the current Generator panel")
                                .clicked()
                            {
                                self.prefs_draft.generating.apply_to(&mut self.gen_options);
                            }
                            if ui
                                .add(
                                    egui::Button::new("Use current")
                                        .min_size(Vec2::new(92.0, btn_h)),
                                )
                                .on_hover_text("Copy settings from the current Generator panel")
                                .clicked()
                            {
                                let keep_threads = self.prefs_draft.generating.max_threads;
                                self.prefs_draft.generating =
                                    GeneratingPreferences::from_options(&self.gen_options);
                                self.prefs_draft.generating.max_threads = keep_threads;
                            }
                        });
                    });
                }
                ui.add_space(6.0);
                egui::CollapsingHeader::new(RichText::new("Generator options").strong())
                    .id_salt("prefs_gen_opts")
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        Self::show_search_mode_combo(
                            ui,
                            "prefs_gen_search_mode_combo",
                            &mut self.prefs_draft.generating.search_mode,
                            is_mobile,
                        );
                        checkbox_row_info(
                            ui,
                            &mut self.prefs_draft.generating.start_from_solution,
                            "Start from solution (evolve / clean)",
                            INFO_GEN_START_FROM_SOLUTION,
                            compact,
                        );
                        checkbox_row_info(
                            ui,
                            &mut self.prefs_draft.generating.notchable_only,
                            "Notchable only (saw-cut)",
                            INFO_GEN_NOTCHABLE,
                            compact,
                        );
                        Self::show_pref_limit_control(
                            ui,
                            "Max notchable pieces",
                            Some(INFO_GEN_MAX_NOTCHABLE),
                            &mut self.prefs_draft.generating.max_notchable_combinations,
                            1..=MAX_NOTCHABLE_LIMIT,
                            1_000_000,
                            compact,
                        );
                        checkbox_row_info(
                            ui,
                            &mut self.prefs_draft.generating.no_overhang_only,
                            "No overhang (3D print)",
                            INFO_GEN_NO_OVERHANG,
                            compact,
                        );
                        checkbox_row_info(
                            ui,
                            &mut self.prefs_draft.generating.balanced_pieces,
                            "Balanced pieces",
                            INFO_GEN_BALANCED_PIECES,
                            compact,
                        );
                        if self.prefs_draft.generating.balanced_pieces {
                            Self::show_pref_limit_control(
                                ui,
                                "Max block difference",
                                Some(INFO_GEN_MAX_PIECE_DIFF),
                                &mut self.prefs_draft.generating.max_piece_diff,
                                0..=MAX_PIECE_DIFF_LIMIT,
                                16,
                                compact,
                            );
                        }
                        checkbox_row_info(
                            ui,
                            &mut self.prefs_draft.generating.piece_fills_dimension,
                            "Piece fills dimension",
                            INFO_GEN_PIECE_FILLS_DIM,
                            compact,
                        );
                        let prev_pref_eq_dim = self.prefs_draft.generating.equal_per_dimension;
                        checkbox_row_info(
                            ui,
                            &mut self.prefs_draft.generating.equal_per_dimension,
                            "Equal on each dimension",
                            INFO_GEN_EQUAL_PER_DIM,
                            compact,
                        );
                        if self.prefs_draft.generating.equal_per_dimension && !prev_pref_eq_dim {
                            self.prefs_draft.generating.piece_fills_dimension = true;
                        }
                        checkbox_row_info(
                            ui,
                            &mut self.prefs_draft.generating.allow_empty,
                            "Allow empty voxels (holey)",
                            INFO_GEN_ALLOW_EMPTY,
                            compact,
                        );
                        if self.prefs_draft.generating.allow_empty {
                            let prev_min = self.prefs_draft.generating.min_empty_voxels;
                            Self::show_pref_limit_control(
                                ui,
                                "Min empty voxels",
                                Some(INFO_GEN_MIN_EMPTY),
                                &mut self.prefs_draft.generating.min_empty_voxels,
                                0..=MAX_EMPTY_VOXELS_LIMIT,
                                32,
                                compact,
                            );
                            if self.prefs_draft.generating.min_empty_voxels != prev_min
                                && self.prefs_draft.generating.min_empty_voxels
                                    > self.prefs_draft.generating.max_empty_voxels
                            {
                                self.prefs_draft.generating.max_empty_voxels =
                                    self.prefs_draft.generating.min_empty_voxels;
                            }
                            let prev_max = self.prefs_draft.generating.max_empty_voxels;
                            Self::show_pref_limit_control(
                                ui,
                                "Max empty voxels",
                                Some(INFO_GEN_MAX_EMPTY),
                                &mut self.prefs_draft.generating.max_empty_voxels,
                                0..=MAX_EMPTY_VOXELS_LIMIT,
                                32,
                                compact,
                            );
                            if self.prefs_draft.generating.max_empty_voxels != prev_max
                                && self.prefs_draft.generating.max_empty_voxels
                                    < self.prefs_draft.generating.min_empty_voxels
                            {
                                self.prefs_draft.generating.min_empty_voxels =
                                    self.prefs_draft.generating.max_empty_voxels;
                            }
                        }
                        checkbox_row_info(
                            ui,
                            &mut self.prefs_draft.generating.randomized,
                            "Random search order",
                            INFO_GEN_RANDOMIZED,
                            compact,
                        );
                        Self::show_seed_control(ui, &mut self.prefs_draft.generating.seed, compact);
                        Self::show_pref_limit_control(
                            ui,
                            "Max sample attempts",
                            Some(INFO_GEN_MAX_SAMPLE_ATTEMPTS),
                            &mut self.prefs_draft.generating.max_sample_attempts,
                            100..=MAX_SAMPLE_ATTEMPTS_LIMIT,
                            10_000_000,
                            compact,
                        );
                        Self::show_pref_limit_control(
                            ui,
                            "Max threads",
                            Some(INFO_GEN_MAX_THREADS),
                            &mut self.prefs_draft.generating.max_threads,
                            1..=MAX_THREADS_LIMIT,
                            64,
                            compact,
                        );
                        ui.weak("Native multi-threading cap (clamped to available CPU cores; 1 = single-threaded).");
                    });

                egui::CollapsingHeader::new(RichText::new("Filter options").strong())
                    .id_salt("prefs_gen_filter_opts")
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        checkbox_row_info(
                            ui,
                            &mut self.prefs_draft.generating.disassemble_only,
                            "Disassemblable only",
                            INFO_GEN_DISASSEMBLE,
                            compact,
                        );
                        Self::show_pref_limit_control(
                            ui,
                            "Min separation level",
                            Some(INFO_GEN_MIN_LEVEL),
                            &mut self.prefs_draft.generating.min_move_level,
                            1..=MAX_MIN_MOVE_LEVEL_LIMIT,
                            20,
                            compact,
                        );
                        Self::show_pref_limit_control(
                            ui,
                            "Max saved puzzles",
                            Some(INFO_GEN_MAX_SAVED),
                            &mut self.prefs_draft.generating.max_saved,
                            1..=MAX_GEN_SAVED_LIMIT,
                            500,
                            compact,
                        );
                        checkbox_row_info(
                            ui,
                            &mut self.prefs_draft.generating.diverse_moves_only,
                            "Diverse moves only (unique move seq)",
                            INFO_GEN_DIVERSE_MOVES,
                            compact,
                        );
                        Self::show_sort_by_combo(
                            ui,
                            "prefs_gen_sort_by_combo",
                            &mut self.prefs_draft.generating.sort_by,
                            is_mobile,
                        );
                    });

                egui::CollapsingHeader::new(RichText::new("Validation options").strong())
                    .id_salt("prefs_gen_validation_opts")
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        checkbox_row_info(
                            ui,
                            &mut self.prefs_draft.generating.verify_unique,
                            "Check uniqueness (solver)",
                            INFO_GEN_VERIFY_UNIQUE,
                            compact,
                        );
                        if self.prefs_draft.generating.verify_unique {
                            let (verify_label, verify_info) =
                                match self.prefs_draft.generating.sort_by {
                                    GeneratorSortBy::HighestLevel => {
                                        ("Check from level", INFO_GEN_VERIFY_MIN_LEVEL)
                                    }
                                    GeneratorSortBy::HighestTotalMoves => {
                                        ("Check from moves", INFO_GEN_VERIFY_MIN_MOVES)
                                    }
                                };
                            Self::show_pref_limit_control(
                                ui,
                                verify_label,
                                Some(verify_info),
                                &mut self.prefs_draft.generating.verify_unique_min_level,
                                1..=MAX_VERIFY_MIN_LEVEL_LIMIT,
                                20,
                                compact,
                            );
                            checkbox_row_info(
                                ui,
                                &mut self.prefs_draft.generating.reject_easier_solutions,
                                "Only keep unique / no easier",
                                INFO_GEN_REJECT_EASIER,
                                compact,
                            );
                            checkbox_row_info(
                                ui,
                                &mut self.prefs_draft.generating.auto_refine_unique,
                                "Auto-refine easier to unique",
                                INFO_GEN_AUTO_REFINE,
                                compact,
                            );
                        }
                    });
            }
            PrefsTab::View => {
                if is_mobile {
                    ui.label(RichText::new("Default viewport settings").strong());
                    ui.add_space(4.0);
                    let gap = 6.0;
                    let bw = ((ui.available_width() - gap) / 2.0).floor().max(80.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        if ui
                            .add(egui::Button::new("Use current").min_size(Vec2::new(bw, btn_h)))
                            .on_hover_text("Copy all settings from the current 3D viewport")
                            .clicked()
                        {
                            self.prefs_draft.view =
                                ViewPreferences::from_render_options(&self.render_options);
                        }
                        if ui
                            .add(egui::Button::new("Apply now").min_size(Vec2::new(bw, btn_h)))
                            .on_hover_text("Apply these settings to the current 3D viewport")
                            .clicked()
                        {
                            self.prefs_draft.view.apply_to(&mut self.render_options);
                        }
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Default viewport settings").strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if ui
                                .add(
                                    egui::Button::new("Apply now").min_size(Vec2::new(82.0, btn_h)),
                                )
                                .on_hover_text("Apply these settings to the current 3D viewport")
                                .clicked()
                            {
                                self.prefs_draft.view.apply_to(&mut self.render_options);
                            }
                            if ui
                                .add(
                                    egui::Button::new("Use current")
                                        .min_size(Vec2::new(92.0, btn_h)),
                                )
                                .on_hover_text("Copy all settings from the current 3D viewport")
                                .clicked()
                            {
                                self.prefs_draft.view =
                                    ViewPreferences::from_render_options(&self.render_options);
                            }
                        });
                    });
                }
                ui.add_space(6.0);
                Self::show_view_settings_groups(
                    ui,
                    "prefs_view",
                    &mut self.prefs_draft.view.material,
                    &mut self.prefs_draft.view.printed_amount,
                    &mut self.prefs_draft.view.wood_tint_amount,
                    &mut self.prefs_draft.view.texture_amount,
                    &mut self.prefs_draft.view.opacity,
                    &mut self.prefs_draft.view.shadow_amount,
                    &mut self.prefs_draft.view.checkered_amount,
                    &mut self.prefs_draft.view.open_amount,
                    &mut self.prefs_draft.view.chamfer_amount,
                    &mut self.prefs_draft.view.edges_amount,
                    None,
                    &mut self.prefs_draft.view.solid_pieces,
                    compact,
                    is_mobile,
                );
            }
        }
    }

    fn show_preferences_footer(&mut self, ui: &mut egui::Ui, is_mobile: bool) {
        let btn_h = if is_mobile { 40.0 } else { 28.0 };
        let mut do_save = false;
        let mut do_cancel = false;
        let mut do_reset = false;

        let pal = UiPalette::from_ui(ui);
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            if ui
                .add(
                    egui::Button::new("Reset Defaults")
                        .min_size(Vec2::new(if is_mobile { 112.0 } else { 104.0 }, btn_h)),
                )
                .on_hover_text("Reset the current section to built-in defaults")
                .clicked()
            {
                do_reset = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let save_btn = egui::Button::new(RichText::new("Save").color(pal.accent_fg))
                    .fill(pal.accent_bg)
                    .min_size(Vec2::new(if is_mobile { 88.0 } else { 76.0 }, btn_h));
                if ui
                    .add(save_btn)
                    .on_hover_text("Save preferences and apply defaults")
                    .clicked()
                {
                    do_save = true;
                }
                if ui
                    .add(
                        egui::Button::new("Cancel")
                            .min_size(Vec2::new(if is_mobile { 84.0 } else { 72.0 }, btn_h)),
                    )
                    .on_hover_text("Close without saving changes")
                    .clicked()
                {
                    do_cancel = true;
                }
            });
        });

        if do_reset {
            self.reset_current_prefs_tab(&ctx);
        }
        if do_cancel {
            self.cancel_preferences(&ctx);
        }
        if do_save {
            self.save_preferences(&ctx);
        }
    }

    fn show_mobile_preferences_frame(&mut self, ui: &mut egui::Ui) {
        let pal = UiPalette::from_ui(ui);
        let ctx = ui.ctx().clone();
        egui::Panel::top("mobile_prefs_header")
            .frame(
                egui::Frame::NONE
                    .fill(pal.bar_bg)
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .stroke(Stroke::new(1.0, pal.border)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("Preferences");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(egui::Button::new("Close").min_size(Vec2::new(68.0, 34.0)))
                            .clicked()
                        {
                            self.cancel_preferences(&ctx);
                        }
                    });
                });
                ui.add_space(6.0);
                self.show_preferences_tabs(ui, true);
            });

        egui::Panel::bottom("mobile_prefs_footer")
            .frame(
                egui::Frame::NONE
                    .fill(pal.bar_bg)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .stroke(Stroke::new(1.0, pal.border)),
            )
            .show(ui, |ui| {
                self.show_preferences_footer(ui, true);
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(pal.panel_bg)
                    .inner_margin(egui::Margin::symmetric(12, 10)),
            )
            .show(ui, |ui| {
                ui.spacing_mut().interact_size.y = 32.0;
                egui::ScrollArea::vertical()
                    .id_salt("mobile_prefs_scroll")
                    .show(ui, |ui| {
                        self.show_preferences_body(ui, true);
                        ui.add_space(12.0);
                    });
            });
    }

    fn open_resize_dialog(&mut self) {
        let max = match self.mode {
            AppMode::Pieces => self
                .puzzle
                .pieces
                .get(self.selected_piece)
                .map_or(Int3D::new(6, 6, 6), |g| g.max),
            _ => self.puzzle.result.max,
        };
        self.resize_draft = [max.x.max(1), max.y.max(1), max.z.max(1)];
        self.show_resize_window = true;
    }

    fn show_dialogs(&mut self, ctx: &egui::Context, is_mobile: bool) {
        if self.show_preferences && !is_mobile {
            let mut open = self.show_preferences;
            let max_h = (ctx.content_rect().height() - 40.0).max(320.0);
            egui::Window::new("Preferences")
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .default_size([480.0, 560.0_f32.min(max_h)])
                .min_size([400.0, 320.0])
                .show(ctx, |ui| {
                    egui::Panel::top("desktop_prefs_tabs")
                        .frame(egui::Frame::NONE)
                        .show_separator_line(false)
                        .show(ui, |ui| {
                            self.show_preferences_tabs(ui, false);
                            ui.add_space(4.0);
                            ui.separator();
                        });
                    egui::Panel::bottom("desktop_prefs_footer")
                        .frame(egui::Frame::NONE)
                        .show_separator_line(false)
                        .show(ui, |ui| {
                            ui.separator();
                            ui.add_space(2.0);
                            self.show_preferences_footer(ui, false);
                        });
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("desktop_prefs_scroll")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    self.show_preferences_body(ui, false);
                                });
                        });
                });
            if !open {
                self.cancel_preferences(ctx);
            }
        }

        if self.show_info_window {
            let mut open = self.show_info_window;
            let mut close_clicked = false;
            egui::Window::new("Puzzle Info")
                .open(&mut open)
                .collapsible(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .default_size([400.0, 240.0])
                .show(ctx, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.info_draft)
                            .desired_width(f32::INFINITY)
                            .desired_rows(8),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        info_icon(ui, INFO_INFO_AUTO_POPUP);
                        ui.checkbox(&mut self.puzzle.info_popup, "Show automatically on load")
                            .on_hover_text(INFO_INFO_AUTO_POPUP);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let pal = UiPalette::from_ui(ui);
                            let store_btn =
                                egui::Button::new(RichText::new("Store").color(pal.accent_fg))
                                    .fill(pal.accent_bg)
                                    .min_size(Vec2::new(72.0, 26.0));
                            if ui
                                .add(store_btn)
                                .on_hover_text("Save these notes into the puzzle")
                                .clicked()
                            {
                                self.puzzle.info = self
                                    .info_draft
                                    .lines()
                                    .map(ToString::to_string)
                                    .collect();
                                self.mark_web_autosave_dirty(true);
                                self.status_message = "Stored puzzle info".to_string();
                            }
                            if ui
                                .add(egui::Button::new("Close").min_size(Vec2::new(68.0, 26.0)))
                                .on_hover_text("Close the Puzzle Info window")
                                .clicked()
                            {
                                close_clicked = true;
                            }
                        });
                    });
                });
            self.show_info_window = open && !close_clicked;
        }

        if self.show_log_window {
            let mut open = self.show_log_window;
            egui::Window::new("Solve Engine Log")
                .open(&mut open)
                .collapsible(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .default_size([520.0, 320.0])
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for line in &self.puzzle.solve_log {
                            ui.monospace(line);
                        }
                    });
                });
            self.show_log_window = open;
        }

        self.show_color_rules_modal(ctx);
        self.show_share_url_modal(ctx);
        self.show_open_url_modal(ctx);
        self.show_pwbp_submit_modal(ctx);

        if self.show_about_window {
            let mut open = self.show_about_window;
            let avail = ctx.content_rect();
            let dlg_w = (avail.width() - 32.0).clamp(300.0, 480.0);
            let max_h = (avail.height() - 96.0).clamp(260.0, 540.0);
            egui::Window::new("About PuzzleSolver 3D")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_min_width(dlg_w);
                    ui.set_max_width(dlg_w);
                    egui::ScrollArea::vertical()
                        .max_height(max_h)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if let Some(tex) = self.icons.app.as_ref() {
                                    ui.image((tex.id(), egui::vec2(48.0, 48.0)));
                                }
                                ui.vertical(|ui| {
                                    ui.heading(format!(
                                        "PuzzleSolver 3D  v{}",
                                        env!("CARGO_PKG_VERSION")
                                    ));
                                    ui.label(
                                        "Cross-platform Rust rewrite of the original Delphi 5 v0.97 solver.",
                                    );
                                    ui.hyperlink_to("puzzle.kmn.info", "https://puzzle.kmn.info");
                                });
                            });

                            ui.add_space(6.0);
                            ui.separator();
                            ui.add_space(4.0);
                            ui.label(RichText::new("Acknowledgments & Inspiration").strong());
                            ui.add_space(3.0);

                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.label(RichText::new("Bill Cutler").strong());
                                ui.label("— pioneering computer analysis of 6-piece burr puzzles, symmetry classification, and exact enumeration benchmarks.");
                            });
                            ui.add_space(2.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.label(RichText::new("Andreas Röver").strong());
                                ui.label("— creator of");
                                ui.hyperlink_to(
                                    "BurrTools",
                                    "https://burrtools.sourceforge.net/",
                                );
                                ui.label("(.xmpuzzle format, multi-stage disassembly levels, and open-source puzzle research).");
                            });
                            ui.add_space(2.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.label(RichText::new("Keiichiro Ishino").strong());
                                ui.label("— creator and maintainer of");
                                ui.hyperlink_to(
                                    "Puzzle Will Be Played",
                                    "https://www.puzzlewillbeplayed.com/",
                                );
                                ui.label("(hosted by Cubicdissection), powering the online puzzle catalog.");
                            });
                            ui.add_space(2.0);
                            ui.weak("Thanks to all mechanical puzzle designers whose work inspires this community.");

                            ui.add_space(6.0);
                            ui.separator();
                            ui.add_space(4.0);
                            ui.label(RichText::new("Open-Source Technology").strong());
                            ui.add_space(3.0);
                            ui.label(
                                "Built with Rust, eframe / egui, three-d (OpenGL / WebGL2), rfd, flate2, quick-xml, png, image, ureq, Trunk (WebAssembly), and optional FFmpeg for video export.",
                            );

                            ui.add_space(6.0);
                            ui.separator();
                            ui.weak("Original © 2000–2026 KMN software / A. van Kammen");
                        });
                });
            self.show_about_window = open;
        }

        if self.show_resize_window {
            let mut open = self.show_resize_window;
            let mut apply = false;
            let mut cancel = false;
            let max_d = puzzlesolver_core::MAX_DIM as i16;
            let target_label = if self.mode == AppMode::Pieces {
                format!(
                    "Piece {}",
                    self.puzzle.piece_display_label(self.selected_piece)
                )
            } else {
                "Result volume".to_string()
            };
            egui::Window::new("Resize Grid")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(format!("Target: {target_label}"));
                    egui::Grid::new("resize_dialog_grid")
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("X:");
                            ui.add(egui::DragValue::new(&mut self.resize_draft[0]).range(1..=max_d))
                                .on_hover_text("Grid width along X axis");
                            ui.label("Y:");
                            ui.add(egui::DragValue::new(&mut self.resize_draft[1]).range(1..=max_d))
                                .on_hover_text("Grid depth along Y axis");
                            ui.label("Z:");
                            ui.add(egui::DragValue::new(&mut self.resize_draft[2]).range(1..=max_d))
                                .on_hover_text("Grid height along Z axis");
                            ui.end_row();
                        });
                    ui.add_space(6.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let pal = UiPalette::from_ui(ui);
                        let apply_btn =
                            egui::Button::new(RichText::new("Apply").color(pal.accent_fg))
                                .fill(pal.accent_bg)
                                .min_size(Vec2::new(72.0, 26.0));
                        if ui
                            .add(apply_btn)
                            .on_hover_text("Resize the active grid to these dimensions")
                            .clicked()
                        {
                            apply = true;
                        }
                        if ui
                            .add(egui::Button::new("Cancel").min_size(Vec2::new(68.0, 26.0)))
                            .on_hover_text("Close without resizing")
                            .clicked()
                        {
                            cancel = true;
                        }
                    });
                });
            if cancel {
                open = false;
            }
            if apply {
                let new_max = Int3D::new(
                    self.resize_draft[0].clamp(1, max_d),
                    self.resize_draft[1].clamp(1, max_d),
                    self.resize_draft[2].clamp(1, max_d),
                );
                if self.mode == AppMode::Pieces {
                    let idx = self.selected_piece;
                    let resized = self
                        .puzzle
                        .pieces
                        .get(idx)
                        .filter(|p| p.max != new_max)
                        .map(|p| p.resized(new_max));
                    if let Some(resized) = resized {
                        self.push_snapshot(self.capture_snapshot());
                        self.puzzle.pieces[idx] = resized;
                        self.editor.z_layer = self.editor.z_layer.min(new_max.z - 1);
                    }
                } else if self.puzzle.result.max != new_max {
                    self.push_snapshot(self.capture_snapshot());
                    self.puzzle.result = self.puzzle.result.resized(new_max);
                    self.puzzle.sync_placement_dims();
                    self.editor.z_layer = self.editor.z_layer.min(new_max.z - 1);
                }
                open = false;
            }
            self.show_resize_window = open;
        }

        let mut close_bt_import = false;
        let mut imported_bt: Option<(Puzzle, String, String)> = None;
        if let Some(ref mut dlg) = self.burrtools_import_dialog {
            match dlg.show(ctx) {
                ImportDialogAction::None => {}
                ImportDialogAction::Cancel => close_bt_import = true,
                ImportDialogAction::Confirm {
                    puzzle,
                    suggested_name,
                    report_summary,
                } => {
                    imported_bt = Some((*puzzle, suggested_name, report_summary));
                    close_bt_import = true;
                }
            }
        }
        if close_bt_import {
            self.burrtools_import_dialog = None;
        }
        if let Some((puzzle, suggested_name, report_summary)) = imported_bt {
            self.request_open_action(PendingOpenAction::LoadedPuzzle {
                name: suggested_name,
                path: None,
                puzzle: Box::new(puzzle),
                status_message: report_summary,
            });
        }

        let mut close_bt_export = false;
        let mut exported_bt: Option<(String, Vec<u8>)> = None;
        if let Some(ref mut dlg) = self.burrtools_export_dialog {
            match dlg.show(ctx) {
                ExportDialogAction::None => {}
                ExportDialogAction::Cancel => close_bt_export = true,
                ExportDialogAction::Confirm {
                    default_name,
                    bytes,
                } => {
                    exported_bt = Some((default_name, bytes));
                    close_bt_export = true;
                }
            }
        }
        if close_bt_export {
            self.burrtools_export_dialog = None;
        }
        if let Some((default_name, bytes)) = exported_bt {
            self.files.save_burrtools(ctx, default_name, bytes);
        }
    }
}

impl eframe::App for PuzzleSolverApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(ref state) = self.last_window_state {
            let _ = crate::preferences::save_window_state(state);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.prefs.appearance.desktop_autosave
            && self.puzzle_path.is_some()
            && (self.desktop_autosave_dirty
                || self.autosave_fingerprint() != self.desktop_autosave_last_fp)
        {
            self.flush_desktop_autosave(self.desktop_autosave_last_save);
        }
        #[cfg(target_arch = "wasm32")]
        if self.prefs.appearance.web_autosave && self.web_autosave_dirty {
            let _ = self.flush_web_autosave(self.web_autosave_last_save);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        #[cfg(not(target_arch = "wasm32"))]
        let ui_frame_start = std::time::Instant::now();
        let ctx = ui.ctx().clone();
        if let Some(ref renderer) = self.renderer {
            renderer.set_gpu_timing_enabled(self.diag_overlay.enabled && self.diag_overlay.show_gpu);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let zoom = ctx.zoom_factor().max(0.25);
            let now = ctx.input(|i| i.time);
            ctx.input(|i| {
                let vp = i.viewport();
                if vp.minimized == Some(true) {
                    return;
                }
                let maximized = vp.maximized == Some(true);
                let mut state = self.last_window_state.unwrap_or(crate::preferences::WindowState {
                    x: None,
                    y: None,
                    width: 1280.0,
                    height: 800.0,
                    maximized: false,
                });
                state.maximized = maximized;
                if !maximized {
                    if let Some(outer) = vp.outer_rect {
                        let ox = (outer.min.x * zoom).round();
                        let oy = (outer.min.y * zoom).round();
                        if ox.is_finite() && oy.is_finite() {
                            state.x = Some(ox);
                            state.y = Some(oy);
                        }
                    }
                    if let Some(inner) = vp.inner_rect {
                        let sw = (inner.width() * zoom).round();
                        let sh = (inner.height() * zoom).round();
                        if sw >= 360.0 && sh >= 520.0 {
                            state.width = sw;
                            state.height = sh;
                        }
                    }
                }
                if self.last_window_state != Some(state) {
                    self.last_window_state = Some(state);
                    self.window_state_dirty_since = Some(now);
                }
            });
            if let (Some(dirty_at), Some(state)) =
                (self.window_state_dirty_since, self.last_window_state)
            {
                if now - dirty_at >= 0.75 && self.saved_window_state != Some(state) {
                    let _ = crate::preferences::save_window_state(&state);
                    self.saved_window_state = Some(state);
                    self.window_state_dirty_since = None;
                }
            }
        }
        self.last_dark_mode = ctx.theme() == egui::Theme::Dark;
        let pal = UiPalette::from_dark_mode(self.last_dark_mode);
        self.poll_background_events(&ctx);
        #[cfg(not(target_arch = "wasm32"))]
        self.tick_desktop_autosave(&ctx);
        #[cfg(target_arch = "wasm32")]
        self.tick_web_autosave(&ctx);
        self.update_auto_camera(&ctx);
        self.update_playback(&ctx);
        #[cfg(not(target_arch = "wasm32"))]
        self.step_movie_export(&ctx, frame);
        let _ = frame;

        #[cfg(not(target_arch = "wasm32"))]
        if self.batch_import.tick(&mut self.library) {
            ctx.request_repaint();
        }
        // Keyboard shortcuts: Ctrl/Cmd+S (Save), Ctrl/Cmd+L (Library), Ctrl/Cmd+Z (Undo), Ctrl/Cmd+Shift+Z or Ctrl/Cmd+Y (Redo).
        let (do_save, do_library) = ctx.input_mut(|i| {
            (
                i.consume_shortcut(&egui::KeyboardShortcut::new(
                    egui::Modifiers::COMMAND,
                    egui::Key::S,
                )),
                i.consume_shortcut(&egui::KeyboardShortcut::new(
                    egui::Modifiers::COMMAND,
                    egui::Key::L,
                )),
            )
        });
        if do_save {
            self.save_puzzle(&ctx);
        }
        if do_library {
            self.show_library = !self.show_library;
        }
        if !ctx.egui_wants_keyboard_input() {
            if self.mode == AppMode::Movie {
                let (do_del, do_space) = ctx.input_mut(|i| {
                    (
                        i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
                        i.key_pressed(egui::Key::Space),
                    )
                });
                if do_del {
                    self.movie.delete_selected();
                }
                if do_space && !self.puzzle.solutions.is_empty() {
                    self.movie.is_playing = !self.movie.is_playing;
                    self.movie.selected = None;
                    if self.movie.is_playing && self.movie.playhead >= self.movie.duration - 0.01 {
                        self.movie.playhead = 0.0;
                    }
                }
            }
            let (do_undo, do_redo) = ctx.input_mut(|i| {
                let redo = i.consume_shortcut(&egui::KeyboardShortcut::new(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::Z,
                )) || i.consume_shortcut(&egui::KeyboardShortcut::new(
                    egui::Modifiers::COMMAND,
                    egui::Key::Y,
                ));
                let undo = !redo
                    && i.consume_shortcut(&egui::KeyboardShortcut::new(
                        egui::Modifiers::COMMAND,
                        egui::Key::Z,
                    ));
                (undo, redo)
            });
            if do_undo {
                self.apply_undo_active();
            } else if do_redo {
                self.apply_redo_active();
            }
        }

        let dt = ctx.input(|i| i.unstable_dt).min(0.05);
        if self.mode == AppMode::Movie {
            self.ensure_movie_populated();
            if self.movie.tick(dt) {
                self.movie.apply_camera_to(&mut self.camera);
                ctx.request_repaint();
            }
        }
        let content_rect = ctx.content_rect();
        let is_mobile = content_rect.width() < MOBILE_BREAKPOINT;

        if is_mobile {
            if self.show_preferences {
                self.show_mobile_preferences_frame(ui);
                self.show_movie_export_dialog(&ctx);
        self.show_dialogs(&ctx, is_mobile);
                return;
            }
            self.show_mobile_bottom_nav(ui, &ctx);

            let mut scene = self.build_scene();
            if self.mode != self.last_mode_for_cam || scene.grid.max != self.last_cam_grid_max {
                self.camera.reset_for_grid(&scene.grid);
                self.last_mode_for_cam = self.mode;
                self.last_cam_grid_max = scene.grid.max;
            }

            let usable_h = (content_rect.height() - 54.0).max(200.0);
            egui::Panel::bottom("mobile_active_panel")
                .resizable(true)
                .default_size(usable_h * 0.50)
                .size_range((usable_h * 0.25)..=(usable_h * 0.78))
                .frame(
                    egui::Frame::NONE
                        .fill(pal.panel_bg)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .stroke(Stroke::new(1.0, pal.border)),
                )
                .show(ui, |ui| {
                    ui.spacing_mut().interact_size.y = 32.0;
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        if self.mobile_show_view {
                            self.show_mobile_view_panel(ui, &scene.grid);
                        } else {
                            match self.mode {
                                AppMode::Pieces => self.show_pieces_panel(ui),
                                AppMode::Result => self.show_result_panel(ui),
                                AppMode::Placements => self.show_placements_panel(ui),
                                AppMode::Generate => self.show_generate_panel(ui),
                                AppMode::Solutions => self.show_solutions_panel(ui),
                                AppMode::Movie => self.show_movie_panel(ui),
                                AppMode::Maker => self.show_maker_section_panel(ui),
                            }
                        }
                        ui.add_space(10.0);
                    });
                });

            let hover_editable = match self.mode {
                AppMode::Pieces => true,
                AppMode::Result => !self.puzzle.solve_analyzed,
                AppMode::Placements => {
                    !self.solver_runner.as_ref().is_some_and(|r| r.is_running())
                }
                _ => false,
            };
            if hover_editable && !self.mobile_show_view {
                scene.hover_cells = self.editor.hovered_cells.clone();
                scene.hover_layer = self.editor.hovered_layer;
                scene.hover_is_erase = self.editor.hovered_is_erase;
            }

            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(pal.viewport_bg))
                .show(ui, |ui| {
                    let avail = ui.available_size().max(Vec2::new(64.0, 64.0));
                    if let Some(ref renderer) = self.renderer {
                        let vp_rect = ui.max_rect();
                        if show_3d_viewport(ui, renderer, scene, &mut self.camera, avail) {
                            self.auto_camera = false;
                        }
                        if self.diag_overlay.enabled {
                            self.paint_diagnostic_overlay(ui, vp_rect);
                        }
                    } else {
                        ui.centered_and_justified(|ui| {
                            ui.label("3D OpenGL/WebGL2 context unavailable.");
                        });
                    }
                });
        } else {
            self.show_top_bars(ui);

            egui::Panel::left("left_panel")
                .default_size(320.0)
                .min_size(250.0)
                .max_size(480.0)
                .show(ui, |ui| {
                    if self.mode == AppMode::Generate {
                        // Generate keeps its action buttons & warning fixed at the top with a
                        // dedicated inner ScrollArea for options underneath.
                        self.show_generate_panel(ui);
                    } else {
                        egui::ScrollArea::vertical().show(ui, |ui| match self.mode {
                            AppMode::Pieces => self.show_pieces_panel(ui),
                            AppMode::Result => self.show_result_panel(ui),
                            AppMode::Placements => self.show_placements_panel(ui),
                            AppMode::Generate => unreachable!(),
                            AppMode::Solutions => self.show_solutions_panel(ui),
                            AppMode::Movie => self.show_movie_panel(ui),
                            AppMode::Maker => self.show_maker_section_panel(ui),
                        });
                    }
                });

            let reset_cam = self.show_right_view_panel(ui);

            if self.mode == AppMode::Movie {
                let has_sol = !self.puzzle.solutions.is_empty();
                let piece_count = self.puzzle.pieces.len();
                let prev_ph = self.movie.playhead;
                let mut acts = crate::movie::TimelineActions::default();
                egui::Panel::bottom("movie_timeline")
                    .resizable(true)
                    .default_size(214.0)
                    .size_range(160.0..=340.0)
                    .frame(
                        egui::Frame::NONE
                            .fill(pal.panel_bg)
                            .inner_margin(egui::Margin::symmetric(10, 6))
                            .stroke(Stroke::new(1.0, pal.border)),
                    )
                    .show(ui, |ui| {
                        acts = self.movie.show_timeline_ui(
                            ui,
                            &self.camera,
                            has_sol,
                            piece_count,
                        );
                    });
                if acts.open_export {
                    self.show_movie_export = true;
                }
                if acts.open_rebuild {
                    self.show_movie_rebuild = true;
                }
                if acts.add_view_key {
                    self.movie
                        .add_viewport_key_at(self.movie.playhead, &self.render_options);
                }
                if acts.add_vis_key {
                    self.movie.add_visibility_key_at(
                        self.movie.playhead,
                        &self.render_options,
                        false,
                    );
                }
                if acts.add_overlay {
                    let info = self.puzzle_info_summary();
                    self.movie.add_overlay_clip_at(self.movie.playhead, &info);
                }
                if (self.movie.playhead - prev_ph).abs() > 1e-5 {
                    self.movie.apply_camera_to(&mut self.camera);
                }
            }

            let scene = self.build_scene();
            if reset_cam {
                self.camera.reset_for_grid(&scene.grid);
            }
            if self.mode != self.last_mode_for_cam || scene.grid.max != self.last_cam_grid_max {
                if self.mode == AppMode::Movie && !self.movie.is_empty() {
                    self.movie.apply_camera_to(&mut self.camera);
                } else {
                    self.camera.reset_for_grid(&scene.grid);
                }
                self.last_mode_for_cam = self.mode;
                self.last_cam_grid_max = scene.grid.max;
            }

            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(pal.viewport_bg))
                .show(ui, |ui| {
                    let vp_rect = ui.available_rect_before_wrap();
                    let hide_badge =
                        scene.piece_grid.is_some() || self.movie.step_clips.is_empty();
                    let fit_export_frame = self.mode == AppMode::Movie
                        && !self.movie.is_empty()
                        && self.movie.show_aspect_guide;
                    let (ew, eh) = self.movie_export_settings.clamped_dims();
                    let target_rect = if fit_export_frame {
                        let matte = if self.last_dark_mode {
                            Color32::from_rgb(10, 11, 15)
                        } else {
                            Color32::from_rgb(198, 204, 214)
                        };
                        ui.painter().rect_filled(vp_rect, 0.0, matte);
                        let inner = vp_rect.shrink(6.0);
                        let target_ar = ew as f32 / eh.max(1) as f32;
                        let cur_ar = inner.width().max(1.0) / inner.height().max(1.0);
                        let (fw, fh) = if cur_ar > target_ar {
                            (inner.height() * target_ar, inner.height())
                        } else {
                            (inner.width(), inner.width() / target_ar)
                        };
                        egui::Rect::from_center_size(
                            inner.center(),
                            Vec2::new(fw.max(64.0), fh.max(64.0)),
                        )
                    } else {
                        vp_rect
                    };

                    if let Some(ref renderer) = self.renderer {
                        let cam_moved = ui
                            .scope_builder(egui::UiBuilder::new().max_rect(target_rect), |ui| {
                                show_3d_viewport(
                                    ui,
                                    renderer,
                                    scene,
                                    &mut self.camera,
                                    target_rect.size().max(Vec2::new(64.0, 64.0)),
                                )
                            })
                            .inner;
                        if cam_moved {
                            self.auto_camera = false;
                            if self.mode == AppMode::Movie {
                                self.movie.is_playing = false;
                                // If a camera diamond is selected, save the updated view straight into it.
                                self.movie.update_selected_camera_from_view(&self.camera);
                            }
                        }
                        if self.mode == AppMode::Movie && !self.movie.is_empty() {
                            let max_step = self
                                .active_movie_solution()
                                .map_or(0, |s| s.positions.len().saturating_sub(1));
                            let cur_step = self.movie.evaluate_step(self.movie.playhead);
                            paint_movie_overlays_egui(
                                ui,
                                target_rect,
                                &self.movie,
                                cur_step,
                                max_step,
                                hide_badge,
                            );
                            if fit_export_frame {
                                ui.painter().rect_stroke(
                                    target_rect,
                                    0.0,
                                    Stroke::new(
                                        1.0,
                                        Color32::from_rgba_unmultiplied(255, 255, 255, 120),
                                    ),
                                    egui::StrokeKind::Outside,
                                );
                            }
                        }
                        if self.diag_overlay.enabled {
                            self.paint_diagnostic_overlay(ui, target_rect);
                        }
                    } else {
                        ui.centered_and_justified(|ui| {
                            ui.label("3D OpenGL/WebGL2 context unavailable.");
                        });
                    }
                });
        }

        #[cfg(not(target_arch = "wasm32"))]
        self.show_autosave_recovery_dialog(&ctx);
        self.show_unsaved_changes_dialog(&ctx);
        #[cfg(not(target_arch = "wasm32"))]
        let current_moves_str = self
            .active_shareable_solution()
            .map(|(s, _)| s.shift_level_string())
            .filter(|s| !s.is_empty());
        #[cfg(not(target_arch = "wasm32"))]
        let lib_action = self.library.show_window(
            &ctx,
            &mut self.show_library,
            &mut self.pwbp,
            current_moves_str.as_deref(),
        );
        #[cfg(target_arch = "wasm32")]
        let lib_action = self.library.show_window(&ctx, &mut self.show_library);
        match lib_action {
            LibraryAction::None => {}
            LibraryAction::Open(src) => {
                self.request_open_action(PendingOpenAction::Library(src));
            }
            LibraryAction::OpenBatchImport => {
                #[cfg(not(target_arch = "wasm32"))]
                self.batch_import.open_dialog();
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.batch_import.show(&ctx, &mut self.library);
            if let PwbpAction::ImportPuzzle { name, puzzle } = self.pwbp.show_import_modal(&ctx) {
                let p_cnt = puzzle.pieces.len();
                let r_max = puzzle.result.max;
                let status_message = format!(
                    "Imported {name} from Puzzle Will Be Played ({p_cnt} pieces, {}×{}×{} result)",
                    r_max.x, r_max.y, r_max.z
                );
                self.show_library = false;
                self.request_open_action(PendingOpenAction::LoadedPuzzle {
                    name,
                    path: None,
                    puzzle,
                    status_message,
                });
            }
        }
        if let Some((shape_name, grid)) =
            self.shape_gallery
                .show_modal(&ctx, &mut self.show_shape_gallery, &self.puzzle.pieces)
        {
            self.push_snapshot(self.capture_snapshot());
            let dims = grid.max;
            let vox = grid.count_nonzero();
            self.puzzle.result = grid;
            self.puzzle.edge_edited = false;
            self.puzzle.edge = self
                .puzzle
                .effective_result_without_cage()
                .default_edge_grid(false);
            self.puzzle.sync_placement_dims();
            self.puzzle.solutions.clear();
            self.puzzle.stats = Default::default();
            self.selected_solution = 0;
            self.status_message = format!(
                "Loaded Result shape: {shape_name} ({}×{}×{}, {vox} voxels)",
                dims.x, dims.y, dims.z
            );
        }
        self.show_movie_note_dialog(&ctx);
        self.show_movie_rebuild_dialog(&ctx);
        self.show_movie_export_dialog(&ctx);
        self.show_dialogs(&ctx, is_mobile);
        self.record_movie_undo_if_changed(&ctx);

        if self.diag_overlay.enabled {
            let perf = self
                .renderer
                .as_ref()
                .map(SharedRenderer::last_perf_stats)
                .unwrap_or_default();
            #[cfg(not(target_arch = "wasm32"))]
            let ui_ms = ui_frame_start.elapsed().as_secs_f32() * 1000.0;
            #[cfg(target_arch = "wasm32")]
            let ui_ms = 0.0_f32;
            let raw_dt = ctx.input(|i| i.unstable_dt).max(0.0001);
            self.perf_monitor.record_frame(raw_dt, ui_ms, perf);
        }
    }
}

/// Build a `RenderSceneData` for a single movie frame completely independently of the UI thread
/// (used by the dedicated background movie render thread).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn build_movie_export_scene(
    puzzle: &Puzzle,
    movie: &MovieTimeline,
    base_opts: &VoxelRenderOptions,
    selected_solution: usize,
    dark_mode: bool,
) -> (RenderSceneData, usize) {
    let mut opts = base_opts.clone();
    let mut offsets = [vec3(0.0, 0.0, 0.0); MAX_PIECES];
    let mut opacity = [1.0_f32; MAX_PIECES];
    let mut cage_opacity = 1.0_f32;
    let mut result_overlay: Option<VoxelGrid> = None;
    let cage_overlay: Option<VoxelGrid>;

    if !movie.is_empty() {
        opts = movie.evaluate_viewport(movie.playhead, &opts);
        let vis = movie.evaluate_visibility(movie.playhead, &opts);
        opts.piece_visible = vis.piece_visible;
        opts.show_result_overlay = vis.show_result_overlay;
        opts.show_cage = vis.show_cage;
        cage_opacity = vis.cage_alpha;
        for p in 0..MAX_PIECES {
            opacity[p] *= vis.piece_alpha[p];
        }
    }

    let active_sol = movie
        .source_solution
        .as_ref()
        .or_else(|| puzzle.solutions.get(selected_solution));
    let max_step = active_sol.map_or(0, |s| s.positions.len().saturating_sub(1));

    let grid = if let Some(sol) = active_sol {
        if sol.positions.len() >= 2 {
            let max_idx = sol.positions.len() - 1;
            let active_progress = if !movie.is_empty() {
                movie.evaluate_step(movie.playhead)
            } else {
                0.0
            };
            let clamped = active_progress.clamp(0.0, max_idx as f32);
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

            let mut removed_a = [false; MAX_PIECES];
            for s in 1..=i0 {
                if let (Some(sh), Some(pos_row)) = (sol.shifts.get(s), sol.positions.get(s)) {
                    if sh.pieces.len() == 1 {
                        let p = sh.pieces[0].saturating_sub(1) as usize;
                        if p < MAX_PIECES && is_out_pos(pos_row[p]) {
                            removed_a[p] = true;
                        }
                    }
                }
            }
            let mut removed_b = removed_a;
            if i1 > i0 {
                if let (Some(sh), Some(pos_row)) = (sol.shifts.get(i1), sol.positions.get(i1)) {
                    if sh.pieces.len() == 1 {
                        let p = sh.pieces[0].saturating_sub(1) as usize;
                        if p < MAX_PIECES && is_out_pos(pos_row[p]) {
                            removed_b[p] = true;
                        }
                    }
                }
            }

            for p in 0..MAX_PIECES {
                let a = sol.positions[i0][p];
                let b = sol.positions[i1][p];
                let out_a = removed_a[p];
                let out_b = removed_b[p];
                if out_a && out_b {
                    opacity[p] = 0.0;
                    offsets[p] = vec3(a.x as f32, a.y as f32, a.z as f32);
                } else if !out_a && out_b {
                    let dir = vec3((b.x - a.x) as f32, (b.y - a.y) as f32, (b.z - a.z) as f32);
                    let len = dir.magnitude();
                    let unit = if len > 0.001 {
                        dir / len
                    } else {
                        vec3(0.0, 0.0, 0.0)
                    };
                    offsets[p] = vec3(a.x as f32, a.y as f32, a.z as f32) + unit * (frac * slide_dist);
                    let f = ((frac - 0.55) / 0.45).clamp(0.0, 1.0);
                    opacity[p] *= 1.0 - f * f;
                } else if out_a && !out_b {
                    let dir = vec3((a.x - b.x) as f32, (a.y - b.y) as f32, (a.z - b.z) as f32);
                    let len = dir.magnitude();
                    let unit = if len > 0.001 {
                        dir / len
                    } else {
                        vec3(0.0, 0.0, 0.0)
                    };
                    let inv = 1.0 - frac;
                    offsets[p] = vec3(b.x as f32, b.y as f32, b.z as f32) + unit * (inv * slide_dist);
                    let f = ((inv - 0.55) / 0.45).clamp(0.0, 1.0);
                    opacity[p] *= 1.0 - f * f;
                } else {
                    offsets[p] = vec3(
                        a.x as f32 + (b.x - a.x) as f32 * frac,
                        a.y as f32 + (b.y - a.y) as f32 * frac,
                        a.z as f32 + (b.z - a.z) as f32 * frac,
                    );
                }
            }
        }
        cage_overlay = puzzle.aligned_cage(sol.grid.max);
        if opts.show_result_overlay {
            result_overlay = Some(puzzle.effective_result_without_cage());
        }
        sol.grid.clone()
    } else {
        opts.show_result_overlay = false;
        cage_overlay = puzzle.aligned_cage(puzzle.result.max);
        puzzle.effective_result_without_cage()
    };

    let (movie_pieces_grid, piece_grid_alpha) = if !movie.is_empty() {
        let vis = movie.evaluate_visibility(movie.playhead, base_opts);
        (vis.show_pieces_grid, vis.pieces_grid_alpha)
    } else {
        (false, 1.0)
    };
    let piece_grid = if movie_pieces_grid && !puzzle.pieces.is_empty() {
        Some(puzzle.pieces.clone())
    } else {
        None
    };
    let custom_background = movie
        .custom_bg
        .map(|[r, g, b]| [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]);

    let must_fill_mask = if opts.show_inside_amount > 0.005
        && grid.max.x > 0
        && grid.max.y > 0
        && grid.max.z > 0
    {
        let base_edge = if puzzle.edge_edited {
            puzzle.edge.clone()
        } else {
            puzzle.effective_result_without_cage().default_edge_grid(false)
        };
        let aligned = if base_edge.max == grid.max {
            base_edge
        } else {
            base_edge.resized(grid.max)
        };
        (aligned.count_nonzero() > 0).then_some(aligned)
    } else {
        None
    };

    let scene = RenderSceneData {
        grid,
        result_overlay,
        cage: cage_overlay,
        piece_offsets: offsets,
        piece_opacity: opacity,
        cage_opacity,
        hover_cells: Vec::new(),
        hover_layer: None,
        hover_is_erase: false,
        piece_grid,
        piece_grid_alpha,
        light_background: !dark_mode,
        custom_background,
        voxel_colors: None,
        color_palette: Vec::new(),
        must_fill_mask,
        options: opts,
    };
    (scene, max_step)
}

/// Compute a smooth, temporally coherent camera pose for a given step in a solution,
/// focusing on keeping the interlocking contact voxels clearly visible without wild camera swings.
pub(crate) fn compute_auto_camera_pose(
    sol: &PuzzleSolution,
    move_idx: usize,
    default_distance: f32,
    prev_pose: Option<SavedCameraPose>,
) -> SavedCameraPose {
    let base_pose = prev_pose
        .unwrap_or_else(|| SavedCameraPose::from_f32(0.65, 0.45, default_distance, [0.0, 0.0, 0.0]));
    let shift = match sol.shifts.get(move_idx) {
        Some(s) => s,
        None => return base_pose,
    };
    let half_x = (sol.grid.max.x as f32 - 1.0) * 0.5;
    let half_y = (sol.grid.max.y as f32 - 1.0) * 0.5;
    let half_z = (sol.grid.max.z as f32 - 1.0) * 0.5;
    let out_thresh = OUT_OF_PUZ_POS - 1;

    if move_idx == 0 || shift.delta == Int3D::ZERO || shift.pieces.is_empty() {
        let pos0 = sol.positions.first();
        let mut bmin = vec3(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        let mut bmax = vec3(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        let mut any = false;
        for z in 0..sol.grid.max.z {
            for y in 0..sol.grid.max.y {
                for x in 0..sol.grid.max.x {
                    let v = sol.grid.get(x, y, z);
                    if v == 0 {
                        continue;
                    }
                    let offset = pos0
                        .and_then(|row| row.get((v - 1) as usize))
                        .copied()
                        .unwrap_or(Int3D::ZERO);
                    if offset.x.abs() >= out_thresh
                        || offset.y.abs() >= out_thresh
                        || offset.z.abs() >= out_thresh
                    {
                        continue;
                    }
                    let wp = vec3(
                        (x as i16 + offset.x) as f32 - half_x,
                        -((y as i16 + offset.y) as f32 - half_y),
                        -((z as i16 + offset.z) as f32 - half_z),
                    );
                    bmin = vec3(bmin.x.min(wp.x), bmin.y.min(wp.y), bmin.z.min(wp.z));
                    bmax = vec3(bmax.x.max(wp.x), bmax.y.max(wp.y), bmax.z.max(wp.z));
                    any = true;
                }
            }
        }
        let center = if any {
            (bmin + bmax) * 0.5
        } else {
            vec3(0.0, 0.0, 0.0)
        };
        return SavedCameraPose::from_f32(
            0.65,
            0.45,
            default_distance,
            [center.x, center.y, center.z],
        );
    }

    let d_world = vec3(
        shift.delta.x as f32,
        -shift.delta.y as f32,
        -shift.delta.z as f32,
    )
    .normalize();

    let prev_pos = sol.positions.get(move_idx.saturating_sub(1));

    // Gather active piece voxels in world-grid coordinates before this move, then isolate
    // the connected subassembly containing `shift.pieces` so that after a multi-piece split
    // the camera centers directly on the active subassembly rather than empty space between halves.
    let mut piece_cells: std::collections::HashMap<u8, Vec<(i16, i16, i16)>> =
        std::collections::HashMap::new();
    let mut piece_bounds: std::collections::HashMap<u8, ((i16, i16, i16), (i16, i16, i16))> =
        std::collections::HashMap::new();

    for z in 0..sol.grid.max.z {
        for y in 0..sol.grid.max.y {
            for x in 0..sol.grid.max.x {
                let v = sol.grid.get(x, y, z);
                if v == 0 {
                    continue;
                }
                let offset = prev_pos
                    .and_then(|row| row.get((v - 1) as usize))
                    .copied()
                    .unwrap_or(Int3D::ZERO);
                if offset.x.abs() >= out_thresh
                    || offset.y.abs() >= out_thresh
                    || offset.z.abs() >= out_thresh
                {
                    continue;
                }
                let gx = x as i16 + offset.x;
                let gy = y as i16 + offset.y;
                let gz = z as i16 + offset.z;
                piece_cells.entry(v).or_default().push((gx, gy, gz));
                piece_bounds
                    .entry(v)
                    .and_modify(|(mn, mx)| {
                        mn.0 = mn.0.min(gx);
                        mn.1 = mn.1.min(gy);
                        mn.2 = mn.2.min(gz);
                        mx.0 = mx.0.max(gx);
                        mx.1 = mx.1.max(gy);
                        mx.2 = mx.2.max(gz);
                    })
                    .or_insert(((gx, gy, gz), (gx, gy, gz)));
            }
        }
    }

    // BFS from `shift.pieces` across nearby active pieces (bounding-box gap <= 2 voxels, and
    // voxel Chebyshev distance <= 2) to identify the active subassembly.
    let mut subassembly: std::collections::HashSet<u8> = std::collections::HashSet::new();
    let mut queue: std::collections::VecDeque<u8> = std::collections::VecDeque::new();
    for &p in &shift.pieces {
        if piece_cells.contains_key(&p) && subassembly.insert(p) {
            queue.push_back(p);
        }
    }
    while let Some(cur_p) = queue.pop_front() {
        let Some(&(mn_a, mx_a)) = piece_bounds.get(&cur_p) else {
            continue;
        };
        let Some(cells_a) = piece_cells.get(&cur_p) else {
            continue;
        };
        for (&other_p, &(mn_b, mx_b)) in &piece_bounds {
            if subassembly.contains(&other_p) {
                continue;
            }
            // Fast AABB gap reject (split subassemblies are separated by >= 2 * axis_dim).
            if mx_a.0 + 2 < mn_b.0
                || mx_b.0 + 2 < mn_a.0
                || mx_a.1 + 2 < mn_b.1
                || mx_b.1 + 2 < mn_a.1
                || mx_a.2 + 2 < mn_b.2
                || mx_b.2 + 2 < mn_a.2
            {
                continue;
            }
            let cells_b = &piece_cells[&other_p];
            let near = cells_a.iter().any(|&(ax, ay, az)| {
                cells_b.iter().any(|&(bx, by, bz)| {
                    (ax - bx).abs() <= 2 && (ay - by).abs() <= 2 && (az - bz).abs() <= 2
                })
            });
            if near && subassembly.insert(other_p) {
                queue.push_back(other_p);
            }
        }
    }

    let mut stationary_set: std::collections::HashSet<(i16, i16, i16)> =
        std::collections::HashSet::new();
    let mut moving_cells: Vec<(i16, i16, i16)> = Vec::new();
    let mut bmin = vec3(f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let mut bmax = vec3(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    let mut active_cnt = 0usize;

    for (&v, cells) in &piece_cells {
        if !subassembly.is_empty() && !subassembly.contains(&v) {
            continue;
        }
        let is_moving = shift.pieces.contains(&v);
        for &(gx, gy, gz) in cells {
            let wp = vec3(
                gx as f32 - half_x,
                -(gy as f32 - half_y),
                -(gz as f32 - half_z),
            );
            bmin = vec3(bmin.x.min(wp.x), bmin.y.min(wp.y), bmin.z.min(wp.z));
            bmax = vec3(bmax.x.max(wp.x), bmax.y.max(wp.y), bmax.z.max(wp.z));
            active_cnt += 1;
            if is_moving {
                moving_cells.push((gx, gy, gz));
            } else {
                stationary_set.insert((gx, gy, gz));
            }
        }
    }

    let puzzle_center = if active_cnt > 0 {
        (bmin + bmax) * 0.5
    } else {
        vec3(0.0, 0.0, 0.0)
    };

    // Identify interlocking voxels: moving voxels directly adjacent to stationary voxels.
    const DIRS6: [(i16, i16, i16); 6] = [
        (1, 0, 0),
        (-1, 0, 0),
        (0, 1, 0),
        (0, -1, 0),
        (0, 0, 1),
        (0, 0, -1),
    ];
    let mut interlock_cells: Vec<((i16, i16, i16), f32)> = Vec::new();

    let dx_s = shift.delta.x.signum();
    let dy_s = shift.delta.y.signum();
    let dz_s = shift.delta.z.signum();

    for &(gx, gy, gz) in &moving_cells {
        let mut w = 0.0_f32;
        for (nx, ny, nz) in DIRS6 {
            if stationary_set.contains(&(gx + nx, gy + ny, gz + nz)) {
                // Extra weight for contact faces perpendicular to slide direction (notch walls).
                let is_perp = (nx * dx_s + ny * dy_s + nz * dz_s) == 0;
                w += if is_perp { 1.5 } else { 1.0 };
            }
        }
        if w > 0.0 {
            interlock_cells.push(((gx, gy, gz), w));
        }
    }

    // Always center the camera directly on the active subassembly's bounding-box center.
    let target = puzzle_center;

    let prev_dir = {
        let yaw = base_pose.yaw();
        let pitch = base_pose.pitch().clamp(-1.2, 1.2);
        vec3(
            pitch.cos() * yaw.sin(),
            pitch.sin(),
            pitch.cos() * yaw.cos(),
        )
        .normalize()
    };

    // Subsample up to 36 interlocking voxels (or moving voxels) for fast visibility raymarch.
    let sample_cells: Vec<(i16, i16, i16)> = if !interlock_cells.is_empty() {
        let stride = (interlock_cells.len() / 36).max(1);
        interlock_cells
            .iter()
            .step_by(stride)
            .map(|(c, _)| *c)
            .collect()
    } else {
        let stride = (moving_cells.len() / 24).max(1);
        moving_cells.iter().step_by(stride).copied().collect()
    };

    let ray_steps = sol.grid.max.x.max(sol.grid.max.y).max(sol.grid.max.z).max(4) as i32;

    // Score a candidate view direction (from target toward camera in world space).
    let score_dir = |dir: three_d::Vec3| -> f32 {
        // Convert world view direction to grid space (Y and Z are negated in world space).
        let gdir = vec3(dir.x, -dir.y, -dir.z);
        let vis_score = if sample_cells.is_empty() || stationary_set.is_empty() {
            1.0
        } else {
            let mut visible = 0usize;
            for &(gx, gy, gz) in &sample_cells {
                let mut occluded = false;
                for s in 1..=ray_steps {
                    let sf = s as f32 * 0.85;
                    let sx = (gx as f32 + gdir.x * sf).round() as i16;
                    let sy = (gy as f32 + gdir.y * sf).round() as i16;
                    let sz = (gz as f32 + gdir.z * sf).round() as i16;
                    if (sx, sy, sz) != (gx, gy, gz) && stationary_set.contains(&(sx, sy, sz)) {
                        occluded = true;
                        break;
                    }
                }
                if !occluded {
                    visible += 1;
                }
            }
            visible as f32 / sample_cells.len() as f32
        };

        // Oblique angle to slide direction (~50°–75° from motion axis is clearest).
        let md = dir.dot(d_world);
        let oblique = 1.0 - ((md.abs() - 0.36).abs() / 0.64).clamp(0.0, 1.0);
        let exit_bonus = if md > -0.15 { 0.14 } else { 0.0 };

        // Comfortable 3/4 elevation bonus (avoid top-down or underside whips).
        let pitch = dir.y.clamp(-1.0, 1.0).asin();
        let elev_score = 1.0 - ((pitch - 0.45).abs() / 0.65).clamp(0.0, 1.0);

        // Strong temporal coherence: prefer minimal angular travel from previous camera pose.
        let angle = dir.dot(prev_dir).clamp(-1.0, 1.0).acos();
        let norm_ang = angle / std::f32::consts::PI;
        let large_turn_pen = ((angle - 1.15).max(0.0) / 2.0).powi(2) * 0.9;
        let coherence = -0.82 * norm_ang - large_turn_pen;

        vis_score * 1.45 + oblique * 0.60 + exit_bonus + elev_score * 0.25 + coherence
    };

    let mut best_dir = prev_dir;
    let mut best_score = score_dir(prev_dir) + 0.08; // Slight hysteresis to stay steady if already good.

    // Evaluate a smooth spherical grid of candidate directions in comfortable showcase elevations.
    const PITCHES: [f32; 3] = [0.28, 0.46, 0.68];
    const AZ_STEPS: usize = 24;
    for &pitch in &PITCHES {
        let cp = pitch.cos();
        let sp = pitch.sin();
        for a in 0..AZ_STEPS {
            let yaw = (a as f32 / AZ_STEPS as f32) * std::f32::consts::TAU;
            let cand = vec3(cp * yaw.sin(), sp, cp * yaw.cos()).normalize();
            let sc = score_dir(cand);
            if sc > best_score {
                best_score = sc;
                best_dir = cand;
            }
        }
    }

    // Clamp maximum single-step turn to ~75° when a previous pose exists so it never snaps wildly.
    let final_dir = if prev_pose.is_some() {
        let ang = prev_dir.dot(best_dir).clamp(-1.0, 1.0).acos();
        let max_turn = 1.32_f32; // ~75 deg
        if ang > max_turn {
            let t = max_turn / ang;
            (prev_dir * (1.0 - t) + best_dir * t).normalize()
        } else {
            best_dir
        }
    } else {
        best_dir
    };

    let pitch = final_dir.y.clamp(-0.92, 0.92).asin().clamp(0.18, 0.85);
    let yaw = final_dir.x.atan2(final_dir.z);
    SavedCameraPose::from_f32(
        yaw,
        pitch,
        default_distance,
        [target.x, target.y, target.z],
    )
}

/// Fill any unset shift camera poses with smooth, coherent automatic camera positions.
fn populate_default_cameras(sol: &mut PuzzleSolution, default_distance: f32) {
    let count = sol.shifts.len();
    let mut prev: Option<SavedCameraPose> = None;
    for i in 0..count {
        if let Some(existing) = sol.shifts[i].camera {
            prev = Some(existing);
        } else {
            let pose = compute_auto_camera_pose(sol, i, default_distance, prev);
            sol.shifts[i].camera = Some(pose);
            prev = Some(pose);
        }
    }
}

/// Format a millisecond duration compactly across scales, e.g. `123ms`, `56s`, `1m10s`, `3h15m`, `2d5h`, `123y20d`.
fn format_timespan_ms(ms: u64) -> String {
    if ms < 1_000 {
        return format!("{ms}ms");
    }
    let total_s = ms / 1_000;
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    const YEAR: u64 = 365 * DAY;

    if total_s < MINUTE {
        format!("{total_s}s")
    } else if total_s < HOUR {
        let m = total_s / MINUTE;
        let s = total_s % MINUTE;
        if s > 0 {
            format!("{m}m{s}s")
        } else {
            format!("{m}m")
        }
    } else if total_s < DAY {
        let h = total_s / HOUR;
        let m = (total_s % HOUR) / MINUTE;
        if m > 0 {
            format!("{h}h{m}m")
        } else {
            format!("{h}h")
        }
    } else if total_s < YEAR {
        let d = total_s / DAY;
        let h = (total_s % DAY) / HOUR;
        if h > 0 {
            format!("{d}d{h}h")
        } else {
            format!("{d}d")
        }
    } else {
        let y = total_s / YEAR;
        let d = (total_s % YEAR) / DAY;
        if d > 0 {
            format!("{y}y{d}d")
        } else {
            format!("{y}y")
        }
    }
}

fn format_progress_pct_ppb(progress: i32, progress_ppb: u64) -> String {
    if progress >= 100_000 || progress_ppb >= 100_000_000_000 {
        return "100%".to_string();
    }
    let pct = if progress_ppb > 0 {
        progress_ppb as f64 / 1_000_000_000.0
    } else if progress > 0 {
        progress as f64 / 1_000.0
    } else {
        0.0
    };
    if pct <= 0.0 {
        "0%".to_string()
    } else if pct < 0.0001 {
        format!("{pct:.9}%")
    } else if pct < 0.01 {
        format!("{pct:.4}%")
    } else if pct < 1.0 || pct > 99.0 {
        format!("{pct:.2}%")
    } else {
        format!("{pct:.1}%")
    }
}

fn estimate_remaining_str(elapsed_ms: u64, progress: u32, running: bool) -> String {
    if progress >= 100_000 {
        return if running {
            "0s".to_string()
        } else {
            "Done".to_string()
        };
    }
    if progress == 0 || (elapsed_ms < 500 && progress < 1_000) {
        return if running {
            "Estimating…".to_string()
        } else {
            "—".to_string()
        };
    }
    let rem_ms = (elapsed_ms as f64) * ((100_000 - progress) as f64) / (progress as f64);
    const YEAR_MS: f64 = 365.0 * 24.0 * 3600.0 * 1000.0;
    if rem_ms >= 1e12 * YEAR_MS {
        "> 1T years".to_string()
    } else if rem_ms >= 1e9 * YEAR_MS {
        format!("~{:.1}B years", rem_ms / (1e9 * YEAR_MS))
    } else if rem_ms >= 1e6 * YEAR_MS {
        format!("~{:.1}M years", rem_ms / (1e6 * YEAR_MS))
    } else if rem_ms >= 1e3 * YEAR_MS {
        format!("~{:.1}k years", rem_ms / (1e3 * YEAR_MS))
    } else {
        format!("~{}", format_timespan_ms(rem_ms.round() as u64))
    }
}

#[cfg(target_arch = "wasm32")]
fn format_bytes(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn format_shared_puzzle_status(puz: &Puzzle) -> String {
    let n = puz.pieces.len();
    let cage_suffix = if puz.has_cage() { " + cage" } else { "" };
    let max = puz.result.max;
    if let Some(sol) = puz.solutions.first() {
        if sol.shifts.is_empty() {
            format!(
                "Loaded shared puzzle ({n} pieces{cage_suffix}, {}x{}x{}, locked)",
                max.x, max.y, max.z
            )
        } else {
            let dl = disassembly_level(sol);
            format!(
                "Loaded shared puzzle ({n} pieces{cage_suffix}, {}x{}x{}, {}, {}m)",
                max.x,
                max.y,
                max.z,
                dl.format_label(),
                dl.total_moves
            )
        }
    } else {
        format!(
            "Loaded shared puzzle ({n} pieces{cage_suffix}, {}x{}x{})",
            max.x, max.y, max.z
        )
    }
}

#[cfg(target_arch = "wasm32")]
fn load_web_url_query_puzzle() -> Option<Result<Puzzle, String>> {
    let search = web_sys::window()
        .and_then(|w| w.location().search().ok())
        .unwrap_or_default();
    if search.is_empty() {
        return None;
    }
    let payload = extract_puzzle_query_param(&search);
    if payload.is_empty() {
        return None;
    }
    Some(decode_solution_payload(&payload).map_err(|e| e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::{estimate_remaining_str, format_timespan_ms};

    #[test]
    fn formats_timespans_across_scales() {
        assert_eq!(format_timespan_ms(0), "0ms");
        assert_eq!(format_timespan_ms(123), "123ms");
        assert_eq!(format_timespan_ms(999), "999ms");
        assert_eq!(format_timespan_ms(1_000), "1s");
        assert_eq!(format_timespan_ms(56_400), "56s");
        assert_eq!(format_timespan_ms(60_000), "1m");
        assert_eq!(format_timespan_ms(70_000), "1m10s");
        assert_eq!(format_timespan_ms(3_600_000), "1h");
        assert_eq!(format_timespan_ms((3 * 3600 + 15 * 60) * 1000), "3h15m");
        assert_eq!(format_timespan_ms(86_400_000), "1d");
        assert_eq!(format_timespan_ms((2 * 86_400 + 5 * 3600) * 1000), "2d5h");
        assert_eq!(
            format_timespan_ms((123 * 365 + 20) * 86_400 * 1000),
            "123y20d"
        );
        assert_eq!(format_timespan_ms(2 * 365 * 86_400 * 1000), "2y");
    }

    #[test]
    fn estimates_remaining_timespans() {
        assert_eq!(estimate_remaining_str(1_000, 0, true), "Estimating…");
        assert_eq!(estimate_remaining_str(1_000, 0, false), "—");
        assert_eq!(estimate_remaining_str(100, 500, true), "Estimating…");
        assert_eq!(estimate_remaining_str(5_000, 100_000, false), "Done");
        assert_eq!(estimate_remaining_str(5_000, 100_000, true), "0s");
        assert_eq!(estimate_remaining_str(10_000, 50_000, true), "~10s");
        // Tiny progress over 10s -> years scale.
        assert!(estimate_remaining_str(31_536_000_000, 1, true).contains("k years"));
        assert!(estimate_remaining_str(100_000_000_000_000, 1, true).contains("M years"));
    }
}
