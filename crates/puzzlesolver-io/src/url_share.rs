use std::fmt;
use std::io::{Read, Write};

use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use puzzlesolver_core::{
    disassemble_solution, extract_pieces_from_solution, AnalysisResult, AnalyzedPiece, Int3D,
    PiecePlacement, Puzzle, PuzzleSolution, RotationOffsets, VoxelGrid, MAX_DIM, MAX_PIECES,
};

/// Base website URL used when exporting shareable puzzle links.
pub const SHARE_BASE_URL: &str = "https://puzzle.kmn.info";

/// Current binary format version number (16-bit unsigned little-endian).
pub const URL_SHARE_FORMAT_VERSION: u16 = 1;

/// Header byte length for version 1:
/// `version_nr (u16) + num_pieces (u16) + dim_x (u16) + dim_y (u16) + dim_z (u16)`.
const HEADER_LEN: usize = 10;

/// Trailing 16-bit flags bitmask (present after the cell stream when non-zero):
/// bit 0 (LSB / last bit): the last piece (`num_pieces`) is the immovable cage.
pub const URL_SHARE_FLAG_LAST_PIECE_IS_CAGE: u16 = 1 << 0;

/// Upper bound on decompressed payload size (24^3 * 6 bits/cell + header + flags = 10,380 bytes).
const MAX_DECOMPRESSED_BYTES: usize = 16_384;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UrlShareError {
    EmptyInput,
    EmptySolution,
    InvalidDimensions(i16, i16, i16),
    InvalidPieceCount(usize),
    InvalidBase64(String),
    DecompressionFailed(String),
    TruncatedData,
    UnsupportedVersion(u16),
    InvalidCellValue { value: u32, max_allowed: u32 },
    MissingPiece(u8),
}

impl fmt::Display for UrlShareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "URL or puzzle code is empty"),
            Self::EmptySolution => write!(f, "Solution has no occupied piece voxels"),
            Self::InvalidDimensions(x, y, z) => {
                write!(f, "Invalid puzzle dimensions {x}x{y}x{z} (must be 1..={MAX_DIM})")
            }
            Self::InvalidPieceCount(n) => {
                write!(f, "Invalid piece count {n} (must be 1..={MAX_PIECES})")
            }
            Self::InvalidBase64(msg) => write!(f, "Invalid Base64 puzzle data: {msg}"),
            Self::DecompressionFailed(msg) => write!(f, "Invalid compressed puzzle data: {msg}"),
            Self::TruncatedData => write!(f, "Shared puzzle data is truncated or incomplete"),
            Self::UnsupportedVersion(v) => {
                write!(
                    f,
                    "Unsupported shared puzzle format version {v} (max supported: {URL_SHARE_FORMAT_VERSION})"
                )
            }
            Self::InvalidCellValue { value, max_allowed } => {
                write!(
                    f,
                    "Corrupt puzzle data: cell value {value} exceeds maximum {max_allowed}"
                )
            }
            Self::MissingPiece(p) => {
                write!(f, "Corrupt puzzle data: piece {p} has no occupied voxels")
            }
        }
    }
}

impl std::error::Error for UrlShareError {}

/// Minimum number of bits per voxel needed to represent `0..=(num_pieces + 1)`:
/// - `0`: empty (outside result)
/// - `1..=num_pieces`: occupied by piece `1..=num_pieces` (and filled in result)
/// - `num_pieces + 1`: empty internal voxel inside `result`
#[inline]
pub fn bits_per_cell(num_pieces: u16) -> u32 {
    let max_val = (num_pieces as u32).saturating_add(1);
    (32 - max_val.leading_zeros()).max(1)
}

