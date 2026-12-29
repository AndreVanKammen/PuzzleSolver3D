use std::cmp::Ordering;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::path::PathBuf;

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use puzzlesolver_core::{disassembly_level_of_shifts, piece_is_notchable, Int3D, Puzzle, VoxelGrid};
#[cfg(not(target_arch = "wasm32"))]
use puzzlesolver_io::{
    cage_candidate_slots, import_burrtools_problem, is_burrtools_bytes, parse_burrtools_bytes,
    parse_puz_bytes, serialize_puz_bytes, BurrToolsDocument, BurrToolsImportOptions,
    RangeImportMode,
};

#[cfg(not(target_arch = "wasm32"))]
use crate::icons::{checkbox_row_info, info_icon};
use crate::palette::{piece_color, CAGE_COLOR};
use crate::theme::UiPalette;

/// Sentinel voxel value in `PuzzleRecord::preview_grid` representing immovable cage voxels.
const PREVIEW_CAGE_ID: u8 = 250;

#[cfg(target_arch = "wasm32")]
const WEB_LIBRARY_KEY: &str = "puzzlesolver3d.library.v1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PuzzleSource {
    File(PathBuf),
    BurrTools {
        path: PathBuf,
        problem_index: usize,
        cage_slot: Option<usize>,
        use_solution_ranges: bool,
    },
    Sample(String),
}

impl PuzzleSource {
    pub fn key(&self) -> String {
        match self {
            PuzzleSource::File(p) => format!("puz:{}", p.to_string_lossy()),
            PuzzleSource::BurrTools {
                path,
                problem_index,
                ..
            } => format!("bt:{problem_index}:{}", path.to_string_lossy()),
            PuzzleSource::Sample(s) => format!("sample:{s}"),
        }
    }

