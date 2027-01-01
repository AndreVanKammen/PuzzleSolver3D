use puzzlesolver_core::{
    GeneratorOptions, GeneratorSearchMode, GeneratorSortBy, SolutionLimits, SolveOptions,
    DEFAULT_MAX_EASIEST_SOLUTIONS, DEFAULT_MAX_HARDEST_SOLUTIONS,
};

use crate::renderer_3d::{MaterialMode, VoxelRenderOptions};
use crate::samples::WOOD_TEXTURES;

pub const MAX_SOLUTION_LIMIT: usize = 10_000;
pub const MAX_GEN_SAVED_LIMIT: usize = 10_000;
pub const MAX_SAMPLE_ATTEMPTS_LIMIT: u64 = 10_000_000_000;
pub const MAX_EMPTY_VOXELS_LIMIT: usize = 10_000;
pub const MAX_PIECE_DIFF_LIMIT: usize = 256;
pub const MAX_NOTCHABLE_LIMIT: usize = 10_000_000;
pub const MAX_NON_NOTCHABLE_VOXELS_LIMIT: usize = 256;
pub const MAX_VERIFY_MIN_LEVEL_LIMIT: usize = 500;
pub const MAX_MIN_MOVE_LEVEL_LIMIT: usize = 500;
pub const MAX_EXPLODED_LIMIT: f32 = 20.0;
pub const MAX_SHADOW_AMOUNT: f32 = 1.35;
pub const DEFAULT_MAX_THREADS: usize = 32;
pub const MAX_THREADS_LIMIT: usize = 256;
pub const MIN_UI_SCALE: f32 = 0.75;
pub const MAX_UI_SCALE: f32 = 2.00;
pub const DEFAULT_UI_SCALE: f32 = 1.00;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Auto,
    Dark,
    Light,
}