/// Encode `sol` (along with the effective `Result` mask from `puzzle`) into a compact
/// URL-safe Base64 string (version 1 binary stream).
pub fn encode_solution_payload(
    puzzle: &Puzzle,
    sol: &PuzzleSolution,
) -> Result<String, UrlShareError> {
    let max = sol.grid.max;
    if max.x <= 0
        || max.y <= 0
        || max.z <= 0
        || max.x > MAX_DIM as i16
        || max.y > MAX_DIM as i16
        || max.z > MAX_DIM as i16
    {
        return Err(UrlShareError::InvalidDimensions(max.x, max.y, max.z));
    }

    // Collect distinct movable piece IDs present in the solution and map them densely to 1..=P.
    let mut present = [false; 256];
    for &v in &sol.grid.data {
        if v != 0 {
            present[v as usize] = true;
        }
    }
    let mut remap = [0u16; 256];
    let mut movable_pieces: u16 = 0;
    for id in 1..=255usize {
        if present[id] {
            movable_pieces += 1;
            if (movable_pieces as usize) > MAX_PIECES {
                return Err(UrlShareError::InvalidPieceCount(movable_pieces as usize));
            }
            remap[id] = movable_pieces;
        }
    }
    if movable_pieces == 0 {
        return Err(UrlShareError::EmptySolution);
    }

    let total_cells = sol.grid.data.len();

    // If the puzzle has an immovable cage, encode it as the last piece (`movable_pieces + 1`)
    // and set `URL_SHARE_FLAG_LAST_PIECE_IS_CAGE` in the trailing flags word.
    let cage_grid = puzzle.aligned_cage(max);
    let has_cage = cage_grid.as_ref().is_some_and(|cg| {
        cg.data
            .iter()
            .zip(sol.grid.data.iter())
            .any(|(&c, &s)| c != 0 && s == 0)
    });
    let num_pieces = if has_cage {
        movable_pieces + 1
    } else {
        movable_pieces
    };
    let flags: u16 = if has_cage {
        URL_SHARE_FLAG_LAST_PIECE_IS_CAGE
    } else {
        0
    };

    // Determine effective Result mask matching `max`.
    let result_mask: Vec<bool> = if puzzle.result.max == max && puzzle.result.count_nonzero() > 0 {
        puzzle.result.data.iter().map(|&v| v != 0).collect()
    } else {
        let mut mask = vec![false; total_cells];
        let mut any_pv = false;
        for pv in &puzzle.placement_volumes {
            if pv.max == max && pv.count_nonzero() > 0 {
                any_pv = true;
                for (i, &v) in pv.data.iter().enumerate() {
                    if v != 0 {
                        mask[i] = true;
                    }
                }
            }
        }
        if !any_pv {
            for (i, &v) in sol.grid.data.iter().enumerate() {
                if v != 0 {
                    mask[i] = true;
                }
            }
        }
        mask
    };

    let bpc = bits_per_cell(num_pieces) as usize;
    let payload_bytes = (total_cells * bpc).div_ceil(8);
    let flags_bytes = if flags != 0 { 2 } else { 0 };
    let mut bytes = Vec::with_capacity(HEADER_LEN + payload_bytes + flags_bytes);

    // 10-byte little-endian header.
    bytes.extend_from_slice(&URL_SHARE_FORMAT_VERSION.to_le_bytes());
    bytes.extend_from_slice(&num_pieces.to_le_bytes());
    bytes.extend_from_slice(&(max.x as u16).to_le_bytes());
    bytes.extend_from_slice(&(max.y as u16).to_le_bytes());
    bytes.extend_from_slice(&(max.z as u16).to_le_bytes());

    // LSB-first bit-packed voxel stream.
    let cage_val = num_pieces as u32;
    let result_only_val = (num_pieces as u32) + 1;
    let mut bit_buf: u64 = 0;
    let mut bit_cnt: usize = 0;
    for i in 0..total_cells {
        let raw = sol.grid.data[i];
        let val: u32 = if raw != 0 {
            remap[raw as usize] as u32
        } else if has_cage && cage_grid.as_ref().is_some_and(|cg| cg.data[i] != 0) {
            cage_val
        } else if result_mask[i] {
            result_only_val
        } else {
            0
        };
        bit_buf |= (val as u64) << bit_cnt;
        bit_cnt += bpc;
        while bit_cnt >= 8 {
            bytes.push((bit_buf & 0xFF) as u8);
            bit_buf >>= 8;
            bit_cnt -= 8;
        }
    }
    if bit_cnt > 0 {
        bytes.push((bit_buf & 0xFF) as u8);
    }
    if flags != 0 {
        bytes.extend_from_slice(&flags.to_le_bytes());
    }

    // Headerless raw DEFLATE compression (RFC 1951, zero wrapper overhead).
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    encoder
        .write_all(&bytes)
        .map_err(|e| UrlShareError::DecompressionFailed(e.to_string()))?;
    let compressed = encoder
        .finish()
        .map_err(|e| UrlShareError::DecompressionFailed(e.to_string()))?;

    Ok(encode_base64_url(&compressed))
}