    pub fn kind_label(&self) -> &'static str {
        match self {
            PuzzleSource::File(_) => ".puz",
            PuzzleSource::BurrTools { .. } => ".xmpuzzle",
            PuzzleSource::Sample(_) => "Sample",
        }
    }

    pub fn display_path(&self) -> String {
        match self {
            PuzzleSource::File(p) => p.display().to_string(),
            PuzzleSource::BurrTools {
                path,
                problem_index,
                ..
            } => format!("{} (Problem #{})", path.display(), problem_index + 1),
            PuzzleSource::Sample(s) => format!("Built-in sample: {s}"),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn exists_on_disk(&self) -> bool {
        match self {
            PuzzleSource::File(p) | PuzzleSource::BurrTools { path: p, .. } => p.is_file(),
            PuzzleSource::Sample(_) => true,
        }
    }

    fn encode(&self) -> String {
        match self {
            PuzzleSource::File(p) => format!("F|{}", escape_field(&p.to_string_lossy())),
            PuzzleSource::BurrTools {
                path,
                problem_index,
                cage_slot,
                use_solution_ranges,
            } => {
                let cs = cage_slot.map_or_else(|| "-".to_string(), |v| v.to_string());
                format!(
                    "B|{}|{}|{}|{}",
                    problem_index,
                    cs,
                    u8::from(*use_solution_ranges),
                    escape_field(&path.to_string_lossy())
                )
            }
            PuzzleSource::Sample(s) => format!("S|{}", escape_field(s)),
        }
    }

    fn decode(raw: &str) -> Option<Self> {
        let mut parts = raw.splitn(2, '|');
        let tag = parts.next()?;
        let rest = parts.next()?;
        match tag {
            "F" => Some(PuzzleSource::File(PathBuf::from(unescape_field(rest)))),
            "S" => Some(PuzzleSource::Sample(unescape_field(rest))),
            "B" => {
                let mut p = rest.splitn(4, '|');
                let problem_index = p.next()?.parse::<usize>().ok()?;
                let cs_str = p.next()?;
                let cage_slot = if cs_str == "-" {
                    None
                } else {
                    Some(cs_str.parse::<usize>().ok()?)
                };
                let use_solution_ranges = p.next()?.parse::<u8>().ok()? != 0;
                let path = PathBuf::from(unescape_field(p.next()?));
                Some(PuzzleSource::BurrTools {
                    path,
                    problem_index,
                    cage_slot,
                    use_solution_ranges,
                })
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PuzzleRecord {
    pub source: PuzzleSource,
    pub name: String,
    pub info_snippet: String,
    pub last_opened_epoch: u64,
    // Physical parameters
    pub piece_count: usize,
    pub result_dims: [i16; 3],
    pub result_voxels: usize,
    pub total_piece_voxels: usize,
    pub empty_voxels: usize,
    pub has_empty_voxels: bool,
    pub has_cage: bool,
    pub min_piece_dim: [i16; 3],
    pub max_piece_dim: [i16; 3],
    pub piece_dims_summary: String,
    pub same_piece_bbox: bool,
    pub all_pieces_notchable: bool,
    // Solution parameters
    pub solved: bool,
    pub solution_count: usize,
    pub assemblies_count: u64,
    pub first_piece_moves: Option<usize>,
    pub total_moves: Option<usize>,
    pub level_str: String,
    pub is_unique: Option<bool>,
    /// Compact trimmed 3D voxel grid for the thumbnail preview (1st solution if available, else result).
    pub preview_grid: Option<VoxelGrid>,
}

/// Extract a trimmed preview grid (1st solution if present, otherwise effective result),
/// overlaying any immovable cage voxels with `PREVIEW_CAGE_ID`.
fn extract_preview_grid(puz: &Puzzle) -> Option<VoxelGrid> {
    let mut grid = puz
        .solutions
        .first()
        .filter(|sol| sol.grid.count_nonzero() > 0)
        .map(|sol| sol.grid.clone())
        .unwrap_or_else(|| puz.effective_result_without_cage());
    if grid.max.x <= 0 || grid.max.y <= 0 || grid.max.z <= 0 {
        return None;
    }
    if let Some(cage) = puz.aligned_cage(grid.max) {
        for (dst, &cg) in grid.data.iter_mut().zip(cage.data.iter()) {
            if cg != 0 && *dst == 0 {
                *dst = PREVIEW_CAGE_ID;
            }
        }
    }
    if grid.trim() {
        Some(grid)
    } else {
        None
    }
}

/// Digit-free symbol table for compact RLE encoding of voxel IDs (`0`, `1..=64`, `PREVIEW_CAGE_ID`).
fn voxel_to_rle_char(v: u8) -> char {
    match v {
        0 => '.',
        1..=26 => (b'A' + (v - 1)) as char,
        27..=52 => (b'a' + (v - 27)) as char,
        53..=64 => {
            const EXTRA: [u8; 12] = *b"!@$%^&*()-_~";
            EXTRA[(v - 53) as usize] as char
        }
        PREVIEW_CAGE_ID => '#',
        _ => 'A',
    }
}

fn rle_char_to_voxel(ch: char) -> Option<u8> {
    match ch {
        '.' => Some(0),
        'A'..='Z' => Some((ch as u8 - b'A') + 1),
        'a'..='z' => Some((ch as u8 - b'a') + 27),
        '#' => Some(PREVIEW_CAGE_ID),
        _ => {
            const EXTRA: [char; 12] = ['!', '@', '$', '%', '^', '&', '*', '(', ')', '-', '_', '~'];
            EXTRA.iter().position(|&c| c == ch).map(|i| 53 + i as u8)
        }
    }
}

fn encode_preview_grid(grid: Option<&VoxelGrid>) -> String {
    let Some(g) = grid else {
        return "-".to_string();
    };
    if g.max.x <= 0 || g.max.y <= 0 || g.max.z <= 0 || g.data.is_empty() {
        return "-".to_string();
    }
    let mut out = format!("{},{},{}:", g.max.x, g.max.y, g.max.z);
    let mut i = 0;
    while i < g.data.len() {
        let ch = voxel_to_rle_char(g.data[i]);
        let mut run = 1usize;
        while i + run < g.data.len() && voxel_to_rle_char(g.data[i + run]) == ch {
            run += 1;
        }
        if run > 1 {
            out.push_str(&run.to_string());
        }
        out.push(ch);
        i += run;
    }
    out
}

fn decode_preview_grid(s: &str) -> Option<VoxelGrid> {
    if s.is_empty() || s == "-" {
        return None;
    }
    let (dims_s, body) = s.split_once(':')?;
    let mut dit = dims_s.split(',');
    let mx: i16 = dit.next()?.parse().ok()?;
    let my: i16 = dit.next()?.parse().ok()?;
    let mz: i16 = dit.next()?.parse().ok()?;
    if mx <= 0 || my <= 0 || mz <= 0 || mx > 32 || my > 32 || mz > 32 {
        return None;
    }
    let expected = (mx as usize) * (my as usize) * (mz as usize);
    let mut data = Vec::with_capacity(expected);
    let mut count = 0usize;
    for ch in body.chars() {
        if let Some(d) = ch.to_digit(10) {
            count = count.saturating_mul(10).saturating_add(d as usize);
        } else {
            let v = rle_char_to_voxel(ch)?;
            let n = count.max(1).min(expected.saturating_sub(data.len()));
            data.resize(data.len() + n, v);
            count = 0;
        }
    }
    if data.len() != expected {
        return None;
    }
    Some(VoxelGrid {
        max: Int3D::new(mx, my, mz),
        data,
    })
}

fn trimmed_dims_sorted(g: &VoxelGrid) -> [i16; 3] {
    if g.max.x <= 0 || g.max.y <= 0 || g.max.z <= 0 {
        return [0, 0, 0];
    }
    let mut min_x = g.max.x;
    let mut min_y = g.max.y;
    let mut min_z = g.max.z;
    let mut max_x = -1i16;
    let mut max_y = -1i16;
    let mut max_z = -1i16;
    for z in 0..g.max.z {
        for y in 0..g.max.y {
            for x in 0..g.max.x {
                if g.get(x, y, z) != 0 {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    min_z = min_z.min(z);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                    max_z = max_z.max(z);
                }
            }
        }
    }
    if max_x < min_x {
        return [0, 0, 0];
    }
    let mut d = [max_x - min_x + 1, max_y - min_y + 1, max_z - min_z + 1];
    d.sort_unstable();
    d
}

fn trimmed_dims_unsorted(g: &VoxelGrid) -> [i16; 3] {
    if g.max.x <= 0 || g.max.y <= 0 || g.max.z <= 0 {
        return [0, 0, 0];
    }
    let mut min_x = g.max.x;
    let mut min_y = g.max.y;
    let mut min_z = g.max.z;
    let mut max_x = -1i16;
    let mut max_y = -1i16;
    let mut max_z = -1i16;
    for z in 0..g.max.z {
        for y in 0..g.max.y {
            for x in 0..g.max.x {
                if g.get(x, y, z) != 0 {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    min_z = min_z.min(z);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                    max_z = max_z.max(z);
                }
            }
        }
    }
    if max_x < min_x {
        return [0, 0, 0];
    }
    [max_x - min_x + 1, max_y - min_y + 1, max_z - min_z + 1]
}

fn format_dims(d: [i16; 3]) -> String {
    format!("{}×{}×{}", d[0], d[1], d[2])
}

fn now_epoch_secs() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }
    #[cfg(target_arch = "wasm32")]
    {
        0
    }
}

impl PuzzleRecord {
    pub fn from_puzzle(source: PuzzleSource, name: String, puz: &Puzzle) -> Self {
        let piece_count = puz.pieces.len();
        let eff_res = puz.effective_result_without_cage();
        let result_dims = trimmed_dims_unsorted(&eff_res);
        let result_voxels = eff_res.count_nonzero();
        let total_piece_voxels: usize = puz.pieces.iter().map(VoxelGrid::count_nonzero).sum();
        let empty_voxels = result_voxels.saturating_sub(total_piece_voxels);
        let has_empty_voxels = empty_voxels > 0;
        let has_cage = puz.has_cage();

        let mut min_piece_dim = [i16::MAX; 3];
        let mut max_piece_dim = [0i16; 3];
        let mut first_bbox: Option<[i16; 3]> = None;
        let mut same_piece_bbox = !puz.pieces.is_empty();
        let mut all_pieces_notchable = !puz.pieces.is_empty();

        for p in &puz.pieces {
            let d = trimmed_dims_sorted(p);
            if let Some(fb) = first_bbox {
                if d != fb {
                    same_piece_bbox = false;
                }
            } else {
                first_bbox = Some(d);
            }
            for k in 0..3 {
                min_piece_dim[k] = min_piece_dim[k].min(d[k]);
                max_piece_dim[k] = max_piece_dim[k].max(d[k]);
            }
            let pid = p.data.iter().copied().find(|&v| v != 0).unwrap_or(1);
            if !piece_is_notchable(p, pid, None) {
                all_pieces_notchable = false;
            }
        }
        if puz.pieces.is_empty() {
            min_piece_dim = [0, 0, 0];
        }
        let piece_dims_summary = if puz.pieces.is_empty() {
            "-".to_string()
        } else if same_piece_bbox {
            format_dims(max_piece_dim)
        } else {
            format!("{}..{}", format_dims(min_piece_dim), format_dims(max_piece_dim))
        };

        // Solution metrics: pick the hardest saved solution (highest 1st-piece moves, then total moves)
        // so puzzles with multiple solutions report their headline difficulty.
        let mut best_first: Option<usize> = None;
        let mut best_total: Option<usize> = None;
        let mut best_level_str = String::new();
        let mut is_unique: Option<bool> = None;

        for sol in &puz.solutions {
            let total = sol.positions.len().saturating_sub(1);
            let lvl = disassembly_level_of_shifts(&sol.shifts, sol.grid.max);
            let first = if sol.shifts.len() > 1 {
                Some(lvl.first_separation)
            } else {
                None
            };
            let better = match (best_first, first) {
                (None, Some(_)) => true,
                (Some(bf), Some(f)) => f > bf || (f == bf && total > best_total.unwrap_or(0)),
                (None, None) => total > best_total.unwrap_or(0),
                _ => false,
            };
            if better || best_total.is_none() {
                best_first = first;
                best_total = if total > 0 || !sol.positions.is_empty() {
                    Some(total)
                } else {
                    None
                };
                let ls = sol.shift_level_string();
                if !ls.is_empty() {
                    best_level_str = ls;
                } else if let Some(ref sep) = sol.separation_info {
                    best_level_str = sep.clone();
                }
            }
            if let Some(u) = sol.uniqueness {
                is_unique = Some(u.is_unique_assembly);
            }
        }

        let solution_count = (puz.stats.solutions_disassembled as usize).max(puz.solutions.len());
        let solved = !puz.solutions.is_empty() || puz.stats.solutions_disassembled > 0;
        if is_unique.is_none() && puz.solve_finished && puz.options.disassemble {
            is_unique = Some(solution_count == 1);
        }

        let info_snippet = puz
            .info
            .iter()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" | ");

        Self {
            source,
            name,
            info_snippet,
            last_opened_epoch: now_epoch_secs(),
            piece_count,
            result_dims,
            result_voxels,
            total_piece_voxels,
            empty_voxels,
            has_empty_voxels,
            has_cage,
            min_piece_dim,
            max_piece_dim,
            piece_dims_summary,
            same_piece_bbox,
            all_pieces_notchable,
            solved,
            solution_count,
            assemblies_count: puz.stats.solutions_assembled.max(0) as u64,
            first_piece_moves: best_first,
            total_moves: best_total,
            level_str: best_level_str,
            is_unique,
            preview_grid: extract_preview_grid(puz),
        }
    }

    fn encode_tsv(&self) -> String {
        let opt_usize = |v: Option<usize>| v.map_or_else(|| "-".to_string(), |n| n.to_string());
        let opt_bool = |v: Option<bool>| match v {
            None => "-",
            Some(true) => "1",
            Some(false) => "0",
        };
        format!(
            "{}\t{}\t{}\t{}\t{}\t{},{},{}\t{}\t{}\t{}\t{}\t{}\t{},{},{}\t{},{},{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            self.source.encode(),
            escape_field(&self.name),
            escape_field(&self.info_snippet),
            self.last_opened_epoch,
            self.piece_count,
            self.result_dims[0],
            self.result_dims[1],
            self.result_dims[2],
            self.result_voxels,
            self.total_piece_voxels,
            self.empty_voxels,
            u8::from(self.has_empty_voxels),
            u8::from(self.has_cage),
            self.min_piece_dim[0],
            self.min_piece_dim[1],
            self.min_piece_dim[2],
            self.max_piece_dim[0],
            self.max_piece_dim[1],
            self.max_piece_dim[2],
            escape_field(&self.piece_dims_summary),
            u8::from(self.same_piece_bbox),
            u8::from(self.all_pieces_notchable),
            u8::from(self.solved),
            self.solution_count,
            self.assemblies_count,
            opt_usize(self.first_piece_moves),
            opt_usize(self.total_moves),
            escape_field(&self.level_str),
            opt_bool(self.is_unique),
            encode_preview_grid(self.preview_grid.as_ref()),
        )
    }

    fn decode_tsv(line: &str) -> Option<Self> {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 23 {
            return None;
        }
        let parse_dims = |s: &str| -> Option<[i16; 3]> {
            let mut it = s.split(',');
            Some([
                it.next()?.parse().ok()?,
                it.next()?.parse().ok()?,
                it.next()?.parse().ok()?,
            ])
        };
        let parse_opt_usize = |s: &str| -> Option<usize> {
            if s == "-" {
                None
            } else {
                s.parse().ok()
            }
        };
        let parse_opt_bool = |s: &str| -> Option<bool> {
            match s {
                "1" => Some(true),
                "0" => Some(false),
                _ => None,
            }
        };

        Some(Self {
            source: PuzzleSource::decode(cols[0])?,
            name: unescape_field(cols[1]),
            info_snippet: unescape_field(cols[2]),
            last_opened_epoch: cols[3].parse().ok()?,
            piece_count: cols[4].parse().ok()?,
            result_dims: parse_dims(cols[5])?,
            result_voxels: cols[6].parse().ok()?,
            total_piece_voxels: cols[7].parse().ok()?,
            empty_voxels: cols[8].parse().ok()?,
            has_empty_voxels: cols[9].parse::<u8>().ok()? != 0,
            has_cage: cols[10].parse::<u8>().ok()? != 0,
            min_piece_dim: parse_dims(cols[11])?,
            max_piece_dim: parse_dims(cols[12])?,
            piece_dims_summary: unescape_field(cols[13]),
            same_piece_bbox: cols[14].parse::<u8>().ok()? != 0,
            all_pieces_notchable: cols[15].parse::<u8>().ok()? != 0,
            solved: cols[16].parse::<u8>().ok()? != 0,
            solution_count: cols[17].parse().ok()?,
            assemblies_count: cols[18].parse().ok()?,
            first_piece_moves: parse_opt_usize(cols[19]),
            total_moves: parse_opt_usize(cols[20]),
            level_str: unescape_field(cols[21]),
            is_unique: parse_opt_bool(cols[22]),
            preview_grid: cols.get(23).and_then(|s| decode_preview_grid(s)),
        })
    }
}

fn escape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            _ => out.push(ch),
        }
    }
    out
}

