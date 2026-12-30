use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use quick_xml::events::{BytesDecl, BytesEnd, BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer};

use puzzlesolver_core::{
    do_rot, is_separation_shift, offset_for_max, ConstraintColor, Int3D, PiecePlacement, Puzzle,
    PuzzleSolution, ShiftEntry, VoxelGrid, MAX_DIM, MAX_PIECES, OUT_OF_PUZ_POS,
};

use crate::cp1252::decode_cp1252;

/// Exact 24 proper rotation matrices used by BurrTools `gridType = 0` (brick/cube).
/// Ordered as `Bases[f] * Rx^s` where `r = 4 * f + s`,
/// `Rx = [[1,0,0],[0,0,-1],[0,1,0]]`, and
/// `Bases = [I, Ry(-90), Ry(180), Ry(+90), Rz(+90), Rz(-90)]`.
pub const BT_ROT_MATRICES: [[[i16; 3]; 3]; 24] = [
    // f = 0: I
    [[1, 0, 0], [0, 1, 0], [0, 0, 1]],
    [[1, 0, 0], [0, 0, -1], [0, 1, 0]],
    [[1, 0, 0], [0, -1, 0], [0, 0, -1]],
    [[1, 0, 0], [0, 0, 1], [0, -1, 0]],
    // f = 1: Ry(-90)
    [[0, 0, -1], [0, 1, 0], [1, 0, 0]],
    [[0, -1, 0], [0, 0, -1], [1, 0, 0]],
    [[0, 0, 1], [0, -1, 0], [1, 0, 0]],
    [[0, 1, 0], [0, 0, 1], [1, 0, 0]],
    // f = 2: Ry(180)
    [[-1, 0, 0], [0, 1, 0], [0, 0, -1]],
    [[-1, 0, 0], [0, 0, -1], [0, -1, 0]],
    [[-1, 0, 0], [0, -1, 0], [0, 0, 1]],
    [[-1, 0, 0], [0, 0, 1], [0, 1, 0]],
    // f = 3: Ry(+90)
    [[0, 0, 1], [0, 1, 0], [-1, 0, 0]],
    [[0, 1, 0], [0, 0, -1], [-1, 0, 0]],
    [[0, 0, -1], [0, -1, 0], [-1, 0, 0]],
    [[0, -1, 0], [0, 0, 1], [-1, 0, 0]],
    // f = 4: Rz(+90)
    [[0, -1, 0], [1, 0, 0], [0, 0, 1]],
    [[0, 0, 1], [1, 0, 0], [0, 1, 0]],
    [[0, 1, 0], [1, 0, 0], [0, 0, -1]],
    [[0, 0, -1], [1, 0, 0], [0, -1, 0]],
    // f = 5: Rz(-90)
    [[0, 1, 0], [-1, 0, 0], [0, 0, 1]],
    [[0, 0, -1], [-1, 0, 0], [0, 1, 0]],
    [[0, -1, 0], [-1, 0, 0], [0, 0, -1]],
    [[0, 0, 1], [-1, 0, 0], [0, -1, 0]],
];

/// Bijection mapping BurrTools rotation index (`0..24`) to PuzzleSolver3D `do_rot` index (`0..24`).
pub const BT_TO_PS_ROT: [u8; 24] = [
    0, 4, 8, 12, 22, 5, 18, 15, 10, 6, 2, 14, 16, 7, 20, 13, 1, 17, 11, 23, 3, 21, 9, 19,
];

/// Inverse bijection mapping PuzzleSolver3D `do_rot` index (`0..24`) to BurrTools rotation index (`0..24`).
pub const PS_TO_BT_ROT: [u8; 24] = [
    0, 16, 10, 20, 1, 5, 9, 13, 2, 22, 8, 18, 3, 15, 11, 7, 12, 17, 6, 23, 14, 21, 4, 19,
];

const BT_EXIT_THRESHOLD: i32 = 1000;
const BT_EXIT_MAGNITUDE: i32 = 30_000;