/// Encode `sol` into a full shareable URL (`https://puzzle.kmn.info?puzzle=...`).
pub fn encode_solution_url(
    puzzle: &Puzzle,
    sol: &PuzzleSolution,
) -> Result<String, UrlShareError> {
    let payload = encode_solution_payload(puzzle, sol)?;
    Ok(format!("{SHARE_BASE_URL}?puzzle={payload}"))
}

/// Extract the `puzzle` parameter from a full URL, query string, or raw Base64 payload.
pub fn extract_puzzle_query_param(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    // Strip any URL fragment (`#...`).
    let without_frag = trimmed.split('#').next().unwrap_or(trimmed).trim();

    // If there is a `?`, parse query key/value pairs after it.
    let query_opt = if let Some((_, q)) = without_frag.split_once('?') {
        Some(q)
    } else if without_frag.contains("puzzle=") {
        Some(without_frag)
    } else {
        None
    };

    let raw_val = if let Some(query) = query_opt {
        let mut found = None;
        for part in query.split('&') {
            if let Some((k, v)) = part.split_once('=') {
                if k.trim().eq_ignore_ascii_case("puzzle") {
                    found = Some(v.trim());
                    break;
                }
            }
        }
        found.unwrap_or("")
    } else {
        without_frag
    };

    percent_decode(raw_val)
}

/// Decode a full shareable URL, query string, or raw Base64 payload into a playable `Puzzle`.
pub fn decode_solution_url(input: &str) -> Result<Puzzle, UrlShareError> {
    let payload = extract_puzzle_query_param(input);
    if payload.is_empty() {
        return Err(UrlShareError::EmptyInput);
    }
    decode_solution_payload(&payload)
}