fn unescape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('\\') => out.push('\\'),
                Some(o) => {
                    out.push('\\');
                    out.push(o);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TriFilter {
    #[default]
    Any,
    Yes,
    No,
}

impl TriFilter {
    pub fn label(self) -> &'static str {
        match self {
            TriFilter::Any => "Any",
            TriFilter::Yes => "Yes",
            TriFilter::No => "No",
        }
    }

    pub fn matches(self, val: bool) -> bool {
        match self {
            TriFilter::Any => true,
            TriFilter::Yes => val,
            TriFilter::No => !val,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LibrarySortColumn {
    Name,
    Type,
    Pieces,
    PieceDims,
    SameBbox,
    ResultVoxels,
    EmptyVoxels,
    Cage,
    FirstMoves,
    TotalMoves,
    Solutions,
    #[default]
    LastOpened,
}

#[derive(Debug, Clone, Default)]
pub struct LibraryFilter {
    pub search: String,
    pub min_pieces: String,
    pub max_pieces: String,
    pub min_result_voxels: String,
    pub max_result_voxels: String,
    pub piece_dims_query: String,
    pub min_first_moves: String,
    pub max_first_moves: String,
    pub min_total_moves: String,
    pub max_total_moves: String,
    pub same_bbox: TriFilter,
    pub has_empty: TriFilter,
    pub has_cage: TriFilter,
    pub solved: TriFilter,
    pub notchable_only: TriFilter,
}

impl LibraryFilter {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn matches(&self, r: &PuzzleRecord) -> bool {
        let q = self.search.trim().to_ascii_lowercase();
        if !q.is_empty() {
            let hay = format!(
                "{} {} {} {} {}",
                r.name,
                r.source.display_path(),
                r.info_snippet,
                r.piece_dims_summary,
                r.level_str
            )
            .to_ascii_lowercase();
            for term in q.split_whitespace() {
                if !hay.contains(term) {
                    return false;
                }
            }
        }
        if let Ok(min_p) = self.min_pieces.trim().parse::<usize>() {
            if r.piece_count < min_p {
                return false;
            }
        }
        if let Ok(max_p) = self.max_pieces.trim().parse::<usize>() {
            if r.piece_count > max_p {
                return false;
            }
        }
        if let Ok(min_v) = self.min_result_voxels.trim().parse::<usize>() {
            if r.result_voxels < min_v {
                return false;
            }
        }
        if let Ok(max_v) = self.max_result_voxels.trim().parse::<usize>() {
            if r.result_voxels > max_v {
                return false;
            }
        }
        let pdq = self.piece_dims_query.trim().to_ascii_lowercase().replace('x', "×");
        if !pdq.is_empty() && !r.piece_dims_summary.to_ascii_lowercase().contains(&pdq) {
            return false;
        }
        if let Ok(min_f) = self.min_first_moves.trim().parse::<usize>() {
            if r.first_piece_moves.unwrap_or(0) < min_f {
                return false;
            }
        }
        if let Ok(max_f) = self.max_first_moves.trim().parse::<usize>() {
            match r.first_piece_moves {
                Some(f) if f <= max_f => {}
                _ => return false,
            }
        }
        if let Ok(min_t) = self.min_total_moves.trim().parse::<usize>() {
            if r.total_moves.unwrap_or(0) < min_t {
                return false;
            }
        }
        if let Ok(max_t) = self.max_total_moves.trim().parse::<usize>() {
            match r.total_moves {
                Some(t) if t <= max_t => {}
                _ => return false,
            }
        }
        if !self.same_bbox.matches(r.same_piece_bbox) {
            return false;
        }
        if !self.has_empty.matches(r.has_empty_voxels) {
            return false;
        }
        if !self.has_cage.matches(r.has_cage) {
            return false;
        }
        if !self.solved.matches(r.solved) {
            return false;
        }
        if !self.notchable_only.matches(r.all_pieces_notchable) {
            return false;
        }
        true
    }
}

pub enum LibraryAction {
    None,
    Open(PuzzleSource),
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    OpenBatchImport,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LibraryTab {
    Local,
    Pwbp,
}

pub struct PuzzleLibrary {
    pub records: Vec<PuzzleRecord>,
    pub filter: LibraryFilter,
    pub sort_col: LibrarySortColumn,
    pub sort_asc: bool,
    pub selected_key: Option<String>,
    pub show_filters: bool,
    pub status_msg: Option<String>,
    #[cfg(not(target_arch = "wasm32"))]
    rescan_state: Option<(usize, usize, usize)>,
    #[cfg(not(target_arch = "wasm32"))]
    active_tab: LibraryTab,
}

impl Default for PuzzleLibrary {
    fn default() -> Self {
        Self {
            records: Vec::new(),
            filter: LibraryFilter::default(),
            sort_col: LibrarySortColumn::LastOpened,
            sort_asc: false,
            selected_key: None,
            show_filters: true,
            status_msg: None,
            #[cfg(not(target_arch = "wasm32"))]
            rescan_state: None,
            #[cfg(not(target_arch = "wasm32"))]
            active_tab: LibraryTab::Local,
        }
    }
}

impl PuzzleLibrary {
    #[cfg(not(target_arch = "wasm32"))]
    fn db_path() -> Option<PathBuf> {
        crate::preferences::native_config_dir().map(|d| d.join("puzzle_library.tsv"))
    }

    pub fn load() -> Self {
        let mut lib = Self::default();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = Self::db_path() {
            if let Ok(text) = std::fs::read_to_string(&path) {
                lib.load_tsv_str(&text);
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(win) = web_sys::window() {
            if let Ok(Some(storage)) = win.local_storage() {
                if let Ok(Some(text)) = storage.get_item(WEB_LIBRARY_KEY) {
                    lib.load_tsv_str(&text);
                }
            }
        }
        lib
    }

    pub fn save(&self) {
        let text = self.to_tsv_string();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = Self::db_path() {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&path, text);
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(win) = web_sys::window() {
            if let Ok(Some(storage)) = win.local_storage() {
                let _ = storage.set_item(WEB_LIBRARY_KEY, &text);
            }
        }
    }

    pub fn to_tsv_string(&self) -> String {
        let mut out = String::from("# PuzzleSolver3D Library v1\n");
        for r in &self.records {
            out.push_str(&r.encode_tsv());
            out.push('\n');
        }
        out
    }

    pub fn load_tsv_str(&mut self, text: &str) {
        self.records.clear();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some(rec) = PuzzleRecord::decode_tsv(trimmed) {
                self.records.push(rec);
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn contains_key(&self, key: &str) -> bool {
        self.records.iter().any(|r| r.source.key() == key)
    }

    pub fn upsert(&mut self, rec: PuzzleRecord) {
        let key = rec.source.key();
        if let Some(existing) = self.records.iter_mut().find(|r| r.source.key() == key) {
            *existing = rec;
        } else {
            self.records.push(rec);
        }
    }

    pub fn remove_by_key(&mut self, key: &str) -> bool {
        let before = self.records.len();
        self.records.retain(|r| r.source.key() != key);
        if self.selected_key.as_deref() == Some(key) {
            self.selected_key = None;
        }
        self.records.len() != before
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn prune_missing(&mut self) -> usize {
        let before = self.records.len();
        self.records.retain(|r| r.source.exists_on_disk());
        before - self.records.len()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn start_rescan(&mut self) {
        if self.records.is_empty() {
            self.status_msg = Some("Library is empty.".to_string());
            return;
        }
        self.rescan_state = Some((0, 0, 0));
        self.status_msg = Some(format!("Rescanning 0 / {}…", self.records.len()));
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn tick_rescan(&mut self, ctx: &egui::Context) {
        let Some((mut idx, mut updated, mut failed)) = self.rescan_state else {
            return;
        };
        let total = self.records.len();
        let batch_end = (idx + 8).min(total);
        while idx < batch_end {
            let old = &self.records[idx];
            let source = old.source.clone();
            let name = old.name.clone();
            let last_opened = old.last_opened_epoch;
            let loaded: Option<Puzzle> = match &source {
                PuzzleSource::File(path) => std::fs::read(path)
                    .ok()
                    .and_then(|bytes| parse_puz_bytes(&bytes).ok()),
                PuzzleSource::BurrTools {
                    path,
                    problem_index,
                    cage_slot,
                    use_solution_ranges,
                } => std::fs::read(path).ok().and_then(|bytes| {
                    let doc = parse_burrtools_bytes(&bytes).ok()?;
                    let opts = BurrToolsImportOptions {
                        problem_index: *problem_index,
                        range_mode: if *use_solution_ranges {
                            RangeImportMode::FromSolution(0)
                        } else {
                            RangeImportMode::FixedCounts
                        },
                        include_solutions: true,
                        cage_slot: *cage_slot,
                    };
                    import_burrtools_problem(&doc, &opts).ok().map(|(p, _)| p)
                }),
                PuzzleSource::Sample(fname) => crate::samples::SAMPLE_PUZZLES
                    .iter()
                    .find(|s| s.filename == fname)
                    .and_then(|s| parse_puz_bytes(s.bytes).ok()),
            };
            if let Some(puz) = loaded {
                let mut rec = PuzzleRecord::from_puzzle(source, name, &puz);
                rec.last_opened_epoch = last_opened;
                self.records[idx] = rec;
                updated += 1;
            } else {
                failed += 1;
            }
            idx += 1;
        }

        if idx >= total {
            self.rescan_state = None;
            self.save();
            self.status_msg = Some(if failed > 0 {
                format!("Rescanned {updated} puzzle(s) ({failed} missing or unreadable)")
            } else {
                format!("Rescanned {updated} puzzle(s)")
            });
        } else {
            self.rescan_state = Some((idx, updated, failed));
            self.status_msg = Some(format!("Rescanning {idx} / {total}…"));
            ctx.request_repaint();
        }
    }

    pub fn filtered_sorted_indices(&self) -> Vec<usize> {
        let mut idxs: Vec<usize> = self
            .records
            .iter()
            .enumerate()
            .filter(|(_, r)| self.filter.matches(r))
            .map(|(i, _)| i)
            .collect();
        let col = self.sort_col;
        let asc = self.sort_asc;
        idxs.sort_by(|&ai, &bi| {
            let a = &self.records[ai];
            let b = &self.records[bi];
            let ord = match col {
                LibrarySortColumn::Name => a
                    .name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase()),
                LibrarySortColumn::Type => a.source.kind_label().cmp(b.source.kind_label()),
                LibrarySortColumn::Pieces => a.piece_count.cmp(&b.piece_count),
                LibrarySortColumn::PieceDims => {
                    a.max_piece_dim.cmp(&b.max_piece_dim).then(a.min_piece_dim.cmp(&b.min_piece_dim))
                }
                LibrarySortColumn::SameBbox => a.same_piece_bbox.cmp(&b.same_piece_bbox),
                LibrarySortColumn::ResultVoxels => a.result_voxels.cmp(&b.result_voxels),
                LibrarySortColumn::EmptyVoxels => a.empty_voxels.cmp(&b.empty_voxels),
                LibrarySortColumn::Cage => a.has_cage.cmp(&b.has_cage),
                LibrarySortColumn::FirstMoves => a
                    .first_piece_moves
                    .unwrap_or(0)
                    .cmp(&b.first_piece_moves.unwrap_or(0)),
                LibrarySortColumn::TotalMoves => {
                    a.total_moves.unwrap_or(0).cmp(&b.total_moves.unwrap_or(0))
                }
                LibrarySortColumn::Solutions => a.solution_count.cmp(&b.solution_count),
                LibrarySortColumn::LastOpened => a.last_opened_epoch.cmp(&b.last_opened_epoch),
            };
            let ord = if ord == Ordering::Equal {
                a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())
            } else {
                ord
            };
            if asc {
                ord
            } else {
                ord.reverse()
            }
        });
        idxs
    }

    pub fn show_window(
        &mut self,
        ctx: &egui::Context,
        open: &mut bool,
        #[cfg(not(target_arch = "wasm32"))] pwbp: &mut crate::pwbp_browser::PwbpBrowser,
        #[cfg(not(target_arch = "wasm32"))] current_puzzle_moves: Option<&str>,
    ) -> LibraryAction {
        if !*open {
            return LibraryAction::None;
        }
        let mut action = LibraryAction::None;
        let mut win_open = *open;
        let mut close_clicked = false;
        #[cfg(not(target_arch = "wasm32"))]
        self.tick_rescan(ctx);

        let max_win_size = (ctx.content_rect().size() - Vec2::splat(24.0))
            .max(Vec2::new(640.0, 520.0));
        let min_win_size = Vec2::new(
            640.0_f32.min(max_win_size.x),
            520.0_f32.min(max_win_size.y),
        );

        egui::Window::new("Puzzle Library")
            .open(&mut win_open)
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_size([1020.0, 660.0])
            .min_size(min_win_size)
            .max_size(max_win_size)
            .show(ctx, |ui| {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if ui
                            .selectable_label(
                                self.active_tab == LibraryTab::Local,
                                RichText::new("Local Library").strong(),
                            )
                            .clicked()
                        {
                            self.active_tab = LibraryTab::Local;
                        }
                        if ui
                            .selectable_label(
                                self.active_tab == LibraryTab::Pwbp,
                                RichText::new("Puzzle Will Be Played").strong(),
                            )
                            .on_hover_text(
                                "Browse & search 7,400+ puzzles from puzzlewillbeplayed.com and import pieces",
                            )
                            .clicked()
                        {
                            self.active_tab = LibraryTab::Pwbp;
                        }
                    });
                    ui.separator();
                    if self.active_tab == LibraryTab::Pwbp {
                        pwbp.show_tab_ui(ui, ctx, current_puzzle_moves, &mut close_clicked);
                        return;
                    }
                }

                let pal = UiPalette::from_ui(ui);

                // Top search & action bar
                ui.horizontal(|ui| {
                    ui.label("Search:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.filter.search)
                            .hint_text("Name, path, notes, dims (e.g. 2×2×6), level…")
                            .desired_width(240.0),
                    );
                    if ui
                        .selectable_label(self.show_filters, "Filters")
                        .on_hover_text("Toggle physical and solution metric filters")
                        .clicked()
                    {
                        self.show_filters = !self.show_filters;
                    }
                    if ui
                        .button("Reset")
                        .on_hover_text("Clear all search and filter criteria")
                        .clicked()
                    {
                        self.filter.reset();
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            let batch_btn = egui::Button::new(
                                RichText::new("Batch Import…").color(pal.accent_fg),
                            )
                            .fill(pal.accent_bg);
                            if ui
                                .add(batch_btn)
                                .on_hover_text("Import multiple .puz and BurrTools .xmpuzzle files or folders into the library")
                                .clicked()
                            {
                                action = LibraryAction::OpenBatchImport;
                            }
                            if ui
                                .button("Prune missing")
                                .on_hover_text("Remove library entries whose files no longer exist on disk")
                                .clicked()
                            {
                                let n = self.prune_missing();
                                self.save();
                                self.status_msg = Some(format!("Removed {n} missing entries"));
                            }
                            let rescanning = self.rescan_state.is_some();
                            if ui
                                .add_enabled(
                                    !rescanning && !self.records.is_empty(),
                                    egui::Button::new(if rescanning {
                                        "Rescanning…"
                                    } else {
                                        "Rescan"
                                    }),
                                )
                                .on_hover_text(
                                    "Re-read all library puzzle files from disk to refresh metrics and 3D thumbnails",
                                )
                                .clicked()
                            {
                                self.start_rescan();
                            }
                        }
                    });
                });

                // Filter panel
                if self.show_filters {
                    ui.add_space(4.0);
                    egui::Frame::NONE
                        .fill(pal.bar_bg)
                        .stroke(Stroke::new(1.0, pal.border))
                        .corner_radius(4.0)
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.weak("Pieces:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.filter.min_pieces)
                                        .hint_text("min")
                                        .desired_width(36.0),
                                );
                                ui.weak("–");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.filter.max_pieces)
                                        .hint_text("max")
                                        .desired_width(36.0),
                                );
                                ui.separator();
                                ui.weak("Result voxels:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.filter.min_result_voxels)
                                        .hint_text("min")
                                        .desired_width(42.0),
                                );
                                ui.weak("–");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.filter.max_result_voxels)
                                        .hint_text("max")
                                        .desired_width(42.0),
                                );
                                ui.separator();
                                ui.weak("Piece dims:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.filter.piece_dims_query)
                                        .hint_text("2x2x6")
                                        .desired_width(68.0),
                                );
                                ui.separator();
                                ui.weak("1st moves:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.filter.min_first_moves)
                                        .hint_text("min")
                                        .desired_width(36.0),
                                );
                                ui.weak("–");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.filter.max_first_moves)
                                        .hint_text("max")
                                        .desired_width(36.0),
                                );
                                ui.separator();
                                ui.weak("Total moves:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.filter.min_total_moves)
                                        .hint_text("min")
                                        .desired_width(36.0),
                                );
                                ui.weak("–");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.filter.max_total_moves)
                                        .hint_text("max")
                                        .desired_width(36.0),
                                );
                            });
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                tri_combo(ui, "lib_same_bbox", "Same bbox", &mut self.filter.same_bbox);
                                tri_combo(ui, "lib_empty", "Empty voxels", &mut self.filter.has_empty);
                                tri_combo(ui, "lib_cage", "Has cage", &mut self.filter.has_cage);
                                tri_combo(ui, "lib_solved", "Solved", &mut self.filter.solved);
                                tri_combo(ui, "lib_notch", "Notchable", &mut self.filter.notchable_only);
                            });
                        });
                }

                ui.add_space(4.0);
                let indices = self.filtered_sorted_indices();
                ui.horizontal(|ui| {
                    ui.weak(format!(
                        "Showing {} of {} puzzles  •  Click column headers to sort, double-click a row to open",
                        indices.len(),
                        self.records.len()
                    ));
                    if let Some(ref msg) = self.status_msg {
                        ui.colored_label(pal.info_text, msg);
                    }
                });
                ui.add_space(4.0);

                // Sortable table header
                let cols: [(&str, f32, LibrarySortColumn); 11] = [
                    ("Name", 180.0, LibrarySortColumn::Name),
                    ("Type", 64.0, LibrarySortColumn::Type),
                    ("Pcs", 40.0, LibrarySortColumn::Pieces),
                    ("Piece Dims", 96.0, LibrarySortColumn::PieceDims),
                    ("Same", 46.0, LibrarySortColumn::SameBbox),
                    ("Result (Vox)", 106.0, LibrarySortColumn::ResultVoxels),
                    ("Empty", 52.0, LibrarySortColumn::EmptyVoxels),
                    ("Cage", 44.0, LibrarySortColumn::Cage),
                    ("1st Mv", 54.0, LibrarySortColumn::FirstMoves),
                    ("Tot Mv", 54.0, LibrarySortColumn::TotalMoves),
                    ("Sols", 48.0, LibrarySortColumn::Solutions),
                ];

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (title, w, col_id) in cols {
                        let active = self.sort_col == col_id;
                        let arrow = if active {
                            if self.sort_asc { " ^" } else { " v" }
                        } else {
                            ""
                        };
                        let lbl = RichText::new(format!("{title}{arrow}")).strong();
                        if ui
                            .add_sized([w, 22.0], egui::Button::new(lbl))
                            .clicked()
                        {
                            if self.sort_col == col_id {
                                self.sort_asc = !self.sort_asc;
                            } else {
                                self.sort_col = col_id;
                                self.sort_asc = matches!(col_id, LibrarySortColumn::Name);
                            }
                        }
                    }
                });
                ui.separator();

                // Rows list (reserve strictly more than the fixed-height footer below so the
                // resizable Window never enters a per-frame height growth feedback loop on hover).
                let footer_reserve = 132.0;
                let list_h = (ui.available_height() - footer_reserve).max(120.0);
                let mut open_source: Option<PuzzleSource> = None;
                let mut select_key: Option<String> = None;
                let mut scroll_to_sel = false;

                // Keyboard Up/Down/PageUp/PageDown/Home/End navigation for the table.
                if !indices.is_empty() {
                    let nav_delta: Option<isize> = ctx.input(|i| {
                        if i.key_pressed(egui::Key::ArrowDown) {
                            Some(1)
                        } else if i.key_pressed(egui::Key::ArrowUp) {
                            Some(-1)
                        } else if i.key_pressed(egui::Key::PageDown) {
                            Some(10)
                        } else if i.key_pressed(egui::Key::PageUp) {
                            Some(-10)
                        } else if i.key_pressed(egui::Key::Home) && !ctx.egui_wants_keyboard_input() {
                            Some(isize::MIN)
                        } else if i.key_pressed(egui::Key::End) && !ctx.egui_wants_keyboard_input() {
                            Some(isize::MAX)
                        } else {
                            None
                        }
                    });
                    if let Some(delta) = nav_delta {
                        let cur_pos = self.selected_key.as_deref().and_then(|k| {
                            indices
                                .iter()
                                .position(|&ri| self.records[ri].source.key() == k)
                        });
                        let last = indices.len() - 1;
                        let next_pos = match (cur_pos, delta) {
                            (_, isize::MIN) => 0,
                            (_, isize::MAX) => last,
                            (None, d) if d > 0 => 0,
                            (None, _) => last,
                            (Some(p), d) => (p as isize + d).clamp(0, last as isize) as usize,
                        };
                        self.selected_key = Some(self.records[indices[next_pos]].source.key());
                        scroll_to_sel = true;
                    }
                }

                egui::ScrollArea::vertical()
                    .id_salt("library_rows_scroll")
                    .max_height(list_h)
                    .min_scrolled_height(list_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if indices.is_empty() {
                            ui.add_space(16.0);
                            ui.centered_and_justified(|ui| {
                                ui.weak(
                                    "No puzzles match. Open puzzles or click Batch Import… to populate your library.",
                                );
                            });
                        }
                        let row_h = 24.0;
                        let full_w = ui.available_width().max(760.0);
                        for (row_i, &rec_idx) in indices.iter().enumerate() {
                            let r = &self.records[rec_idx];
                            let key = r.source.key();
                            let is_sel = self.selected_key.as_deref() == Some(key.as_str());
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(full_w, row_h), Sense::click());
                            let p = ui.painter();
                            if is_sel {
                                p.rect_filled(rect, 3.0, pal.accent_bg);
                            } else if resp.hovered() {
                                p.rect_filled(rect, 3.0, pal.list_row_bg);
                            } else if row_i % 2 == 1 {
                                p.rect_filled(rect, 2.0, pal.subtle_stripe);
                            }
                            let fg = if is_sel { pal.accent_fg } else { pal.list_row_text };
                            let font = egui::FontId::proportional(12.0);
                            let mut x = rect.left() + 4.0;
                            let cy = rect.center().y;

                            let cells: [String; 11] = [
                                truncate_str(&r.name, 26),
                                r.source.kind_label().to_string(),
                                r.piece_count.to_string(),
                                r.piece_dims_summary.clone(),
                                if r.same_piece_bbox { "Yes" } else { "No" }.to_string(),
                                format!("{} ({})", format_dims(r.result_dims), r.result_voxels),
                                if r.has_empty_voxels {
                                    format!("{}", r.empty_voxels)
                                } else {
                                    "0".to_string()
                                },
                                if r.has_cage { "Yes" } else { "-" }.to_string(),
                                r.first_piece_moves
                                    .map_or_else(|| "-".to_string(), |v| v.to_string()),
                                r.total_moves
                                    .map_or_else(|| "-".to_string(), |v| v.to_string()),
                                if r.solved {
                                    r.solution_count.to_string()
                                } else {
                                    "-".to_string()
                                },
                            ];
                            for ((_, w, _), text) in cols.iter().zip(cells.iter()) {
                                p.text(
                                    egui::Pos2::new(x + 2.0, cy),
                                    egui::Align2::LEFT_CENTER,
                                    text,
                                    font.clone(),
                                    fg,
                                );
                                x += w + 4.0;
                            }
                            if resp.clicked() {
                                select_key = Some(key.clone());
                            }
                            if resp.double_clicked() {
                                open_source = Some(r.source.clone());
                            }
                            if is_sel && scroll_to_sel {
                                resp.scroll_to_me(Some(egui::Align::Center));
                            }
                        }
                    });

                if let Some(k) = select_key {
                    self.selected_key = Some(k);
                }

                // Selected details, bottom-left 3D thumbnail viewer, & footer buttons
                ui.separator();
                let selected_rec = self
                    .selected_key
                    .as_deref()
                    .and_then(|k| self.records.iter().find(|r| r.source.key() == k))
                    .cloned();

                let footer_h = 108.0;
                let thumb_sz = 104.0;
                ui.allocate_ui(Vec2::new(ui.available_width(), footer_h), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;

                        // Left: compact isometric 3D voxel thumbnail (1st solution or result)
                        let (thumb_rect, thumb_resp) =
                            ui.allocate_exact_size(Vec2::splat(thumb_sz), Sense::hover());
                        let p = ui.painter();
                        p.rect_filled(thumb_rect, 4.0, pal.bar_bg);
                        p.rect_stroke(
                            thumb_rect,
                            4.0,
                            Stroke::new(1.0, pal.border),
                            StrokeKind::Inside,
                        );
                        if let Some(ref rec) = selected_rec {
                            if let Some(ref grid) = rec.preview_grid {
                                draw_voxel_thumbnail(p, thumb_rect.shrink(5.0), grid);
                                let tip = if rec.solved {
                                    format!(
                                        "1st solution preview ({}×{}×{})",
                                        grid.max.x, grid.max.y, grid.max.z
                                    )
                                } else {
                                    format!(
                                        "Result shape preview ({}×{}×{})",
                                        grid.max.x, grid.max.y, grid.max.z
                                    )
                                };
                                thumb_resp.on_hover_text(tip);
                            } else {
                                p.text(
                                    thumb_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "Click Rescan",
                                    egui::FontId::proportional(11.0),
                                    pal.list_row_text.linear_multiply(0.55),
                                );
                                thumb_resp.on_hover_text(
                                    "No cached thumbnail yet — click Rescan to generate thumbnails for existing entries",
                                );
                            }
                        } else {
                            p.text(
                                thumb_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "Preview",
                                egui::FontId::proportional(11.0),
                                pal.list_row_text.linear_multiply(0.45),
                            );
                        }

                        // Right: details + status + action buttons
                        let right_w = ui.available_width().max(240.0);
                        ui.allocate_ui(Vec2::new(right_w, footer_h), |ui| {
                            ui.vertical(|ui| {
                                ui.allocate_ui(Vec2::new(right_w, 66.0), |ui| {
                                    if let Some(ref rec) = selected_rec {
                                        ui.horizontal(|ui| {
                                            ui.strong(truncate_str(&rec.name, 40));
                                            ui.weak("—");
                                            ui.weak(truncate_str(&rec.source.display_path(), 52));
                                            if !rec.level_str.is_empty() {
                                                ui.colored_label(
                                                    pal.info_text,
                                                    format!("Level {}", rec.level_str),
                                                );
                                            }
                                            if rec.assemblies_count > 0 {
                                                ui.weak(format!(
                                                    "({} assemblies)",
                                                    rec.assemblies_count
                                                ));
                                            }
                                        });
                                        if !rec.info_snippet.is_empty() {
                                            ui.weak(truncate_str(&rec.info_snippet, 110));
                                        }
                                    } else {
                                        ui.weak(
                                            "Select a puzzle row to inspect details or double-click to open.",
                                        );
                                    }
                                });

                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    if let Some(ref rec) = selected_rec {
                                        if ui
                                            .add(
                                                egui::Button::new("Remove entry")
                                                    .min_size(Vec2::new(100.0, 26.0)),
                                            )
                                            .on_hover_text(
                                                "Remove this reference from the local library (does not delete the file)",
                                            )
                                            .clicked()
                                        {
                                            self.remove_by_key(&rec.source.key());
                                            self.save();
                                        }
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            let can_open = selected_rec.is_some();
                                            let open_btn = egui::Button::new(
                                                RichText::new("Open Puzzle").color(Color32::WHITE),
                                            )
                                            .fill(Color32::from_rgb(24, 108, 152))
                                            .min_size(Vec2::new(104.0, 26.0));
                                            if ui
                                                .add_enabled(can_open, open_btn)
                                                .on_hover_text("Load the selected puzzle")
                                                .clicked()
                                            {
                                                if let Some(rec) = selected_rec {
                                                    open_source = Some(rec.source);
                                                }
                                            }
                                            if ui
                                                .add(
                                                    egui::Button::new("Close")
                                                        .min_size(Vec2::new(72.0, 26.0)),
                                                )
                                                .on_hover_text("Close Puzzle Library")
                                                .clicked()
                                            {
                                                close_clicked = true;
                                            }
                                        },
                                    );
                                });
                            });
                        });
                    });
                });

                if let Some(src) = open_source {
                    action = LibraryAction::Open(src);
                    close_clicked = true;
                }
            });

        *open = win_open && !close_clicked;
        action
    }
}