/// Human-readable name for a BurrTools `gridType` integer.
pub fn grid_type_name(grid_type: u8) -> &'static str {
    match grid_type {
        0 => "Brick / Cube",
        1 => "Triangular prism",
        2 => "Spheres",
        3 => "Rhombic",
        4 => "Tetrahedral-octahedral",
        _ => "Unknown",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompatibilityKind {
    /// Feature was converted using an adapted equivalent in the target format.
    Adapted,
    /// Feature is not supported in the target format and was omitted.
    Omitted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatibilityNote {
    pub kind: CompatibilityKind,
    pub feature: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConversionReport {
    pub summary: Vec<String>,
    pub notes: Vec<CompatibilityNote>,
}

impl ConversionReport {
    pub fn push_summary(&mut self, msg: impl Into<String>) {
        self.summary.push(msg.into());
    }

    pub fn push_adapted(&mut self, feature: impl Into<String>, detail: impl Into<String>) {
        self.notes.push(CompatibilityNote {
            kind: CompatibilityKind::Adapted,
            feature: feature.into(),
            detail: detail.into(),
        });
    }

    pub fn push_omitted(&mut self, feature: impl Into<String>, detail: impl Into<String>) {
        self.notes.push(CompatibilityNote {
            kind: CompatibilityKind::Omitted,
            feature: feature.into(),
            detail: detail.into(),
        });
    }

    pub fn has_omissions(&self) -> bool {
        self.notes
            .iter()
            .any(|n| n.kind == CompatibilityKind::Omitted)
    }

    pub fn omitted(&self) -> impl Iterator<Item = &CompatibilityNote> {
        self.notes
            .iter()
            .filter(|n| n.kind == CompatibilityKind::Omitted)
    }

    pub fn adapted(&self) -> impl Iterator<Item = &CompatibilityNote> {
        self.notes
            .iter()
            .filter(|n| n.kind == CompatibilityKind::Adapted)
    }
}

#[derive(Debug)]
pub enum BurrToolsError {
    Io(io::Error),
    Xml(String),
    UnsupportedGridType { grid_type: u8, name: &'static str },
    NoProblems,
    InvalidProblemIndex(usize),
    MissingResult(usize),
    InvalidShapeRef(usize),
    EmptyShape(String),
    DimensionLimitExceeded { label: String, dims: Int3D },
    TooManyPieces { count: usize },
    InvalidData(String),
}

impl fmt::Display for BurrToolsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BurrToolsError::Io(e) => write!(f, "I/O error: {e}"),
            BurrToolsError::Xml(msg) => write!(f, "XML error: {msg}"),
            BurrToolsError::UnsupportedGridType { grid_type, name } => write!(
                f,
                "Unsupported BurrTools grid type {grid_type} ({name}). PuzzleSolver3D only supports Brick / Cube grids (type 0)."
            ),
            BurrToolsError::NoProblems => {
                write!(f, "BurrTools file contains no <problem> definitions.")
            }
            BurrToolsError::InvalidProblemIndex(i) => {
                write!(f, "Problem index {i} is out of range.")
            }
            BurrToolsError::MissingResult(i) => {
                write!(f, "Problem {} does not define a <result> shape.", i + 1)
            }
            BurrToolsError::InvalidShapeRef(id) => {
                write!(f, "Shape reference id={id} does not exist.")
            }
            BurrToolsError::EmptyShape(label) => {
                write!(f, "{label} shape is empty.")
            }
            BurrToolsError::DimensionLimitExceeded { label, dims } => write!(
                f,
                "{label} dimensions ({}x{}x{}) exceed PuzzleSolver3D limit of {MAX_DIM} per axis.",
                dims.x, dims.y, dims.z
            ),
            BurrToolsError::TooManyPieces { count } => write!(
                f,
                "Puzzle has {count} pieces, exceeding PuzzleSolver3D limit of {MAX_PIECES}."
            ),
            BurrToolsError::InvalidData(msg) => write!(f, "Invalid BurrTools data: {msg}"),
        }
    }
}

impl std::error::Error for BurrToolsError {}

impl From<io::Error> for BurrToolsError {
    fn from(value: io::Error) -> Self {
        BurrToolsError::Io(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BtColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BtVoxel {
    /// 0 = empty (`_`), 1 = fixed (`#`), 2 = variable (`+`).
    pub state: u8,
    /// 0 = default/uncolored, 1+ = 1-based color index into `colors`.
    pub color: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BtVoxelShape {
    pub dims: Int3D,
    pub name: Option<String>,
    pub weight: u32,
    pub shape_type: u8,
    /// X-fastest flat voxel list: `x + dims.x * (y + dims.y * z)`.
    pub voxels: Vec<BtVoxel>,
}

impl BtVoxelShape {
    pub fn get(&self, x: i16, y: i16, z: i16) -> BtVoxel {
        let idx = offset_for_max(self.dims, Int3D::new(x, y, z));
        self.voxels[idx]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BtProblemShape {
    pub id: usize,
    pub count: Option<usize>,
    pub min: Option<usize>,
    pub max: Option<usize>,
    pub group: u32,
}

impl BtProblemShape {
    pub fn is_variable_range(&self) -> bool {
        matches!((self.min, self.max), (Some(mn), Some(mx)) if mn != mx)
    }

    pub fn effective_max_count(&self) -> usize {
        if let Some(c) = self.count {
            c
        } else if let Some(mx) = self.max {
            mx
        } else {
            self.min.unwrap_or(1)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BtColorPair {
    pub piece: u16,
    pub result: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BtPlacement {
    pub dx: i16,
    pub dy: i16,
    pub dz: i16,
    pub rot: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BtSepState {
    pub dx: Vec<i32>,
    pub dy: Vec<i32>,
    pub dz: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BtSeparation {
    pub sep_type: Option<String>,
    /// 0-based indices into the problem's expanded piece slots.
    pub pieces: Vec<usize>,
    pub states: Vec<BtSepState>,
    pub removed: Option<Box<BtSeparation>>,
    pub left: Option<Box<BtSeparation>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BtSolution {
    pub asm_num: Option<u64>,
    pub sol_num: Option<u64>,
    /// One entry per expanded problem shape slot (`None` = `'x'` unused piece).
    pub assembly: Vec<Option<BtPlacement>>,
    pub separation: Option<BtSeparation>,
    pub separation_info: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BtProblem {
    pub name: Option<String>,
    pub state: Option<u32>,
    pub assemblies: Option<u64>,
    pub solutions_count: Option<u64>,
    pub time_secs: Option<u64>,
    pub shapes: Vec<BtProblemShape>,
    pub result_id: Option<usize>,
    pub bitmap: Vec<BtColorPair>,
    pub solutions: Vec<BtSolution>,
    pub has_assembler: bool,
}

impl BtProblem {
    pub fn has_variable_ranges(&self) -> bool {
        self.shapes.iter().any(BtProblemShape::is_variable_range)
    }

    /// Expanded shape ID per BurrTools slot index (0-based).
    pub fn expanded_slot_shape_ids(&self) -> Vec<usize> {
        let mut slots = Vec::new();
        for s in &self.shapes {
            let cnt = s.effective_max_count();
            for _ in 0..cnt {
                slots.push(s.id);
            }
        }
        slots
    }

    /// Expanded disassembly group ID per BurrTools slot index (0-based).
    pub fn expanded_slot_groups(&self) -> Vec<u32> {
        let mut slots = Vec::new();
        for s in &self.shapes {
            let cnt = s.effective_max_count();
            for _ in 0..cnt {
                slots.push(s.group);
            }
        }
        slots
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BurrToolsDocument {
    pub version: u32,
    pub grid_type: u8,
    pub colors: Vec<BtColor>,
    pub shapes: Vec<BtVoxelShape>,
    pub problems: Vec<BtProblem>,
    pub comment: Option<String>,
    pub comment_popup: bool,
    pub was_compressed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeImportMode {
    /// Import the exact subset of pieces placed in `problem.solutions[index]`.
    FromSolution(usize),
    /// Import fixed counts (`count`, or `max` for variable ranges), capped at `MAX_PIECES`.
    FixedCounts,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BurrToolsImportOptions {
    pub problem_index: usize,
    pub include_solutions: bool,
    pub range_mode: RangeImportMode,
    /// Optional 0-based expanded problem slot to import as PuzzleSolver3D's fixed immovable `Cage`.
    pub cage_slot: Option<usize>,
}

impl Default for BurrToolsImportOptions {
    fn default() -> Self {
        Self {
            problem_index: 0,
            include_solutions: true,
            range_mode: RangeImportMode::FixedCounts,
            cage_slot: None,
        }
    }
}

impl BurrToolsImportOptions {
    pub fn default_for_problem(doc: &BurrToolsDocument, problem_index: usize) -> Self {
        let range_mode = doc
            .problems
            .get(problem_index)
            .filter(|p| p.has_variable_ranges() && !p.solutions.is_empty())
            .map(|_| RangeImportMode::FromSolution(0))
            .unwrap_or(RangeImportMode::FixedCounts);
        let cage_slot = if matches!(range_mode, RangeImportMode::FromSolution(_)) {
            None
        } else {
            detect_cage_slot(doc, problem_index)
        };
        Self {
            problem_index,
            include_solutions: true,
            range_mode,
            cage_slot,
        }
    }
}

/// Returns `(slot_idx, shape_id)` for every non-empty single-copy (`count == 1`) shape in `problem_index`
/// that can be imported as PuzzleSolver3D's fixed immovable `Cage`.
pub fn cage_candidate_slots(doc: &BurrToolsDocument, problem_index: usize) -> Vec<(usize, usize)> {
    let Some(prob) = doc.problems.get(problem_index) else {
        return Vec::new();
    };
    if doc.grid_type != 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut slot_idx = 0usize;
    for ps in &prob.shapes {
        let cnt = ps.effective_max_count();
        if !ps.is_variable_range() && cnt == 1 {
            if let Some(sh) = doc.shapes.get(ps.id) {
                if sh.voxels.iter().any(|v| v.state == 1) {
                    out.push((slot_idx, ps.id));
                }
            }
        }
        slot_idx += cnt;
    }
    out
}

/// Auto-detect a single-copy BurrTools piece that represents a fixed box/frame/cage.
pub fn detect_cage_slot(doc: &BurrToolsDocument, problem_index: usize) -> Option<usize> {
    if doc.grid_type != 0 {
        return None;
    }
    let prob = doc.problems.get(problem_index)?;
    let res_id = prob.result_id?;
    let res_shape = doc.shapes.get(res_id)?;
    let total_slots = prob.expanded_slot_shape_ids().len();
    if total_slots < 2 {
        return None;
    }

    let candidates = cage_candidate_slots(doc, problem_index);

    // Priority 1: matching result dimensions (or weight > 1) and named cage/box/frame.
    for &(slot_idx, shape_id) in &candidates {
        let sh = &doc.shapes[shape_id];
        let matches_dims_or_weight = sh.dims == res_shape.dims || sh.weight > 1;
        if matches_dims_or_weight {
            if let Some(name) = sh.name.as_deref() {
                let lower = name.to_ascii_lowercase();
                if lower.contains("cage") || lower.contains("box") || lower.contains("frame") {
                    return Some(slot_idx);
                }
            }
        }
    }

    // Priority 2: heavy shape (weight > 1) with full result dimensions.
    for &(slot_idx, shape_id) in &candidates {
        let sh = &doc.shapes[shape_id];
        if sh.weight > 1 && sh.dims == res_shape.dims {
            return Some(slot_idx);
        }
    }

    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BurrToolsExportOptions {
    pub compress: bool,
    pub include_solutions: bool,
    pub include_disassembly: bool,
    pub deduplicate_pieces: bool,
    pub problem_name: String,
}

impl Default for BurrToolsExportOptions {
    fn default() -> Self {
        Self {
            compress: true,
            include_solutions: true,
            include_disassembly: true,
            deduplicate_pieces: true,
            problem_name: "Problem".to_string(),
        }
    }
}

/// Fast check whether `bytes` looks like a BurrTools `.xmpuzzle` file (gzipped or plain XML).
pub fn is_burrtools_bytes(bytes: &[u8]) -> bool {
    if bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b {
        let mut dec = GzDecoder::new(bytes);
        let mut head = [0u8; 256];
        if let Ok(n) = dec.read(&mut head) {
            let s = String::from_utf8_lossy(&head[..n]);
            return s.contains("<puzzle");
        }
        return false;
    }
    let len = bytes.len().min(512);
    let s = String::from_utf8_lossy(&bytes[..len]);
    let trimmed = s.trim_start();
    (trimmed.starts_with("<?xml") || trimmed.starts_with("<puzzle")) && s.contains("<puzzle")
}

/// Parse a BurrTools `.xmpuzzle` file from disk.
pub fn parse_burrtools_file(path: impl AsRef<Path>) -> Result<BurrToolsDocument, BurrToolsError> {
    let bytes = fs::read(path)?;
    parse_burrtools_bytes(&bytes)
}

/// Parse a BurrTools `.xmpuzzle` file from raw bytes (auto-detects gzip and UTF-8 / CP1252).
pub fn parse_burrtools_bytes(bytes: &[u8]) -> Result<BurrToolsDocument, BurrToolsError> {
    let (xml_bytes, was_compressed) = if bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b {
        let mut dec = GzDecoder::new(bytes);
        let mut out = Vec::new();
        dec.read_to_end(&mut out)
            .map_err(|e| BurrToolsError::InvalidData(format!("gzip decompression failed: {e}")))?;
        (out, true)
    } else {
        (bytes.to_vec(), false)
    };

    let xml_str = match std::str::from_utf8(&xml_bytes) {
        Ok(s) => s.to_string(),
        Err(_) => decode_cp1252(&xml_bytes),
    };

    parse_burrtools_xml(&xml_str, was_compressed)
}

fn attr_str(e: &BytesStart<'_>, name: &[u8]) -> Result<Option<String>, BurrToolsError> {
    for attr in e.attributes() {
        let attr = attr.map_err(|err| BurrToolsError::Xml(err.to_string()))?;
        if attr.key.as_ref() == name {
            let val = attr
                .normalized_value(quick_xml::XmlVersion::Explicit1_0)
                .map_err(|err| BurrToolsError::Xml(err.to_string()))?;
            return Ok(Some(val.into_owned()));
        }
    }
    Ok(None)
}

fn parse_attr_usize(e: &BytesStart<'_>, name: &[u8]) -> Result<Option<usize>, BurrToolsError> {
    match attr_str(e, name)? {
        Some(s) => s
            .trim()
            .parse::<usize>()
            .map(Some)
            .map_err(|_| BurrToolsError::InvalidData(format!("invalid integer '{s}'"))),
        None => Ok(None),
    }
}

fn parse_attr_u64(e: &BytesStart<'_>, name: &[u8]) -> Result<Option<u64>, BurrToolsError> {
    match attr_str(e, name)? {
        Some(s) => s
            .trim()
            .parse::<u64>()
            .map(Some)
            .map_err(|_| BurrToolsError::InvalidData(format!("invalid integer '{s}'"))),
        None => Ok(None),
    }
}

fn parse_attr_u32(e: &BytesStart<'_>, name: &[u8]) -> Result<Option<u32>, BurrToolsError> {
    match attr_str(e, name)? {
        Some(s) => s
            .trim()
            .parse::<u32>()
            .map(Some)
            .map_err(|_| BurrToolsError::InvalidData(format!("invalid integer '{s}'"))),
        None => Ok(None),
    }
}

fn parse_attr_u8(e: &BytesStart<'_>, name: &[u8]) -> Result<Option<u8>, BurrToolsError> {
    match attr_str(e, name)? {
        Some(s) => s
            .trim()
            .parse::<u8>()
            .map(Some)
            .map_err(|_| BurrToolsError::InvalidData(format!("invalid integer '{s}'"))),
        None => Ok(None),
    }
}

fn parse_attr_i16(e: &BytesStart<'_>, name: &[u8]) -> Result<Option<i16>, BurrToolsError> {
    match attr_str(e, name)? {
        Some(s) => s
            .trim()
            .parse::<i16>()
            .map(Some)
            .map_err(|_| BurrToolsError::InvalidData(format!("invalid integer '{s}'"))),
        None => Ok(None),
    }
}

/// Tokenize a BurrTools voxel string (`_`, `#`, `+` with optional trailing decimal color index).
fn parse_voxel_tokens(text: &str, expected: usize) -> Result<Vec<BtVoxel>, BurrToolsError> {
    let mut out = Vec::with_capacity(expected);
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        let state = match ch {
            '_' => 0u8,
            '#' => 1u8,
            '+' => 2u8,
            c if c.is_ascii_whitespace() => continue,
            other => {
                return Err(BurrToolsError::InvalidData(format!(
                    "unexpected voxel character '{other}'"
                )));
            }
        };
        let mut color = 0u32;
        while let Some(&d) = chars.peek() {
            if let Some(dig) = d.to_digit(10) {
                color = color.saturating_mul(10).saturating_add(dig);
                chars.next();
            } else {
                break;
            }
        }
        out.push(BtVoxel {
            state,
            color: color.min(u16::MAX as u32) as u16,
        });
    }
    if out.len() != expected {
        return Err(BurrToolsError::InvalidData(format!(
            "voxel count mismatch: expected {expected}, found {}",
            out.len()
        )));
    }
    Ok(out)
}

fn parse_i32_list(text: &str) -> Result<Vec<i32>, BurrToolsError> {
    let mut out = Vec::new();
    for tok in text.split_ascii_whitespace() {
        let v = tok
            .parse::<i32>()
            .map_err(|_| BurrToolsError::InvalidData(format!("invalid i32 token '{tok}'")))?;
        out.push(v);
    }
    Ok(out)
}

fn parse_usize_list(text: &str) -> Result<Vec<usize>, BurrToolsError> {
    let mut out = Vec::new();
    for tok in text.split_ascii_whitespace() {
        let v = tok
            .parse::<usize>()
            .map_err(|_| BurrToolsError::InvalidData(format!("invalid usize token '{tok}'")))?;
        out.push(v);
    }
    Ok(out)
}

fn parse_assembly(text: &str) -> Result<Vec<Option<BtPlacement>>, BurrToolsError> {
    let toks: Vec<&str> = text.split_ascii_whitespace().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if toks[i] == "x" || toks[i] == "X" {
            out.push(None);
            i += 1;
        } else {
            if i + 4 > toks.len() {
                return Err(BurrToolsError::InvalidData(
                    "truncated assembly placement tuple".to_string(),
                ));
            }
            let parse_i = |s: &str| {
                s.parse::<i16>()
                    .map_err(|_| BurrToolsError::InvalidData(format!("invalid assembly int '{s}'")))
            };
            let dx = parse_i(toks[i])?;
            let dy = parse_i(toks[i + 1])?;
            let dz = parse_i(toks[i + 2])?;
            let rot = toks[i + 3]
                .parse::<u8>()
                .map_err(|_| BurrToolsError::InvalidData(format!("invalid rot '{}'", toks[i + 3])))?;
            out.push(Some(BtPlacement { dx, dy, dz, rot }));
            i += 4;
        }
    }
    Ok(out)
}

fn parse_sep_state(reader: &mut Reader<&[u8]>) -> Result<BtSepState, BurrToolsError> {
    let mut dx = Vec::new();
    let mut dy = Vec::new();
    let mut dz = Vec::new();
    let mut current_tag: Option<Vec<u8>> = None;
    let mut text_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                current_tag = Some(e.name().as_ref().to_vec());
                text_buf.clear();
            }
            Ok(Event::Text(t)) => {
                if current_tag.is_some() {
                    text_buf.push_str(
                        &t.decode()
                            .map_err(|err| BurrToolsError::Xml(err.to_string()))?,
                    );
                }
            }
            Ok(Event::End(e)) => {
                let name = e.name();
                match name.as_ref() {
                    b"dx" => dx = parse_i32_list(&text_buf)?,
                    b"dy" => dy = parse_i32_list(&text_buf)?,
                    b"dz" => dz = parse_i32_list(&text_buf)?,
                    b"state" => return Ok(BtSepState { dx, dy, dz }),
                    _ => {}
                }
                current_tag = None;
                text_buf.clear();
            }
            Ok(Event::Eof) => {
                return Err(BurrToolsError::Xml(
                    "unexpected EOF inside <state>".to_string(),
                ));
            }
            Err(e) => return Err(BurrToolsError::Xml(e.to_string())),
            _ => {}
        }
    }
}

fn parse_separation(
    reader: &mut Reader<&[u8]>,
    sep_type: Option<String>,
) -> Result<BtSeparation, BurrToolsError> {
    let mut pieces = Vec::new();
    let mut states = Vec::new();
    let mut removed = None;
    let mut left = None;
    let mut in_pieces = false;
    let mut text_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match e.name().as_ref() {
                b"pieces" => {
                    in_pieces = true;
                    text_buf.clear();
                }
                b"state" => {
                    states.push(parse_sep_state(reader)?);
                }
                b"separation" => {
                    let child_type = attr_str(&e, b"type")?;
                    let child = parse_separation(reader, child_type)?;
                    if child.sep_type.as_deref() == Some("removed") {
                        removed = Some(Box::new(child));
                    } else {
                        left = Some(Box::new(child));
                    }
                }
                _ => {}
            },
            Ok(Event::Text(t)) => {
                if in_pieces {
                    text_buf.push_str(
                        &t.decode()
                            .map_err(|err| BurrToolsError::Xml(err.to_string()))?,
                    );
                }
            }
            Ok(Event::End(e)) => match e.name().as_ref() {
                b"pieces" => {
                    pieces = parse_usize_list(&text_buf)?;
                    in_pieces = false;
                    text_buf.clear();
                }
                b"separation" => {
                    return Ok(BtSeparation {
                        sep_type,
                        pieces,
                        states,
                        removed,
                        left,
                    });
                }
                _ => {}
            },
            Ok(Event::Eof) => {
                return Err(BurrToolsError::Xml(
                    "unexpected EOF inside <separation>".to_string(),
                ));
            }
            Err(e) => return Err(BurrToolsError::Xml(e.to_string())),
            _ => {}
        }
    }
}

fn parse_burrtools_xml(xml: &str, was_compressed: bool) -> Result<BurrToolsDocument, BurrToolsError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut version = 2u32;
    let mut grid_type = 0u8;
    let mut colors = Vec::new();
    let mut shapes = Vec::new();
    let mut problems = Vec::new();
    let mut comment: Option<String> = None;
    let mut comment_popup = false;
    let mut saw_puzzle_root = false;

    let mut in_shapes = false;
    let mut in_problems = false;
    let mut in_comment = false;

    let mut cur_voxel: Option<(Int3D, Option<String>, u32, u8, String)> = None;
    let mut cur_problem: Option<BtProblem> = None;
    let mut cur_solution: Option<BtSolution> = None;
    let mut cur_sol_text_tag: Option<Vec<u8>> = None;
    let mut text_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name_bytes = e.name().as_ref().to_vec();
                match name_bytes.as_slice() {
                    b"puzzle" => {
                        saw_puzzle_root = true;
                        if let Some(v) = parse_attr_u32(&e, b"version")? {
                            version = v;
                        }
                    }
                    b"gridType" => {
                        if let Some(t) = parse_attr_u8(&e, b"type")? {
                            grid_type = t;
                        }
                    }
                    b"shapes" => {
                        if cur_problem.is_none() {
                            in_shapes = true;
                        }
                    }
                    b"voxel" if in_shapes && cur_problem.is_none() => {
                        let x = parse_attr_i16(&e, b"x")?.unwrap_or(0);
                        let y = parse_attr_i16(&e, b"y")?.unwrap_or(0);
                        let z = parse_attr_i16(&e, b"z")?.unwrap_or(0);
                        let name = attr_str(&e, b"name")?;
                        let weight = parse_attr_u32(&e, b"weight")?.unwrap_or(1);
                        let shape_type = parse_attr_u8(&e, b"type")?.unwrap_or(0);
                        cur_voxel = Some((Int3D::new(x, y, z), name, weight, shape_type, String::new()));
                    }
                    b"problems" => {
                        in_problems = true;
                    }
                    b"problem" if in_problems => {
                        cur_problem = Some(BtProblem {
                            name: attr_str(&e, b"name")?,
                            state: parse_attr_u32(&e, b"state")?,
                            assemblies: parse_attr_u64(&e, b"assemblies")?,
                            solutions_count: parse_attr_u64(&e, b"solutions")?,
                            time_secs: parse_attr_u64(&e, b"time")?,
                            shapes: Vec::new(),
                            result_id: None,
                            bitmap: Vec::new(),
                            solutions: Vec::new(),
                            has_assembler: false,
                        });
                    }
                    b"assembler" => {
                        if let Some(prob) = cur_problem.as_mut() {
                            prob.has_assembler = true;
                        }
                    }
                    b"solution" if cur_problem.is_some() => {
                        cur_solution = Some(BtSolution {
                            asm_num: parse_attr_u64(&e, b"asmNum")?,
                            sol_num: parse_attr_u64(&e, b"solNum")?,
                            assembly: Vec::new(),
                            separation: None,
                            separation_info: None,
                        });
                    }
                    b"assembly" | b"separationInfo" if cur_solution.is_some() => {
                        cur_sol_text_tag = Some(name_bytes);
                        text_buf.clear();
                    }
                    b"separation" if cur_solution.is_some() => {
                        let sep_type = attr_str(&e, b"type")?;
                        let sep = parse_separation(&mut reader, sep_type)?;
                        if let Some(sol) = cur_solution.as_mut() {
                            sol.separation = Some(sep);
                        }
                    }
                    b"comment" => {
                        in_comment = true;
                        comment_popup = attr_str(&e, b"popup")?.is_some();
                        text_buf.clear();
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => match e.name().as_ref() {
                b"puzzle" => {
                    saw_puzzle_root = true;
                    if let Some(v) = parse_attr_u32(&e, b"version")? {
                        version = v;
                    }
                }
                b"gridType" => {
                    if let Some(t) = parse_attr_u8(&e, b"type")? {
                        grid_type = t;
                    }
                }
                b"color" => {
                    let r = parse_attr_u8(&e, b"red")?.unwrap_or(0);
                    let g = parse_attr_u8(&e, b"green")?.unwrap_or(0);
                    let b = parse_attr_u8(&e, b"blue")?.unwrap_or(0);
                    colors.push(BtColor { r, g, b });
                }
                b"shape" => {
                    if let Some(prob) = cur_problem.as_mut() {
                        if let Some(id) = parse_attr_usize(&e, b"id")? {
                            prob.shapes.push(BtProblemShape {
                                id,
                                count: parse_attr_usize(&e, b"count")?,
                                min: parse_attr_usize(&e, b"min")?,
                                max: parse_attr_usize(&e, b"max")?,
                                group: parse_attr_u32(&e, b"group")?.unwrap_or(0),
                            });
                        }
                    }
                }
                b"result" => {
                    if let Some(prob) = cur_problem.as_mut() {
                        prob.result_id = parse_attr_usize(&e, b"id")?;
                    }
                }
                b"pair" => {
                    if let Some(prob) = cur_problem.as_mut() {
                        let piece = parse_attr_usize(&e, b"piece")?.unwrap_or(0) as u16;
                        let result = parse_attr_usize(&e, b"result")?.unwrap_or(0) as u16;
                        prob.bitmap.push(BtColorPair { piece, result });
                    }
                }
                b"assembler" => {
                    if let Some(prob) = cur_problem.as_mut() {
                        prob.has_assembler = true;
                    }
                }
                b"voxel" if in_shapes && cur_problem.is_none() => {
                    let x = parse_attr_i16(&e, b"x")?.unwrap_or(0);
                    let y = parse_attr_i16(&e, b"y")?.unwrap_or(0);
                    let z = parse_attr_i16(&e, b"z")?.unwrap_or(0);
                    let expected = VoxelGrid::calc_size(Int3D::new(x, y, z));
                    let voxels = parse_voxel_tokens("", expected)?;
                    shapes.push(BtVoxelShape {
                        dims: Int3D::new(x, y, z),
                        name: attr_str(&e, b"name")?,
                        weight: parse_attr_u32(&e, b"weight")?.unwrap_or(1),
                        shape_type: parse_attr_u8(&e, b"type")?.unwrap_or(0),
                        voxels,
                    });
                }
                b"comment" => {
                    comment_popup = attr_str(&e, b"popup")?.is_some();
                }
                _ => {}
            },
            Ok(Event::Text(t)) => {
                let s = t
                    .decode()
                    .map_err(|err| BurrToolsError::Xml(err.to_string()))?;
                if let Some(ref mut v) = cur_voxel {
                    v.4.push_str(&s);
                } else if cur_sol_text_tag.is_some() || in_comment {
                    text_buf.push_str(&s);
                }
            }
            Ok(Event::GeneralRef(g)) => {
                let decoded = match g.resolve_char_ref() {
                    Ok(Some(ch)) => ch.to_string(),
                    Ok(None) => match g.decode() {
                        Ok(name) => match name.as_ref() {
                            "amp" => "&".to_string(),
                            "lt" => "<".to_string(),
                            "gt" => ">".to_string(),
                            "quot" => "\"".to_string(),
                            "apos" => "'".to_string(),
                            _ => String::new(),
                        },
                        Err(_) => String::new(),
                    },
                    Err(_) => String::new(),
                };
                if let Some(ref mut v) = cur_voxel {
                    v.4.push_str(&decoded);
                } else if cur_sol_text_tag.is_some() || in_comment {
                    text_buf.push_str(&decoded);
                }
            }
            Ok(Event::End(e)) => match e.name().as_ref() {
                b"voxel" => {
                    if let Some((dims, name, weight, shape_type, buf)) = cur_voxel.take() {
                        let expected = VoxelGrid::calc_size(dims);
                        let voxels = parse_voxel_tokens(&buf, expected)?;
                        shapes.push(BtVoxelShape {
                            dims,
                            name,
                            weight,
                            shape_type,
                            voxels,
                        });
                    }
                }
                b"shapes" => {
                    if cur_problem.is_none() {
                        in_shapes = false;
                    }
                }
                b"assembly" => {
                    if cur_sol_text_tag.as_deref() == Some(b"assembly") {
                        if let Some(sol) = cur_solution.as_mut() {
                            sol.assembly = parse_assembly(&text_buf)?;
                        }
                        cur_sol_text_tag = None;
                        text_buf.clear();
                    }
                }
                b"separationInfo" => {
                    if cur_sol_text_tag.as_deref() == Some(b"separationInfo") {
                        if let Some(sol) = cur_solution.as_mut() {
                            let s = text_buf.trim();
                            if !s.is_empty() {
                                sol.separation_info = Some(s.to_string());
                            }
                        }
                        cur_sol_text_tag = None;
                        text_buf.clear();
                    }
                }
                b"solution" => {
                    if let (Some(prob), Some(sol)) = (cur_problem.as_mut(), cur_solution.take()) {
                        prob.solutions.push(sol);
                    }
                }
                b"problem" => {
                    if let Some(prob) = cur_problem.take() {
                        problems.push(prob);
                    }
                }
                b"problems" => {
                    in_problems = false;
                }
                b"comment" if in_comment => {
                    if !text_buf.is_empty() {
                        comment = Some(text_buf.clone());
                    }
                    in_comment = false;
                    text_buf.clear();
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => return Err(BurrToolsError::Xml(e.to_string())),
            _ => {}
        }
    }

    if !saw_puzzle_root {
        return Err(BurrToolsError::InvalidData(
            "missing root <puzzle> element".to_string(),
        ));
    }

    Ok(BurrToolsDocument {
        version,
        grid_type,
        colors,
        shapes,
        problems,
        comment,
        comment_popup,
        was_compressed,
    })
}

#[inline]
fn apply_mat(m: [[i16; 3]; 3], p: Int3D) -> Int3D {
    Int3D::new(
        m[0][0] * p.x + m[0][1] * p.y + m[0][2] * p.z,
        m[1][0] * p.x + m[1][1] * p.y + m[1][2] * p.z,
        m[2][0] * p.x + m[2][1] * p.y + m[2][2] * p.z,
    )
}

#[inline]
fn axis_get(p: Int3D, axis: usize) -> i16 {
    match axis {
        0 => p.x,
        1 => p.y,
        _ => p.z,
    }
}

#[inline]
fn axis_vec(axis: usize, val: i16) -> Int3D {
    match axis {
        0 => Int3D::new(val, 0, 0),
        1 => Int3D::new(0, val, 0),
        _ => Int3D::new(0, 0, val),
    }
}

#[inline]
fn primary_axis_and_sign(dx: i32, dy: i32, dz: i32) -> (usize, i16) {
    let ax = dx.abs();
    let ay = dy.abs();
    let az = dz.abs();
    if ax >= ay && ax >= az {
        (0, if dx >= 0 { 1 } else { -1 })
    } else if ay >= ax && ay >= az {
        (1, if dy >= 0 { 1 } else { -1 })
    } else {
        (2, if dz >= 0 { 1 } else { -1 })
    }
}

/// Trim a piece shape keeping only `#` (fixed) voxels; returns
/// `(trimmed_grid, trimmed_colors, min_p, skipped_plus_count)`.
fn extract_piece_grid_with_colors(
    shape: &BtVoxelShape,
    max_color: u16,
) -> (Option<VoxelGrid>, VoxelGrid, Int3D, usize) {
    let mut found = false;
    let mut min_p = shape.dims;
    let mut max_p = Int3D::ZERO;
    let mut skipped_plus = 0usize;

    for z in 0..shape.dims.z {
        for y in 0..shape.dims.y {
            for x in 0..shape.dims.x {
                let v = shape.get(x, y, z);
                if v.state == 1 {
                    found = true;
                    min_p.x = min_p.x.min(x);
                    min_p.y = min_p.y.min(y);
                    min_p.z = min_p.z.min(z);
                    max_p.x = max_p.x.max(x);
                    max_p.y = max_p.y.max(y);
                    max_p.z = max_p.z.max(z);
                } else if v.state == 2 {
                    skipped_plus += 1;
                }
            }
        }
    }

    if !found {
        return (None, VoxelGrid::default(), Int3D::ZERO, skipped_plus);
    }

    let trimmed_max = Int3D::new(
        max_p.x - min_p.x + 1,
        max_p.y - min_p.y + 1,
        max_p.z - min_p.z + 1,
    );
    let mut grid = VoxelGrid::new(trimmed_max);
    let mut colors = VoxelGrid::new(trimmed_max);
    let mut any_color = false;
    for z in 0..trimmed_max.z {
        for y in 0..trimmed_max.y {
            for x in 0..trimmed_max.x {
                let v = shape.get(x + min_p.x, y + min_p.y, z + min_p.z);
                if v.state == 1 {
                    grid.set(x, y, z, 1);
                    if v.color > 0 && v.color <= max_color {
                        colors.set(x, y, z, v.color as u8);
                        any_color = true;
                    }
                }
            }
        }
    }

    (
        Some(grid),
        if any_color {
            colors
        } else {
            VoxelGrid::default()
        },
        min_p,
        skipped_plus,
    )
}

fn stamp_shape_at_bt_placement(
    shape: &BtVoxelShape,
    pl: BtPlacement,
    res_offset: Int3D,
    result_max: Int3D,
) -> Option<VoxelGrid> {
    if pl.rot >= 24 {
        return None;
    }
    let m = BT_ROT_MATRICES[pl.rot as usize];
    let mut grid = VoxelGrid::new(result_max);
    for z in 0..shape.dims.z {
        for y in 0..shape.dims.y {
            for x in 0..shape.dims.x {
                if shape.get(x, y, z).state == 1 {
                    let rp = apply_mat(m, Int3D::new(x, y, z));
                    let dst = Int3D::new(rp.x + pl.dx - res_offset.x, rp.y + pl.dy - res_offset.y, rp.z + pl.dz - res_offset.z);
                    if !grid.in_bounds(dst.x, dst.y, dst.z) {
                        return None;
                    }
                    grid.set(dst.x, dst.y, dst.z, 1);
                }
            }
        }
    }
    Some(grid)
}

fn find_cage_grid_in_result(
    cage_shape: &BtVoxelShape,
    res_shape: &BtVoxelShape,
    res_offset: Int3D,
    result_grid: &VoxelGrid,
    preferred_pl: Option<BtPlacement>,
) -> Option<VoxelGrid> {
    if let Some(pl) = preferred_pl {
        if let Some(g) = stamp_shape_at_bt_placement(cage_shape, pl, res_offset, result_grid.max) {
            return Some(g);
        }
    }

    if cage_shape.dims == res_shape.dims {
        let mut fits = true;
        'check: for z in 0..cage_shape.dims.z {
            for y in 0..cage_shape.dims.y {
                for x in 0..cage_shape.dims.x {
                    if cage_shape.get(x, y, z).state == 1 && res_shape.get(x, y, z).state == 0 {
                        fits = false;
                        break 'check;
                    }
                }
            }
        }
        if fits {
            let id = BtPlacement {
                dx: 0,
                dy: 0,
                dz: 0,
                rot: 0,
            };
            if let Some(g) = stamp_shape_at_bt_placement(cage_shape, id, res_offset, result_grid.max)
            {
                return Some(g);
            }
        }
    }

    let (maybe_trim, _, min_p, _) = extract_piece_grid_with_colors(cage_shape, 0);
    let trimmed = maybe_trim?;
    let rmax = result_grid.max;
    for bt_rot in 0..24u8 {
        let ps_rot = BT_TO_PS_ROT[bt_rot as usize];
        let (c_ps, rot_max) = do_rot(ps_rot, Int3D::ZERO, trimmed.max);
        if rot_max.x > rmax.x || rot_max.y > rmax.y || rot_max.z > rmax.z {
            continue;
        }
        let r_min = apply_mat(BT_ROT_MATRICES[bt_rot as usize], min_p);
        for oz in 0..=(rmax.z - rot_max.z) {
            for oy in 0..=(rmax.y - rot_max.y) {
                for ox in 0..=(rmax.x - rot_max.x) {
                    let mut all_fit = true;
                    'vox: for pz in 0..trimmed.max.z {
                        for py in 0..trimmed.max.y {
                            for px in 0..trimmed.max.x {
                                if trimmed.get(px, py, pz) != 0 {
                                    let (rp, _) = do_rot(ps_rot, Int3D::new(px, py, pz), trimmed.max);
                                    if result_grid.get(ox + rp.x, oy + rp.y, oz + rp.z) == 0 {
                                        all_fit = false;
                                        break 'vox;
                                    }
                                }
                            }
                        }
                    }
                    if all_fit {
                        let pl = BtPlacement {
                            dx: ox + c_ps.x - r_min.x + res_offset.x,
                            dy: oy + c_ps.y - r_min.y + res_offset.y,
                            dz: oz + c_ps.z - r_min.z + res_offset.z,
                            rot: bt_rot,
                        };
                        if let Some(g) =
                            stamp_shape_at_bt_placement(cage_shape, pl, res_offset, rmax)
                        {
                            return Some(g);
                        }
                    }
                }
            }
        }
    }

    None
}

fn flatten_separation(
    node: &BtSeparation,
    slot_to_ps_piece: &[Option<u8>],
    cage_slot: Option<usize>,
    result_max: Int3D,
    cur_pos: &mut [Int3D; MAX_PIECES],
    shifts: &mut Vec<ShiftEntry>,
) {
    let n_pieces = node.pieces.len();
    let cage_idx = cage_slot.and_then(|cs| node.pieces.iter().position(|&s| s == cs));

    for pair in node.states.windows(2) {
        let a = &pair[0];
        let b = &pair[1];
        if a.dx.len() < n_pieces
            || a.dy.len() < n_pieces
            || a.dz.len() < n_pieces
            || b.dx.len() < n_pieces
            || b.dy.len() < n_pieces
            || b.dz.len() < n_pieces
        {
            continue;
        }

        let d_cage = if let Some(cj) = cage_idx {
            (b.dx[cj] - a.dx[cj], b.dy[cj] - a.dy[cj], b.dz[cj] - a.dz[cj])
        } else {
            (0, 0, 0)
        };

        let mut groups: Vec<((i32, i32, i32), Vec<u8>)> = Vec::new();
        for (j, &slot) in node.pieces.iter().enumerate() {
            if Some(j) == cage_idx {
                continue;
            }
            let Some(&Some(ps_nr)) = slot_to_ps_piece.get(slot) else {
                continue;
            };
            let d = (
                b.dx[j] - a.dx[j] - d_cage.0,
                b.dy[j] - a.dy[j] - d_cage.1,
                b.dz[j] - a.dz[j] - d_cage.2,
            );
            if d == (0, 0, 0) {
                continue;
            }
            if let Some(entry) = groups.iter_mut().find(|(k, _)| *k == d) {
                entry.1.push(ps_nr);
            } else {
                groups.push((d, vec![ps_nr]));
            }
        }

        for ((dx, dy, dz), mut moving) in groups {
            moving.sort_unstable();
            moving.dedup();
            let max_abs = dx.abs().max(dy.abs()).max(dz.abs());
            if max_abs >= BT_EXIT_THRESHOLD {
                let (axis, sign) = primary_axis_and_sign(dx, dy, dz);
                if moving.len() == 1 {
                    let p_idx = (moving[0] - 1) as usize;
                    let cur_c = axis_get(cur_pos[p_idx], axis);
                    let target = if sign > 0 {
                        (cur_c + OUT_OF_PUZ_POS).max(OUT_OF_PUZ_POS)
                    } else {
                        (cur_c - OUT_OF_PUZ_POS).min(-OUT_OF_PUZ_POS)
                    };
                    let delta = axis_vec(axis, target - cur_c);
                    cur_pos[p_idx] = cur_pos[p_idx].add(delta);
                    shifts.push(ShiftEntry {
                        delta,
                        pieces: moving,
                        camera: None,
                    });
                } else {
                    let dist = axis_get(result_max, axis).max(2) * 2;
                    let delta = axis_vec(axis, sign * dist);
                    for &ps_nr in &moving {
                        let p_idx = (ps_nr - 1) as usize;
                        cur_pos[p_idx] = cur_pos[p_idx].add(delta);
                    }
                    shifts.push(ShiftEntry {
                        delta,
                        pieces: moving,
                        camera: None,
                    });
                }
            } else {
                let delta = Int3D::new(
                    dx.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                    dy.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                    dz.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                );
                for &ps_nr in &moving {
                    let p_idx = (ps_nr - 1) as usize;
                    cur_pos[p_idx] = cur_pos[p_idx].add(delta);
                }
                shifts.push(ShiftEntry {
                    delta,
                    pieces: moving,
                    camera: None,
                });
            }
        }
    }

    // Recurse on separated sub-assembly (`removed`) first, then remaining (`left`).
    if let Some(ref rem) = node.removed {
        flatten_separation(rem, slot_to_ps_piece, cage_slot, result_max, cur_pos, shifts);
    }
    if let Some(ref left) = node.left {
        flatten_separation(left, slot_to_ps_piece, cage_slot, result_max, cur_pos, shifts);
    }
}

/// Convert a parsed BurrTools document problem into a PuzzleSolver3D `Puzzle` plus a full compatibility report.
pub fn import_burrtools_problem(
    doc: &BurrToolsDocument,
    options: &BurrToolsImportOptions,
) -> Result<(Puzzle, ConversionReport), BurrToolsError> {
    if doc.grid_type != 0 {
        return Err(BurrToolsError::UnsupportedGridType {
            grid_type: doc.grid_type,
            name: grid_type_name(doc.grid_type),
        });
    }
    if doc.problems.is_empty() {
        return Err(BurrToolsError::NoProblems);
    }
    let prob = doc
        .problems
        .get(options.problem_index)
        .ok_or(BurrToolsError::InvalidProblemIndex(options.problem_index))?;
    let res_id = prob
        .result_id
        .ok_or(BurrToolsError::MissingResult(options.problem_index))?;
    let res_shape = doc
        .shapes
        .get(res_id)
        .ok_or(BurrToolsError::InvalidShapeRef(res_id))?;

    let mut report = ConversionReport::default();

    // 1. Convert result shape (trim only if exceeding MAX_DIM).
    let mut found_res = false;
    let mut min_res = res_shape.dims;
    let mut max_res = Int3D::ZERO;
    let mut has_fixed_res = false;
    let mut has_var_res = false;
    let mut res_has_color = false;

    for z in 0..res_shape.dims.z {
        for y in 0..res_shape.dims.y {
            for x in 0..res_shape.dims.x {
                let v = res_shape.get(x, y, z);
                if v.state == 1 || v.state == 2 {
                    found_res = true;
                    min_res.x = min_res.x.min(x);
                    min_res.y = min_res.y.min(y);
                    min_res.z = min_res.z.min(z);
                    max_res.x = max_res.x.max(x);
                    max_res.y = max_res.y.max(y);
                    max_res.z = max_res.z.max(z);
                    if v.state == 1 {
                        has_fixed_res = true;
                    } else {
                        has_var_res = true;
                    }
                    if v.color > 0 {
                        res_has_color = true;
                    }
                }
            }
        }
    }
    if !found_res {
        return Err(BurrToolsError::EmptyShape("Result".to_string()));
    }

    let (result_max, res_offset) = if (res_shape.dims.x as usize) > MAX_DIM
        || (res_shape.dims.y as usize) > MAX_DIM
        || (res_shape.dims.z as usize) > MAX_DIM
    {
        let tight = Int3D::new(
            max_res.x - min_res.x + 1,
            max_res.y - min_res.y + 1,
            max_res.z - min_res.z + 1,
        );
        if (tight.x as usize) > MAX_DIM
            || (tight.y as usize) > MAX_DIM
            || (tight.z as usize) > MAX_DIM
        {
            return Err(BurrToolsError::DimensionLimitExceeded {
                label: "Result".to_string(),
                dims: tight,
            });
        }
        report.push_adapted(
            "Oversized result bounding box",
            format!(
                "Trimmed result volume from {}x{}x{} to {}x{}x{} to fit the {MAX_DIM}-voxel limit.",
                res_shape.dims.x, res_shape.dims.y, res_shape.dims.z, tight.x, tight.y, tight.z
            ),
        );
        (tight, min_res)
    } else {
        (res_shape.dims, Int3D::ZERO)
    };

    let palette_cap = doc.colors.len().min(64) as u16;
    let mut result_grid = VoxelGrid::new(result_max);
    let mut result_colors = VoxelGrid::new(result_max);
    let mut edge_grid = VoxelGrid::new(result_max);
    for z in 0..result_max.z {
        for y in 0..result_max.y {
            for x in 0..result_max.x {
                let v = res_shape.get(x + res_offset.x, y + res_offset.y, z + res_offset.z);
                if v.state == 1 {
                    result_grid.set(x, y, z, 1);
                    edge_grid.set(x, y, z, 2);
                    if v.color > 0 && v.color <= palette_cap {
                        result_colors.set(x, y, z, v.color as u8);
                    }
                } else if v.state == 2 {
                    result_grid.set(x, y, z, 1);
                    if v.color > 0 && v.color <= palette_cap {
                        result_colors.set(x, y, z, v.color as u8);
                    }
                }
            }
        }
    }

    if has_var_res && has_fixed_res {
        report.push_adapted(
            "Mixed fixed (#) and variable (+) result voxels",
            "Fixed voxels were mapped to required Edge voxels and variable voxels to optional Result voxels.",
        );
    } else if has_var_res && !has_fixed_res {
        report.push_adapted(
            "All-variable (+) result volume",
            "Mapped all result voxels to optional voxels with empty 'Must contain' requirements.",
        );
    }

    // 2. Expand problem shape slots and determine which slots become PuzzleSolver3D pieces.
    let expanded_slots = prob.expanded_slot_shape_ids();
    let expanded_groups = prob.expanded_slot_groups();
    let has_ranges = prob.has_variable_ranges();
    let mut selected_slots: Vec<usize> = Vec::new();
    let mut used_solution_for_ranges: Option<usize> = None;

    if has_ranges {
        match options.range_mode {
            RangeImportMode::FromSolution(sol_idx) => {
                if let Some(sol) = prob.solutions.get(sol_idx) {
                    used_solution_for_ranges = Some(sol_idx);
                    for (slot_idx, placed) in sol.assembly.iter().enumerate() {
                        if placed.is_some() && slot_idx < expanded_slots.len() {
                            selected_slots.push(slot_idx);
                        }
                    }
                    report.push_adapted(
                        "Variable piece ranges (min..max)",
                        format!(
                            "Imported the {} pieces placed in Solution #{}.",
                            selected_slots.len(),
                            sol_idx + 1
                        ),
                    );
                } else {
                    selected_slots.extend(0..expanded_slots.len());
                }
                report.push_omitted(
                    "Variable piece count ranges (min..max)",
                    "PuzzleSolver3D requires a fixed set of pieces; min..max search ranges were omitted.",
                );
            }
            RangeImportMode::FixedCounts => {
                selected_slots.extend(0..expanded_slots.len());
                report.push_omitted(
                    "Variable piece count ranges (min..max)",
                    "Used maximum shape counts instead of min..max ranges (PuzzleSolver3D uses a fixed piece list).",
                );
            }
        }
    } else {
        selected_slots.extend(0..expanded_slots.len());
    }

    // Optional immovable Cage extraction (excluded from movable pieces).
    let mut cage_slot_active: Option<usize> = None;
    let mut cage_shape_id: Option<usize> = None;
    let mut cage_grid = VoxelGrid::default();
    let mut used_shape_ids = vec![false; doc.shapes.len()];
    used_shape_ids[res_id] = true;

    if let Some(c_slot) = options.cage_slot {
        if let Some(pos) = selected_slots.iter().position(|&s| s == c_slot) {
            if selected_slots.len() >= 2 {
                let sid = expanded_slots[c_slot];
                let cage_shape = doc
                    .shapes
                    .get(sid)
                    .ok_or(BurrToolsError::InvalidShapeRef(sid))?;
                let preferred_pl = prob
                    .solutions
                    .first()
                    .and_then(|s| s.assembly.get(c_slot).copied().flatten());
                let cg = find_cage_grid_in_result(
                    cage_shape,
                    res_shape,
                    res_offset,
                    &result_grid,
                    preferred_pl,
                )
                .ok_or_else(|| {
                    BurrToolsError::InvalidData(format!(
                        "selected cage shape #{sid} does not fit inside the result volume"
                    ))
                })?;
                if cg.count_nonzero() > 0 {
                    for (r, &c) in result_grid.data.iter_mut().zip(cg.data.iter()) {
                        if c != 0 {
                            *r = 0;
                        }
                    }
                    for (rc, &c) in result_colors.data.iter_mut().zip(cg.data.iter()) {
                        if c != 0 {
                            *rc = 0;
                        }
                    }
                    for (e, &c) in edge_grid.data.iter_mut().zip(cg.data.iter()) {
                        if c != 0 {
                            *e = 0;
                        }
                    }
                    cage_grid = cg;
                    cage_slot_active = Some(c_slot);
                    cage_shape_id = Some(sid);
                    used_shape_ids[sid] = true;
                    selected_slots.remove(pos);

                    let cage_label = cage_shape
                        .name
                        .as_deref()
                        .filter(|n| !n.trim().is_empty())
                        .map(|n| format!("\"{n}\""))
                        .unwrap_or_else(|| format!("#{sid}"));
                    report.push_adapted(
                        "Immovable Cage",
                        format!(
                            "Imported shape {cage_label} as PuzzleSolver3D's fixed immovable Cage (excluded from movable pieces)."
                        ),
                    );
                }
            }
        }
    }

    let mut truncated_pieces = 0usize;
    if selected_slots.len() > MAX_PIECES {
        truncated_pieces = selected_slots.len() - MAX_PIECES;
        selected_slots.truncate(MAX_PIECES);
        report.push_omitted(
            format!("Pieces beyond {MAX_PIECES}-piece limit"),
            format!(
                "PuzzleSolver3D supports at most {MAX_PIECES} pieces; omitted {truncated_pieces} extra piece(s)."
            ),
        );
    }

    // Build PuzzleSolver3D piece grids, metadata, & trim offsets.
    let mut pieces = Vec::with_capacity(selected_slots.len());
    let mut piece_colors = Vec::with_capacity(selected_slots.len());
    let mut piece_names = Vec::with_capacity(selected_slots.len());
    let mut piece_groups = Vec::with_capacity(selected_slots.len());
    let mut piece_weights = Vec::with_capacity(selected_slots.len());
    let mut piece_min_offsets = Vec::with_capacity(selected_slots.len());
    let mut slot_to_ps_piece: Vec<Option<u8>> = vec![None; expanded_slots.len()];

    let mut pieces_with_plus = 0usize;
    let mut piece_has_color = false;

    for (ps_idx, &slot_idx) in selected_slots.iter().enumerate() {
        let shape_id = expanded_slots[slot_idx];
        let shape = doc
            .shapes
            .get(shape_id)
            .ok_or(BurrToolsError::InvalidShapeRef(shape_id))?;
        used_shape_ids[shape_id] = true;

        let (maybe_grid, p_colors, min_p, skipped_plus) =
            extract_piece_grid_with_colors(shape, palette_cap);
        if p_colors.count_nonzero() > 0 {
            piece_has_color = true;
        }
        if skipped_plus > 0 {
            pieces_with_plus += 1;
        }
        let mut grid = maybe_grid
            .ok_or_else(|| BurrToolsError::EmptyShape(format!("Piece shape #{shape_id}")))?;
        if (grid.max.x as usize) > MAX_DIM
            || (grid.max.y as usize) > MAX_DIM
            || (grid.max.z as usize) > MAX_DIM
        {
            return Err(BurrToolsError::DimensionLimitExceeded {
                label: format!("Piece #{}", ps_idx + 1),
                dims: grid.max,
            });
        }
        grid.force_color((ps_idx + 1) as u8);
        pieces.push(grid);
        piece_colors.push(p_colors);
        piece_names.push(
            shape
                .name
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .to_string(),
        );
        let grp = expanded_groups
            .get(slot_idx)
            .copied()
            .unwrap_or(0)
            .min(u16::MAX as u32) as u16;
        piece_groups.push(grp);
        piece_weights.push(shape.weight.max(1));
        piece_min_offsets.push(min_p);
        slot_to_ps_piece[slot_idx] = Some((ps_idx + 1) as u8);
    }

    // 3. Build Puzzle struct.
    let mut puzzle = Puzzle::new();
    puzzle.pieces = pieces;
    puzzle.piece_names = piece_names;
    puzzle.piece_groups = piece_groups;
    puzzle.piece_weights = piece_weights;
    puzzle.result = result_grid;
    puzzle.edge = edge_grid;
    puzzle.cage = cage_grid;
    puzzle.edge_edited = true;
    let effective_res_has_color = result_colors.count_nonzero() > 0;
    if !doc.colors.is_empty() && (effective_res_has_color || piece_has_color) {
        puzzle.color_palette = doc
            .colors
            .iter()
            .take(64)
            .map(|c| ConstraintColor::new(c.r, c.g, c.b))
            .collect();
        for pair in &prob.bitmap {
            if pair.piece < palette_cap && pair.result < palette_cap {
                puzzle.set_color_rule((pair.piece + 1) as u8, (pair.result + 1) as u8, true);
            }
        }
        if effective_res_has_color {
            puzzle.result_colors = result_colors;
        }
        if piece_has_color {
            puzzle.piece_colors = piece_colors;
        }
    }
    puzzle.options.disassemble = true;
    puzzle.options.allow_doubles = false;
    puzzle.options.save_solutions = true;

    if let Some(ref c) = doc.comment {
        let lines: Vec<String> = c.lines().map(ToString::to_string).collect();
        if lines.iter().any(|l| !l.trim().is_empty()) {
            puzzle.info = lines;
            puzzle.info_popup = doc.comment_popup;
        }
    }

    if let Some(t) = prob.time_secs {
        puzzle.stats.msecs_elapsed = t.saturating_mul(1000);
    }
    if let Some(a) = prob.assemblies {
        puzzle.stats.solutions_assembled = a as i64;
    }
    if let Some(s) = prob.solutions_count {
        puzzle.stats.solutions_disassembled = s as i64;
    }

    // 4. Import solutions.
    let mut skipped_diff_subset = 0usize;
    let mut skipped_diff_cage = 0usize;
    let mut skipped_invalid_asm = 0usize;
    let mut sep_info_only_count = 0usize;
    let mut imported_sep_trees = 0usize;

    if options.include_solutions && truncated_pieces == 0 {
        for sol in &prob.solutions {
            // If a cage slot was extracted, verify this solution places the cage onto the exact same voxels.
            if let (Some(c_slot), Some(c_sid)) = (cage_slot_active, cage_shape_id) {
                let Some(sol_cage_pl) = sol.assembly.get(c_slot).copied().flatten() else {
                    skipped_diff_cage += 1;
                    continue;
                };
                let sol_cage_grid = stamp_shape_at_bt_placement(
                    &doc.shapes[c_sid],
                    sol_cage_pl,
                    res_offset,
                    result_max,
                );
                if sol_cage_grid.as_ref() != Some(&puzzle.cage) {
                    skipped_diff_cage += 1;
                    continue;
                }
            }

            // Check exact match between placed movable slots in `sol.assembly` and `selected_slots`.
            let mut active_slots = Vec::new();
            let mut mismatch = false;
            for (slot_idx, placed) in sol.assembly.iter().enumerate() {
                if Some(slot_idx) == cage_slot_active {
                    continue;
                }
                if placed.is_some() {
                    if slot_idx >= slot_to_ps_piece.len() || slot_to_ps_piece[slot_idx].is_none() {
                        mismatch = true;
                        break;
                    }
                    active_slots.push(slot_idx);
                }
            }
            if mismatch || active_slots.len() != selected_slots.len() {
                skipped_diff_subset += 1;
                continue;
            }

            let mut sol_grid = VoxelGrid::new(result_max);
            let mut placements = vec![
                PiecePlacement {
                    offset: 0,
                    rotation: 255,
                };
                puzzle.pieces.len()
            ];
            let mut ok = true;

            for &slot_idx in &active_slots {
                let Some(bt_pl) = sol.assembly[slot_idx] else {
                    continue;
                };
                let Some(ps_nr) = slot_to_ps_piece[slot_idx] else {
                    continue;
                };
                let ps_idx = (ps_nr - 1) as usize;
                let piece = &puzzle.pieces[ps_idx];
                let min_p = piece_min_offsets[ps_idx];
                if bt_pl.rot >= 24 {
                    ok = false;
                    break;
                }
                let ps_rot = BT_TO_PS_ROT[bt_pl.rot as usize];
                let (c_ps, rot_max) = do_rot(ps_rot, Int3D::ZERO, piece.max);
                let r_min = apply_mat(BT_ROT_MATRICES[bt_pl.rot as usize], min_p);
                let o_ps = Int3D::new(bt_pl.dx, bt_pl.dy, bt_pl.dz)
                    .add(r_min)
                    .sub(c_ps)
                    .sub(res_offset);

                if o_ps.x < 0
                    || o_ps.y < 0
                    || o_ps.z < 0
                    || o_ps.x + rot_max.x > result_max.x
                    || o_ps.y + rot_max.y > result_max.y
                    || o_ps.z + rot_max.z > result_max.z
                {
                    ok = false;
                    break;
                }

                let ps_off = offset_for_max(result_max, o_ps) as u16;
                placements[ps_idx] = PiecePlacement {
                    offset: ps_off,
                    rotation: ps_rot,
                };

                for pz in 0..piece.max.z {
                    for py in 0..piece.max.y {
                        for px in 0..piece.max.x {
                            if piece.get(px, py, pz) != 0 {
                                let (rp, _) = do_rot(ps_rot, Int3D::new(px, py, pz), piece.max);
                                let dst = o_ps.add(rp);
                                sol_grid.set(dst.x, dst.y, dst.z, ps_nr);
                            }
                        }
                    }
                }
            }

            if !ok {
                skipped_invalid_asm += 1;
                continue;
            }

            let shifts = if let Some(ref sep) = sol.separation {
                imported_sep_trees += 1;
                let mut sh = vec![ShiftEntry::default()];
                let mut cur_pos = [Int3D::ZERO; MAX_PIECES];
                flatten_separation(
                    sep,
                    &slot_to_ps_piece,
                    cage_slot_active,
                    result_max,
                    &mut cur_pos,
                    &mut sh,
                );
                sh
            } else {
                if sol.separation_info.is_some() {
                    sep_info_only_count += 1;
                }
                Vec::new()
            };

            let mut ps_sol = PuzzleSolution::new(sol_grid, placements, shifts);
            if sol.separation.is_none() {
                ps_sol.separation_info = sol.separation_info.clone();
            }
            puzzle.solutions.push(ps_sol);
        }

        puzzle.stats.solutions_disassembled = puzzle.solutions.len() as i64;
        if puzzle.stats.solutions_assembled < puzzle.solutions.len() as i64 {
            puzzle.stats.solutions_assembled = puzzle.solutions.len() as i64;
        }
    }

    // 5. Build comprehensive compatibility report.
    report.push_summary(format!(
        "Pieces: {}{}, Result: {}x{}x{}, Solutions imported: {} (with move trees: {})",
        puzzle.pieces.len(),
        if puzzle.has_cage() { " + 1 cage" } else { "" },
        result_max.x,
        result_max.y,
        result_max.z,
        puzzle.solutions.len(),
        imported_sep_trees
    ));

    if doc.version > 2 {
        report.push_omitted(
            format!("File format version {}", doc.version),
            "Only BurrTools format version 2 is fully supported; unknown newer fields were ignored.",
        );
    }

    if doc.problems.len() > 1 {
        let others: Vec<String> = doc
            .problems
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != options.problem_index)
            .map(|(i, p)| {
                p.name
                    .as_deref()
                    .filter(|n| !n.is_empty())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| format!("Problem {}", i + 1))
            })
            .collect();
        report.push_omitted(
            format!("{} additional problem(s)", doc.problems.len() - 1),
            format!(
                "PuzzleSolver3D stores one problem per file. Omitted: {}.",
                others.join(", ")
            ),
        );
    }

    let unused_shapes = used_shape_ids.iter().filter(|&&u| !u).count();
    if unused_shapes > 0 {
        report.push_omitted(
            format!("{unused_shapes} unused library shape(s)"),
            "Shapes not referenced by the selected problem were omitted.",
        );
    }

    if doc.colors.len() > 64 {
        report.push_omitted(
            format!("{} extra constraint color(s)", doc.colors.len() - 64),
            "PuzzleSolver3D supports up to 64 constraint colors; colors beyond #64 were omitted.",
        );
    } else if !puzzle.color_palette.is_empty() {
        report.push_summary(format!(
            "Color constraints: {} color(s), {} rule(s)",
            puzzle.color_palette.len(),
            puzzle.color_rules.len()
        ));
    } else if (res_has_color || piece_has_color) && doc.colors.is_empty() {
        report.push_omitted(
            "Undefined color indices",
            "Voxels referenced color indices without a <colors> palette; imported uncolored.",
        );
    }

    if pieces_with_plus > 0 {
        report.push_omitted(
            format!("Variable (+) voxels on {pieces_with_plus} piece shape(s)"),
            "PuzzleSolver3D pieces only support solid voxels; '+' voxels on pieces were omitted.",
        );
    }

    if prob.has_assembler {
        report.push_omitted(
            "Saved assembler checkpoint",
            "BurrTools mid-solve <assembler> state cannot be imported into PuzzleSolver3D.",
        );
    }

    if sep_info_only_count > 0 {
        report.push_adapted(
            format!("Move-count-only disassembly ({sep_info_only_count} solution(s))"),
            "Imported BurrTools <separationInfo> level summary; source file did not include step-by-step move coordinates.",
        );
    }

    if skipped_diff_subset > 0 {
        let reason = if used_solution_for_ranges.is_some() {
            "they use a different piece subset than the selected solution"
        } else {
            "their placed pieces do not match the imported piece list"
        };
        report.push_omitted(
            format!("{skipped_diff_subset} solution(s) skipped"),
            format!("Skipped {skipped_diff_subset} solution(s) because {reason}."),
        );
    }

    if skipped_diff_cage > 0 {
        report.push_omitted(
            format!("{skipped_diff_cage} solution(s) with different cage orientation"),
            "Skipped solution(s) where the selected Cage piece was placed at a different position or orientation.",
        );
    }

    if skipped_invalid_asm > 0 {
        report.push_omitted(
            format!("{skipped_invalid_asm} out-of-bounds solution(s)"),
            "Skipped solution(s) whose piece coordinates fell outside the result volume.",
        );
    }

    if !options.include_solutions && !prob.solutions.is_empty() {
        report.push_omitted(
            format!("{} stored solution(s)", prob.solutions.len()),
            "Solutions were excluded by import options.",
        );
    } else if options.include_solutions && truncated_pieces > 0 && !prob.solutions.is_empty() {
        report.push_omitted(
            format!("{} stored solution(s)", prob.solutions.len()),
            format!("Solutions were omitted because the puzzle exceeded the {MAX_PIECES}-piece limit."),
        );
    }

    Ok((puzzle, report))
}

/// Checks if two trimmed grids (and their optional constraint color grids) are identical up to
/// any of the 24 proper rotations.
fn same_shape_under_rotation(
    a: &VoxelGrid,
    a_colors: Option<&VoxelGrid>,
    b: &VoxelGrid,
    b_colors: Option<&VoxelGrid>,
) -> bool {
    if a.count_nonzero() != b.count_nonzero() {
        return false;
    }
    if a_colors.is_some() != b_colors.is_some() {
        return false;
    }
    for rot in 0..24u8 {
        let r = a.rotated(rot);
        if r.max != b.max {
            continue;
        }
        let shape_eq = r
            .data
            .iter()
            .zip(b.data.iter())
            .all(|(&va, &vb)| (va != 0) == (vb != 0));
        if !shape_eq {
            continue;
        }
        if let (Some(ac), Some(bc)) = (a_colors, b_colors) {
            let rc = ac.rotated(rot);
            if rc.max != bc.max || rc.data != bc.data {
                continue;
            }
        }
        return true;
    }
    false
}

/// Recover the exact BurrTools `(dx, dy, dz, bt_rot)` placing `canon_shape` onto all voxels
/// labeled `piece_nr` inside `sol_grid`.
fn recover_piece_bt_placement(
    canon_shape: &VoxelGrid,
    sol_grid: &VoxelGrid,
    piece_nr: u8,
) -> Option<BtPlacement> {
    let mut found = false;
    let mut min_p = sol_grid.max;
    let mut max_p = Int3D::ZERO;
    let mut count = 0usize;

    for z in 0..sol_grid.max.z {
        for y in 0..sol_grid.max.y {
            for x in 0..sol_grid.max.x {
                if sol_grid.get(x, y, z) == piece_nr {
                    found = true;
                    count += 1;
                    min_p.x = min_p.x.min(x);
                    min_p.y = min_p.y.min(y);
                    min_p.z = min_p.z.min(z);
                    max_p.x = max_p.x.max(x);
                    max_p.y = max_p.y.max(y);
                    max_p.z = max_p.z.max(z);
                }
            }
        }
    }
    if !found || count != canon_shape.count_nonzero() {
        return None;
    }

    let box_max = Int3D::new(
        max_p.x - min_p.x + 1,
        max_p.y - min_p.y + 1,
        max_p.z - min_p.z + 1,
    );

    for bt_rot in 0..24u8 {
        let ps_rot = BT_TO_PS_ROT[bt_rot as usize];
        let (c_ps, rot_max) = do_rot(ps_rot, Int3D::ZERO, canon_shape.max);
        if rot_max != box_max {
            continue;
        }
        let mut all_match = true;
        'vox: for pz in 0..canon_shape.max.z {
            for py in 0..canon_shape.max.y {
                for px in 0..canon_shape.max.x {
                    if canon_shape.get(px, py, pz) != 0 {
                        let (rp, _) = do_rot(ps_rot, Int3D::new(px, py, pz), canon_shape.max);
                        if sol_grid.get(min_p.x + rp.x, min_p.y + rp.y, min_p.z + rp.z) != piece_nr {
                            all_match = false;
                            break 'vox;
                        }
                    }
                }
            }
        }
        if all_match {
            return Some(BtPlacement {
                dx: min_p.x + c_ps.x,
                dy: min_p.y + c_ps.y,
                dz: min_p.z + c_ps.z,
                rot: bt_rot,
            });
        }
    }

    None
}

fn snapshot_sep_state(active_slots: &[usize], pos: &BTreeMap<usize, [i32; 3]>) -> BtSepState {
    let mut dx = Vec::with_capacity(active_slots.len());
    let mut dy = Vec::with_capacity(active_slots.len());
    let mut dz = Vec::with_capacity(active_slots.len());
    for slot in active_slots {
        let p = pos[slot];
        dx.push(p[0]);
        dy.push(p[1]);
        dz.push(p[2]);
    }
    BtSepState { dx, dy, dz }
}

fn build_bt_separation(
    sep_type: Option<String>,
    active_slots: &[usize],
    initial_pos: &BTreeMap<usize, [i32; 3]>,
    shifts: &[&ShiftEntry],
    slot_for_ps_piece: &[Option<usize>],
    grid_max: Int3D,
) -> Option<BtSeparation> {
    if active_slots.len() <= 1 || shifts.is_empty() {
        return None;
    }

    let mut cur_pos = initial_pos.clone();
    let mut states = vec![snapshot_sep_state(active_slots, &cur_pos)];

    for (idx, sh) in shifts.iter().enumerate() {
        let mut moving: Vec<usize> = Vec::new();
        for &p_nr in &sh.pieces {
            if p_nr >= 1 {
                if let Some(Some(slot)) = slot_for_ps_piece.get((p_nr - 1) as usize) {
                    if active_slots.contains(slot) && !moving.contains(slot) {
                        moving.push(*slot);
                    }
                }
            }
        }
        if moving.is_empty() {
            continue;
        }

        if is_separation_shift(sh, grid_max) && moving.len() < active_slots.len() {
            let (axis, sign) = primary_axis_and_sign(
                sh.delta.x as i32,
                sh.delta.y as i32,
                sh.delta.z as i32,
            );
            let pre_exit_pos = cur_pos.clone();
            let exit_delta = (sign as i32) * BT_EXIT_MAGNITUDE;
            for &slot in &moving {
                if let Some(p) = cur_pos.get_mut(&slot) {
                    p[axis] += exit_delta;
                }
            }
            states.push(snapshot_sep_state(active_slots, &cur_pos));

            let left_slots: Vec<usize> = active_slots
                .iter()
                .copied()
                .filter(|s| !moving.contains(s))
                .collect();

            let mut rem_shifts = Vec::new();
            let mut left_shifts = Vec::new();
            for &next_sh in &shifts[(idx + 1)..] {
                let mut all_in_rem = !next_sh.pieces.is_empty();
                let mut all_in_left = !next_sh.pieces.is_empty();
                for &p_nr in &next_sh.pieces {
                    let slot = if p_nr >= 1 {
                        slot_for_ps_piece
                            .get((p_nr - 1) as usize)
                            .copied()
                            .flatten()
                    } else {
                        None
                    };
                    match slot {
                        Some(s) if moving.contains(&s) => all_in_left = false,
                        Some(s) if left_slots.contains(&s) => all_in_rem = false,
                        _ => {
                            all_in_rem = false;
                            all_in_left = false;
                        }
                    }
                }
                if all_in_rem {
                    rem_shifts.push(next_sh);
                } else if all_in_left {
                    left_shifts.push(next_sh);
                }
            }

            let removed = if moving.len() >= 2 {
                build_bt_separation(
                    Some("removed".to_string()),
                    &moving,
                    &pre_exit_pos,
                    &rem_shifts,
                    slot_for_ps_piece,
                    grid_max,
                )
                .map(Box::new)
            } else {
                None
            };
            let left = if left_slots.len() >= 2 {
                build_bt_separation(
                    Some("left".to_string()),
                    &left_slots,
                    &pre_exit_pos,
                    &left_shifts,
                    slot_for_ps_piece,
                    grid_max,
                )
                .map(Box::new)
            } else {
                None
            };

            return Some(BtSeparation {
                sep_type,
                pieces: active_slots.to_vec(),
                states,
                removed,
                left,
            });
        } else if moving.len() < active_slots.len() {
            for &slot in &moving {
                if let Some(p) = cur_pos.get_mut(&slot) {
                    p[0] += sh.delta.x as i32;
                    p[1] += sh.delta.y as i32;
                    p[2] += sh.delta.z as i32;
                }
            }
            states.push(snapshot_sep_state(active_slots, &cur_pos));
        }
    }

    None
}

fn encode_voxel_grid_str(shape: &BtVoxelShape) -> String {
    let mut out = String::with_capacity(shape.voxels.len());
    for v in &shape.voxels {
        match v.state {
            0 => out.push('_'),
            1 => {
                out.push('#');
                if v.color > 0 {
                    out.push_str(&v.color.to_string());
                }
            }
            _ => {
                out.push('+');
                if v.color > 0 {
                    out.push_str(&v.color.to_string());
                }
            }
        }
    }
    out
}

fn write_i32_list(out: &[i32]) -> String {
    let mut s = String::new();
    for (i, v) in out.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        s.push_str(&v.to_string());
    }
    s
}

fn write_usize_list(out: &[usize]) -> String {
    let mut s = String::new();
    for (i, v) in out.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        s.push_str(&v.to_string());
    }
    s
}

fn write_separation_xml<W: Write>(
    writer: &mut Writer<W>,
    sep: &BtSeparation,
) -> Result<(), BurrToolsError> {
    let mut el = BytesStart::new("separation");
    if let Some(ref t) = sep.sep_type {
        el.push_attribute(("type", t.as_str()));
    }
    writer
        .write_event(Event::Start(el))
        .map_err(|e| BurrToolsError::Xml(e.to_string()))?;

    let mut pcs = BytesStart::new("pieces");
    let cnt = sep.pieces.len().to_string();
    pcs.push_attribute(("count", cnt.as_str()));
    writer
        .write_event(Event::Start(pcs))
        .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
    writer
        .write_event(Event::Text(BytesText::new(&write_usize_list(&sep.pieces))))
        .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
    writer
        .write_event(Event::End(BytesEnd::new("pieces")))
        .map_err(|e| BurrToolsError::Xml(e.to_string()))?;

    for st in &sep.states {
        writer
            .write_event(Event::Start(BytesStart::new("state")))
            .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
        for (tag, vals) in [("dx", &st.dx), ("dy", &st.dy), ("dz", &st.dz)] {
            writer
                .write_event(Event::Start(BytesStart::new(tag)))
                .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
            writer
                .write_event(Event::Text(BytesText::new(&write_i32_list(vals))))
                .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
            writer
                .write_event(Event::End(BytesEnd::new(tag)))
                .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
        }
        writer
            .write_event(Event::End(BytesEnd::new("state")))
            .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
    }

    if let Some(ref rem) = sep.removed {
        write_separation_xml(writer, rem)?;
    }
    if let Some(ref left) = sep.left {
        write_separation_xml(writer, left)?;
    }

    writer
        .write_event(Event::End(BytesEnd::new("separation")))
        .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
    Ok(())
}

fn serialize_burrtools_doc(doc: &BurrToolsDocument, compress: bool) -> Result<Vec<u8>, BurrToolsError> {
    let mut xml_buf = Vec::new();
    {
        let mut writer = Writer::new_with_indent(&mut xml_buf, b' ', 1);
        writer
            .write_event(Event::Decl(BytesDecl::new("1.0", None, None)))
            .map_err(|e| BurrToolsError::Xml(e.to_string()))?;

        let mut root = BytesStart::new("puzzle");
        let ver_s = doc.version.to_string();
        root.push_attribute(("version", ver_s.as_str()));
        writer
            .write_event(Event::Start(root))
            .map_err(|e| BurrToolsError::Xml(e.to_string()))?;

        let mut gt = BytesStart::new("gridType");
        let gt_s = doc.grid_type.to_string();
        gt.push_attribute(("type", gt_s.as_str()));
        writer
            .write_event(Event::Empty(gt))
            .map_err(|e| BurrToolsError::Xml(e.to_string()))?;

        if doc.colors.is_empty() {
            writer
                .write_event(Event::Empty(BytesStart::new("colors")))
                .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
        } else {
            writer
                .write_event(Event::Start(BytesStart::new("colors")))
                .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
            for c in &doc.colors {
                let mut ce = BytesStart::new("color");
                let rs = c.r.to_string();
                let gs = c.g.to_string();
                let bs = c.b.to_string();
                ce.push_attribute(("red", rs.as_str()));
                ce.push_attribute(("green", gs.as_str()));
                ce.push_attribute(("blue", bs.as_str()));
                writer
                    .write_event(Event::Empty(ce))
                    .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
            }
            writer
                .write_event(Event::End(BytesEnd::new("colors")))
                .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
        }

        // Shapes
        writer
            .write_event(Event::Start(BytesStart::new("shapes")))
            .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
        for sh in &doc.shapes {
            let mut ve = BytesStart::new("voxel");
            let xs = sh.dims.x.to_string();
            let ys = sh.dims.y.to_string();
            let zs = sh.dims.z.to_string();
            let ws = sh.weight.to_string();
            let ts = sh.shape_type.to_string();
            ve.push_attribute(("x", xs.as_str()));
            ve.push_attribute(("y", ys.as_str()));
            ve.push_attribute(("z", zs.as_str()));
            if sh.weight != 1 {
                ve.push_attribute(("weight", ws.as_str()));
            }
            if let Some(ref name) = sh.name {
                ve.push_attribute(("name", name.as_str()));
            }
            ve.push_attribute(("type", ts.as_str()));
            writer
                .write_event(Event::Start(ve))
                .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
            writer
                .write_event(Event::Text(BytesText::new(&encode_voxel_grid_str(sh))))
                .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
            writer
                .write_event(Event::End(BytesEnd::new("voxel")))
                .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
        }
        writer
            .write_event(Event::End(BytesEnd::new("shapes")))
            .map_err(|e| BurrToolsError::Xml(e.to_string()))?;

        // Problems
        writer
            .write_event(Event::Start(BytesStart::new("problems")))
            .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
        for prob in &doc.problems {
            let mut pe = BytesStart::new("problem");
            if let Some(ref name) = prob.name {
                pe.push_attribute(("name", name.as_str()));
            }
            let st_s = prob.state.unwrap_or(0).to_string();
            pe.push_attribute(("state", st_s.as_str()));
            let asm_s = prob.assemblies.map(|v| v.to_string());
            if let Some(ref s) = asm_s {
                pe.push_attribute(("assemblies", s.as_str()));
            }
            let sol_s = prob.solutions_count.map(|v| v.to_string());
            if let Some(ref s) = sol_s {
                pe.push_attribute(("solutions", s.as_str()));
            }
            let t_s = prob.time_secs.unwrap_or(0).to_string();
            pe.push_attribute(("time", t_s.as_str()));
            writer
                .write_event(Event::Start(pe))
                .map_err(|e| BurrToolsError::Xml(e.to_string()))?;

            writer
                .write_event(Event::Start(BytesStart::new("shapes")))
                .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
            for ps in &prob.shapes {
                let mut se = BytesStart::new("shape");
                let id_s = ps.id.to_string();
                let cnt_s = ps.count.unwrap_or(1).to_string();
                let grp_s = ps.group.to_string();
                se.push_attribute(("id", id_s.as_str()));
                se.push_attribute(("count", cnt_s.as_str()));
                if ps.group != 0 {
                    se.push_attribute(("group", grp_s.as_str()));
                }
                writer
                    .write_event(Event::Empty(se))
                    .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
            }
            writer
                .write_event(Event::End(BytesEnd::new("shapes")))
                .map_err(|e| BurrToolsError::Xml(e.to_string()))?;

            let mut re = BytesStart::new("result");
            let rid_s = prob.result_id.unwrap_or(0).to_string();
            re.push_attribute(("id", rid_s.as_str()));
            writer
                .write_event(Event::Empty(re))
                .map_err(|e| BurrToolsError::Xml(e.to_string()))?;

            if prob.bitmap.is_empty() {
                writer
                    .write_event(Event::Empty(BytesStart::new("bitmap")))
                    .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
            } else {
                writer
                    .write_event(Event::Start(BytesStart::new("bitmap")))
                    .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
                for pair in &prob.bitmap {
                    let mut p = BytesStart::new("pair");
                    let ps = pair.piece.to_string();
                    let rs = pair.result.to_string();
                    p.push_attribute(("piece", ps.as_str()));
                    p.push_attribute(("result", rs.as_str()));
                    writer
                        .write_event(Event::Empty(p))
                        .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
                }
                writer
                    .write_event(Event::End(BytesEnd::new("bitmap")))
                    .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
            }

            if !prob.solutions.is_empty() {
                writer
                    .write_event(Event::Start(BytesStart::new("solutions")))
                    .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
                for sol in &prob.solutions {
                    let mut se = BytesStart::new("solution");
                    let asm_s = sol.asm_num.map(|v| v.to_string());
                    if let Some(ref s) = asm_s {
                        se.push_attribute(("asmNum", s.as_str()));
                    }
                    let sol_s = sol.sol_num.map(|v| v.to_string());
                    if let Some(ref s) = sol_s {
                        se.push_attribute(("solNum", s.as_str()));
                    }
                    writer
                        .write_event(Event::Start(se))
                        .map_err(|e| BurrToolsError::Xml(e.to_string()))?;

                    let mut asm_text = String::new();
                    for (idx, item) in sol.assembly.iter().enumerate() {
                        if idx > 0 {
                            asm_text.push(' ');
                        }
                        match item {
                            Some(pl) => {
                                asm_text.push_str(&format!(
                                    "{} {} {} {}",
                                    pl.dx, pl.dy, pl.dz, pl.rot
                                ));
                            }
                            None => asm_text.push('x'),
                        }
                    }
                    writer
                        .write_event(Event::Start(BytesStart::new("assembly")))
                        .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
                    writer
                        .write_event(Event::Text(BytesText::new(&asm_text)))
                        .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
                    writer
                        .write_event(Event::End(BytesEnd::new("assembly")))
                        .map_err(|e| BurrToolsError::Xml(e.to_string()))?;

                    if let Some(ref sep) = sol.separation {
                        write_separation_xml(&mut writer, sep)?;
                    } else if let Some(ref info) = sol.separation_info {
                        writer
                            .write_event(Event::Start(BytesStart::new("separationInfo")))
                            .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
                        writer
                            .write_event(Event::Text(BytesText::new(info)))
                            .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
                        writer
                            .write_event(Event::End(BytesEnd::new("separationInfo")))
                            .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
                    }

                    writer
                        .write_event(Event::End(BytesEnd::new("solution")))
                        .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
                }
                writer
                    .write_event(Event::End(BytesEnd::new("solutions")))
                    .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
            }

            writer
                .write_event(Event::End(BytesEnd::new("problem")))
                .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
        }
        writer
            .write_event(Event::End(BytesEnd::new("problems")))
            .map_err(|e| BurrToolsError::Xml(e.to_string()))?;

        if let Some(ref c) = doc.comment {
            let mut comment_el = BytesStart::new("comment");
            if doc.comment_popup {
                comment_el.push_attribute(("popup", ""));
            }
            writer
                .write_event(Event::Start(comment_el))
                .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
            writer
                .write_event(Event::Text(BytesText::new(c)))
                .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
            writer
                .write_event(Event::End(BytesEnd::new("comment")))
                .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
        } else {
            writer
                .write_event(Event::Empty(BytesStart::new("comment")))
                .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
        }

        writer
            .write_event(Event::End(BytesEnd::new("puzzle")))
            .map_err(|e| BurrToolsError::Xml(e.to_string()))?;
    }

    xml_buf.push(b'\n');

    if compress {
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&xml_buf)
            .map_err(BurrToolsError::Io)?;
        enc.finish().map_err(BurrToolsError::Io)
    } else {
        Ok(xml_buf)
    }
}

/// Export a PuzzleSolver3D `Puzzle` to BurrTools `.xmpuzzle` bytes with a full compatibility report.
pub fn export_burrtools_with_report(
    puzzle: &Puzzle,
    options: &BurrToolsExportOptions,
) -> Result<(Vec<u8>, ConversionReport), BurrToolsError> {
    let res_max = puzzle.result.max;
    if res_max.x <= 0 || res_max.y <= 0 || res_max.z <= 0 || puzzle.result.count_nonzero() == 0 {
        return Err(BurrToolsError::EmptyShape("Result".to_string()));
    }

    let mut report = ConversionReport::default();
    let aligned_cage = puzzle.aligned_cage(res_max);
    let has_cage = aligned_cage.is_some();
    let has_user_colors = puzzle.has_color_constraints();
    let aligned_res_colors = if has_user_colors {
        puzzle.aligned_result_colors(res_max)
    } else {
        None
    };

    let (colors, bitmap, default_piece_color, default_res_color, cage_color) = if has_user_colors {
        let mut cols: Vec<BtColor> = puzzle
            .color_palette
            .iter()
            .map(|c| BtColor {
                r: c.r,
                g: c.g,
                b: c.b,
            })
            .collect();
        let mut pairs: Vec<BtColorPair> = puzzle
            .color_rules
            .iter()
            .filter(|&&(p, r)| p > 0 && r > 0)
            .map(|&(p, r)| BtColorPair {
                piece: (p - 1) as u16,
                result: (r - 1) as u16,
            })
            .collect();
        let cage_c = if has_cage {
            report.push_adapted(
                "Immovable Cage",
                "Converted the fixed Cage into a heavy color-locked \"Cage\" piece so BurrTools keeps it stationary.",
            );
            cols.push(BtColor {
                r: 120,
                g: 130,
                b: 145,
            });
            let c_idx = cols.len() as u16;
            pairs.push(BtColorPair {
                piece: c_idx - 1,
                result: c_idx - 1,
            });
            c_idx
        } else {
            0u16
        };
        (cols, pairs, 0u16, 0u16, cage_c)
    } else if has_cage {
        report.push_adapted(
            "Immovable Cage",
            "Converted the fixed Cage into a heavy color-locked \"Cage\" piece so BurrTools keeps it stationary.",
        );
        (
            vec![
                BtColor {
                    r: 120,
                    g: 130,
                    b: 145,
                },
                BtColor {
                    r: 195,
                    g: 145,
                    b: 85,
                },
            ],
            vec![
                BtColorPair {
                    piece: 0,
                    result: 0,
                },
                BtColorPair {
                    piece: 1,
                    result: 1,
                },
            ],
            2u16,
            2u16,
            1u16,
        )
    } else {
        (Vec::new(), Vec::new(), 0u16, 0u16, 0u16)
    };

    // Prepare trimmed movable pieces & deduplicate identical shapes up to 24 rotations.
    let mut shapes: Vec<BtVoxelShape> = Vec::new();
    let mut canon_grids: Vec<VoxelGrid> = Vec::new();
    let mut canon_colors: Vec<Option<VoxelGrid>> = Vec::new();
    let mut canon_names: Vec<String> = Vec::new();
    let mut canon_groups: Vec<u16> = Vec::new();
    let mut canon_weights: Vec<u32> = Vec::new();
    let mut group_counts: Vec<usize> = Vec::new();
    let mut ps_piece_group: Vec<Option<usize>> = vec![None; puzzle.pieces.len()];
    let mut empty_pieces = 0usize;
    let mut total_piece_blocks = 0usize;

    for (i, piece) in puzzle.pieces.iter().enumerate() {
        let mut trimmed = piece.clone();
        let mut trimmed_colors = if has_user_colors {
            puzzle.aligned_piece_colors(i).unwrap_or_default()
        } else {
            VoxelGrid::default()
        };
        if !trimmed.trim_with_colors(&mut trimmed_colors) {
            empty_pieces += 1;
            continue;
        }
        let trimmed_colors_opt = (trimmed_colors.max == trimmed.max
            && trimmed_colors.count_nonzero() > 0)
            .then_some(trimmed_colors);
        total_piece_blocks += trimmed.count_nonzero();
        let pname = puzzle.piece_name(i).trim().to_string();
        let pgrp = puzzle.piece_group(i);
        let pwt = puzzle.piece_weight(i);

        let group_idx = if options.deduplicate_pieces {
            canon_grids.iter().enumerate().position(|(gi, cg)| {
                canon_names[gi] == pname
                    && canon_groups[gi] == pgrp
                    && canon_weights[gi] == pwt
                    && same_shape_under_rotation(
                        cg,
                        canon_colors[gi].as_ref(),
                        &trimmed,
                        trimmed_colors_opt.as_ref(),
                    )
            })
        } else {
            None
        };

        if let Some(gi) = group_idx {
            group_counts[gi] += 1;
            ps_piece_group[i] = Some(gi);
        } else {
            let gi = canon_grids.len();
            let mut voxels = Vec::with_capacity(VoxelGrid::calc_size(trimmed.max));
            for z in 0..trimmed.max.z {
                for y in 0..trimmed.max.y {
                    for x in 0..trimmed.max.x {
                        let st = if trimmed.get(x, y, z) != 0 { 1 } else { 0 };
                        let col = if st == 0 {
                            0
                        } else if let Some(ref tc) = trimmed_colors_opt {
                            tc.get(x, y, z) as u16
                        } else {
                            default_piece_color
                        };
                        voxels.push(BtVoxel {
                            state: st,
                            color: col,
                        });
                    }
                }
            }
            let bt_name = if !pname.is_empty() {
                pname.clone()
            } else {
                format!("Piece {}", gi + 1)
            };
            shapes.push(BtVoxelShape {
                dims: trimmed.max,
                name: Some(bt_name),
                weight: pwt,
                shape_type: 0,
                voxels,
            });
            canon_grids.push(trimmed);
            canon_colors.push(trimmed_colors_opt);
            canon_names.push(pname);
            canon_groups.push(pgrp);
            canon_weights.push(pwt);
            group_counts.push(1);
            ps_piece_group[i] = Some(gi);
        }
    }

    if empty_pieces > 0 {
        report.push_omitted(
            format!("{empty_pieces} empty piece(s)"),
            "Empty piece grids were skipped during export.",
        );
    }

    // Assign BurrTools slot indices in grouped order matching `<problems><problem><shapes>`.
    let mut problem_shapes: Vec<BtProblemShape> = Vec::new();
    let mut slot_for_ps_piece: Vec<Option<usize>> = vec![None; puzzle.pieces.len()];
    let mut next_slot = 0usize;

    for (gi, &cnt) in group_counts.iter().enumerate() {
        problem_shapes.push(BtProblemShape {
            id: gi,
            count: Some(cnt),
            min: None,
            max: None,
            group: canon_groups[gi] as u32,
        });
        for (ps_idx, g_opt) in ps_piece_group.iter().enumerate() {
            if *g_opt == Some(gi) {
                slot_for_ps_piece[ps_idx] = Some(next_slot);
                next_slot += 1;
            }
        }
    }

    // Optional Cage shape (last slot, heavy weight).
    let cage_slot = if let Some(ref cg) = aligned_cage {
        let cage_shape_id = shapes.len();
        let voxels: Vec<BtVoxel> = (0..res_max.z)
            .flat_map(|z| (0..res_max.y).map(move |y| (y, z)))
            .flat_map(|(y, z)| {
                (0..res_max.x).map(move |x| {
                    let st = if cg.get(x, y, z) != 0 { 1 } else { 0 };
                    BtVoxel {
                        state: st,
                        color: if st != 0 { cage_color } else { 0 },
                    }
                })
            })
            .collect();
        shapes.push(BtVoxelShape {
            dims: res_max,
            name: Some("Cage".to_string()),
            weight: (next_slot as u32 + 1).max(2),
            shape_type: 0,
            voxels,
        });
        problem_shapes.push(BtProblemShape {
            id: cage_shape_id,
            count: Some(1),
            min: None,
            max: None,
            group: 0,
        });
        let s = next_slot;
        next_slot += 1;
        Some(s)
    } else {
        None
    };

    let total_slots = next_slot;

    // Build Result shape (`#` = required/fixed, `+` = optional/variable).
    let effective_result = puzzle.effective_result_without_cage();
    let eff_res_blocks = effective_result.count_nonzero();
    let all_fixed = total_piece_blocks == eff_res_blocks && eff_res_blocks > 0;
    let edge_grid = if !all_fixed {
        let eg = if puzzle.edge_edited {
            puzzle.edge.resized(res_max)
        } else {
            effective_result.default_edge_grid(false)
        };
        (eg.count_nonzero() > 0).then_some(eg)
    } else {
        None
    };

    if !all_fixed && edge_grid.is_some() {
        report.push_adapted(
            "Must contain / Edge shell",
            "Required 'Must contain' voxels were exported as fixed (#) and remaining result voxels as variable (+).",
        );
    } else if !all_fixed && edge_grid.is_none() {
        report.push_adapted(
            "Empty 'Must contain' (all optional)",
            "Exported all effective result voxels as variable (+) so empty spaces may appear anywhere.",
        );
    }

    let result_shape_id = shapes.len();
    let mut res_voxels = Vec::with_capacity(VoxelGrid::calc_size(res_max));
    for z in 0..res_max.z {
        for y in 0..res_max.y {
            for x in 0..res_max.x {
                let is_cage = aligned_cage.as_ref().is_some_and(|cg| cg.get(x, y, z) != 0);
                if is_cage {
                    res_voxels.push(BtVoxel {
                        state: 1,
                        color: cage_color,
                    });
                } else if effective_result.get(x, y, z) != 0 {
                    let st = if all_fixed {
                        1
                    } else if let Some(ref eg) = edge_grid {
                        if eg.get(x, y, z) != 0 {
                            1
                        } else {
                            2
                        }
                    } else {
                        2
                    };
                    let col = if let Some(ref rc) = aligned_res_colors {
                        rc.get(x, y, z) as u16
                    } else {
                        default_res_color
                    };
                    res_voxels.push(BtVoxel {
                        state: st,
                        color: col,
                    });
                } else {
                    res_voxels.push(BtVoxel { state: 0, color: 0 });
                }
            }
        }
    }
    shapes.push(BtVoxelShape {
        dims: res_max,
        name: Some("Result".to_string()),
        weight: 1,
        shape_type: 0,
        voxels: res_voxels,
    });

    // Build solutions.
    let mut bt_solutions = Vec::new();
    let mut skipped_solutions = 0usize;
    let mut exported_sep_trees = 0usize;
    let mut omitted_cameras = 0usize;
    let mut omitted_movies = 0usize;
    let mut omitted_uniqueness = 0usize;

    if options.include_solutions {
        for (sol_idx, sol) in puzzle.solutions.iter().enumerate() {
            let mut assembly: Vec<Option<BtPlacement>> = vec![None; total_slots];
            let mut init_pos: BTreeMap<usize, [i32; 3]> = BTreeMap::new();
            let mut ok = true;

            for (ps_idx, g_opt) in ps_piece_group.iter().enumerate() {
                let (Some(gi), Some(slot)) = (*g_opt, slot_for_ps_piece[ps_idx]) else {
                    continue;
                };
                if let Some(bt_pl) =
                    recover_piece_bt_placement(&canon_grids[gi], &sol.grid, (ps_idx + 1) as u8)
                {
                    init_pos.insert(
                        slot,
                        [bt_pl.dx as i32, bt_pl.dy as i32, bt_pl.dz as i32],
                    );
                    assembly[slot] = Some(bt_pl);
                } else {
                    ok = false;
                    break;
                }
            }

            if !ok {
                skipped_solutions += 1;
                continue;
            }

            if let Some(cs) = cage_slot {
                assembly[cs] = Some(BtPlacement {
                    dx: 0,
                    dy: 0,
                    dz: 0,
                    rot: 0,
                });
                init_pos.insert(cs, [0, 0, 0]);
            }

            let separation = if options.include_disassembly && sol.shifts.len() > 1 {
                let active_slots: Vec<usize> = (0..total_slots).collect();
                let shift_refs: Vec<&ShiftEntry> = sol.shifts.iter().skip(1).collect();
                let sep = build_bt_separation(
                    None,
                    &active_slots,
                    &init_pos,
                    &shift_refs,
                    &slot_for_ps_piece,
                    sol.grid.max,
                );
                if sep.is_some() {
                    exported_sep_trees += 1;
                }
                sep
            } else {
                None
            };

            omitted_cameras += sol.shifts.iter().filter(|sh| sh.camera.is_some()).count();
            if sol.movie.is_some() {
                omitted_movies += 1;
            }
            if sol.uniqueness.is_some() {
                omitted_uniqueness += 1;
            }

            bt_solutions.push(BtSolution {
                asm_num: Some(sol_idx as u64),
                sol_num: Some(sol_idx as u64),
                assembly,
                separation_info: if separation.is_none() {
                    sol.separation_info.clone()
                } else {
                    None
                },
                separation,
            });
        }
    }

    let prob_state = if !bt_solutions.is_empty() || puzzle.solve_finished {
        2
    } else {
        0
    };
    let doc = BurrToolsDocument {
        version: 2,
        grid_type: 0,
        colors,
        shapes,
        problems: vec![BtProblem {
            name: Some(options.problem_name.clone()),
            state: Some(prob_state),
            assemblies: (puzzle.stats.solutions_assembled > 0)
                .then_some(puzzle.stats.solutions_assembled as u64)
                .or_else(|| (!bt_solutions.is_empty()).then_some(bt_solutions.len() as u64)),
            solutions_count: (!bt_solutions.is_empty()).then_some(bt_solutions.len() as u64),
            time_secs: Some(puzzle.stats.msecs_elapsed / 1000),
            shapes: problem_shapes,
            result_id: Some(result_shape_id),
            bitmap,
            solutions: bt_solutions,
            has_assembler: false,
        }],
        comment: (!puzzle.info.is_empty()).then(|| puzzle.info.join("\n")),
        comment_popup: puzzle.info_popup && !puzzle.info.is_empty(),
        was_compressed: options.compress,
    };

    let bytes = serialize_burrtools_doc(&doc, options.compress)?;

    // Build comprehensive export compatibility report.
    let n_piece_shapes = group_counts.len();
    let n_exported_sols = doc.problems[0].solutions.len();
    report.push_summary(format!(
        "Shapes: {} piece ({} slot(s)){}, Result: {}x{}x{}, Solutions: {} (move trees: {}), {}",
        n_piece_shapes,
        total_slots - usize::from(has_cage),
        if has_cage { " + 1 cage" } else { "" },
        res_max.x,
        res_max.y,
        res_max.z,
        n_exported_sols,
        exported_sep_trees,
        if options.compress {
            "gzipped .xmpuzzle"
        } else {
            "plain XML"
        }
    ));

    if !puzzle.placement_volumes.is_empty() {
        report.push_omitted(
            format!("{} placement volume(s)", puzzle.placement_volumes.len()),
            "BurrTools has no equivalent to PuzzleSolver3D placement volume envelopes.",
        );
    }

    let piece_placement_lists = puzzle
        .piece_placements
        .iter()
        .filter(|p| p.is_some())
        .count();
    if piece_placement_lists > 0 {
        report.push_omitted(
            format!("Saved piece placements ({piece_placement_lists} piece(s))"),
            "Precomputed solver placement lists are not supported in BurrTools.",
        );
    }

    if !puzzle.generated_solutions.is_empty() {
        report.push_omitted(
            format!("{} generated candidate(s)", puzzle.generated_solutions.len()),
            "BurrTools does not store PuzzleSolver3D burr generator candidates.",
        );
    }

    if puzzle.generator_state.is_some() || puzzle.generator_stats.is_some() {
        report.push_omitted(
            "Burr generator state / stats",
            "PuzzleSolver3D generator settings, progress, and checkpoints are not supported in BurrTools.",
        );
    }

    if !puzzle.solve_log.is_empty() {
        report.push_omitted(
            format!("Solve engine log ({} line(s))", puzzle.solve_log.len()),
            "BurrTools does not have a solve engine log section.",
        );
    }

    if omitted_movies > 0 {
        report.push_omitted(
            format!("Movie timeline(s) ({omitted_movies} solution(s))"),
            "BurrTools does not support PuzzleSolver3D movie editor timelines or keyframes.",
        );
    }

    if omitted_cameras > 0 {
        report.push_omitted(
            format!("{omitted_cameras} saved camera viewpoint(s)"),
            "BurrTools does not store per-move camera poses.",
        );
    }

    if omitted_uniqueness > 0 {
        report.push_omitted(
            format!("Uniqueness report(s) ({omitted_uniqueness} solution(s))"),
            "BurrTools does not store PuzzleSolver3D uniqueness verification metadata.",
        );
    }

    if puzzle.options.allow_doubles {
        report.push_omitted(
            "Option: Allow doubles",
            "BurrTools does not import PuzzleSolver3D's 'Allow doubles' solver option.",
        );
    }
    if !puzzle.options.disassemble {
        report.push_omitted(
            "Option: Disassemble disabled",
            "BurrTools does not import PuzzleSolver3D's assembly-only toggle.",
        );
    }
    if !puzzle.options.save_solutions {
        report.push_omitted(
            "Option: Save solutions disabled",
            "BurrTools does not import PuzzleSolver3D's 'Save solutions' toggle.",
        );
    }
    if puzzle.options.scan_for_placement {
        report.push_omitted(
            "Option: Scan for placement",
            "BurrTools does not support PuzzleSolver3D's 'Scan for placement' option.",
        );
    }

    if skipped_solutions > 0 {
        report.push_omitted(
            format!("{skipped_solutions} unconverted solution(s)"),
            "Skipped solution(s) whose pieces could not be matched to the exported piece shapes.",
        );
    }

    if !options.include_solutions && !puzzle.solutions.is_empty() {
        report.push_omitted(
            format!("{} solution(s) excluded", puzzle.solutions.len()),
            "Solutions were excluded by export options.",
        );
    }

    Ok((bytes, report))
}

/// Export a `Puzzle` directly to a BurrTools `.xmpuzzle` file on disk.
pub fn write_burrtools_file(
    path: impl AsRef<Path>,
    puzzle: &Puzzle,
    options: &BurrToolsExportOptions,
) -> Result<ConversionReport, BurrToolsError> {
    let (bytes, report) = export_burrtools_with_report(puzzle, options)?;
    fs::write(path, bytes)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ps_matrix(rot: u8) -> [[i16; 3]; 3] {
        let probe = Int3D::new(10, 20, 30);
        let (o, _) = do_rot(rot, Int3D::ZERO, probe);
        let (ex, _) = do_rot(rot, Int3D::new(1, 0, 0), probe);
        let (ey, _) = do_rot(rot, Int3D::new(0, 1, 0), probe);
        let (ez, _) = do_rot(rot, Int3D::new(0, 0, 1), probe);
        [
            [ex.x - o.x, ey.x - o.x, ez.x - o.x],
            [ex.y - o.y, ey.y - o.y, ez.y - o.y],
            [ex.z - o.z, ey.z - o.z, ez.z - o.z],
        ]
    }

    #[test]
    fn rotation_tables_are_exact_bijection() {
        for bt in 0..24usize {
            let m = BT_ROT_MATRICES[bt];
            let det = (m[0][0] as i32)
                * ((m[1][1] * m[2][2] - m[1][2] * m[2][1]) as i32)
                - (m[0][1] as i32) * ((m[1][0] * m[2][2] - m[1][2] * m[2][0]) as i32)
                + (m[0][2] as i32) * ((m[1][0] * m[2][1] - m[1][1] * m[2][0]) as i32);
            assert_eq!(det, 1, "bt rot {bt} det != 1");

            let ps = BT_TO_PS_ROT[bt];
            assert_eq!(PS_TO_BT_ROT[ps as usize], bt as u8);
            assert_eq!(ps_matrix(ps), m, "matrix mismatch for bt={bt} ps={ps}");
        }
    }

    #[test]
    fn voxel_token_roundtrip() {
        let shape = BtVoxelShape {
            dims: Int3D::new(3, 2, 1),
            name: None,
            weight: 1,
            shape_type: 0,
            voxels: parse_voxel_tokens("_ # + #1 +2 #12", 6).expect("parse tokens"),
        };
        assert_eq!(shape.voxels[0], BtVoxel { state: 0, color: 0 });
        assert_eq!(shape.voxels[1], BtVoxel { state: 1, color: 0 });
        assert_eq!(shape.voxels[2], BtVoxel { state: 2, color: 0 });
        assert_eq!(shape.voxels[3], BtVoxel { state: 1, color: 1 });
        assert_eq!(shape.voxels[4], BtVoxel { state: 2, color: 2 });
        assert_eq!(shape.voxels[5], BtVoxel { state: 1, color: 12 });
        assert_eq!(encode_voxel_grid_str(&shape), "_#+#1+2#12");
    }

    #[test]
    fn draculas_dental_desaster_import_solve_and_roundtrip() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let path = manifest_dir.join("../../test-data/local/bur-tools/DraculasDentalDesaster.xmpuzzle");
        if !path.exists() {
            return;
        }
        let doc = parse_burrtools_file(&path).expect("parse DraculasDentalDesaster.xmpuzzle");
        let (puzzle, report) =
            import_burrtools_problem(&doc, &BurrToolsImportOptions::default())
                .expect("import DraculasDentalDesaster");

        assert_eq!(puzzle.pieces.len(), 9);
        assert_eq!(puzzle.color_palette.len(), 2);
        assert_eq!(puzzle.color_palette[0], ConstraintColor::new(245, 19, 64));
        assert_eq!(puzzle.color_palette[1], ConstraintColor::new(118, 114, 124));
        assert_eq!(puzzle.color_rules, vec![(1, 1), (2, 2)]);
        assert!(puzzle.result_colors.count_nonzero() > 0);
        assert!(puzzle.piece_colors.iter().all(|g| g.count_nonzero() > 0));
        assert!(
            !report.has_omissions(),
            "unexpected omissions: {:?}",
            report.notes
        );

        // Solve from scratch and verify color constraints yield the exact 1 unique solution!
        let mut solve_puz = puzzle.clone();
        solve_puz.solutions.clear();
        solve_puz.solve_analyzed = false;
        solve_puz.solve_started = false;
        solve_puz.solve_finished = false;
        let solved = puzzlesolver_core::solve_puzzle(&solve_puz).expect("solve Dracula");
        assert_eq!(
            solved.solutions.len(),
            1,
            "Dracula's Dental Disaster should have exactly 1 unique disassemblable solution (assembled={})",
            solved.stats.solutions_assembled
        );

        // Round-trip through .puz
        let puz_bytes = crate::serialize_puz_bytes(&puzzle);
        let reparsed_puz = crate::parse_puz_bytes(&puz_bytes).expect("reparse .puz");
        assert_eq!(reparsed_puz.color_palette, puzzle.color_palette);
        assert_eq!(reparsed_puz.color_rules, puzzle.color_rules);
        assert_eq!(reparsed_puz.result_colors, puzzle.result_colors);
        assert_eq!(reparsed_puz.piece_colors, puzzle.piece_colors);

        // Round-trip through .xmpuzzle
        let (bt_bytes, bt_report) =
            export_burrtools_with_report(&puzzle, &BurrToolsExportOptions::default())
                .expect("export .xmpuzzle");
        assert!(!bt_report.has_omissions());
        let bt_doc = parse_burrtools_bytes(&bt_bytes).expect("reparse .xmpuzzle");
        let (reimported, _) =
            import_burrtools_problem(&bt_doc, &BurrToolsImportOptions::default())
                .expect("reimport .xmpuzzle");
        assert_eq!(reimported.color_palette, puzzle.color_palette);
        assert_eq!(reimported.color_rules, puzzle.color_rules);
        assert_eq!(reimported.result_colors, puzzle.result_colors);
        assert_eq!(reimported.piece_colors.len(), puzzle.piece_colors.len());
    }
}