/// Decode a Base64 solution payload into a complete `Puzzle` (pieces, result, and disassembled solution).
pub fn decode_solution_payload(payload: &str) -> Result<Puzzle, UrlShareError> {
    let cleaned = payload.trim();
    if cleaned.is_empty() {
        return Err(UrlShareError::EmptyInput);
    }
    let compressed = decode_base64_url(cleaned)?;
    let mut decoder = DeflateDecoder::new(compressed.as_slice());
    let mut bytes = Vec::new();
    decoder
        .by_ref()
        .take((MAX_DECOMPRESSED_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| UrlShareError::DecompressionFailed(e.to_string()))?;
    if bytes.len() > MAX_DECOMPRESSED_BYTES {
        return Err(UrlShareError::DecompressionFailed(
            "decompressed payload exceeds maximum allowed size".to_string(),
        ));
    }
    if bytes.len() < HEADER_LEN {
        return Err(UrlShareError::TruncatedData);
    }

    let version = u16::from_le_bytes([bytes[0], bytes[1]]);
    if version != URL_SHARE_FORMAT_VERSION {
        return Err(UrlShareError::UnsupportedVersion(version));
    }

    let num_pieces = u16::from_le_bytes([bytes[2], bytes[3]]);
    if num_pieces == 0 || (num_pieces as usize) > MAX_PIECES + 1 {
        return Err(UrlShareError::InvalidPieceCount(num_pieces as usize));
    }

    let dx = u16::from_le_bytes([bytes[4], bytes[5]]);
    let dy = u16::from_le_bytes([bytes[6], bytes[7]]);
    let dz = u16::from_le_bytes([bytes[8], bytes[9]]);
    if dx == 0
        || dy == 0
        || dz == 0
        || (dx as usize) > MAX_DIM
        || (dy as usize) > MAX_DIM
        || (dz as usize) > MAX_DIM
    {
        return Err(UrlShareError::InvalidDimensions(
            dx as i16, dy as i16, dz as i16,
        ));
    }

    let max = Int3D::new(dx as i16, dy as i16, dz as i16);
    let total_cells = (dx as usize) * (dy as usize) * (dz as usize);
    let bpc = bits_per_cell(num_pieces) as usize;
    let needed_payload = (total_cells * bpc).div_ceil(8);
    let flags_offset = HEADER_LEN + needed_payload;
    if bytes.len() < flags_offset {
        return Err(UrlShareError::TruncatedData);
    }

    // Optional trailing flags behind the cell stream (u16 little-endian, or 0 if absent).
    let flags: u16 = if bytes.len() >= flags_offset + 2 {
        u16::from_le_bytes([bytes[flags_offset], bytes[flags_offset + 1]])
    } else if bytes.len() == flags_offset + 1 {
        bytes[flags_offset] as u16
    } else {
        0
    };
    let last_piece_is_cage = (flags & URL_SHARE_FLAG_LAST_PIECE_IS_CAGE) != 0;
    let movable_pieces = if last_piece_is_cage {
        if num_pieces < 2 {
            return Err(UrlShareError::InvalidPieceCount(0));
        }
        num_pieces - 1
    } else {
        if (num_pieces as usize) > MAX_PIECES {
            return Err(UrlShareError::InvalidPieceCount(num_pieces as usize));
        }
        num_pieces
    };

    let mask: u64 = (1u64 << bpc) - 1;
    let max_val = (num_pieces as u32) + 1;
    let mut sol_grid = VoxelGrid::new(max);
    let mut result_grid = VoxelGrid::new(max);
    let mut cage_grid = last_piece_is_cage.then(|| VoxelGrid::new(max));
    let mut piece_counts = vec![0usize; num_pieces as usize];

    let mut byte_idx = HEADER_LEN;
    let mut bit_buf: u64 = 0;
    let mut bit_cnt: usize = 0;

    for i in 0..total_cells {
        while bit_cnt < bpc {
            bit_buf |= (bytes[byte_idx] as u64) << bit_cnt;
            byte_idx += 1;
            bit_cnt += 8;
        }
        let val = (bit_buf & mask) as u32;
        bit_buf >>= bpc;
        bit_cnt -= bpc;

        if val > max_val {
            return Err(UrlShareError::InvalidCellValue {
                value: val,
                max_allowed: max_val,
            });
        }
        if val >= 1 && val <= movable_pieces as u32 {
            sol_grid.data[i] = val as u8;
            result_grid.data[i] = 1;
            piece_counts[(val - 1) as usize] += 1;
        } else if last_piece_is_cage && val == num_pieces as u32 {
            if let Some(ref mut cg) = cage_grid {
                cg.data[i] = 1;
            }
            piece_counts[(val - 1) as usize] += 1;
        } else if val == max_val {
            // Internal empty voxel inside Result.
            result_grid.data[i] = 1;
        }
    }

    for (idx, &cnt) in piece_counts.iter().enumerate() {
        if cnt == 0 {
            return Err(UrlShareError::MissingPiece((idx + 1) as u8));
        }
    }

    // Disassemble the exact assembled grid (against the cage if present) so the recipient gets
    // a playable animation immediately.
    let shifts =
        disassemble_assembled_grid(&sol_grid, movable_pieces as usize, cage_grid.as_ref())
            .unwrap_or_default();
    let sol = PuzzleSolution::new(sol_grid, Vec::new(), shifts);
    let pieces = extract_pieces_from_solution(&sol);

    let mut puzzle = Puzzle::new();
    puzzle.result = result_grid;
    if let Some(cg) = cage_grid {
        puzzle.cage = cg;
    }
    puzzle.pieces = pieces;
    puzzle.piece_groups = vec![0; puzzle.pieces.len()];
    puzzle.piece_weights = vec![1; puzzle.pieces.len()];
    puzzle.stats.solutions_assembled = 1;
    puzzle.stats.solutions_disassembled = i64::from(!sol.shifts.is_empty());
    puzzle.solutions.push(sol);
    puzzle.info.push("Shared via PuzzleSolver3D URL".to_string());

    Ok(puzzle)
}

/// Run the rectilinear BFS disassembler directly on an already-assembled `VoxelGrid`
/// (`1..=piece_count` piece IDs, optional immovable cage, no placement search required).
fn disassemble_assembled_grid(
    sol_grid: &VoxelGrid,
    piece_count: usize,
    cage_grid: Option<&VoxelGrid>,
) -> Option<Vec<puzzlesolver_core::ShiftEntry>> {
    let max = sol_grid.max;
    let mut analyzed_pieces = Vec::with_capacity(piece_count);
    for pi in 0..piece_count {
        let color = (pi + 1) as u8;
        let mut pg = VoxelGrid::new(max);
        let mut block_count = 0usize;
        for (i, &v) in sol_grid.data.iter().enumerate() {
            if v == color {
                pg.data[i] = color;
                block_count += 1;
            }
        }
        let ro = RotationOffsets::new(&pg, max, 0, 0);
        let mut rotations: [Option<RotationOffsets>; 24] = std::array::from_fn(|_| None);
        rotations[0] = Some(ro);
        analyzed_pieces.push(AnalyzedPiece {
            color,
            canonical_index: pi + 1,
            group_count: 1,
            disasm_group: 0,
            weight: 1,
            block_count,
            rotations,
            placements: Vec::new(),
        });
    }

    let result_offsets: Vec<u16> = sol_grid
        .data
        .iter()
        .enumerate()
        .filter_map(|(i, &v)| (v != 0).then_some(i as u16))
        .collect();

    let cage_ro = cage_grid.map(|cg| RotationOffsets::new(cg, max, 0, 0));

    let analysis = AnalysisResult {
        result_max: max,
        result_offsets,
        edge_offsets: Vec::new(),
        empty_room: 0,
        cage_ro,
        result_colors: None,
        pieces: analyzed_pieces,
        sorted_indices: (0..piece_count).collect(),
        result_symmetry: [false; 24],
    };

    let placements: Vec<PiecePlacement> = (0..piece_count)
        .map(|_| PiecePlacement {
            offset: 0,
            rotation: 0,
        })
        .collect();

    disassemble_solution(&analysis, &placements, piece_count)
}

const B64URL_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn encode_base64_url(input: &[u8]) -> String {
    let mut out = String::with_capacity((input.len() * 4).div_ceil(3));
    let (chunks, rem) = input.as_chunks::<3>();
    for c in chunks {
        let n = ((c[0] as u32) << 16) | ((c[1] as u32) << 8) | (c[2] as u32);
        out.push(B64URL_ALPHABET[((n >> 18) & 63) as usize] as char);
        out.push(B64URL_ALPHABET[((n >> 12) & 63) as usize] as char);
        out.push(B64URL_ALPHABET[((n >> 6) & 63) as usize] as char);
        out.push(B64URL_ALPHABET[(n & 63) as usize] as char);
    }
    match rem.len() {
        1 => {
            let n = (rem[0] as u32) << 16;
            out.push(B64URL_ALPHABET[((n >> 18) & 63) as usize] as char);
            out.push(B64URL_ALPHABET[((n >> 12) & 63) as usize] as char);
        }
        2 => {
            let n = ((rem[0] as u32) << 16) | ((rem[1] as u32) << 8);
            out.push(B64URL_ALPHABET[((n >> 18) & 63) as usize] as char);
            out.push(B64URL_ALPHABET[((n >> 12) & 63) as usize] as char);
            out.push(B64URL_ALPHABET[((n >> 6) & 63) as usize] as char);
        }
        _ => {}
    }
    out
}

fn decode_base64_url(input: &str) -> Result<Vec<u8>, UrlShareError> {
    let mut vals: Vec<u8> = Vec::with_capacity(input.len());
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' => vals.push(b - b'A'),
            b'a'..=b'z' => vals.push(b - b'a' + 26),
            b'0'..=b'9' => vals.push(b - b'0' + 52),
            b'-' | b'+' => vals.push(62),
            b'_' | b'/' => vals.push(63),
            b'=' | b' ' | b'\r' | b'\n' | b'\t' => {}
            other => {
                return Err(UrlShareError::InvalidBase64(format!(
                    "unexpected character '{}'",
                    other as char
                )));
            }
        }
    }
    if vals.len() % 4 == 1 {
        return Err(UrlShareError::InvalidBase64(
            "invalid Base64 length".to_string(),
        ));
    }
    let mut out = Vec::with_capacity((vals.len() * 3) / 4);
    let (chunks, rem) = vals.as_chunks::<4>();
    for c in chunks {
        let n = ((c[0] as u32) << 18)
            | ((c[1] as u32) << 12)
            | ((c[2] as u32) << 6)
            | (c[3] as u32);
        out.push(((n >> 16) & 0xFF) as u8);
        out.push(((n >> 8) & 0xFF) as u8);
        out.push((n & 0xFF) as u8);
    }
    match rem.len() {
        2 => {
            let n = ((rem[0] as u32) << 18) | ((rem[1] as u32) << 12);
            out.push(((n >> 16) & 0xFF) as u8);
        }
        3 => {
            let n = ((rem[0] as u32) << 18) | ((rem[1] as u32) << 12) | ((rem[2] as u32) << 6);
            out.push(((n >> 16) & 0xFF) as u8);
            out.push(((n >> 8) & 0xFF) as u8);
        }
        _ => {}
    }
    Ok(out)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_per_cell_uses_minimal_bits_for_n_plus_2_states() {
        assert_eq!(bits_per_cell(1), 2); // 0, 1, 2
        assert_eq!(bits_per_cell(2), 2); // 0, 1, 2, 3
        assert_eq!(bits_per_cell(3), 3); // 0..=4
        assert_eq!(bits_per_cell(6), 3); // 0..=7 (6-piece burr fits in 3 bits!)
        assert_eq!(bits_per_cell(7), 4); // 0..=8
        assert_eq!(bits_per_cell(14), 4); // 0..=15
        assert_eq!(bits_per_cell(15), 5); // 0..=16
        assert_eq!(bits_per_cell(32), 6); // 0..=33
    }

    #[test]
    fn roundtrip_preserves_solution_internal_holes_and_disassembly() {
        // 3x2x1 puzzle with 2 pieces and 1 internal empty Result voxel at (1, 0, 0).
        let max = Int3D::new(3, 2, 1);
        let mut res = VoxelGrid::new(max);
        for x in 0..3 {
            for y in 0..2 {
                res.set(x, y, 0, 1);
            }
        }
        // Leave (2, 1, 0) outside Result too so we exercise all 3 states: 0, 1..=N, N+1.
        res.set(2, 1, 0, 0);

        let mut sol_grid = VoxelGrid::new(max);
        sol_grid.set(0, 0, 0, 1);
        sol_grid.set(0, 1, 0, 1);
        sol_grid.set(1, 1, 0, 1);
        sol_grid.set(2, 0, 0, 2);
        // (1, 0, 0) is empty in sol_grid, filled in res -> encoded as N+1 = 3.

        let mut puzzle = Puzzle::new();
        puzzle.result = res.clone();
        let sol = PuzzleSolution::new(sol_grid.clone(), Vec::new(), Vec::new());

        let url = encode_solution_url(&puzzle, &sol).expect("encode url");
        assert!(url.starts_with("https://puzzle.kmn.info?puzzle="));

        // Decode from full URL, query string, and raw payload.
        let decoded = decode_solution_url(&url).expect("decode full url");
        assert_eq!(decoded.result, res);
        assert_eq!(decoded.pieces.len(), 2);
        assert_eq!(decoded.solutions.len(), 1);
        assert_eq!(decoded.solutions[0].grid, sol_grid);
        assert!(
            !decoded.solutions[0].shifts.is_empty(),
            "decoded solution should be disassembled for immediate playback"
        );

        let with_extra = format!("{url}&utm_source=test#top");
        let decoded2 = decode_solution_url(&with_extra).expect("decode url with extra params");
        assert_eq!(decoded2.solutions[0].grid, sol_grid);
        assert_eq!(decoded2.result, res);
    }

    #[test]
    fn six_piece_burr_url_compresses_smaller_than_raw() {
        let max = Int3D::new(6, 6, 6);
        let mut sol_grid = VoxelGrid::new(max);
        // Realistic 6-rod 6x6x6 burr occupancy.
        let boxes = [
            (1..3, 0..6, 1..5),
            (3..5, 0..6, 1..5),
            (0..6, 1..3, 1..5),
            (0..6, 3..5, 1..5),
            (1..5, 1..3, 0..6),
            (1..5, 3..5, 0..6),
        ];
        for (i, (xr, yr, zr)) in boxes.into_iter().enumerate() {
            for x in xr {
                for y in yr.clone() {
                    for z in zr.clone() {
                        if sol_grid.get(x, y, z) == 0 {
                            sol_grid.set(x, y, z, (i + 1) as u8);
                        }
                    }
                }
            }
        }
        let mut puzzle = Puzzle::new();
        puzzle.result = sol_grid.clone();
        let sol = PuzzleSolution::new(sol_grid.clone(), Vec::new(), Vec::new());
        let payload = encode_solution_payload(&puzzle, &sol).expect("encode");
        // Raw uncompressed is 91 bytes -> 122 base64 chars; raw DEFLATE should shrink it further.
        assert!(
            payload.len() < 122,
            "expected compressed 6x6x6 burr payload < 122 chars, got {} ({payload})",
            payload.len()
        );
        let decoded = decode_solution_payload(&payload).expect("decode");
        assert_eq!(decoded.solutions[0].grid, sol_grid);
    }

    #[test]
    fn rejects_unsupported_version_and_corrupt_payloads() {
        let mut bad_ver = vec![0u8; 12];
        bad_ver[0..2].copy_from_slice(&2u16.to_le_bytes());
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::best());
        enc.write_all(&bad_ver).unwrap();
        let b64 = encode_base64_url(&enc.finish().unwrap());
        assert_eq!(
            decode_solution_payload(&b64).unwrap_err(),
            UrlShareError::UnsupportedVersion(2)
        );
        assert_eq!(
            decode_solution_url("").unwrap_err(),
            UrlShareError::EmptyInput
        );
    }

    #[test]
    fn roundtrip_preserves_cage_as_last_piece_with_trailing_flag() {
        // 3x3x3 box with a U-shaped cage around a single movable piece + 1 internal Result hole.
        let max = Int3D::new(3, 3, 3);
        let mut cage = VoxelGrid::new(max);
        // Cage walls on x=0 and x=2, floor on y=0.
        for y in 0..3 {
            for z in 0..3 {
                cage.set(0, y, z, 1);
                cage.set(2, y, z, 1);
            }
        }
        for z in 0..3 {
            cage.set(1, 0, z, 1);
        }

        let mut sol_grid = VoxelGrid::new(max);
        sol_grid.set(1, 1, 1, 1);
        sol_grid.set(1, 2, 1, 1);

        let mut res = VoxelGrid::new(max);
        res.set(1, 1, 1, 1);
        res.set(1, 2, 1, 1);
        res.set(1, 1, 2, 1); // internal empty Result voxel

        let mut puzzle = Puzzle::new();
        puzzle.result = res.clone();
        puzzle.cage = cage.clone();
        let sol = PuzzleSolution::new(sol_grid.clone(), Vec::new(), Vec::new());

        let url = encode_solution_url(&puzzle, &sol).expect("encode cage url");
        let decoded = decode_solution_url(&url).expect("decode cage url");
        assert!(decoded.has_cage(), "decoded puzzle must restore cage");
        assert_eq!(decoded.cage, cage);
        assert_eq!(decoded.pieces.len(), 1, "cage must not be in movable pieces");
        assert_eq!(decoded.result, res, "result must preserve pieces + internal hole without cage");
        assert_eq!(decoded.solutions.len(), 1);
        assert_eq!(decoded.solutions[0].grid, sol_grid);
        assert!(
            !decoded.solutions[0].shifts.is_empty(),
            "piece should slide out of the open-top U-cage"
        );
    }
}