fn shade_rgb(c: Color32, factor: f32) -> Color32 {
    Color32::from_rgb(
        (c.r() as f32 * factor).clamp(0.0, 255.0).round() as u8,
        (c.g() as f32 * factor).clamp(0.0, 255.0).round() as u8,
        (c.b() as f32 * factor).clamp(0.0, 255.0).round() as u8,
    )
}

/// Render a crisp orthographic isometric 3D voxel thumbnail directly via `egui::Painter`
/// in exact back-to-front painter's order (no GPU context or stored image needed).
pub(crate) fn draw_voxel_thumbnail(painter: &egui::Painter, rect: Rect, grid: &VoxelGrid) {
    if grid.max.x <= 0 || grid.max.y <= 0 || grid.max.z <= 0 {
        return;
    }
    const COS30: f32 = 0.8660254;
    const SIN30: f32 = 0.48;
    const Y_SCALE: f32 = 0.95;

    let project = |fx: f32, fy: f32, fz: f32| -> (f32, f32) {
        ((fx + fz) * COS30, fy * Y_SCALE + (fx - fz) * SIN30)
    };

    // Compute exact projected 2D bounds of all occupied voxels to auto-fit & center.
    let mut min_sx = f32::INFINITY;
    let mut max_sx = f32::NEG_INFINITY;
    let mut min_sy = f32::INFINITY;
    let mut max_sy = f32::NEG_INFINITY;
    let mut any = false;
    for z in 0..grid.max.z {
        for y in 0..grid.max.y {
            for x in 0..grid.max.x {
                if grid.get(x, y, z) == 0 {
                    continue;
                }
                any = true;
                let fx = x as f32;
                let fy = y as f32;
                let fz = z as f32;
                for (dx, dy, dz) in [
                    (0.0, 0.0, 0.0),
                    (1.0, 0.0, 0.0),
                    (0.0, 1.0, 0.0),
                    (1.0, 1.0, 0.0),
                    (0.0, 0.0, 1.0),
                    (1.0, 0.0, 1.0),
                    (0.0, 1.0, 1.0),
                    (1.0, 1.0, 1.0),
                ] {
                    let (sx, sy) = project(fx + dx, fy + dy, fz + dz);
                    min_sx = min_sx.min(sx);
                    max_sx = max_sx.max(sx);
                    min_sy = min_sy.min(sy);
                    max_sy = max_sy.max(sy);
                }
            }
        }
    }
    if !any {
        return;
    }

    let span_x = (max_sx - min_sx).max(0.1);
    let span_y = (max_sy - min_sy).max(0.1);
    let scale = (rect.width() / span_x).min(rect.height() / span_y) * 0.94;
    let mid_sx = (min_sx + max_sx) * 0.5;
    let mid_sy = (min_sy + max_sy) * 0.5;
    let center = rect.center();

    let to_pos = |fx: f32, fy: f32, fz: f32| -> Pos2 {
        let (sx, sy) = project(fx, fy, fz);
        Pos2::new(
            center.x + (sx - mid_sx) * scale,
            center.y + (sy - mid_sy) * scale,
        )
    };

    let edge_stroke = Stroke::new(0.5, Color32::from_rgba_unmultiplied(0, 0, 0, 55));

    // Exact back-to-front painter's order for camera at (+X, +Y_world=-y, +Z_world=-z):
    // x ascending, y descending, z descending.
    for x in 0..grid.max.x {
        for y in (0..grid.max.y).rev() {
            for z in (0..grid.max.z).rev() {
                let v = grid.get(x, y, z);
                if v == 0 {
                    continue;
                }
                let base = if v == PREVIEW_CAGE_ID {
                    CAGE_COLOR
                } else {
                    piece_color(v)
                };
                let fx = x as f32;
                let fy = y as f32;
                let fz = z as f32;

                // Top face (y - 1)
                if y == 0 || grid.get(x, y - 1, z) == 0 {
                    let pts = vec![
                        to_pos(fx, fy, fz),
                        to_pos(fx + 1.0, fy, fz),
                        to_pos(fx + 1.0, fy, fz + 1.0),
                        to_pos(fx, fy, fz + 1.0),
                    ];
                    painter.add(egui::Shape::convex_polygon(
                        pts,
                        shade_rgb(base, 1.08),
                        edge_stroke,
                    ));
                }
                // Right face (x + 1)
                if x + 1 >= grid.max.x || grid.get(x + 1, y, z) == 0 {
                    let pts = vec![
                        to_pos(fx + 1.0, fy, fz),
                        to_pos(fx + 1.0, fy, fz + 1.0),
                        to_pos(fx + 1.0, fy + 1.0, fz + 1.0),
                        to_pos(fx + 1.0, fy + 1.0, fz),
                    ];
                    painter.add(egui::Shape::convex_polygon(
                        pts,
                        shade_rgb(base, 0.88),
                        edge_stroke,
                    ));
                }
                // Left face (z - 1)
                if z == 0 || grid.get(x, y, z - 1) == 0 {
                    let pts = vec![
                        to_pos(fx, fy, fz),
                        to_pos(fx + 1.0, fy, fz),
                        to_pos(fx + 1.0, fy + 1.0, fz),
                        to_pos(fx, fy + 1.0, fz),
                    ];
                    painter.add(egui::Shape::convex_polygon(
                        pts,
                        shade_rgb(base, 0.72),
                        edge_stroke,
                    ));
                }
            }
        }
    }
}