impl ThemeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    pub fn from_str_lossy(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" | "system" => Some(Self::Auto),
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }

    pub fn to_egui(self) -> eframe::egui::ThemePreference {
        match self {
            Self::Auto => eframe::egui::ThemePreference::System,
            Self::Dark => eframe::egui::ThemePreference::Dark,
            Self::Light => eframe::egui::ThemePreference::Light,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AppearancePreferences {
    pub ui_scale: f32,
    pub theme: ThemeMode,
    pub load_last_puzzle: bool,
    pub web_autosave: bool,
    pub desktop_autosave: bool,
}

impl Default for AppearancePreferences {
    fn default() -> Self {
        Self {
            ui_scale: DEFAULT_UI_SCALE,
            theme: ThemeMode::Auto,
            load_last_puzzle: true,
            web_autosave: true,
            desktop_autosave: true,
        }
    }
}

/// How disassembly move counts are calculated and displayed in solution lists & overlays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MoveCountMode {
    /// Standard rectilinear / BurrTools counting: each straight slide = 1 move.
    #[default]
    Standard,
    /// Unit-step counting: each 1-voxel displacement = 1 move (exit slides count as 1).
    UnitSteps,
    /// Exclude final free exits (trailing 1-move single-piece removals).
    ExcludeFinalExits,
}

impl MoveCountMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::UnitSteps => "unit_steps",
            Self::ExcludeFinalExits => "exclude_final_exits",
        }
    }

    pub fn from_str_lossy(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "standard" | "rectilinear" | "slides" => Some(Self::Standard),
            "unit_steps" | "unit" | "voxels" => Some(Self::UnitSteps),
            "exclude_final_exits" | "no_final_exits" | "interlocking" => {
                Some(Self::ExcludeFinalExits)
            }
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Standard => "Standard (1 slide = 1 move)",
            Self::UnitSteps => "Unit steps (1 voxel = 1 move)",
            Self::ExcludeFinalExits => "Exclude trailing free exits",
        }
    }

    /// Compute the move count of a solution according to this counting mode.
    pub fn count_moves(self, sol: &puzzlesolver_core::PuzzleSolution) -> usize {
        if sol.shifts.len() <= 1 {
            return 0;
        }
        match self {
            Self::Standard => sol.shifts.len() - 1,
            Self::UnitSteps => {
                let mut total = 0usize;
                for sh in sol.shifts.iter().skip(1) {
                    if puzzlesolver_core::is_separation_shift(sh, sol.grid.max) {
                        total += 1;
                    } else {
                        let d = sh.delta;
                        let step = (d.x.abs() + d.y.abs() + d.z.abs()).max(1) as usize;
                        total += step;
                    }
                }
                total
            }
            Self::ExcludeFinalExits => {
                let mut end = sol.shifts.len();
                while end > 1 {
                    let sh = &sol.shifts[end - 1];
                    if sh.pieces.len() == 1
                        && puzzlesolver_core::is_separation_shift(sh, sol.grid.max)
                    {
                        end -= 1;
                    } else {
                        break;
                    }
                }
                end.saturating_sub(1)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SolvingPreferences {
    pub keep_easiest_solutions: usize,
    pub keep_hardest_solutions: usize,
    pub max_threads: usize,
    pub move_count_mode: MoveCountMode,
    pub show_stage_levels: bool,
    pub default_options: SolveOptions,
}

impl Default for SolvingPreferences {
    fn default() -> Self {
        Self {
            keep_easiest_solutions: DEFAULT_MAX_EASIEST_SOLUTIONS,
            keep_hardest_solutions: DEFAULT_MAX_HARDEST_SOLUTIONS,
            max_threads: DEFAULT_MAX_THREADS,
            move_count_mode: MoveCountMode::Standard,
            show_stage_levels: false,
            default_options: SolveOptions::default(),
        }
    }
}

impl SolvingPreferences {
    pub fn limits(&self) -> SolutionLimits {
        SolutionLimits::new(self.keep_easiest_solutions, self.keep_hardest_solutions)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GeneratingPreferences {
    pub search_mode: GeneratorSearchMode,
    pub start_from_solution: bool,
    pub disassemble_only: bool,
    pub notchable_only: bool,
    pub no_overhang_only: bool,
    pub balanced_pieces: bool,
    pub max_piece_diff: usize,
    pub piece_fills_dimension: bool,
    pub equal_per_dimension: bool,
    pub max_notchable_combinations: usize,
    pub allow_empty: bool,
    pub min_empty_voxels: usize,
    pub max_empty_voxels: usize,
    pub min_move_level: usize,
    pub max_saved: usize,
    pub max_sample_attempts: u64,
    pub verify_unique: bool,
    pub verify_unique_min_level: usize,
    pub reject_easier_solutions: bool,
    pub auto_refine_unique: bool,
    pub diverse_moves_only: bool,
    pub sort_by: GeneratorSortBy,
    pub max_threads: usize,
    pub randomized: bool,
    pub seed: u64,
    pub use_gpu: bool,
    pub collapse_mirrors: bool,
}

impl Default for GeneratingPreferences {
    fn default() -> Self {
        Self::from_options(&GeneratorOptions::default())
    }
}

impl GeneratingPreferences {
    pub fn from_options(opts: &GeneratorOptions) -> Self {
        Self {
            search_mode: opts.search_mode,
            start_from_solution: opts.start_from_solution,
            disassemble_only: opts.disassemble_only,
            notchable_only: opts.notchable_only,
            no_overhang_only: opts.no_overhang_only,
            balanced_pieces: opts.balanced_pieces,
            max_piece_diff: opts.max_piece_diff,
            piece_fills_dimension: opts.piece_fills_dimension,
            equal_per_dimension: opts.equal_per_dimension,
            max_notchable_combinations: opts.max_notchable_combinations,
            allow_empty: opts.allow_empty,
            min_empty_voxels: opts.min_empty_voxels,
            max_empty_voxels: opts.max_empty_voxels,
            min_move_level: opts.min_move_level,
            max_saved: opts.max_saved,
            max_sample_attempts: opts.max_sample_attempts,
            verify_unique: opts.verify_unique,
            verify_unique_min_level: opts.verify_unique_min_level,
            reject_easier_solutions: opts.reject_easier_solutions,
            auto_refine_unique: opts.auto_refine_unique,
            diverse_moves_only: opts.diverse_moves_only,
            sort_by: opts.sort_by,
            max_threads: DEFAULT_MAX_THREADS,
            randomized: opts.randomized,
            seed: opts.seed,
            use_gpu: opts.use_gpu,
            collapse_mirrors: opts.collapse_mirrors,
        }
    }

    pub fn apply_to(&self, opts: &mut GeneratorOptions) {
        opts.search_mode = self.search_mode;
        opts.start_from_solution = self.start_from_solution;
        opts.require_connected = true;
        opts.disassemble_only = self.disassemble_only;
        opts.notchable_only = self.notchable_only;
        opts.no_overhang_only = self.no_overhang_only;
        opts.balanced_pieces = self.balanced_pieces;
        opts.max_piece_diff = self.max_piece_diff.min(MAX_PIECE_DIFF_LIMIT);
        opts.piece_fills_dimension = self.piece_fills_dimension;
        opts.equal_per_dimension = self.equal_per_dimension;
        opts.max_notchable_combinations = self
            .max_notchable_combinations
            .clamp(1, MAX_NOTCHABLE_LIMIT);
        opts.max_non_notchable_voxels = MAX_NON_NOTCHABLE_VOXELS_LIMIT;
        opts.allow_empty = self.allow_empty;
        opts.max_empty_voxels = self.max_empty_voxels.min(MAX_EMPTY_VOXELS_LIMIT);
        opts.min_empty_voxels = self.min_empty_voxels.min(opts.max_empty_voxels);
        opts.min_move_level = self.min_move_level.clamp(1, MAX_MIN_MOVE_LEVEL_LIMIT);
        opts.max_saved = self.max_saved.clamp(1, MAX_GEN_SAVED_LIMIT);
        opts.max_sample_attempts = self
            .max_sample_attempts
            .clamp(100, MAX_SAMPLE_ATTEMPTS_LIMIT);
        opts.verify_unique = self.verify_unique;
        opts.verify_unique_min_level = self
            .verify_unique_min_level
            .clamp(1, MAX_VERIFY_MIN_LEVEL_LIMIT);
        opts.reject_easier_solutions = self.reject_easier_solutions;
        opts.auto_refine_unique = self.auto_refine_unique;
        opts.deduplicate = true;
        opts.diverse_moves_only = self.diverse_moves_only;
        opts.sort_by = self.sort_by;
        opts.randomized = self.randomized;
        opts.seed = self.seed;
        opts.use_gpu = self.use_gpu;
        opts.collapse_mirrors = self.collapse_mirrors;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ViewPreferences {
    pub material: MaterialMode,
    pub printed_amount: f32,
    pub wood_tint_amount: f32,
    pub texture_amount: f32,
    pub edges_amount: f32,
    pub solid_pieces: bool,
    pub open_amount: f32,
    pub chamfer_amount: f32,
    pub checkered_amount: f32,
    pub shadow_amount: f32,
    pub opacity: f32,
}

impl Default for ViewPreferences {
    fn default() -> Self {
        Self::from_render_options(&VoxelRenderOptions::default())
    }
}

impl ViewPreferences {
    pub fn from_render_options(opts: &VoxelRenderOptions) -> Self {
        Self {
            material: opts.material,
            printed_amount: opts.printed_amount,
            wood_tint_amount: opts.wood_tint_amount,
            texture_amount: opts.texture_amount,
            edges_amount: opts.edges_amount,
            solid_pieces: opts.solid_pieces,
            open_amount: opts.open_amount,
            chamfer_amount: opts.chamfer_amount,
            checkered_amount: opts.checkered_amount,
            shadow_amount: opts.shadow_amount,
            opacity: opts.opacity,
        }
    }

    pub fn apply_to(&self, opts: &mut VoxelRenderOptions) {
        opts.material = self.material;
        opts.printed_amount = self.printed_amount.clamp(0.0, 1.0);
        opts.wood_tint_amount = self.wood_tint_amount.clamp(0.0, 1.0);
        opts.texture_amount = self.texture_amount.clamp(0.0, 1.0);
        opts.edges_amount = self.edges_amount.clamp(0.0, 1.0);
        opts.solid_pieces = self.solid_pieces;
        opts.open_amount = self.open_amount.clamp(0.0, 1.0);
        opts.chamfer_amount = self.chamfer_amount.clamp(0.0, 0.16);
        opts.checkered_amount = self.checkered_amount.clamp(0.0, 1.0);
        opts.shadow_amount = self.shadow_amount.clamp(0.0, MAX_SHADOW_AMOUNT);
        opts.opacity = self.opacity.clamp(0.0, 1.0);
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AppPreferences {
    pub appearance: AppearancePreferences,
    pub solving: SolvingPreferences,
    pub generating: GeneratingPreferences,
    pub view: ViewPreferences,
}

impl AppPreferences {
    pub fn clamp_values(&mut self) {
        self.appearance.ui_scale = sanitize_f32(
            self.appearance.ui_scale,
            DEFAULT_UI_SCALE,
            MIN_UI_SCALE,
            MAX_UI_SCALE,
        );

        self.solving.keep_easiest_solutions =
            self.solving.keep_easiest_solutions.min(MAX_SOLUTION_LIMIT);
        self.solving.keep_hardest_solutions =
            self.solving.keep_hardest_solutions.min(MAX_SOLUTION_LIMIT);
        self.solving.max_threads = self.solving.max_threads.clamp(1, MAX_THREADS_LIMIT);

        self.generating.max_notchable_combinations = self
            .generating
            .max_notchable_combinations
            .clamp(1, MAX_NOTCHABLE_LIMIT);
        self.generating.max_empty_voxels =
            self.generating.max_empty_voxels.min(MAX_EMPTY_VOXELS_LIMIT);
        self.generating.min_empty_voxels = self
            .generating
            .min_empty_voxels
            .min(self.generating.max_empty_voxels);
        self.generating.max_piece_diff =
            self.generating.max_piece_diff.min(MAX_PIECE_DIFF_LIMIT);
        self.generating.min_move_level = self
            .generating
            .min_move_level
            .clamp(1, MAX_MIN_MOVE_LEVEL_LIMIT);
        self.generating.max_saved = self.generating.max_saved.clamp(1, MAX_GEN_SAVED_LIMIT);
        self.generating.max_sample_attempts = self
            .generating
            .max_sample_attempts
            .clamp(100, MAX_SAMPLE_ATTEMPTS_LIMIT);
        self.generating.verify_unique_min_level = self
            .generating
            .verify_unique_min_level
            .clamp(1, MAX_VERIFY_MIN_LEVEL_LIMIT);
        self.generating.max_threads = self.generating.max_threads.clamp(1, MAX_THREADS_LIMIT);

        if let MaterialMode::Wood(idx) = self.view.material {
            if idx >= WOOD_TEXTURES.len() {
                self.view.material = MaterialMode::WoodPerPiece;
            }
        }
        self.view.wood_tint_amount = sanitize_f32(self.view.wood_tint_amount, 0.0, 0.0, 1.0);
        self.view.printed_amount = sanitize_f32(self.view.printed_amount, 0.0, 0.0, 1.0);
        self.view.texture_amount = sanitize_f32(self.view.texture_amount, 1.0, 0.0, 1.0);
        self.view.edges_amount = sanitize_f32(self.view.edges_amount, 0.0, 0.0, 1.0);
        self.view.open_amount = sanitize_f32(self.view.open_amount, 0.03, 0.0, 1.0);
        self.view.chamfer_amount = sanitize_f32(self.view.chamfer_amount, 0.03, 0.0, 0.16);
        self.view.checkered_amount = sanitize_f32(self.view.checkered_amount, 0.0, 0.0, 1.0);
        self.view.shadow_amount =
            sanitize_f32(self.view.shadow_amount, 1.0, 0.0, MAX_SHADOW_AMOUNT);
        self.view.opacity = sanitize_f32(self.view.opacity, 1.0, 0.0, 1.0);
    }

    pub fn to_ini_string(&self) -> String {
        let mut out = String::with_capacity(1024);
        out.push_str("# PuzzleSolver 3D Preferences\n\n");

        out.push_str("[appearance]\n");
        out.push_str(&format!("ui_scale = {:.2}\n", self.appearance.ui_scale));
        out.push_str(&format!("theme = {}\n", self.appearance.theme.as_str()));
        out.push_str(&format!(
            "load_last_puzzle = {}\n",
            self.appearance.load_last_puzzle
        ));
        out.push_str(&format!(
            "web_autosave = {}\n",
            self.appearance.web_autosave
        ));
        out.push_str(&format!(
            "desktop_autosave = {}\n\n",
            self.appearance.desktop_autosave
        ));

        out.push_str("[solving]\n");
        out.push_str(&format!(
            "keep_easiest_solutions = {}\n",
            self.solving.keep_easiest_solutions
        ));
        out.push_str(&format!(
            "keep_hardest_solutions = {}\n",
            self.solving.keep_hardest_solutions
        ));
        out.push_str(&format!("max_threads = {}\n", self.solving.max_threads));
        out.push_str(&format!(
            "move_count_mode = {}\n",
            self.solving.move_count_mode.as_str()
        ));
        out.push_str(&format!(
            "show_stage_levels = {}\n",
            self.solving.show_stage_levels
        ));
        out.push_str(&format!(
            "save_solutions = {}\n",
            self.solving.default_options.save_solutions
        ));
        out.push_str(&format!(
            "disassemble = {}\n",
            self.solving.default_options.disassemble
        ));
        out.push_str(&format!(
            "allow_doubles = {}\n",
            self.solving.default_options.allow_doubles
        ));

        out.push_str("\n[generating]\n");
        out.push_str(&format!(
            "search_mode = {}\n",
            self.generating.search_mode.as_str()
        ));
        out.push_str(&format!(
            "start_from_solution = {}\n",
            self.generating.start_from_solution
        ));
        out.push_str(&format!(
            "disassemble_only = {}\n",
            self.generating.disassemble_only
        ));
        out.push_str(&format!(
            "notchable_only = {}\n",
            self.generating.notchable_only
        ));
        out.push_str(&format!(
            "no_overhang_only = {}\n",
            self.generating.no_overhang_only
        ));
        out.push_str(&format!(
            "balanced_pieces = {}\n",
            self.generating.balanced_pieces
        ));
        out.push_str(&format!(
            "max_piece_diff = {}\n",
            self.generating.max_piece_diff
        ));
        out.push_str(&format!(
            "piece_fills_dimension = {}\n",
            self.generating.piece_fills_dimension
        ));
        out.push_str(&format!(
            "equal_per_dimension = {}\n",
            self.generating.equal_per_dimension
        ));
        out.push_str(&format!(
            "max_notchable_combinations = {}\n",
            self.generating.max_notchable_combinations
        ));
        out.push_str(&format!("allow_empty = {}\n", self.generating.allow_empty));
        out.push_str(&format!(
            "min_empty_voxels = {}\n",
            self.generating.min_empty_voxels
        ));
        out.push_str(&format!(
            "max_empty_voxels = {}\n",
            self.generating.max_empty_voxels
        ));
        out.push_str(&format!(
            "min_move_level = {}\n",
            self.generating.min_move_level
        ));
        out.push_str(&format!("max_saved = {}\n", self.generating.max_saved));
        out.push_str(&format!(
            "max_sample_attempts = {}\n",
            self.generating.max_sample_attempts
        ));
        out.push_str(&format!(
            "verify_unique = {}\n",
            self.generating.verify_unique
        ));
        out.push_str(&format!(
            "verify_unique_min_level = {}\n",
            self.generating.verify_unique_min_level
        ));
        out.push_str(&format!(
            "reject_easier_solutions = {}\n",
            self.generating.reject_easier_solutions
        ));
        out.push_str(&format!(
            "auto_refine_unique = {}\n",
            self.generating.auto_refine_unique
        ));
        out.push_str(&format!(
            "diverse_moves_only = {}\n",
            self.generating.diverse_moves_only
        ));
        out.push_str(&format!(
            "sort_by = {}\n",
            self.generating.sort_by.as_str()
        ));
        out.push_str(&format!("max_threads = {}\n", self.generating.max_threads));
        out.push_str(&format!("randomized = {}\n", self.generating.randomized));
        out.push_str(&format!("seed = {}\n", self.generating.seed));
        out.push_str(&format!("use_gpu = {}\n", self.generating.use_gpu));
        out.push_str(&format!(
            "collapse_mirrors = {}\n",
            self.generating.collapse_mirrors
        ));

        out.push_str("\n[view]\n");
        out.push_str(&format!(
            "material = {}\n",
            format_material(self.view.material)
        ));
        out.push_str(&format!(
            "printed_amount = {:.4}\n",
            self.view.printed_amount
        ));
        out.push_str(&format!(
            "wood_tint_amount = {:.4}\n",
            self.view.wood_tint_amount
        ));
        out.push_str(&format!(
            "texture_amount = {:.4}\n",
            self.view.texture_amount
        ));
        out.push_str(&format!("edges_amount = {:.4}\n", self.view.edges_amount));
        out.push_str(&format!("solid_pieces = {}\n", self.view.solid_pieces));
        out.push_str(&format!("open_amount = {:.4}\n", self.view.open_amount));
        out.push_str(&format!(
            "chamfer_amount = {:.4}\n",
            self.view.chamfer_amount
        ));
        out.push_str(&format!(
            "checkered_amount = {:.4}\n",
            self.view.checkered_amount
        ));
        out.push_str(&format!("shadow_amount = {:.4}\n", self.view.shadow_amount));
        out.push_str(&format!("opacity = {:.4}\n", self.view.opacity));
        out
    }

    pub fn from_ini_str(input: &str) -> Self {
        let mut prefs = Self::default();
        let mut section = "";

        for raw_line in input.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim();
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim();

            match section {
                "appearance" => match key {
                    "ui_scale" => {
                        if let Ok(f) = val.parse::<f32>() {
                            prefs.appearance.ui_scale = f;
                        }
                    }
                    "theme" => {
                        if let Some(t) = ThemeMode::from_str_lossy(val) {
                            prefs.appearance.theme = t;
                        }
                    }
                    "load_last_puzzle" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.appearance.load_last_puzzle = b;
                        }
                    }
                    "web_autosave" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.appearance.web_autosave = b;
                        }
                    }
                    "desktop_autosave" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.appearance.desktop_autosave = b;
                        }
                    }
                    _ => {}
                },
                "solving" => match key {
                    "keep_easiest_solutions" => {
                        if let Ok(n) = val.parse::<usize>() {
                            prefs.solving.keep_easiest_solutions = n;
                        }
                    }
                    "keep_hardest_solutions" => {
                        if let Ok(n) = val.parse::<usize>() {
                            prefs.solving.keep_hardest_solutions = n;
                        }
                    }
                    "max_threads" => {
                        if let Ok(n) = val.parse::<usize>() {
                            prefs.solving.max_threads = n;
                        }
                    }
                    "move_count_mode" => {
                        if let Some(m) = MoveCountMode::from_str_lossy(val) {
                            prefs.solving.move_count_mode = m;
                        }
                    }
                    "show_stage_levels" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.solving.show_stage_levels = b;
                        }
                    }
                    "save_solutions" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.solving.default_options.save_solutions = b;
                        }
                    }
                    "disassemble" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.solving.default_options.disassemble = b;
                        }
                    }
                    "allow_doubles" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.solving.default_options.allow_doubles = b;
                        }
                    }
                    _ => {}
                },
                "generating" => match key {
                    "search_mode" => {
                        if let Some(m) = GeneratorSearchMode::from_str_lossy(val) {
                            prefs.generating.search_mode = m;
                        }
                    }
                    "start_from_solution" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.generating.start_from_solution = b;
                        }
                    }
                    "disassemble_only" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.generating.disassemble_only = b;
                        }
                    }
                    "notchable_only" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.generating.notchable_only = b;
                        }
                    }
                    "no_overhang_only" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.generating.no_overhang_only = b;
                        }
                    }
                    "balanced_pieces" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.generating.balanced_pieces = b;
                        }
                    }
                    "max_piece_diff" => {
                        if let Ok(n) = val.parse::<usize>() {
                            prefs.generating.max_piece_diff = n;
                        }
                    }
                    "piece_fills_dimension" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.generating.piece_fills_dimension = b;
                        }
                    }
                    "equal_per_dimension" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.generating.equal_per_dimension = b;
                        }
                    }
                    "max_notchable_combinations" => {
                        if let Ok(n) = val.parse::<usize>() {
                            prefs.generating.max_notchable_combinations = n;
                        }
                    }
                    "allow_empty" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.generating.allow_empty = b;
                        }
                    }
                    "min_empty_voxels" => {
                        if let Ok(n) = val.parse::<usize>() {
                            prefs.generating.min_empty_voxels = n;
                        }
                    }
                    "max_empty_voxels" => {
                        if let Ok(n) = val.parse::<usize>() {
                            prefs.generating.max_empty_voxels = n;
                        }
                    }
                    "min_move_level" => {
                        if let Ok(n) = val.parse::<usize>() {
                            prefs.generating.min_move_level = n;
                        }
                    }
                    "max_saved" => {
                        if let Ok(n) = val.parse::<usize>() {
                            prefs.generating.max_saved = n;
                        }
                    }
                    "max_sample_attempts" => {
                        if let Ok(n) = val.parse::<u64>() {
                            prefs.generating.max_sample_attempts = n;
                        }
                    }
                    "verify_unique" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.generating.verify_unique = b;
                        }
                    }
                    "verify_unique_min_level" => {
                        if let Ok(n) = val.parse::<usize>() {
                            prefs.generating.verify_unique_min_level = n;
                        }
                    }
                    "reject_easier_solutions" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.generating.reject_easier_solutions = b;
                        }
                    }
                    "auto_refine_unique" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.generating.auto_refine_unique = b;
                        }
                    }
                    "diverse_moves_only" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.generating.diverse_moves_only = b;
                        }
                    }
                    "sort_by" => {
                        if let Some(s) = GeneratorSortBy::from_str_lossy(val) {
                            prefs.generating.sort_by = s;
                        }
                    }
                    "max_threads" => {
                        if let Ok(n) = val.parse::<usize>() {
                            prefs.generating.max_threads = n;
                        }
                    }
                    "randomized" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.generating.randomized = b;
                        }
                    }
                    "seed" => {
                        if let Ok(n) = val.parse::<u64>() {
                            prefs.generating.seed = n;
                        }
                    }
                    "use_gpu" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.generating.use_gpu = b;
                        }
                    }
                    "collapse_mirrors" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.generating.collapse_mirrors = b;
                        }
                    }
                    _ => {}
                },
                "view" => match key {
                    "material" => {
                        if let Some(m) = parse_material(val) {
                            prefs.view.material = m;
                        }
                    }
                    "printed_amount" => {
                        if let Ok(f) = val.parse::<f32>() {
                            prefs.view.printed_amount = f;
                        }
                    }
                    "show_3d_printed" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.view.printed_amount = if b { 0.5 } else { 0.0 };
                        }
                    }
                    "wood_tint_amount" => {
                        if let Ok(f) = val.parse::<f32>() {
                            prefs.view.wood_tint_amount = f;
                        }
                    }
                    "texture_amount" => {
                        if let Ok(f) = val.parse::<f32>() {
                            prefs.view.texture_amount = f;
                        }
                    }
                    "edges_amount" => {
                        if let Ok(f) = val.parse::<f32>() {
                            prefs.view.edges_amount = f;
                        }
                    }
                    "show_edges" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.view.edges_amount = if b { 1.0 } else { 0.0 };
                        }
                    }
                    "solid_pieces" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.view.solid_pieces = b;
                        }
                    }
                    "open_amount" => {
                        if let Ok(f) = val.parse::<f32>() {
                            prefs.view.open_amount = f;
                        }
                    }
                    "chamfer_amount" => {
                        if let Ok(f) = val.parse::<f32>() {
                            prefs.view.chamfer_amount = f;
                        }
                    }
                    "checkered_amount" => {
                        if let Ok(f) = val.parse::<f32>() {
                            prefs.view.checkered_amount = f;
                        }
                    }
                    "checkered" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.view.checkered_amount = if b { 0.5 } else { 0.0 };
                        }
                    }
                    "shadows" => {
                        if let Some(b) = parse_bool(val) {
                            prefs.view.shadow_amount = if b { 1.0 } else { 0.0 };
                        }
                    }
                    "shadow_amount" => {
                        if let Ok(f) = val.parse::<f32>() {
                            prefs.view.shadow_amount = f;
                        }
                    }
                    "opacity" => {
                        if let Ok(f) = val.parse::<f32>() {
                            prefs.view.opacity = f;
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }

        prefs.clamp_values();
        prefs
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn load() -> Self {
        let Some(path) = native_config_path() else {
            return Self::default();
        };
        match std::fs::read_to_string(&path) {
            Ok(contents) => Self::from_ini_str(&contents),
            Err(_) => Self::default(),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn save(&self) -> Result<(), String> {
        let mut copy = self.clone();
        copy.clamp_values();
        let path = native_config_path()
            .ok_or_else(|| "Could not determine local configuration directory".to_string())?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create config directory: {e}"))?;
        }
        std::fs::write(&path, copy.to_ini_string())
            .map_err(|e| format!("Failed to write {}: {e}", path.display()))
    }

    #[cfg(target_arch = "wasm32")]
    pub fn load() -> Self {
        let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) else {
            return Self::default();
        };
        match storage.get_item(WEB_STORAGE_KEY) {
            Ok(Some(contents)) => Self::from_ini_str(&contents),
            _ => Self::default(),
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub fn save(&self) -> Result<(), String> {
        let mut copy = self.clone();
        copy.clamp_values();
        let storage = web_sys::window()
            .and_then(|w| w.local_storage().ok().flatten())
            .ok_or_else(|| "Browser localStorage is unavailable".to_string())?;
        storage
            .set_item(WEB_STORAGE_KEY, &copy.to_ini_string())
            .map_err(|e| format!("Failed to save to localStorage: {e:?}"))
    }
}

#[cfg(target_arch = "wasm32")]
const WEB_STORAGE_KEY: &str = "puzzlesolver3d.preferences";
#[cfg(target_arch = "wasm32")]
const WEB_AUTOSAVE_NAME_KEY: &str = "puzzlesolver3d.autosave.name";
#[cfg(target_arch = "wasm32")]
const WEB_AUTOSAVE_PUZ_KEY: &str = "puzzlesolver3d.autosave.puz";

/// Reference to the last opened, saved, or selected puzzle for startup restore on native builds.
#[cfg(any(not(target_arch = "wasm32"), test))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LastPuzzleRef {
    File(std::path::PathBuf),
    Sample(String),
}

#[cfg(any(not(target_arch = "wasm32"), test))]
impl LastPuzzleRef {
    pub fn encode(&self) -> String {
        match self {
            Self::File(path) => format!("file:{}", path.to_string_lossy()),
            Self::Sample(filename) => format!("sample:{filename}"),
        }
    }

    pub fn decode(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if let Some(path_str) = trimmed.strip_prefix("file:") {
            let p = path_str.trim();
            if !p.is_empty() {
                return Some(Self::File(std::path::PathBuf::from(p)));
            }
        } else if let Some(sample_str) = trimmed.strip_prefix("sample:") {
            let s = sample_str.trim();
            if !s.is_empty() {
                return Some(Self::Sample(s.to_string()));
            }
        }
        None
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn display_name(&self) -> String {
        match self {
            Self::File(path) => path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| path.display().to_string()),
            Self::Sample(filename) => filename.clone(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn native_config_dir() -> Option<std::path::PathBuf> {
    use std::path::PathBuf;

    #[cfg(target_os = "windows")]
    {
        let base = std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))?;
        Some(base.join("puzzlesolver-3d"))
    }

    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        Some(
            home.join("Library")
                .join("Application Support")
                .join("puzzlesolver-3d"),
        )
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("puzzlesolver-3d"))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn native_config_path() -> Option<std::path::PathBuf> {
    native_config_dir().map(|d| d.join("preferences.ini"))
}

#[cfg(not(target_arch = "wasm32"))]
fn native_last_puzzle_path() -> Option<std::path::PathBuf> {
    native_config_dir().map(|d| d.join("last_puzzle.txt"))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_last_puzzle_ref(last: &LastPuzzleRef) -> Result<(), String> {
    let path = native_last_puzzle_path()
        .ok_or_else(|| "Could not determine local configuration directory".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create config directory: {e}"))?;
    }
    std::fs::write(&path, last.encode())
        .map_err(|e| format!("Failed to write {}: {e}", path.display()))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_last_puzzle_ref() -> Option<LastPuzzleRef> {
    let path = native_last_puzzle_path()?;
    let raw = std::fs::read_to_string(path).ok()?;
    LastPuzzleRef::decode(&raw)
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowState {
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

#[cfg(not(target_arch = "wasm32"))]
fn native_window_state_path() -> Option<std::path::PathBuf> {
    native_config_dir().map(|d| d.join("window_state.ini"))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_window_state(state: &WindowState) -> Result<(), String> {
    let path = native_window_state_path()
        .ok_or_else(|| "Could not determine local configuration directory".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create config directory: {e}"))?;
    }
    let mut text = String::new();
    if let (Some(x), Some(y)) = (state.x, state.y) {
        text.push_str(&format!("x={x:.1}\ny={y:.1}\n"));
    }
    text.push_str(&format!(
        "width={:.1}\nheight={:.1}\nmaximized={}\n",
        state.width.max(360.0),
        state.height.max(520.0),
        u8::from(state.maximized),
    ));
    std::fs::write(&path, text)
        .map_err(|e| format!("Failed to write {}: {e}", path.display()))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_window_state() -> Option<WindowState> {
    let path = native_window_state_path()?;
    let raw = std::fs::read_to_string(path).ok()?;
    let mut x = None;
    let mut y = None;
    let mut width = 1280.0_f32;
    let mut height = 800.0_f32;
    let mut maximized = false;
    for line in raw.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim();
        match k {
            "x" => x = v.parse::<f32>().ok().filter(|n| n.is_finite()),
            "y" => y = v.parse::<f32>().ok().filter(|n| n.is_finite()),
            "width" => {
                if let Ok(w) = v.parse::<f32>() {
                    if w.is_finite() && w >= 360.0 && w <= 16384.0 {
                        width = w;
                    }
                }
            }
            "height" => {
                if let Ok(h) = v.parse::<f32>() {
                    if h.is_finite() && h >= 520.0 && h <= 16384.0 {
                        height = h;
                    }
                }
            }
            "maximized" => maximized = v == "1" || v.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }
    Some(WindowState {
        x,
        y,
        width,
        height,
        maximized,
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub fn clear_last_puzzle_ref() {
    if let Some(path) = native_last_puzzle_path() {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(target_arch = "wasm32")]
fn web_local_storage() -> Option<web_sys::Storage> {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten())
}

#[cfg(target_arch = "wasm32")]
pub fn save_web_autosave(name: &str, puz_text: &str) -> Result<usize, String> {
    let storage =
        web_local_storage().ok_or_else(|| "Browser localStorage is unavailable".to_string())?;
    storage
        .set_item(WEB_AUTOSAVE_NAME_KEY, name)
        .map_err(|e| format!("Failed to save puzzle name to localStorage: {e:?}"))?;
    storage
        .set_item(WEB_AUTOSAVE_PUZ_KEY, puz_text)
        .map_err(|e| format!("Failed to save puzzle to localStorage (quota exceeded?): {e:?}"))?;
    Ok(name.len() + puz_text.len())
}

#[cfg(target_arch = "wasm32")]
pub fn load_web_autosave() -> Option<(String, String)> {
    let storage = web_local_storage()?;
    let name = storage
        .get_item(WEB_AUTOSAVE_NAME_KEY)
        .ok()
        .flatten()
        .unwrap_or_else(|| "untitled.puz".to_string());
    let puz = storage.get_item(WEB_AUTOSAVE_PUZ_KEY).ok().flatten()?;
    if puz.is_empty() {
        return None;
    }
    Some((name, puz))
}

#[cfg(target_arch = "wasm32")]
pub fn clear_web_autosave() {
    if let Some(storage) = web_local_storage() {
        let _ = storage.remove_item(WEB_AUTOSAVE_NAME_KEY);
        let _ = storage.remove_item(WEB_AUTOSAVE_PUZ_KEY);
    }
}

#[cfg(target_arch = "wasm32")]
pub fn web_autosave_size_bytes() -> Option<usize> {
    let storage = web_local_storage()?;
    let puz = storage.get_item(WEB_AUTOSAVE_PUZ_KEY).ok().flatten()?;
    if puz.is_empty() {
        return None;
    }
    let name_len = storage
        .get_item(WEB_AUTOSAVE_NAME_KEY)
        .ok()
        .flatten()
        .map_or(0, |s| s.len());
    Some(name_len + puz.len())
}

fn sanitize_f32(val: f32, default: f32, min: f32, max: f32) -> f32 {
    if val.is_finite() {
        val.clamp(min, max)
    } else {
        default
    }
}

fn parse_bool(s: &str) -> Option<bool> {
    match s.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

fn format_material(mode: MaterialMode) -> String {
    match mode {
        MaterialMode::SolidColors => "solid".to_string(),
        MaterialMode::RestrictionColors => "restriction".to_string(),
        MaterialMode::WoodPerPiece => "mixed_wood".to_string(),
        MaterialMode::Wood(idx) => {
            if let Some(tex) = WOOD_TEXTURES.get(idx) {
                format!("wood:{}", tex.name)
            } else {
                "mixed_wood".to_string()
            }
        }
    }
}

fn parse_material(s: &str) -> Option<MaterialMode> {
    if s.eq_ignore_ascii_case("solid") {
        return Some(MaterialMode::SolidColors);
    }
    if s.eq_ignore_ascii_case("restriction") {
        return Some(MaterialMode::RestrictionColors);
    }
    if s.eq_ignore_ascii_case("mixed_wood") {
        return Some(MaterialMode::WoodPerPiece);
    }
    if let Some(rest) = s.strip_prefix("wood:") {
        if let Some(idx) = WOOD_TEXTURES
            .iter()
            .position(|t| t.name.eq_ignore_ascii_case(rest))
        {
            return Some(MaterialMode::Wood(idx));
        }
        if let Ok(idx) = rest.parse::<usize>() {
            if idx < WOOD_TEXTURES.len() {
                return Some(MaterialMode::Wood(idx));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use puzzlesolver_core::DEFAULT_MAX_SAMPLE_ATTEMPTS;

    #[test]
    fn preferences_roundtrip_all_sections() {
        let mut prefs = AppPreferences::default();
        prefs.appearance.ui_scale = 1.5;
        prefs.appearance.theme = ThemeMode::Light;
        prefs.appearance.load_last_puzzle = false;
        prefs.appearance.web_autosave = false;

        prefs.solving.keep_easiest_solutions = 25;
        prefs.solving.keep_hardest_solutions = 75;
        prefs.solving.max_threads = 12;
        prefs.solving.default_options.allow_doubles = true;

        prefs.generating.search_mode = GeneratorSearchMode::HillClimb;
        prefs.generating.notchable_only = false;
        prefs.generating.no_overhang_only = true;
        prefs.generating.balanced_pieces = true;
        prefs.generating.max_piece_diff = 3;
        prefs.generating.piece_fills_dimension = true;
        prefs.generating.equal_per_dimension = true;
        prefs.generating.max_notchable_combinations = 500_000;
        prefs.generating.allow_empty = true;
        prefs.generating.min_empty_voxels = 4;
        prefs.generating.max_empty_voxels = 128;
        prefs.generating.min_move_level = 4;
        prefs.generating.max_saved = 250;
        prefs.generating.max_sample_attempts = 2_500_000_000;
        prefs.generating.verify_unique = true;
        prefs.generating.verify_unique_min_level = 6;
        prefs.generating.reject_easier_solutions = false;
        prefs.generating.auto_refine_unique = true;
        prefs.generating.diverse_moves_only = true;
        prefs.generating.sort_by = GeneratorSortBy::HighestTotalMoves;
        prefs.generating.max_threads = 8;
        prefs.generating.randomized = true;
        prefs.generating.seed = 777_12345;

        prefs.view.material = MaterialMode::Wood(2);
        prefs.view.printed_amount = 0.65;
        prefs.view.wood_tint_amount = 0.35;
        prefs.view.edges_amount = 0.72;
        prefs.view.solid_pieces = false;
        prefs.view.open_amount = 0.25;
        prefs.view.chamfer_amount = 0.08;
        prefs.view.checkered_amount = 0.45;
        prefs.view.shadow_amount = 0.65;
        prefs.view.opacity = 0.55;

        let encoded = prefs.to_ini_string();
        let decoded = AppPreferences::from_ini_str(&encoded);
        assert_eq!(decoded.appearance, prefs.appearance);
        assert_eq!(decoded.solving, prefs.solving);
        assert_eq!(decoded.generating, prefs.generating);
        let mut gen_opts = GeneratorOptions {
            require_connected: false,
            deduplicate: false,
            max_non_notchable_voxels: 1,
            ..Default::default()
        };
        decoded.generating.apply_to(&mut gen_opts);
        assert!(gen_opts.require_connected);
        assert!(gen_opts.deduplicate);
        assert_eq!(gen_opts.max_non_notchable_voxels, MAX_NON_NOTCHABLE_VOXELS_LIMIT);
        assert_eq!(decoded.view.material, prefs.view.material);
        assert!((decoded.view.wood_tint_amount - prefs.view.wood_tint_amount).abs() < 1e-3);
        assert!((decoded.view.edges_amount - prefs.view.edges_amount).abs() < 1e-3);
        assert_eq!(decoded.view.solid_pieces, prefs.view.solid_pieces);
        assert!((decoded.view.open_amount - prefs.view.open_amount).abs() < 1e-3);
        assert!((decoded.view.chamfer_amount - prefs.view.chamfer_amount).abs() < 1e-3);
        assert!((decoded.view.checkered_amount - prefs.view.checkered_amount).abs() < 1e-3);
        assert!((decoded.view.shadow_amount - prefs.view.shadow_amount).abs() < 1e-3);
        assert!((decoded.view.opacity - prefs.view.opacity).abs() < 1e-3);
    }

    #[test]
    fn preferences_invalid_values_clamp_and_fallback() {
        let raw = "
            [appearance]
            ui_scale = 9.0
            theme = unknown
            [solving]
            keep_easiest_solutions = 999999
            keep_hardest_solutions = not_a_number
            max_threads = 0
            [generating]
            min_move_level = 0
            max_notchable_combinations = 0
            max_non_notchable_voxels = 999
            max_empty_voxels = 99999
            max_saved = 0
            max_sample_attempts = 10
            verify_unique_min_level = 999
            max_threads = 9999
            [view]
            material = wood:UnknownWood
            wood_tint_amount = NaN
            edges_amount = 3.0
            checkered_amount = -0.5
            opacity = NaN
            chamfer_amount = 9.0
            exploded = 5.0
            show_result_overlay = true
        ";
        let prefs = AppPreferences::from_ini_str(raw);
        assert_eq!(prefs.appearance.ui_scale, MAX_UI_SCALE);
        assert_eq!(prefs.appearance.theme, ThemeMode::Auto);
        let prefs_nan = AppPreferences::from_ini_str("[appearance]\nui_scale = NaN\ntheme = system\n");
        assert_eq!(prefs_nan.appearance.ui_scale, DEFAULT_UI_SCALE);
        assert_eq!(prefs_nan.appearance.theme, ThemeMode::Auto);
        assert_eq!(prefs.solving.keep_easiest_solutions, MAX_SOLUTION_LIMIT);
        assert_eq!(
            prefs.solving.keep_hardest_solutions,
            DEFAULT_MAX_HARDEST_SOLUTIONS
        );
        assert_eq!(prefs.solving.max_threads, 1);
        assert_eq!(prefs.generating.min_move_level, 1);
        assert_eq!(prefs.generating.max_notchable_combinations, 1);
        assert_eq!(prefs.generating.max_empty_voxels, MAX_EMPTY_VOXELS_LIMIT);
        assert_eq!(prefs.generating.max_saved, 1);
        assert_eq!(prefs.generating.max_sample_attempts, 100);
        assert_eq!(
            prefs.generating.verify_unique_min_level,
            MAX_VERIFY_MIN_LEVEL_LIMIT
        );
        assert_eq!(prefs.generating.max_threads, MAX_THREADS_LIMIT);
        assert_eq!(
            GeneratingPreferences::default().max_sample_attempts,
            DEFAULT_MAX_SAMPLE_ATTEMPTS
        );
        assert_eq!(prefs.view.material, MaterialMode::WoodPerPiece);
        assert_eq!(prefs.view.wood_tint_amount, 0.0);
        assert_eq!(prefs.view.edges_amount, 1.0);
        assert_eq!(prefs.view.checkered_amount, 0.0);
        assert_eq!(prefs.view.opacity, 1.0);
        assert!((prefs.view.chamfer_amount - 0.16).abs() < 1e-6);

        let legacy = AppPreferences::from_ini_str(
            "[view]\nshow_edges = true\ncheckered = true\n",
        );
        assert_eq!(legacy.view.edges_amount, 1.0);
        assert!((legacy.view.checkered_amount - 0.5).abs() < 1e-6);
    }

    #[test]
    fn last_puzzle_ref_roundtrip() {
        let file_ref = LastPuzzleRef::File(std::path::PathBuf::from("/tmp/my puzzle.puz"));
        assert_eq!(LastPuzzleRef::decode(&file_ref.encode()), Some(file_ref));

        let sample_ref = LastPuzzleRef::Sample("dnorty.puz".to_string());
        assert_eq!(LastPuzzleRef::decode(&sample_ref.encode()), Some(sample_ref));

        assert_eq!(LastPuzzleRef::decode(""), None);
        assert_eq!(LastPuzzleRef::decode("file:"), None);
        assert_eq!(LastPuzzleRef::decode("sample:   "), None);
        assert_eq!(LastPuzzleRef::decode("unknown:foo"), None);
    }
}