fn tri_combo(ui: &mut egui::Ui, id: &str, label: &str, val: &mut TriFilter) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.weak(format!("{label}:"));
        egui::ComboBox::from_id_salt(id)
            .width(54.0)
            .selected_text(val.label())
            .show_ui(ui, |ui| {
                ui.selectable_value(val, TriFilter::Any, "Any");
                ui.selectable_value(val, TriFilter::Yes, "Yes");
                ui.selectable_value(val, TriFilter::No, "No");
            });
    });
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

// ============================================================================
// Batch Importer (.puz & BurrTools .xmpuzzle) with Apply-to-All / Ask-per-File
// ============================================================================

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BatchMultiProblemPolicy {
    #[default]
    ImportAll,
    FirstOnly,
    AskPerFile,
}

#[cfg(not(target_arch = "wasm32"))]
impl BatchMultiProblemPolicy {
    pub fn label(self) -> &'static str {
        match self {
            Self::ImportAll => "Import all problems",
            Self::FirstOnly => "Import first problem only",
            Self::AskPerFile => "Ask per file",
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BatchRangePolicy {
    #[default]
    FirstSolutionOrFixed,
    FixedCounts,
    AskPerFile,
}

#[cfg(not(target_arch = "wasm32"))]
impl BatchRangePolicy {
    pub fn label(self) -> &'static str {
        match self {
            Self::FirstSolutionOrFixed => "Pieces from Solution #1 (else fixed)",
            Self::FixedCounts => "Fixed shape counts",
            Self::AskPerFile => "Ask per file",
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BatchCagePolicy {
    #[default]
    AutoDetect,
    None,
    AskPerFile,
}

#[cfg(not(target_arch = "wasm32"))]
impl BatchCagePolicy {
    pub fn label(self) -> &'static str {
        match self {
            Self::AutoDetect => "Auto-detect cage (BurrTools default)",
            Self::None => "None (all movable pieces)",
            Self::AskPerFile => "Ask per file",
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone)]
pub struct BatchImportOptions {
    pub recursive_folders: bool,
    pub skip_existing: bool,
    pub include_bt_solutions: bool,
    pub save_converted_puz: bool,
    pub multi_problem: BatchMultiProblemPolicy,
    pub range_policy: BatchRangePolicy,
    pub cage_policy: BatchCagePolicy,
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for BatchImportOptions {
    fn default() -> Self {
        Self {
            recursive_folders: true,
            skip_existing: false,
            include_bt_solutions: true,
            save_converted_puz: false,
            multi_problem: BatchMultiProblemPolicy::ImportAll,
            range_policy: BatchRangePolicy::FirstSolutionOrFixed,
            cage_policy: BatchCagePolicy::AutoDetect,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct PendingBtPrompt {
    path: PathBuf,
    doc: BurrToolsDocument,
    import_all_problems: bool,
    selected_problem: usize,
    use_solution_ranges: bool,
    cage_slot: Option<usize>,
    apply_to_all_remaining: bool,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub struct BatchImportDialog {
    pub open: bool,
    pub options: BatchImportOptions,
    pub queue: Vec<PathBuf>,
    pub cursor: usize,
    pub running: bool,
    pub imported_count: usize,
    pub skipped_count: usize,
    pub error_count: usize,
    pub last_error: Option<String>,
    pub status: Option<String>,
    pending_prompt: Option<PendingBtPrompt>,
}

#[cfg(not(target_arch = "wasm32"))]
impl BatchImportDialog {
    pub fn open_dialog(&mut self) {
        self.open = true;
        self.status = None;
        self.last_error = None;
    }

    fn collect_folder(dir: &Path, recursive: bool, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                if recursive {
                    Self::collect_folder(&p, true, out);
                }
            } else if is_supported_puzzle_file(&p) {
                out.push(p);
            }
        }
    }

    /// Process a small batch of queued files per frame so the UI stays responsive.
    pub fn tick(&mut self, library: &mut PuzzleLibrary) -> bool {
        if !self.running || self.pending_prompt.is_some() {
            return false;
        }
        let mut processed_this_frame = 0usize;
        while self.cursor < self.queue.len() && processed_this_frame < 6 {
            let path = self.queue[self.cursor].clone();
            if self.process_one_file(&path, library) {
                // Paused on interactive BurrTools prompt
                return true;
            }
            self.cursor += 1;
            processed_this_frame += 1;
        }
        if self.cursor >= self.queue.len() {
            self.running = false;
            library.save();
            self.status = Some(format!(
                "Done! Imported {} puzzle(s), skipped {}, {} error(s).",
                self.imported_count, self.skipped_count, self.error_count
            ));
        }
        true
    }

    /// Returns `true` if paused waiting for user answer on `pending_prompt`.
    fn process_one_file(&mut self, path: &Path, library: &mut PuzzleLibrary) -> bool {
        let Ok(bytes) = std::fs::read(path) else {
            self.error_count += 1;
            self.last_error = Some(format!("Could not read {}", path.display()));
            return false;
        };
        let fname = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        let lower = fname.to_ascii_lowercase();
        let is_bt = lower.ends_with(".xmpuzzle")
            || lower.ends_with(".xml")
            || is_burrtools_bytes(&bytes);

        if !is_bt {
            let src = PuzzleSource::File(path.to_path_buf());
            if self.options.skip_existing && library.contains_key(&src.key()) {
                self.skipped_count += 1;
                return false;
            }
            match parse_puz_bytes(&bytes) {
                Ok(puz) => {
                    let rec = PuzzleRecord::from_puzzle(src, fname, &puz);
                    library.upsert(rec);
                    self.imported_count += 1;
                }
                Err(err) => {
                    self.error_count += 1;
                    self.last_error = Some(format!("{fname}: {err}"));
                }
            }
            return false;
        }

        // BurrTools file
        let doc = match parse_burrtools_bytes(&bytes) {
            Ok(d) => d,
            Err(err) => {
                self.error_count += 1;
                self.last_error = Some(format!("{fname}: {err}"));
                return false;
            }
        };
        if doc.grid_type != 0 || doc.problems.is_empty() {
            self.skipped_count += 1;
            return false;
        }

        let needs_multi_ask =
            doc.problems.len() > 1 && self.options.multi_problem == BatchMultiProblemPolicy::AskPerFile;
        let needs_range_ask = doc.problems.iter().any(|p| p.has_variable_ranges())
            && self.options.range_policy == BatchRangePolicy::AskPerFile;
        let needs_cage_ask = self.options.cage_policy == BatchCagePolicy::AskPerFile
            && !cage_candidate_slots(&doc, 0).is_empty()
            && !doc.problems[0].has_variable_ranges();

        if needs_multi_ask || needs_range_ask || needs_cage_ask {
            let def_opts = BurrToolsImportOptions::default_for_problem(&doc, 0);
            self.pending_prompt = Some(PendingBtPrompt {
                path: path.to_path_buf(),
                doc,
                import_all_problems: true,
                selected_problem: 0,
                use_solution_ranges: matches!(def_opts.range_mode, RangeImportMode::FromSolution(_)),
                cage_slot: def_opts.cage_slot,
                apply_to_all_remaining: false,
            });
            return true;
        }

        self.import_bt_doc_with_options(path, &doc, library);
        false
    }

    fn import_bt_doc_with_options(
        &mut self,
        path: &Path,
        doc: &BurrToolsDocument,
        library: &mut PuzzleLibrary,
    ) {
        let prob_indices: Vec<usize> = match self.options.multi_problem {
            BatchMultiProblemPolicy::ImportAll => (0..doc.problems.len()).collect(),
            BatchMultiProblemPolicy::FirstOnly | BatchMultiProblemPolicy::AskPerFile => vec![0],
        };
        for pi in prob_indices {
            self.import_single_bt_problem(
                path,
                doc,
                pi,
                None,
                None,
                library,
            );
        }
    }

    fn import_single_bt_problem(
        &mut self,
        path: &Path,
        doc: &BurrToolsDocument,
        pi: usize,
        override_use_sol: Option<bool>,
        override_cage: Option<Option<usize>>,
        library: &mut PuzzleLibrary,
    ) {
        let mut opts = BurrToolsImportOptions::default_for_problem(doc, pi);
        opts.include_solutions = self.options.include_bt_solutions;
        let prob = &doc.problems[pi];

        if prob.has_variable_ranges() {
            let use_sol = override_use_sol.unwrap_or(match self.options.range_policy {
                BatchRangePolicy::FirstSolutionOrFixed | BatchRangePolicy::AskPerFile => {
                    !prob.solutions.is_empty()
                }
                BatchRangePolicy::FixedCounts => false,
            });
            opts.range_mode = if use_sol && !prob.solutions.is_empty() {
                RangeImportMode::FromSolution(0)
            } else {
                RangeImportMode::FixedCounts
            };
        }
        if let Some(cs) = override_cage {
            opts.cage_slot = cs;
        } else if self.options.cage_policy == BatchCagePolicy::None {
            opts.cage_slot = None;
        }

        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "puzzle".to_string());
        let display_name = if doc.problems.len() > 1 {
            let pname = prob
                .name
                .as_deref()
                .filter(|n| !n.trim().is_empty())
                .map(|n| format!(" - {n}"))
                .unwrap_or_else(|| format!(" (Problem #{})", pi + 1));
            format!("{stem}{pname}")
        } else {
            stem.clone()
        };

        let src = if self.options.save_converted_puz {
            let suffix = if doc.problems.len() > 1 {
                format!("{stem}_p{}.puz", pi + 1)
            } else {
                format!("{stem}.puz")
            };
            PuzzleSource::File(path.with_file_name(suffix))
        } else {
            PuzzleSource::BurrTools {
                path: path.to_path_buf(),
                problem_index: pi,
                cage_slot: opts.cage_slot,
                use_solution_ranges: matches!(opts.range_mode, RangeImportMode::FromSolution(_)),
            }
        };

        if self.options.skip_existing && library.contains_key(&src.key()) {
            self.skipped_count += 1;
            return;
        }

        match import_burrtools_problem(doc, &opts) {
            Ok((puz, _report)) => {
                if self.options.save_converted_puz {
                    if let PuzzleSource::File(ref out_p) = src {
                        let _ = std::fs::write(out_p, serialize_puz_bytes(&puz));
                    }
                }
                let rec = PuzzleRecord::from_puzzle(src, display_name, &puz);
                library.upsert(rec);
                self.imported_count += 1;
            }
            Err(err) => {
                self.error_count += 1;
                self.last_error = Some(format!("{display_name}: {err}"));
            }
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, library: &mut PuzzleLibrary) {
        if !self.open {
            return;
        }
        let mut win_open = self.open;
        let mut close_clicked = false;
        let running = self.running;

        egui::Window::new("Batch Import Puzzles")
            .open(&mut win_open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(480.0)
            .show(ctx, |ui| {
                let pal = UiPalette::from_ui(ui);
                ui.spacing_mut().item_spacing.y = 5.0;

                // If paused on an interactive BurrTools question, show the prompt!
                if let Some(ref mut pr) = self.pending_prompt {
                    let fname = pr
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| pr.path.display().to_string());
                    egui::Frame::NONE
                        .fill(pal.banner_info.fill)
                        .stroke(Stroke::new(1.0, pal.banner_info.stroke))
                        .corner_radius(4.0)
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            ui.colored_label(
                                pal.banner_info.text,
                                format!("Import question for: {fname}"),
                            );
                        });
                    if pr.doc.problems.len() > 1 {
                        ui.horizontal(|ui| {
                            ui.label(format!("Multiple problems ({})", pr.doc.problems.len()));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.radio_value(&mut pr.import_all_problems, false, "First only");
                                ui.radio_value(&mut pr.import_all_problems, true, "All problems");
                            });
                        });
                    }
                    let prob = &pr.doc.problems[pr.selected_problem.min(pr.doc.problems.len() - 1)];
                    if prob.has_variable_ranges() {
                        ui.horizontal(|ui| {
                            ui.label("Variable piece ranges");
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.radio_value(&mut pr.use_solution_ranges, false, "Fixed counts");
                                ui.radio_value(
                                    &mut pr.use_solution_ranges,
                                    true,
                                    "From Solution #1",
                                );
                            });
                        });
                    }
                    let candidates = cage_candidate_slots(&pr.doc, pr.selected_problem);
                    if !candidates.is_empty() && !prob.has_variable_ranges() {
                        ui.horizontal(|ui| {
                            ui.label("Immovable Cage");
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let cur_lbl = match pr.cage_slot {
                                    None => "None".to_string(),
                                    Some(cs) => format!("Piece #{}", cs + 1),
                                };
                                egui::ComboBox::from_id_salt("batch_prompt_cage")
                                    .width(160.0)
                                    .selected_text(cur_lbl)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut pr.cage_slot, None, "None");
                                        for &(slot, _) in &candidates {
                                            ui.selectable_value(
                                                &mut pr.cage_slot,
                                                Some(slot),
                                                format!("Piece #{}", slot + 1),
                                            );
                                        }
                                    });
                            });
                        });
                    }
                    checkbox_row_info(
                        ui,
                        &mut pr.apply_to_all_remaining,
                        "Do the same for all remaining imports",
                        "Apply these choices automatically to every remaining file in this batch.",
                        true,
                    );
                    ui.separator();
                    let mut do_continue = false;
                    let mut do_skip = false;
                    ui.horizontal(|ui| {
                        if ui.button("Skip file").clicked() {
                            do_skip = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let ok_btn = egui::Button::new(
                                RichText::new("Continue").color(Color32::WHITE),
                            )
                            .fill(Color32::from_rgb(24, 108, 152))
                            .min_size(Vec2::new(92.0, 26.0));
                            if ui.add(ok_btn).clicked() {
                                do_continue = true;
                            }
                        });
                    });
                    if do_continue {
                        let pr = self.pending_prompt.take().unwrap();
                        if pr.apply_to_all_remaining {
                            self.options.multi_problem = if pr.import_all_problems {
                                BatchMultiProblemPolicy::ImportAll
                            } else {
                                BatchMultiProblemPolicy::FirstOnly
                            };
                            self.options.range_policy = if pr.use_solution_ranges {
                                BatchRangePolicy::FirstSolutionOrFixed
                            } else {
                                BatchRangePolicy::FixedCounts
                            };
                            self.options.cage_policy = if pr.cage_slot.is_some() {
                                BatchCagePolicy::AutoDetect
                            } else {
                                BatchCagePolicy::None
                            };
                        }
                        let indices: Vec<usize> = if pr.import_all_problems {
                            (0..pr.doc.problems.len()).collect()
                        } else {
                            vec![pr.selected_problem]
                        };
                        for pi in indices {
                            self.import_single_bt_problem(
                                &pr.path,
                                &pr.doc,
                                pi,
                                Some(pr.use_solution_ranges),
                                Some(pr.cage_slot),
                                library,
                            );
                        }
                        self.cursor += 1;
                    } else if do_skip {
                        self.pending_prompt = None;
                        self.skipped_count += 1;
                        self.cursor += 1;
                    }
                    return;
                }

                // Normal configuration & file selection UI
                ui.add_enabled_ui(!running, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if ui
                            .button("Add Files…")
                            .on_hover_text("Select one or more .puz or BurrTools .xmpuzzle files")
                            .clicked()
                        {
                            if let Some(files) = rfd::FileDialog::new()
                                .add_filter("Puzzle files", &["puz", "puzzle", "xmpuzzle", "xml"])
                                .pick_files()
                            {
                                for f in files {
                                    if !self.queue.contains(&f) {
                                        self.queue.push(f);
                                    }
                                }
                            }
                        }
                        if ui
                            .button("Add Folder…")
                            .on_hover_text("Scan a folder for all .puz and .xmpuzzle files")
                            .clicked()
                        {
                            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                let mut found = Vec::new();
                                Self::collect_folder(&dir, self.options.recursive_folders, &mut found);
                                for f in found {
                                    if !self.queue.contains(&f) {
                                        self.queue.push(f);
                                    }
                                }
                            }
                        }
                        if ui
                            .add_enabled(!self.queue.is_empty(), egui::Button::new("Clear list"))
                            .clicked()
                        {
                            self.queue.clear();
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.strong(format!("{} file(s) queued", self.queue.len()));
                        });
                    });

                    checkbox_row_info(
                        ui,
                        &mut self.options.recursive_folders,
                        "Scan subfolders recursively",
                        "Include nested subdirectories when clicking Add Folder…",
                        true,
                    );
                    checkbox_row_info(
                        ui,
                        &mut self.options.skip_existing,
                        "Skip puzzles already in library",
                        "When unchecked, existing library entries are updated with fresh metrics.",
                        true,
                    );

                    ui.separator();
                    ui.label(RichText::new("BurrTools (.xmpuzzle) import rules").strong());
                    ui.horizontal(|ui| {
                        info_icon(ui, "What to do when a BurrTools file contains multiple problems.");
                        ui.label("Multiple problems");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            egui::ComboBox::from_id_salt("batch_bt_multi")
                                .width(220.0)
                                .selected_text(self.options.multi_problem.label())
                                .show_ui(ui, |ui| {
                                    for p in [
                                        BatchMultiProblemPolicy::ImportAll,
                                        BatchMultiProblemPolicy::FirstOnly,
                                        BatchMultiProblemPolicy::AskPerFile,
                                    ] {
                                        ui.selectable_value(&mut self.options.multi_problem, p, p.label());
                                    }
                                });
                        });
                    });
                    ui.horizontal(|ui| {
                        info_icon(ui, "What to do when a BurrTools problem uses min..max piece count ranges.");
                        ui.label("Variable ranges");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            egui::ComboBox::from_id_salt("batch_bt_range")
                                .width(220.0)
                                .selected_text(self.options.range_policy.label())
                                .show_ui(ui, |ui| {
                                    for p in [
                                        BatchRangePolicy::FirstSolutionOrFixed,
                                        BatchRangePolicy::FixedCounts,
                                        BatchRangePolicy::AskPerFile,
                                    ] {
                                        ui.selectable_value(&mut self.options.range_policy, p, p.label());
                                    }
                                });
                        });
                    });
                    ui.horizontal(|ui| {
                        info_icon(ui, "How to handle stationary frame/cage pieces detected in BurrTools files.");
                        ui.label("Immovable cage");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            egui::ComboBox::from_id_salt("batch_bt_cage")
                                .width(220.0)
                                .selected_text(self.options.cage_policy.label())
                                .show_ui(ui, |ui| {
                                    for p in [
                                        BatchCagePolicy::AutoDetect,
                                        BatchCagePolicy::None,
                                        BatchCagePolicy::AskPerFile,
                                    ] {
                                        ui.selectable_value(&mut self.options.cage_policy, p, p.label());
                                    }
                                });
                        });
                    });
                    checkbox_row_info(
                        ui,
                        &mut self.options.include_bt_solutions,
                        "Import BurrTools solutions",
                        "Include saved BurrTools assemblies and disassembly moves when indexing.",
                        true,
                    );
                    checkbox_row_info(
                        ui,
                        &mut self.options.save_converted_puz,
                        "Also save converted .puz file next to .xmpuzzle",
                        "When unchecked, indexes the .xmpuzzle directly without creating extra files on disk.",
                        true,
                    );
                });

                if running {
                    ui.add_space(6.0);
                    let frac = self.cursor as f32 / self.queue.len().max(1) as f32;
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .text(format!(
                                "Importing {} / {} ({} ok, {} skipped, {} err)",
                                self.cursor,
                                self.queue.len(),
                                self.imported_count,
                                self.skipped_count,
                                self.error_count
                            ))
                            .animate(true),
                    );
                }

                if let Some(ref msg) = self.status {
                    ui.colored_label(pal.success_text, msg);
                }
                if let Some(ref err) = self.last_error {
                    ui.colored_label(pal.warn_text, format!("Last error: {err}"));
                }

                ui.add_space(6.0);
                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if running {
                        if ui
                            .add(egui::Button::new("Cancel").min_size(Vec2::new(80.0, 28.0)))
                            .clicked()
                        {
                            self.running = false;
                            library.save();
                        }
                    } else {
                        let start_btn = egui::Button::new(
                            RichText::new("Start Import").color(Color32::WHITE),
                        )
                        .fill(Color32::from_rgb(24, 108, 152))
                        .min_size(Vec2::new(104.0, 28.0));
                        if ui
                            .add_enabled(!self.queue.is_empty(), start_btn)
                            .on_hover_text("Scan and index all queued puzzle files into the local library")
                            .clicked()
                        {
                            self.cursor = 0;
                            self.imported_count = 0;
                            self.skipped_count = 0;
                            self.error_count = 0;
                            self.last_error = None;
                            self.status = None;
                            self.running = true;
                        }
                        if ui
                            .add(egui::Button::new("Close").min_size(Vec2::new(72.0, 28.0)))
                            .clicked()
                        {
                            close_clicked = true;
                        }
                    }
                });
            });

        self.open = win_open && !close_clicked;
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn is_supported_puzzle_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "puz" | "puzzle" | "xmpuzzle" | "xml"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use puzzlesolver_core::{Int3D, PuzzleSolution, ShiftEntry};

    #[test]
    fn library_record_metrics_and_tsv_roundtrip() {
        let mut puz = Puzzle::new();
        let mut p1 = VoxelGrid::new(Int3D::new(2, 2, 6));
        for z in 0..6 {
            p1.set(0, 0, z, 1);
            p1.set(1, 0, z, 1);
            p1.set(0, 1, z, 1);
            p1.set(1, 1, z, 1);
        }
        let p2 = p1.clone();
        puz.pieces.push(p1);
        puz.pieces.push(p2);
        let mut res = VoxelGrid::new(Int3D::new(6, 6, 6));
        for x in 0..4 {
            for y in 0..4 {
                for z in 0..4 {
                    res.set(x, y, z, 1);
                }
            }
        }
        puz.result = res;
        puz.info = vec!["Classic burr".to_string()];
        let sol = PuzzleSolution::new(
            VoxelGrid::new(Int3D::new(6, 6, 6)),
            Vec::new(),
            vec![
                ShiftEntry {
                    delta: Int3D::ZERO,
                    pieces: Vec::new(),
                    camera: None,
                },
                ShiftEntry {
                    delta: Int3D::new(1, 0, 0),
                    pieces: vec![1],
                    camera: None,
                },
                ShiftEntry {
                    delta: Int3D::new(41, 0, 0),
                    pieces: vec![1],
                    camera: None,
                },
            ],
        );
        puz.solutions.push(sol);

        let rec = PuzzleRecord::from_puzzle(
            PuzzleSource::File(PathBuf::from("/tmp/test_burr.puz")),
            "test_burr.puz".to_string(),
            &puz,
        );
        assert_eq!(rec.piece_count, 2);
        assert!(rec.same_piece_bbox);
        assert_eq!(rec.piece_dims_summary, "2×2×6");
        assert_eq!(rec.result_voxels, 64);
        assert!(rec.has_empty_voxels);
        assert_eq!(rec.empty_voxels, 16);
        assert!(!rec.has_cage);
        assert_eq!(rec.first_piece_moves, Some(2));
        assert_eq!(rec.total_moves, Some(2));
        assert!(rec.preview_grid.is_some());

        let mut lib = PuzzleLibrary::default();
        lib.upsert(rec.clone());
        let tsv = lib.to_tsv_string();
        let mut lib2 = PuzzleLibrary::default();
        lib2.load_tsv_str(&tsv);
        assert_eq!(lib2.records.len(), 1);
        assert_eq!(lib2.records[0], rec);

        // Filter tests
        lib2.filter.same_bbox = TriFilter::Yes;
        lib2.filter.has_empty = TriFilter::Yes;
        lib2.filter.min_first_moves = "2".to_string();
        assert_eq!(lib2.filtered_sorted_indices().len(), 1);
        lib2.filter.has_cage = TriFilter::Yes;
        assert_eq!(lib2.filtered_sorted_indices().len(), 0);
    }
}
