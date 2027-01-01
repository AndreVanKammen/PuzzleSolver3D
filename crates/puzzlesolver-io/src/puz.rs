use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use puzzlesolver_core::{
    ConstraintColor, ExactCoverWorkItem, FirstMoveWorkItem, GeneratorCheckpoint,
    GeneratorCheckpointKind, GeneratorOptions, GeneratorStats, Int3D, PiecePlacement, Puzzle,
    PuzzleSolution, SavedCameraClip, SavedCameraPose, SavedMovieData, SavedOverlayClip,
    SavedStepClip, SavedViewportKey, SavedVisibilityKey, ShiftEntry, UniquenessReport, VoxelGrid,
    MAX_PIECES, MAX_PLACEMENTS, SOLVE_ENGINE_VERSION,
};

use crate::cp1252::{decode_cp1252, encode_cp1252};

#[derive(Debug)]
pub enum ParseError {
    Io(io::Error),
    InvalidSyntax { line: usize, message: String },
    UnexpectedEof { line: usize, context: &'static str },
    InvalidNumber { line: usize, token: String },
    LimitExceeded { line: usize, message: String },
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::Io(e) => write!(f, "I/O error: {e}"),
            ParseError::InvalidSyntax { line, message } => {
                write!(f, "line {line}: {message}")
            }
            ParseError::UnexpectedEof { line, context } => {
                write!(f, "line {line}: unexpected EOF while reading {context}")
            }
            ParseError::InvalidNumber { line, token } => {
                write!(f, "line {line}: invalid integer '{token}'")
            }
            ParseError::LimitExceeded { line, message } => {
                write!(f, "line {line}: {message}")
            }
        }
    }
}

impl std::error::Error for ParseError {}

impl From<io::Error> for ParseError {
    fn from(value: io::Error) -> Self {
        ParseError::Io(value)
    }
}

/// Split a directive line on commas and ASCII spaces, omitting empty tokens
/// (matching Delphi's `TCommandLineParser.Create(S, [',', ' '])`).
fn split_header_tokens(line: &str) -> Vec<&str> {
    line.split(|c| c == ',' || c == ' ')
        .filter(|tok| !tok.is_empty())
        .collect()
}

fn parse_i16(line: usize, tok: &str) -> Result<i16, ParseError> {
    tok.trim().parse::<i16>().map_err(|_| ParseError::InvalidNumber {
        line,
        token: tok.to_string(),
    })
}

fn parse_u8(line: usize, tok: &str) -> Result<u8, ParseError> {
    tok.trim().parse::<u8>().map_err(|_| ParseError::InvalidNumber {
        line,
        token: tok.to_string(),
    })
}

fn parse_u16(line: usize, tok: &str) -> Result<u16, ParseError> {
    tok.trim().parse::<u16>().map_err(|_| ParseError::InvalidNumber {
        line,
        token: tok.to_string(),
    })
}

fn parse_f32(line: usize, tok: &str) -> Result<f32, ParseError> {
    tok.trim().parse::<f32>().map_err(|_| ParseError::InvalidNumber {
        line,
        token: tok.to_string(),
    })
}

fn parse_i64(line: usize, tok: &str) -> Result<i64, ParseError> {
    tok.trim().parse::<i64>().map_err(|_| ParseError::InvalidNumber {
        line,
        token: tok.to_string(),
    })
}

fn parse_u64(line: usize, tok: &str) -> Result<u64, ParseError> {
    tok.trim().parse::<u64>().map_err(|_| ParseError::InvalidNumber {
        line,
        token: tok.to_string(),
    })
}

fn parse_usize(line: usize, tok: &str) -> Result<usize, ParseError> {
    tok.trim()
        .parse::<usize>()
        .map_err(|_| ParseError::InvalidNumber {
            line,
            token: tok.to_string(),
        })
}

fn decode_voxel_char(ch: char) -> u8 {
    match ch {
        'A'..='Z' => (ch as u8) - b'A' + 1,
        '0'..='9' => 27 + (ch as u8) - b'0',
        'a'..='z' => 37 + (ch as u8) - b'a',
        '!' => 63,
        '@' => 64,
        _ => 0,
    }
}

fn encode_voxel_value(val: u8) -> char {
    match val {
        1..=26 => (b'A' + val - 1) as char,
        27..=36 => (b'0' + (val - 27)) as char,
        37..=62 => (b'a' + (val - 37)) as char,
        63 => '!',
        64 => '@',
        _ => ' ',
    }
}

fn read_grid<'a>(
    lines: &[&'a str],
    cursor: &mut usize,
    dims: Int3D,
    forced_color: u8,
) -> Result<VoxelGrid, ParseError> {
    let mut grid = VoxelGrid::new(dims);
    let max_x = dims.x.max(0) as usize;
    let max_y = dims.y.max(0) as usize;
    let max_z = dims.z.max(0) as usize;

    for y in 0..max_y {
        if *cursor >= lines.len() {
            return Err(ParseError::UnexpectedEof {
                line: *cursor + 1,
                context: "voxel row",
            });
        }
        let row = lines[*cursor];
        *cursor += 1;

        for (z, slice) in row.split(',').take(max_z).enumerate() {
            for (x, ch) in slice.chars().take(max_x).enumerate() {
                let mut color = decode_voxel_char(ch);
                if forced_color != 0 && color != 0 {
                    color = forced_color;
                }
                grid.set(x as i16, y as i16, z as i16, color);
            }
        }
    }

    Ok(grid)
}

fn read_solution_directive(
    keyword: &str,
    tokens: &[&str],
    line_no: usize,
    lines: &[&str],
    cursor: &mut usize,
) -> Result<PuzzleSolution, ParseError> {
    if tokens.len() < 5 {
        return Err(ParseError::InvalidSyntax {
            line: line_no,
            message: format!("{keyword} requires X,Y,Z,OplCount"),
        });
    }
    let dims = Int3D::new(
        parse_i16(line_no, tokens[1])?,
        parse_i16(line_no, tokens[2])?,
        parse_i16(line_no, tokens[3])?,
    );
    let opl_count = parse_usize(line_no, tokens[4])?;

    let pair_count = (tokens.len() - 5) / 2;
    let mut placements = Vec::with_capacity(pair_count);
    for i in 0..pair_count {
        let rotation = parse_u8(line_no, tokens[5 + i * 2])?;
        let offset = parse_u16(line_no, tokens[6 + i * 2])?;
        placements.push(PiecePlacement { offset, rotation });
    }

    let grid = read_grid(lines, cursor, dims, 0)?;

    let mut shifts = Vec::with_capacity(opl_count);
    for _ in 0..opl_count {
        if *cursor >= lines.len() {
            return Err(ParseError::UnexpectedEof {
                line: *cursor + 1,
                context: "solution shift line",
            });
        }
        let shift_line_no = *cursor + 1;
        let sline = lines[*cursor];
        *cursor += 1;

        let parts: Vec<&str> = sline
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect();
        if parts.len() < 4 {
            return Err(ParseError::InvalidSyntax {
                line: shift_line_no,
                message: format!("invalid shift line: '{sline}'"),
            });
        }
        let delta = Int3D::new(
            parse_i16(shift_line_no, parts[0])?,
            parse_i16(shift_line_no, parts[1])?,
            parse_i16(shift_line_no, parts[2])?,
        );
        let count = parse_usize(shift_line_no, parts[3])?;
        if parts.len() < 4 + count {
            return Err(ParseError::InvalidSyntax {
                line: shift_line_no,
                message: format!(
                    "shift line declares {count} pieces but only {} provided",
                    parts.len() - 4
                ),
            });
        }
        let mut pieces = Vec::with_capacity(count);
        for p_tok in parts.iter().skip(4).take(count) {
            pieces.push(parse_u8(shift_line_no, p_tok)?);
        }
        shifts.push(ShiftEntry {
            delta,
            pieces,
            camera: None,
        });
    }

    // Optional per-move saved camera poses (Rust-edition extension, backward compatible).
    if *cursor < lines.len() {
        let peek_tokens: Vec<&str> = lines[*cursor]
            .split(|c: char| c == ' ' || c == '\t' || c == ',')
            .filter(|s| !s.is_empty())
            .collect();
        if peek_tokens
            .first()
            .is_some_and(|t| t.eq_ignore_ascii_case("CAMERAS"))
        {
            let cam_header_line = *cursor + 1;
            *cursor += 1;
            let cam_count = if peek_tokens.len() >= 2 {
                parse_usize(cam_header_line, peek_tokens[1])?
            } else {
                0
            };
            for _ in 0..cam_count {
                if *cursor >= lines.len() {
                    return Err(ParseError::UnexpectedEof {
                        line: *cursor + 1,
                        context: "CAMERAS entry",
                    });
                }
                let cline_no = *cursor + 1;
                let cline = lines[*cursor];
                *cursor += 1;
                let parts: Vec<&str> = cline
                    .split(',')
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .collect();
                if parts.len() >= 7 {
                    let step_idx = parse_usize(cline_no, parts[0])?;
                    let parse_f = |s: &str| -> Result<f32, ParseError> {
                        s.parse::<f32>().map_err(|_| ParseError::InvalidNumber {
                            line: cline_no,
                            token: s.to_string(),
                        })
                    };
                    let yaw = parse_f(parts[1])?;
                    let pitch = parse_f(parts[2])?;
                    let distance = parse_f(parts[3])?;
                    let tx = parse_f(parts[4])?;
                    let ty = parse_f(parts[5])?;
                    let tz = parse_f(parts[6])?;
                    if let Some(sh) = shifts.get_mut(step_idx) {
                        sh.camera = Some(SavedCameraPose::from_f32(
                            yaw,
                            pitch,
                            distance,
                            [tx, ty, tz],
                        ));
                    }
                }
            }
        }
    }

    // Optional uniqueness report (Rust-edition extension, backward compatible).
    let mut uniqueness = None;
    if *cursor < lines.len() {
        let peek_tokens: Vec<&str> = lines[*cursor]
            .split(|c: char| c == ' ' || c == '\t' || c == ',')
            .filter(|s| !s.is_empty())
            .collect();
        if peek_tokens
            .first()
            .is_some_and(|t| t.eq_ignore_ascii_case("UNIQUENESS"))
        {
            let uline_no = *cursor + 1;
            *cursor += 1;
            if peek_tokens.len() < 8 {
                return Err(ParseError::InvalidSyntax {
                    line: uline_no,
                    message: "UNIQUENESS requires 7 fields".to_string(),
                });
            }
            let target_level = parse_usize(uline_no, peek_tokens[1])?;
            let disassemblable_count = parse_usize(uline_no, peek_tokens[2])?;
            let easier_count = parse_usize(uline_no, peek_tokens[3])?;
            let min_raw = parse_i64(uline_no, peek_tokens[4])?;
            let min_level = (min_raw >= 0).then_some(min_raw as usize);
            let exhaustive = parse_u8(uline_no, peek_tokens[5])? != 0;
            let is_unique_assembly = parse_u8(uline_no, peek_tokens[6])? != 0;
            let has_no_easier_solution = parse_u8(uline_no, peek_tokens[7])? != 0;
            uniqueness = Some(UniquenessReport {
                target_level,
                disassemblable_count,
                easier_count,
                min_level,
                exhaustive,
                is_unique_assembly,
                has_no_easier_solution,
            });
        }
    }

    let mut movie: Option<SavedMovieData> = None;
    if *cursor < lines.len() {
        let peek_tokens: Vec<&str> = lines[*cursor]
            .split(|c: char| c == ',' || c == ' ' || c == '\t')
            .filter(|s| !s.is_empty())
            .collect();
        if peek_tokens
            .first()
            .is_some_and(|t| t.eq_ignore_ascii_case("MOVIE"))
        {
            let mline_no = *cursor + 1;
            *cursor += 1;
            movie = Some(read_movie_directive(&peek_tokens, mline_no, lines, cursor)?);
        }
    }

    let mut separation_info: Option<String> = None;
    if *cursor < lines.len() {
        let mut iter = lines[*cursor]
            .trim_start()
            .splitn(2, |c: char| c.is_ascii_whitespace());
        if iter
            .next()
            .is_some_and(|kw| kw.eq_ignore_ascii_case("SEPINFO"))
        {
            *cursor += 1;
            let rest = iter.next().unwrap_or("").trim();
            if !rest.is_empty() {
                separation_info = Some(rest.to_string());
            }
        }
    }

    let mut sol = PuzzleSolution::new(grid, placements, shifts);
    sol.uniqueness = uniqueness;
    sol.movie = movie;
    sol.separation_info = separation_info;
    sol.make_positions_from_shifts();
    Ok(sol)
}

fn write_solution_directive(
    out: &mut String,
    keyword: &str,
    sol: &PuzzleSolution,
    piece_count: usize,
) {
    let mut extra = sol.shifts.len().to_string();
    if sol.has_placement_metadata() {
        for pl in sol.placements.iter().take(piece_count) {
            extra.push_str(&format!(",{},{}", pl.rotation, pl.offset));
        }
    }
    write_grid(out, keyword, &sol.grid, 0, &extra);
    for sh in &sol.shifts {
        out.push_str(&format!(
            "{},{},{},{}",
            sh.delta.x,
            sh.delta.y,
            sh.delta.z,
            sh.pieces.len()
        ));
        for &p in &sh.pieces {
            out.push(',');
            out.push_str(&p.to_string());
        }
        out.push_str("\r\n");
    }
    let saved_cams: Vec<(usize, SavedCameraPose)> = sol
        .shifts
        .iter()
        .enumerate()
        .filter_map(|(idx, sh)| sh.camera.map(|c| (idx, c)))
        .collect();
    if !saved_cams.is_empty() {
        out.push_str(&format!("CAMERAS {}\r\n", saved_cams.len()));
        for (idx, cam) in saved_cams {
            let t = cam.target();
            out.push_str(&format!(
                "{idx},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4}\r\n",
                cam.yaw(),
                cam.pitch(),
                cam.distance(),
                t[0],
                t[1],
                t[2]
            ));
        }
    }
    if let Some(u) = sol.uniqueness {
        let min_lvl = u.min_level.map_or(-1i64, |v| v as i64);
        out.push_str(&format!(
            "UNIQUENESS {},{},{},{},{},{},{}\r\n",
            u.target_level,
            u.disassemblable_count,
            u.easier_count,
            min_lvl,
            u8::from(u.exhaustive),
            u8::from(u.is_unique_assembly),
            u8::from(u.has_no_easier_solution),
        ));
    }
    if let Some(ref m) = sol.movie {
        write_movie_directive(out, m);
    }
    if let Some(ref info) = sol.separation_info {
        let sanitized = info.replace(['\r', '\n'], " ");
        let trimmed = sanitized.trim();
        if !trimmed.is_empty() {
            out.push_str(&format!("SEPINFO {trimmed}\r\n"));
        }
    }
}

fn escape_movie_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            _ => out.push(ch),
        }
    }
    out
}

fn unescape_movie_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn read_movie_directive(
    peek_tokens: &[&str],
    mline_no: usize,
    lines: &[&str],
    cursor: &mut usize,
) -> Result<SavedMovieData, ParseError> {
    if peek_tokens.len() < 6 {
        return Err(ParseError::InvalidSyntax {
            line: mline_no,
            message: "MOVIE requires 5 fields: duration_ms,looping,speed_pct,cam_count,step_count".to_string(),
        });
    }
    let duration_ms = parse_u64(mline_no, peek_tokens[1])? as u32;
    let looping = parse_u8(mline_no, peek_tokens[2])? != 0;
    let speed_pct = parse_u64(mline_no, peek_tokens[3])? as u32;
    let cam_count = parse_usize(mline_no, peek_tokens[4])?;
    let step_count = parse_usize(mline_no, peek_tokens[5])?;
    let view_count = peek_tokens
        .get(6)
        .map(|t| parse_usize(mline_no, t))
        .transpose()?
        .unwrap_or(0);
    let vis_count = peek_tokens
        .get(7)
        .map(|t| parse_usize(mline_no, t))
        .transpose()?
        .unwrap_or(0);
    let ov_count = peek_tokens
        .get(8)
        .map(|t| parse_usize(mline_no, t))
        .transpose()?
        .unwrap_or(0);
    let step_badge_enabled = peek_tokens
        .get(9)
        .map(|t| parse_u8(mline_no, t))
        .transpose()?
        .unwrap_or(0)
        != 0;
    let step_badge_pos = peek_tokens
        .get(10)
        .map(|t| parse_u8(mline_no, t))
        .transpose()?
        .unwrap_or(2);
    let step_badge_size_milli = peek_tokens
        .get(11)
        .map(|t| parse_u64(mline_no, t))
        .transpose()?
        .map_or(18_000, |v| v as u32);
    let show_aspect_guide = peek_tokens
        .get(12)
        .map(|t| parse_u8(mline_no, t))
        .transpose()?
        .unwrap_or(0)
        != 0;
    let custom_bg = if peek_tokens.len() >= 17
        && parse_u8(mline_no, peek_tokens[13])? != 0
    {
        Some([
            parse_u8(mline_no, peek_tokens[14])?,
            parse_u8(mline_no, peek_tokens[15])?,
            parse_u8(mline_no, peek_tokens[16])?,
        ])
    } else {
        None
    };
    let step_badge_font = peek_tokens
        .get(17)
        .map(|t| parse_u8(mline_no, t))
        .transpose()?
        .unwrap_or(1);
    let step_badge_text_color = if peek_tokens.len() >= 22 {
        [
            parse_u8(mline_no, peek_tokens[18])?,
            parse_u8(mline_no, peek_tokens[19])?,
            parse_u8(mline_no, peek_tokens[20])?,
            parse_u8(mline_no, peek_tokens[21])?,
        ]
    } else {
        [242, 246, 255, 255]
    };
    let step_badge_bg_color = if peek_tokens.len() >= 26 {
        [
            parse_u8(mline_no, peek_tokens[22])?,
            parse_u8(mline_no, peek_tokens[23])?,
            parse_u8(mline_no, peek_tokens[24])?,
            parse_u8(mline_no, peek_tokens[25])?,
        ]
    } else {
        [16, 20, 28, 165]
    };
    let step_badge_show_backdrop = peek_tokens
        .get(26)
        .map(|t| parse_u8(mline_no, t))
        .transpose()?
        .map_or(true, |v| v != 0);
    let mut camera_clips = Vec::with_capacity(cam_count);
    for _ in 0..cam_count {
        if *cursor >= lines.len() {
            return Err(ParseError::UnexpectedEof {
                line: *cursor + 1,
                context: "MOVIE camera clip",
            });
        }
        let cline_no = *cursor + 1;
        let toks: Vec<&str> = lines[*cursor]
            .split(|c: char| c == ',' || c == ' ' || c == '\t')
            .filter(|s| !s.is_empty())
            .collect();
        *cursor += 1;
        if toks.len() < 16 || !toks[0].eq_ignore_ascii_case("C") {
            return Err(ParseError::InvalidSyntax {
                line: cline_no,
                message: "MOVIE camera clip expects C + 15 fields".to_string(),
            });
        }
        let start_ms = parse_u64(cline_no, toks[1])? as u32;
        let end_ms = parse_u64(cline_no, toks[2])? as u32;
        let ease = parse_u8(cline_no, toks[3])?;
        let syaw = parse_f32(cline_no, toks[4])?;
        let spitch = parse_f32(cline_no, toks[5])?;
        let sdist = parse_f32(cline_no, toks[6])?;
        let stx = parse_f32(cline_no, toks[7])?;
        let sty = parse_f32(cline_no, toks[8])?;
        let stz = parse_f32(cline_no, toks[9])?;
        let eyaw = parse_f32(cline_no, toks[10])?;
        let epitch = parse_f32(cline_no, toks[11])?;
        let edist = parse_f32(cline_no, toks[12])?;
        let etx = parse_f32(cline_no, toks[13])?;
        let ety = parse_f32(cline_no, toks[14])?;
        let etz = parse_f32(cline_no, toks[15])?;
        camera_clips.push(SavedCameraClip {
            start_ms,
            end_ms,
            ease,
            start_pose: SavedCameraPose::from_f32(syaw, spitch, sdist, [stx, sty, stz]),
            end_pose: SavedCameraPose::from_f32(eyaw, epitch, edist, [etx, ety, etz]),
        });
    }
    let mut step_clips = Vec::with_capacity(step_count);
    for _ in 0..step_count {
        if *cursor >= lines.len() {
            return Err(ParseError::UnexpectedEof {
                line: *cursor + 1,
                context: "MOVIE step clip",
            });
        }
        let sline_no = *cursor + 1;
        let toks: Vec<&str> = lines[*cursor]
            .split(|c: char| c == ',' || c == ' ' || c == '\t')
            .filter(|s| !s.is_empty())
            .collect();
        *cursor += 1;
        if toks.len() < 6 || !toks[0].eq_ignore_ascii_case("S") {
            return Err(ParseError::InvalidSyntax {
                line: sline_no,
                message: "MOVIE step clip expects S + 5 fields".to_string(),
            });
        }
        let start_ms = parse_u64(sline_no, toks[1])? as u32;
        let end_ms = parse_u64(sline_no, toks[2])? as u32;
        let ease = parse_u8(sline_no, toks[3])?;
        let from_step_milli = parse_i64(sline_no, toks[4])? as i32;
        let to_step_milli = parse_i64(sline_no, toks[5])? as i32;
        step_clips.push(SavedStepClip {
            start_ms,
            end_ms,
            ease,
            from_step_milli,
            to_step_milli,
        });
    }
    let mut viewport_keys = Vec::with_capacity(view_count);
    for _ in 0..view_count {
        if *cursor >= lines.len() {
            return Err(ParseError::UnexpectedEof {
                line: *cursor + 1,
                context: "MOVIE viewport key",
            });
        }
        let vline_no = *cursor + 1;
        let toks: Vec<&str> = lines[*cursor]
            .split(|c: char| c == ',' || c == ' ' || c == '\t')
            .filter(|s| !s.is_empty())
            .collect();
        *cursor += 1;
        if toks.len() < 13 || !toks[0].eq_ignore_ascii_case("V") {
            return Err(ParseError::InvalidSyntax {
                line: vline_no,
                message: "MOVIE viewport key expects V + 12 fields".to_string(),
            });
        }
        let shadow_milli = if toks.len() >= 14 {
            parse_u64(vline_no, toks[13])? as u16
        } else {
            1000
        };
        let show_inside_milli = if toks.len() >= 15 {
            parse_u64(vline_no, toks[14])? as u16
        } else {
            0
        };
        viewport_keys.push(SavedViewportKey {
            time_ms: parse_u64(vline_no, toks[1])? as u32,
            ease: parse_u8(vline_no, toks[2])?,
            exploded_milli: parse_u64(vline_no, toks[3])? as u16,
            opacity_milli: parse_u64(vline_no, toks[4])? as u16,
            open_milli: parse_u64(vline_no, toks[5])? as u16,
            edges_milli: parse_u64(vline_no, toks[6])? as u16,
            wood_tint_milli: parse_u64(vline_no, toks[7])? as u16,
            texture_milli: parse_u64(vline_no, toks[8])? as u16,
            shadow_milli,
            checkered_milli: parse_u64(vline_no, toks[9])? as u16,
            chamfer_milli: parse_u64(vline_no, toks[10])? as u16,
            show_inside_milli,
            solid_pieces: parse_u8(vline_no, toks[11])? != 0,
            material_tag: parse_u8(vline_no, toks[12])?,
        });
    }
    let mut visibility_keys = Vec::with_capacity(vis_count);
    for _ in 0..vis_count {
        if *cursor >= lines.len() {
            return Err(ParseError::UnexpectedEof {
                line: *cursor + 1,
                context: "MOVIE visibility key",
            });
        }
        let hline_no = *cursor + 1;
        let toks: Vec<&str> = lines[*cursor]
            .split(|c: char| c == ',' || c == ' ' || c == '\t')
            .filter(|s| !s.is_empty())
            .collect();
        *cursor += 1;
        if toks.len() < 7 || !toks[0].eq_ignore_ascii_case("H") {
            return Err(ParseError::InvalidSyntax {
                line: hline_no,
                message: "MOVIE visibility key expects H + 6 fields".to_string(),
            });
        }
        visibility_keys.push(SavedVisibilityKey {
            time_ms: parse_u64(hline_no, toks[1])? as u32,
            fade_ms: parse_u64(hline_no, toks[2])? as u32,
            piece_visible_mask: parse_u64(hline_no, toks[3])? as u32,
            show_result_overlay: parse_u8(hline_no, toks[4])? != 0,
            show_cage: parse_u8(hline_no, toks[5])? != 0,
            show_pieces_grid: parse_u8(hline_no, toks[6])? != 0,
        });
    }
    let mut overlay_clips = Vec::with_capacity(ov_count);
    for _ in 0..ov_count {
        if *cursor >= lines.len() {
            return Err(ParseError::UnexpectedEof {
                line: *cursor + 1,
                context: "MOVIE overlay clip",
            });
        }
        let oline_no = *cursor + 1;
        let toks: Vec<&str> = lines[*cursor]
            .split(|c: char| c == ',' || c == ' ' || c == '\t')
            .filter(|s| !s.is_empty())
            .collect();
        *cursor += 1;
        if toks.len() < 17 || !toks[0].eq_ignore_ascii_case("O") {
            return Err(ParseError::InvalidSyntax {
                line: oline_no,
                message: "MOVIE overlay clip expects O + 16 fields".to_string(),
            });
        }
        let mut read_ov_text = |expected_tag: &str| -> Result<String, ParseError> {
            if *cursor >= lines.len() {
                return Err(ParseError::UnexpectedEof {
                    line: *cursor + 1,
                    context: "MOVIE overlay text",
                });
            }
            let raw = lines[*cursor];
            *cursor += 1;
            let trimmed = raw.trim_start();
            let rest = if let Some(after) = trimmed.strip_prefix(expected_tag) {
                after.strip_prefix(' ').unwrap_or(after)
            } else {
                trimmed
            };
            Ok(unescape_movie_text(rest))
        };
        let title = read_ov_text("OT")?;
        let subtitle = read_ov_text("OS")?;
        let body = read_ov_text("OB")?;
        overlay_clips.push(SavedOverlayClip {
            start_ms: parse_u64(oline_no, toks[1])? as u32,
            end_ms: parse_u64(oline_no, toks[2])? as u32,
            fade_in_ms: parse_u64(oline_no, toks[3])? as u32,
            fade_out_ms: parse_u64(oline_no, toks[4])? as u32,
            position: parse_u8(oline_no, toks[5])?,
            font_family: parse_u8(oline_no, toks[6])?,
            font_size_milli: parse_u64(oline_no, toks[7])? as u32,
            text_color: [
                parse_u8(oline_no, toks[8])?,
                parse_u8(oline_no, toks[9])?,
                parse_u8(oline_no, toks[10])?,
                parse_u8(oline_no, toks[11])?,
            ],
            bg_color: [
                parse_u8(oline_no, toks[12])?,
                parse_u8(oline_no, toks[13])?,
                parse_u8(oline_no, toks[14])?,
                parse_u8(oline_no, toks[15])?,
            ],
            show_backdrop: parse_u8(oline_no, toks[16])? != 0,
            title,
            subtitle,
            body,
        });
    }
    Ok(SavedMovieData {
        duration_ms,
        looping,
        speed_pct,
        camera_clips,
        step_clips,
        viewport_keys,
        visibility_keys,
        overlay_clips,
        step_badge_enabled,
        step_badge_pos,
        step_badge_font,
        step_badge_size_milli,
        step_badge_text_color,
        step_badge_bg_color,
        step_badge_show_backdrop,
        show_aspect_guide,
        custom_bg,
        source_solution: None,
    })
}

fn write_movie_directive(out: &mut String, m: &SavedMovieData) {
    let (bg_en, bg_rgb) = match m.custom_bg {
        Some(rgb) => (1u8, rgb),
        None => (0u8, [0, 0, 0]),
    };
    out.push_str(&format!(
        "MOVIE {},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\r\n",
        m.duration_ms,
        u8::from(m.looping),
        m.speed_pct,
        m.camera_clips.len(),
        m.step_clips.len(),
        m.viewport_keys.len(),
        m.visibility_keys.len(),
        m.overlay_clips.len(),
        u8::from(m.step_badge_enabled),
        m.step_badge_pos,
        m.step_badge_size_milli,
        u8::from(m.show_aspect_guide),
        bg_en,
        bg_rgb[0],
        bg_rgb[1],
        bg_rgb[2],
        m.step_badge_font,
        m.step_badge_text_color[0],
        m.step_badge_text_color[1],
        m.step_badge_text_color[2],
        m.step_badge_text_color[3],
        m.step_badge_bg_color[0],
        m.step_badge_bg_color[1],
        m.step_badge_bg_color[2],
        m.step_badge_bg_color[3],
        u8::from(m.step_badge_show_backdrop),
    ));
    for c in &m.camera_clips {
        let st = c.start_pose.target();
        let et = c.end_pose.target();
        out.push_str(&format!(
            "C,{},{},{},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4}\r\n",
            c.start_ms,
            c.end_ms,
            c.ease,
            c.start_pose.yaw(),
            c.start_pose.pitch(),
            c.start_pose.distance(),
            st[0],
            st[1],
            st[2],
            c.end_pose.yaw(),
            c.end_pose.pitch(),
            c.end_pose.distance(),
            et[0],
            et[1],
            et[2],
        ));
    }
    for s in &m.step_clips {
        out.push_str(&format!(
            "S,{},{},{},{},{}\r\n",
            s.start_ms, s.end_ms, s.ease, s.from_step_milli, s.to_step_milli,
        ));
    }
    for v in &m.viewport_keys {
        out.push_str(&format!(
            "V,{},{},{},{},{},{},{},{},{},{},{},{},{},{}\r\n",
            v.time_ms,
            v.ease,
            v.exploded_milli,
            v.opacity_milli,
            v.open_milli,
            v.edges_milli,
            v.wood_tint_milli,
            v.texture_milli,
            v.checkered_milli,
            v.chamfer_milli,
            u8::from(v.solid_pieces),
            v.material_tag,
            v.shadow_milli,
            v.show_inside_milli,
        ));
    }
    for h in &m.visibility_keys {
        out.push_str(&format!(
            "H,{},{},{},{},{},{}\r\n",
            h.time_ms,
            h.fade_ms,
            h.piece_visible_mask,
            u8::from(h.show_result_overlay),
            u8::from(h.show_cage),
            u8::from(h.show_pieces_grid),
        ));
    }
    for o in &m.overlay_clips {
        out.push_str(&format!(
            "O,{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\r\n",
            o.start_ms,
            o.end_ms,
            o.fade_in_ms,
            o.fade_out_ms,
            o.position,
            o.font_family,
            o.font_size_milli,
            o.text_color[0],
            o.text_color[1],
            o.text_color[2],
            o.text_color[3],
            o.bg_color[0],
            o.bg_color[1],
            o.bg_color[2],
            o.bg_color[3],
            u8::from(o.show_backdrop),
        ));
        out.push_str(&format!("OT {}\r\n", escape_movie_text(&o.title)));
        out.push_str(&format!("OS {}\r\n", escape_movie_text(&o.subtitle)));
        out.push_str(&format!("OB {}\r\n", escape_movie_text(&o.body)));
    }
}

fn write_grid(out: &mut String, keyword: &str, grid: &VoxelGrid, forced_color: u8, extra: &str) {
    out.push_str(keyword);
    out.push(' ');
    out.push_str(&format!("{},{},{}", grid.max.x, grid.max.y, grid.max.z));
    if !extra.is_empty() {
        out.push(',');
        out.push_str(extra);
    }
    out.push_str("\r\n");

    let max_x = grid.max.x.max(0) as usize;
    let max_y = grid.max.y.max(0) as usize;
    let max_z = grid.max.z.max(0) as usize;

    for y in 0..max_y {
        for z in 0..max_z {
            if z > 0 {
                out.push(',');
            }
            for x in 0..max_x {
                let raw = grid.get(x as i16, y as i16, z as i16);
                let val = if raw != 0 && raw != 255 && forced_color != 0 {
                    forced_color
                } else {
                    raw
                };
                out.push(encode_voxel_value(val));
            }
        }
        out.push_str("\r\n");
    }
}

/// Split text into lines stripping trailing `\r`, matching Delphi `readln` behavior.
fn split_puz_lines(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    lines
}

/// Magic header for compressed binary-stream `.puzz` files (`"PUZZ"` + version `1` + raw DEFLATE).
pub const PUZZ_MAGIC: &[u8; 5] = b"PUZZ\x01";

/// Maximum decompressed size accepted for `.puzz` files (256 MiB).
const MAX_PUZZ_DECOMPRESSED_BYTES: usize = 256 * 1024 * 1024;

/// Compress raw Windows-1252 `.puz` bytes into the binary-stream `.puzz` format (`PUZZ\x01` + DEFLATE).
pub fn compress_puzz_bytes(raw_puz_bytes: &[u8]) -> Vec<u8> {
    use flate2::write::DeflateEncoder;
    use flate2::Compression;
    use std::io::Write;

    let mut out = Vec::with_capacity(PUZZ_MAGIC.len() + raw_puz_bytes.len() / 4);
    out.extend_from_slice(PUZZ_MAGIC);
    let mut enc = DeflateEncoder::new(out, Compression::best());
    let _ = enc.write_all(raw_puz_bytes);
    enc.finish().unwrap_or_default()
}

/// Returns `true` if `path` has the `.puzz` extension (case-insensitive).
pub fn is_puzz_extension(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("puzz"))
}

/// Parse a `.puz` or compressed `.puzz` file from raw bytes.
///
/// Transparently handles plain Windows-1252 `.puz`, binary-stream `.puzz` (`PUZZ\x01` + DEFLATE),
/// and standard gzip-compressed `.puz` (`0x1f 0x8b`).
pub fn parse_puz_bytes(bytes: &[u8]) -> Result<Puzzle, ParseError> {
    use std::io::Read;

    if bytes.starts_with(PUZZ_MAGIC) {
        let decoder = flate2::read::DeflateDecoder::new(&bytes[PUZZ_MAGIC.len()..]);
        let mut raw = Vec::new();
        decoder
            .take((MAX_PUZZ_DECOMPRESSED_BYTES + 1) as u64)
            .read_to_end(&mut raw)
            .map_err(|e| ParseError::InvalidSyntax {
                line: 1,
                message: format!("Failed to decompress .puzz binary stream: {e}"),
            })?;
        if raw.len() > MAX_PUZZ_DECOMPRESSED_BYTES {
            return Err(ParseError::LimitExceeded {
                line: 1,
                message: "Decompressed .puzz payload exceeds maximum allowed size".to_string(),
            });
        }
        let text = decode_cp1252(&raw);
        return parse_puz_str(&text);
    }
    if bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b {
        let decoder = flate2::read::GzDecoder::new(bytes);
        let mut raw = Vec::new();
        decoder
            .take((MAX_PUZZ_DECOMPRESSED_BYTES + 1) as u64)
            .read_to_end(&mut raw)
            .map_err(|e| ParseError::InvalidSyntax {
                line: 1,
                message: format!("Failed to decompress gzip .puzz stream: {e}"),
            })?;
        if raw.len() > MAX_PUZZ_DECOMPRESSED_BYTES {
            return Err(ParseError::LimitExceeded {
                line: 1,
                message: "Decompressed .puzz payload exceeds maximum allowed size".to_string(),
            });
        }
        let text = decode_cp1252(&raw);
        return parse_puz_str(&text);
    }
    let text = decode_cp1252(bytes);
    parse_puz_str(&text)
}

/// Parse a `.puz` file from a decoded UTF-8 string.
pub fn parse_puz_str(text: &str) -> Result<Puzzle, ParseError> {
    let lines = split_puz_lines(text);
    let mut cursor = 0usize;
    let mut puzzle = Puzzle::new();
    let mut legacy_outer_limits: Option<bool> = None;
    let mut puzzle_movie_solution: Option<PuzzleSolution> = None;

    while cursor < lines.len() {
        let line_no = cursor + 1;
        let line = lines[cursor];
        cursor += 1;

        let tokens = split_header_tokens(line);
        if tokens.is_empty() {
            continue;
        }

        let kw = tokens[0].to_ascii_uppercase();
        match kw.as_str() {
            "PIECE" | "STUK" => {
                if tokens.len() < 4 {
                    return Err(ParseError::InvalidSyntax {
                        line: line_no,
                        message: format!("{kw} requires 3 dimensions"),
                    });
                }
                if puzzle.pieces.len() >= MAX_PIECES {
                    return Err(ParseError::LimitExceeded {
                        line: line_no,
                        message: format!("exceeded MAX_PIECES ({MAX_PIECES})"),
                    });
                }
                let dims = Int3D::new(
                    parse_i16(line_no, tokens[1])?,
                    parse_i16(line_no, tokens[2])?,
                    parse_i16(line_no, tokens[3])?,
                );
                let color = (puzzle.pieces.len() + 1) as u8;
                let grid = read_grid(&lines, &mut cursor, dims, color)?;
                puzzle.pieces.push(grid);
            }
            "PIECENAME" => {
                // Syntax: PIECENAME <1-based-idx>,<name>  (or space separator; preserves spaces in name).
                let after_kw = line[tokens[0].len()..].trim_start();
                let sep_pos = after_kw.find([',', ' ', '\t']);
                let (idx_tok, name_part) = match sep_pos {
                    Some(pos) => (after_kw[..pos].trim(), after_kw[pos + 1..].trim()),
                    None => (after_kw.trim(), ""),
                };
                let piece_nr = parse_usize(line_no, idx_tok)?;
                if piece_nr == 0 || piece_nr > MAX_PIECES {
                    return Err(ParseError::LimitExceeded {
                        line: line_no,
                        message: format!("PIECENAME piece_nr {piece_nr} out of 1..={MAX_PIECES}"),
                    });
                }
                puzzle.set_piece_name(piece_nr - 1, name_part.to_string());
            }
            "PIECEGROUP" => {
                if tokens.len() < 3 {
                    return Err(ParseError::InvalidSyntax {
                        line: line_no,
                        message: "PIECEGROUP requires PieceNr,Group".to_string(),
                    });
                }
                let piece_nr = parse_usize(line_no, tokens[1])?;
                if piece_nr == 0 || piece_nr > MAX_PIECES {
                    return Err(ParseError::LimitExceeded {
                        line: line_no,
                        message: format!("PIECEGROUP piece_nr {piece_nr} out of 1..={MAX_PIECES}"),
                    });
                }
                let group = parse_u16(line_no, tokens[2])?;
                puzzle.set_piece_group(piece_nr - 1, group);
            }
            "PIECEWEIGHT" => {
                if tokens.len() < 3 {
                    return Err(ParseError::InvalidSyntax {
                        line: line_no,
                        message: "PIECEWEIGHT requires PieceNr,Weight".to_string(),
                    });
                }
                let piece_nr = parse_usize(line_no, tokens[1])?;
                if piece_nr == 0 || piece_nr > MAX_PIECES {
                    return Err(ParseError::LimitExceeded {
                        line: line_no,
                        message: format!("PIECEWEIGHT piece_nr {piece_nr} out of 1..={MAX_PIECES}"),
                    });
                }
                let weight = parse_u64(line_no, tokens[2])?.clamp(1, u32::MAX as u64) as u32;
                puzzle.set_piece_weight(piece_nr - 1, weight);
            }
            "RESULT" | "OPLOSSING" => {
                if tokens.len() < 4 {
                    return Err(ParseError::InvalidSyntax {
                        line: line_no,
                        message: format!("{kw} requires 3 dimensions"),
                    });
                }
                let dims = Int3D::new(
                    parse_i16(line_no, tokens[1])?,
                    parse_i16(line_no, tokens[2])?,
                    parse_i16(line_no, tokens[3])?,
                );
                puzzle.result = read_grid(&lines, &mut cursor, dims, 1)?;
            }
            "EDGE" => {
                if tokens.len() < 4 {
                    return Err(ParseError::InvalidSyntax {
                        line: line_no,
                        message: "EDGE requires 3 dimensions".to_string(),
                    });
                }
                let dims = Int3D::new(
                    parse_i16(line_no, tokens[1])?,
                    parse_i16(line_no, tokens[2])?,
                    parse_i16(line_no, tokens[3])?,
                );
                puzzle.edge = read_grid(&lines, &mut cursor, dims, 2)?;
                puzzle.edge_edited = true;
            }
            "CAGE" => {
                if tokens.len() < 4 {
                    return Err(ParseError::InvalidSyntax {
                        line: line_no,
                        message: "CAGE requires 3 dimensions".to_string(),
                    });
                }
                let dims = Int3D::new(
                    parse_i16(line_no, tokens[1])?,
                    parse_i16(line_no, tokens[2])?,
                    parse_i16(line_no, tokens[3])?,
                );
                puzzle.cage = read_grid(&lines, &mut cursor, dims, 1)?;
            }
            "COLORS" => {
                let rest = line.trim_start();
                let payload = rest
                    .split_once(char::is_whitespace)
                    .map(|(_, p)| p.trim())
                    .unwrap_or("");
                puzzle.color_palette.clear();
                for entry in payload.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                    let comps: Vec<&str> = entry.split(',').map(str::trim).collect();
                    if comps.len() != 3 {
                        return Err(ParseError::InvalidSyntax {
                            line: line_no,
                            message: format!("COLORS entry '{entry}' must be r,g,b"),
                        });
                    }
                    let r = parse_u8(line_no, comps[0])?;
                    let g = parse_u8(line_no, comps[1])?;
                    let b = parse_u8(line_no, comps[2])?;
                    if puzzle.color_palette.len() < 64 {
                        puzzle.color_palette.push(ConstraintColor::new(r, g, b));
                    }
                }
            }
            "COLORRULES" => {
                let rest = line.trim_start();
                let payload = rest
                    .split_once(char::is_whitespace)
                    .map(|(_, p)| p.trim())
                    .unwrap_or("");
                puzzle.color_rules.clear();
                for entry in payload.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    let Some((ps, rs)) = entry.split_once(':') else {
                        return Err(ParseError::InvalidSyntax {
                            line: line_no,
                            message: format!("COLORRULES pair '{entry}' must be piece:result"),
                        });
                    };
                    let pc = parse_u8(line_no, ps.trim())?;
                    let rc = parse_u8(line_no, rs.trim())?;
                    puzzle.set_color_rule(pc, rc, true);
                }
            }
            "RESULTCOLORS" => {
                if tokens.len() < 4 {
                    return Err(ParseError::InvalidSyntax {
                        line: line_no,
                        message: "RESULTCOLORS requires 3 dimensions".to_string(),
                    });
                }
                let dims = Int3D::new(
                    parse_i16(line_no, tokens[1])?,
                    parse_i16(line_no, tokens[2])?,
                    parse_i16(line_no, tokens[3])?,
                );
                puzzle.result_colors = read_grid(&lines, &mut cursor, dims, 0)?;
            }
            "PIECECOLORS" => {
                if tokens.len() < 5 {
                    return Err(ParseError::InvalidSyntax {
                        line: line_no,
                        message: "PIECECOLORS requires X,Y,Z,PieceNr".to_string(),
                    });
                }
                let dims = Int3D::new(
                    parse_i16(line_no, tokens[1])?,
                    parse_i16(line_no, tokens[2])?,
                    parse_i16(line_no, tokens[3])?,
                );
                let piece_nr = parse_usize(line_no, tokens[4])?;
                if piece_nr == 0 || piece_nr > MAX_PIECES {
                    return Err(ParseError::InvalidSyntax {
                        line: line_no,
                        message: format!("PIECECOLORS piece_nr {piece_nr} out of 1..={MAX_PIECES}"),
                    });
                }
                let grid = read_grid(&lines, &mut cursor, dims, 0)?;
                if puzzle.piece_colors.len() < piece_nr {
                    puzzle.piece_colors.resize(piece_nr, VoxelGrid::default());
                }
                puzzle.piece_colors[piece_nr - 1] = grid;
            }
            "PLACEMENT" => {
                if tokens.len() < 4 {
                    return Err(ParseError::InvalidSyntax {
                        line: line_no,
                        message: "PLACEMENT requires 3 dimensions".to_string(),
                    });
                }
                let dims = Int3D::new(
                    parse_i16(line_no, tokens[1])?,
                    parse_i16(line_no, tokens[2])?,
                    parse_i16(line_no, tokens[3])?,
                );
                let color = (puzzle.placement_volumes.len() + 1) as u8;
                let pv = read_grid(&lines, &mut cursor, dims, color)?;
                puzzle.placement_volumes.push(pv);
            }
            "SOLUTION" => {
                let sol = read_solution_directive("SOLUTION", &tokens, line_no, &lines, &mut cursor)?;
                puzzle.solutions.push(sol);
            }
            "MOVIE" => {
                let m = read_movie_directive(&tokens, line_no, &lines, &mut cursor)?;
                puzzle.movie = Some(m);
            }
            "MOVIESOLUTION" => {
                let mut sol =
                    read_solution_directive("MOVIESOLUTION", &tokens, line_no, &lines, &mut cursor)?;
                sol.movie = None;
                puzzle_movie_solution = Some(sol);
            }
            "GENERATED" => {
                let sol =
                    read_solution_directive("GENERATED", &tokens, line_no, &lines, &mut cursor)?;
                puzzle.generated_solutions.push(sol);
            }
            "GENOPTIONS" => {
                let opts = puzzle
                    .generator_options
                    .get_or_insert_with(GeneratorOptions::default);
                for tok in tokens.iter().skip(1) {
                    if let Some((k, v)) = tok.split_once('=') {
                        match k.trim() {
                            "outer_limits" => {
                                let _ = parse_u8(line_no, v)?;
                            }
                            "require_connected" => {
                                opts.require_connected = parse_u8(line_no, v)? != 0
                            }
                            "disassemble_only" => {
                                opts.disassemble_only = parse_u8(line_no, v)? != 0
                            }
                            "notchable_only" => opts.notchable_only = parse_u8(line_no, v)? != 0,
                            "no_overhang_only" => {
                                opts.no_overhang_only = parse_u8(line_no, v)? != 0
                            }
                            "balanced_pieces" => {
                                opts.balanced_pieces = parse_u8(line_no, v)? != 0
                            }
                            "max_piece_diff" => opts.max_piece_diff = parse_usize(line_no, v)?,
                            "piece_fills_dimension" => {
                                opts.piece_fills_dimension = parse_u8(line_no, v)? != 0
                            }
                            "equal_per_dimension" => {
                                opts.equal_per_dimension = parse_u8(line_no, v)? != 0
                            }
                            "max_notchable_combinations" => {
                                opts.max_notchable_combinations = parse_usize(line_no, v)?
                            }
                            "max_non_notchable_voxels" => {
                                opts.max_non_notchable_voxels = parse_usize(line_no, v)?
                            }
                            "allow_empty" => opts.allow_empty = parse_u8(line_no, v)? != 0,
                            "min_empty_voxels" => opts.min_empty_voxels = parse_usize(line_no, v)?,
                            "max_empty_voxels" => opts.max_empty_voxels = parse_usize(line_no, v)?,
                            "min_piece_voxels" => opts.min_piece_voxels = parse_usize(line_no, v)?,
                            "min_move_level" => opts.min_move_level = parse_usize(line_no, v)?,
                            "max_saved" => opts.max_saved = parse_usize(line_no, v)?,
                            "max_sample_attempts" => {
                                opts.max_sample_attempts = parse_u64(line_no, v)?
                            }
                            "verify_unique" => opts.verify_unique = parse_u8(line_no, v)? != 0,
                            "verify_unique_min_level" => {
                                opts.verify_unique_min_level = parse_usize(line_no, v)?
                            }
                            "reject_easier_solutions" => {
                                opts.reject_easier_solutions = parse_u8(line_no, v)? != 0
                            }
                            "auto_refine_unique" => {
                                opts.auto_refine_unique = parse_u8(line_no, v)? != 0
                            }
                            "deduplicate" => opts.deduplicate = parse_u8(line_no, v)? != 0,
                            "diverse_moves_only" => {
                                opts.diverse_moves_only = parse_u8(line_no, v)? != 0
                            }
                            "sort_by" => {
                                if let Some(s) =
                                    puzzlesolver_core::GeneratorSortBy::from_str_lossy(v)
                                {
                                    opts.sort_by = s;
                                }
                            }
                            "randomized" => opts.randomized = parse_u8(line_no, v)? != 0,
                            "seed" => opts.seed = parse_u64(line_no, v)?,
                            "search_mode" => {
                                if let Some(m) =
                                    puzzlesolver_core::GeneratorSearchMode::from_str_lossy(v)
                                {
                                    opts.search_mode = m;
                                }
                            }
                            "start_from_solution" => {
                                opts.start_from_solution = parse_u8(line_no, v)? != 0
                            }
                            _ => {}
                        }
                    }
                }
            }
            "GENSTATS" => {
                let st = puzzle
                    .generator_stats
                    .get_or_insert_with(GeneratorStats::default);
                for tok in tokens.iter().skip(1) {
                    if let Some((k, v)) = tok.split_once('=') {
                        match k.trim() {
                            "checked" => st.checked = parse_u64(line_no, v)?,
                            "pruned" => st.pruned = parse_u64(line_no, v)?,
                            "valid_connected" => st.valid_connected = parse_u64(line_no, v)?,
                            "valid_disassemblable" => {
                                st.valid_disassemblable = parse_u64(line_no, v)?
                            }
                            "unique_disassemblable" => {
                                st.unique_disassemblable = parse_u64(line_no, v)?
                            }
                            "duplicates_skipped" => st.duplicates_skipped = parse_u64(line_no, v)?,
                            "uniqueness_checked" => st.uniqueness_checked = parse_u64(line_no, v)?,
                            "uniqueness_rejected" => {
                                st.uniqueness_rejected = parse_u64(line_no, v)?
                            }
                            "unique_verified" => st.unique_verified = parse_u64(line_no, v)?,
                            "uniqueness_refined" => st.uniqueness_refined = parse_u64(line_no, v)?,
                            "best_level" => st.best_level = parse_usize(line_no, v)?,
                            "best_split_pieces" => st.best_split_pieces = parse_usize(line_no, v)?,
                            "best_moves" => st.best_moves = parse_usize(line_no, v)?,
                            "progress" => st.progress = parse_i64(line_no, v)? as i32,
                            "elapsed_ms" => st.elapsed_ms = parse_u64(line_no, v)?,
                            "is_sampled" => st.is_sampled = parse_u8(line_no, v)? != 0,
                            "is_hill_climb" => st.is_hill_climb = parse_u8(line_no, v)? != 0,
                            _ => {}
                        }
                    }
                }
            }
            "GENLEVELS" => {
                let st = puzzle
                    .generator_stats
                    .get_or_insert_with(GeneratorStats::default);
                for (i, tok) in tokens.iter().skip(1).enumerate() {
                    if i < st.level_counts.len() {
                        st.level_counts[i] = parse_u64(line_no, tok)?;
                    }
                }
            }
            "GENHOLES" => {
                let st = puzzle
                    .generator_stats
                    .get_or_insert_with(GeneratorStats::default);
                for (i, tok) in tokens.iter().skip(1).enumerate() {
                    if i < st.hole_counts.len() {
                        st.hole_counts[i] = parse_u64(line_no, tok)?;
                    }
                }
            }
            "GENSTATE" => {
                let mut kind_str = "";
                let mut fingerprint = 0u64;
                let mut total_weight = 0u64;
                let mut completed_weight = 0u64;
                let mut count = 0usize;
                let mut attempts_done = 0u64;
                let mut max_attempts = 0u64;
                let mut next_seed = 0u64;
                for tok in tokens.iter().skip(1) {
                    if let Some((k, v)) = tok.split_once('=') {
                        match k.trim() {
                            "kind" => kind_str = v.trim(),
                            "fingerprint" => fingerprint = parse_u64(line_no, v)?,
                            "total" => total_weight = parse_u64(line_no, v)?,
                            "completed" => completed_weight = parse_u64(line_no, v)?,
                            "count" => count = parse_usize(line_no, v)?,
                            "attempts_done" => attempts_done = parse_u64(line_no, v)?,
                            "max_attempts" => max_attempts = parse_u64(line_no, v)?,
                            "next_seed" => next_seed = parse_u64(line_no, v)?,
                            _ => {}
                        }
                    }
                }
                match kind_str {
                    "exact" => {
                        let mut items = Vec::with_capacity(count);
                        for _ in 0..count {
                            if cursor >= lines.len() {
                                return Err(ParseError::UnexpectedEof {
                                    line: line_no,
                                    context: "GENSTATE exact items",
                                });
                            }
                            let item_line_no = cursor + 1;
                            let raw = lines[cursor].trim();
                            cursor += 1;
                            let parts: Vec<&str> = raw.split(',').collect();
                            if parts.len() < 4 {
                                return Err(ParseError::InvalidSyntax {
                                    line: item_line_no,
                                    message: "GENSTATE exact line requires slot,start,end,weight[,prefix]".to_string(),
                                });
                            }
                            let slot_idx = parse_u8(item_line_no, parts[0])?;
                            let start_idx = parse_usize(item_line_no, parts[1])?;
                            let end_idx = parse_usize(item_line_no, parts[2])?;
                            let weight = parse_u64(item_line_no, parts[3])?;
                            let mut prefix = Vec::new();
                            if let Some(pref_str) = parts.get(4).map(|s| s.trim()) {
                                if !pref_str.is_empty() {
                                    for pair in pref_str.split(';') {
                                        if let Some((ps, pp)) = pair.split_once(':') {
                                            prefix.push((
                                                parse_u8(item_line_no, ps)?,
                                                parse_usize(item_line_no, pp)?,
                                            ));
                                        }
                                    }
                                }
                            }
                            items.push(ExactCoverWorkItem {
                                prefix,
                                slot_idx,
                                start_idx,
                                end_idx,
                                weight,
                            });
                        }
                        puzzle.generator_state = Some(GeneratorCheckpoint {
                            fingerprint,
                            total_weight,
                            completed_weight,
                            kind: GeneratorCheckpointKind::ExactCover { items },
                        });
                    }
                    "firstmove" => {
                        let mut items = Vec::with_capacity(count);
                        for _ in 0..count {
                            if cursor >= lines.len() {
                                return Err(ParseError::UnexpectedEof {
                                    line: line_no,
                                    context: "GENSTATE firstmove items",
                                });
                            }
                            let item_line_no = cursor + 1;
                            let raw = lines[cursor].trim();
                            cursor += 1;
                            let parts: Vec<&str> = raw.split(',').collect();
                            if parts.len() < 6 {
                                return Err(ParseError::InvalidSyntax {
                                    line: item_line_no,
                                    message: "GENSTATE firstmove line requires 6 fields".to_string(),
                                });
                            }
                            items.push(FirstMoveWorkItem {
                                task_idx: parse_usize(item_line_no, parts[0])?,
                                s_start: parse_usize(item_line_no, parts[1])?,
                                s_end: parse_usize(item_line_no, parts[2])?,
                                n_start: parse_usize(item_line_no, parts[3])?,
                                n_end: parse_usize(item_line_no, parts[4])?,
                                weight: parse_u64(item_line_no, parts[5])?,
                            });
                        }
                        puzzle.generator_state = Some(GeneratorCheckpoint {
                            fingerprint,
                            total_weight,
                            completed_weight,
                            kind: GeneratorCheckpointKind::FirstMove { items },
                        });
                    }
                    "sampled" => {
                        let mut elites = Vec::with_capacity(count);
                        for _ in 0..count {
                            if cursor >= lines.len() {
                                return Err(ParseError::UnexpectedEof {
                                    line: line_no,
                                    context: "GENSTATE sampled elites",
                                });
                            }
                            let item_line_no = cursor + 1;
                            let raw = lines[cursor].trim();
                            cursor += 1;
                            let parts: Vec<&str> = raw.split(',').collect();
                            if parts.len() < 4 {
                                return Err(ParseError::InvalidSyntax {
                                    line: item_line_no,
                                    message: "GENSTATE sampled elite requires level,moves,faces,chosen".to_string(),
                                });
                            }
                            let lvl = parse_usize(item_line_no, parts[0])?;
                            let moves = parse_usize(item_line_no, parts[1])?;
                            let faces = parse_usize(item_line_no, parts[2])?;
                            let mut chosen = Vec::new();
                            let ch_str = parts[3].trim();
                            if !ch_str.is_empty() {
                                for tok in ch_str.split(';') {
                                    if !tok.is_empty() {
                                        chosen.push(parse_usize(item_line_no, tok)?);
                                    }
                                }
                            }
                            elites.push((lvl, moves, faces, chosen));
                        }
                        puzzle.generator_state = Some(GeneratorCheckpoint {
                            fingerprint,
                            total_weight,
                            completed_weight,
                            kind: GeneratorCheckpointKind::Sampled {
                                attempts_done,
                                max_attempts,
                                next_seed,
                                elites,
                            },
                        });
                    }
                    _ => {
                        // Skip unknown future checkpoint versions cleanly if count lines follow.
                        for _ in 0..count {
                            if cursor < lines.len() {
                                cursor += 1;
                            }
                        }
                    }
                }
            }
            "FINISHED" => {
                puzzle.solve_analyzed = true;
                puzzle.solve_started = true;
                puzzle.solve_finished = true;
            }
            "ABORTED" => {
                puzzle.solve_analyzed = true;
                puzzle.solve_started = true;
                puzzle.stats.recurse_progress.fill(0);
                for (i, tok) in tokens.iter().skip(1).enumerate() {
                    if i < MAX_PIECES {
                        puzzle.stats.recurse_progress[i] = parse_usize(line_no, tok)?;
                    }
                }
            }
            "ANALYZED" => {
                puzzle.solve_analyzed = true;
            }
            "ENGINEVERSION" => {
                if tokens.len() < 2 {
                    return Err(ParseError::InvalidSyntax {
                        line: line_no,
                        message: "ENGINEVERSION requires a version number".to_string(),
                    });
                }
                puzzle.engine_version = Some(parse_i64(line_no, tokens[1])? as i32);
            }
            "STATS" => {
                if tokens.len() < 9 {
                    return Err(ParseError::InvalidSyntax {
                        line: line_no,
                        message: "STATS requires 8 fields".to_string(),
                    });
                }
                puzzle.stats.solutions_disassembled = parse_i64(line_no, tokens[1])?;
                puzzle.stats.solutions_assembled = parse_i64(line_no, tokens[2])?;
                puzzle.stats.total_piece_checked = parse_i64(line_no, tokens[3])? as u64;
                puzzle.stats.total_piece_backtrack = parse_i64(line_no, tokens[4])? as u64;
                puzzle.stats.total_piece_fit = parse_i64(line_no, tokens[5])? as u64;
                puzzle.stats.progress = parse_i64(line_no, tokens[6])? as i32;
                puzzle.stats.msecs_left = parse_i64(line_no, tokens[7])? as u64;
                puzzle.stats.msecs_elapsed = parse_i64(line_no, tokens[8])? as u64;
            }
            "PIECEPLACEMENTS" => {
                if tokens.len() < 3 {
                    return Err(ParseError::InvalidSyntax {
                        line: line_no,
                        message: "PIECEPLACEMENTS requires PieceNr,Count".to_string(),
                    });
                }
                let piece_nr = parse_usize(line_no, tokens[1])?;
                let count = parse_usize(line_no, tokens[2])?;
                if piece_nr == 0 || piece_nr > MAX_PIECES {
                    return Err(ParseError::LimitExceeded {
                        line: line_no,
                        message: format!("PIECEPLACEMENTS piece_nr {piece_nr} out of 1..={MAX_PIECES}"),
                    });
                }
                if count > MAX_PLACEMENTS {
                    return Err(ParseError::LimitExceeded {
                        line: line_no,
                        message: format!("PIECEPLACEMENTS count {count} exceeds {MAX_PLACEMENTS}"),
                    });
                }
                let mut list = Vec::with_capacity(count);
                for _ in 0..count {
                    if cursor >= lines.len() {
                        return Err(ParseError::UnexpectedEof {
                            line: cursor + 1,
                            context: "PIECEPLACEMENTS entry",
                        });
                    }
                    let entry_line_no = cursor + 1;
                    let eline = lines[cursor];
                    cursor += 1;
                    let parts: Vec<&str> = eline
                        .split(',')
                        .map(str::trim)
                        .filter(|p| !p.is_empty())
                        .collect();
                    if parts.len() < 2 {
                        return Err(ParseError::InvalidSyntax {
                            line: entry_line_no,
                            message: format!("invalid PIECEPLACEMENTS entry: '{eline}'"),
                        });
                    }
                    let offset = parse_u16(entry_line_no, parts[0])?;
                    let rotation = parse_u8(entry_line_no, parts[1])?;
                    list.push(PiecePlacement { offset, rotation });
                }
                puzzle.piece_placements[piece_nr - 1] = Some(list);
            }
            "INFORMATION" => {
                if tokens.len() < 2 {
                    return Err(ParseError::InvalidSyntax {
                        line: line_no,
                        message: "INFORMATION requires a line count".to_string(),
                    });
                }
                let count = parse_usize(line_no, tokens[1])?;
                for _ in 0..count {
                    if cursor >= lines.len() {
                        return Err(ParseError::UnexpectedEof {
                            line: cursor + 1,
                            context: "INFORMATION line",
                        });
                    }
                    puzzle.info.push(lines[cursor].to_string());
                    cursor += 1;
                }
            }
            "INFOPOPUP" => {
                if tokens.len() < 2 {
                    return Err(ParseError::InvalidSyntax {
                        line: line_no,
                        message: "INFOPOPUP requires a value (0 or 1)".to_string(),
                    });
                }
                puzzle.info_popup = parse_u8(line_no, tokens[1])? != 0;
            }
            "SOLVELOG" => {
                if tokens.len() < 2 {
                    return Err(ParseError::InvalidSyntax {
                        line: line_no,
                        message: "SOLVELOG requires a line count".to_string(),
                    });
                }
                let count = parse_usize(line_no, tokens[1])?;
                for _ in 0..count {
                    if cursor >= lines.len() {
                        return Err(ParseError::UnexpectedEof {
                            line: cursor + 1,
                            context: "SOLVELOG line",
                        });
                    }
                    puzzle.solve_log.push(lines[cursor].to_string());
                    cursor += 1;
                }
            }
            "OPTIONS" => {
                if tokens.len() < 5 {
                    return Err(ParseError::InvalidSyntax {
                        line: line_no,
                        message: "OPTIONS requires 4 boolean flags".to_string(),
                    });
                }
                legacy_outer_limits = Some(parse_u8(line_no, tokens[1])? != 0);
                puzzle.options.disassemble = parse_u8(line_no, tokens[2])? != 0;
                puzzle.options.save_solutions = parse_u8(line_no, tokens[3])? != 0;
                puzzle.options.allow_doubles = parse_u8(line_no, tokens[4])? != 0;
            }
            other => {
                return Err(ParseError::InvalidSyntax {
                    line: line_no,
                    message: format!("unknown directive '{other}'"),
                });
            }
        }
    }

    if legacy_outer_limits == Some(false) {
        puzzle.clear_must_contain();
    }
    if let Some(sol) = puzzle_movie_solution {
        if let Some(ref mut m) = puzzle.movie {
            m.source_solution = Some(Box::new(sol));
        }
    }

    Ok(puzzle)
}

/// Read and parse a `.puz` file from disk using Windows-1252 decoding.
pub fn parse_puz_file(path: impl AsRef<Path>) -> Result<Puzzle, ParseError> {
    let bytes = fs::read(path)?;
    parse_puz_bytes(&bytes)
}

/// Serialize a `Puzzle` to canonical CRLF-terminated `.puz` text matching Delphi `SavePuzzel`.
pub fn serialize_puz(puzzle: &Puzzle) -> String {
    let mut out = String::new();

    for (idx, piece) in puzzle.pieces.iter().enumerate() {
        write_grid(&mut out, "PIECE", piece, (idx + 1) as u8, "");
    }

    for idx in 0..puzzle.pieces.len() {
        let name = puzzle.piece_name(idx).trim();
        if !name.is_empty() {
            let clean = name.replace(['\r', '\n'], " ");
            out.push_str(&format!("PIECENAME {},{}\r\n", idx + 1, clean));
        }
        let group = puzzle.piece_group(idx);
        if group != 0 {
            out.push_str(&format!("PIECEGROUP {},{}\r\n", idx + 1, group));
        }
        let weight = puzzle.piece_weight(idx);
        if weight != 1 {
            out.push_str(&format!("PIECEWEIGHT {},{}\r\n", idx + 1, weight));
        }
    }

    write_grid(&mut out, "RESULT", &puzzle.result, 1, "");

    if puzzle.edge_edited {
        write_grid(&mut out, "EDGE", &puzzle.edge, 2, "");
    }

    if puzzle.has_cage() {
        write_grid(&mut out, "CAGE", &puzzle.cage, 1, "");
    }

    if puzzle.has_color_constraints() {
        let palette_str: Vec<String> = puzzle
            .color_palette
            .iter()
            .map(|c| format!("{},{},{}", c.r, c.g, c.b))
            .collect();
        out.push_str(&format!("COLORS {}\r\n", palette_str.join(";")));
        if !puzzle.color_rules.is_empty() {
            let rules_str: Vec<String> = puzzle
                .color_rules
                .iter()
                .map(|&(p, r)| format!("{p}:{r}"))
                .collect();
            out.push_str(&format!("COLORRULES {}\r\n", rules_str.join(",")));
        }
        if let Some(rc) = puzzle.aligned_result_colors(puzzle.result.max) {
            write_grid(&mut out, "RESULTCOLORS", &rc, 0, "");
        }
        for idx in 0..puzzle.pieces.len() {
            if let Some(pc) = puzzle.aligned_piece_colors(idx) {
                write_grid(&mut out, "PIECECOLORS", &pc, 0, &(idx + 1).to_string());
            }
        }
    }

    for (idx, pv) in puzzle.placement_volumes.iter().enumerate() {
        write_grid(&mut out, "PLACEMENT", pv, (idx + 1) as u8, "");
    }

    if !puzzle.info.is_empty() {
        out.push_str(&format!("INFORMATION {}\r\n", puzzle.info.len()));
        for line in &puzzle.info {
            out.push_str(line);
            out.push_str("\r\n");
        }
        if puzzle.info_popup {
            out.push_str("INFOPOPUP 1\r\n");
        }
    }

    let has_required_edge = !puzzle.edge_edited || puzzle.edge.count_nonzero() > 0;
    out.push_str(&format!(
        "OPTIONS {},{},{},{}\r\n",
        u8::from(has_required_edge),
        u8::from(puzzle.options.disassemble),
        u8::from(puzzle.options.save_solutions),
        u8::from(puzzle.options.allow_doubles),
    ));

    if puzzle.solve_analyzed {
        for (i, list_opt) in puzzle.piece_placements.iter().enumerate().take(puzzle.pieces.len()) {
            if let Some(list) = list_opt {
                out.push_str(&format!("PIECEPLACEMENTS {},{}\r\n", i + 1, list.len()));
                for pl in list {
                    out.push_str(&format!("{},{}\r\n", pl.offset, pl.rotation));
                }
            }
        }

        let ver = puzzle.engine_version.unwrap_or(SOLVE_ENGINE_VERSION);
        out.push_str(&format!("ENGINEVERSION {ver}\r\n"));

        if puzzle.solve_finished {
            out.push_str("FINISHED\r\n");
        } else if puzzle.solve_started {
            out.push_str("ABORTED");
            for i in 0..puzzle.pieces.len() {
                out.push(',');
                out.push_str(&puzzle.stats.recurse_progress[i].to_string());
            }
            out.push_str("\r\n");
        } else {
            out.push_str("ANALYZED\r\n");
        }

        let st = &puzzle.stats;
        out.push_str(&format!(
            "STATS {},{},{},{},{},{},{},{}\r\n",
            st.solutions_disassembled,
            st.solutions_assembled,
            st.total_piece_checked,
            st.total_piece_backtrack,
            st.total_piece_fit,
            st.progress,
            st.msecs_left,
            st.msecs_elapsed,
        ));

        for sol in &puzzle.solutions {
            write_solution_directive(&mut out, "SOLUTION", sol, puzzle.pieces.len());
        }

        if !puzzle.solve_log.is_empty() {
            out.push_str(&format!("SOLVELOG {}\r\n", puzzle.solve_log.len()));
            for line in &puzzle.solve_log {
                out.push_str(line);
                out.push_str("\r\n");
            }
        }
    }

    if let Some(opts) = &puzzle.generator_options {
        out.push_str(&format!(
            "GENOPTIONS search_mode={},start_from_solution={},require_connected={},disassemble_only={},notchable_only={},no_overhang_only={},balanced_pieces={},max_piece_diff={},piece_fills_dimension={},equal_per_dimension={},max_notchable_combinations={},max_non_notchable_voxels={},allow_empty={},min_empty_voxels={},max_empty_voxels={},min_piece_voxels={},min_move_level={},max_saved={},max_sample_attempts={},verify_unique={},verify_unique_min_level={},reject_easier_solutions={},auto_refine_unique={},deduplicate={},diverse_moves_only={},sort_by={},randomized={},seed={}\r\n",
            opts.search_mode.as_str(),
            u8::from(opts.start_from_solution),
            u8::from(opts.require_connected),
            u8::from(opts.disassemble_only),
            u8::from(opts.notchable_only),
            u8::from(opts.no_overhang_only),
            u8::from(opts.balanced_pieces),
            opts.max_piece_diff,
            u8::from(opts.piece_fills_dimension),
            u8::from(opts.equal_per_dimension),
            opts.max_notchable_combinations,
            opts.max_non_notchable_voxels,
            u8::from(opts.allow_empty),
            opts.min_empty_voxels,
            opts.max_empty_voxels,
            opts.min_piece_voxels,
            opts.min_move_level,
            opts.max_saved,
            opts.max_sample_attempts,
            u8::from(opts.verify_unique),
            opts.verify_unique_min_level,
            u8::from(opts.reject_easier_solutions),
            u8::from(opts.auto_refine_unique),
            u8::from(opts.deduplicate),
            u8::from(opts.diverse_moves_only),
            opts.sort_by.as_str(),
            u8::from(opts.randomized),
            opts.seed,
        ));
    }

    if let Some(st) = &puzzle.generator_stats {
        out.push_str(&format!(
            "GENSTATS checked={},pruned={},valid_connected={},valid_disassemblable={},unique_disassemblable={},duplicates_skipped={},uniqueness_checked={},uniqueness_rejected={},unique_verified={},uniqueness_refined={},best_level={},best_split_pieces={},best_moves={},progress={},elapsed_ms={},is_sampled={},is_hill_climb={}\r\n",
            st.checked,
            st.pruned,
            st.valid_connected,
            st.valid_disassemblable,
            st.unique_disassemblable,
            st.duplicates_skipped,
            st.uniqueness_checked,
            st.uniqueness_rejected,
            st.unique_verified,
            st.uniqueness_refined,
            st.best_level,
            st.best_split_pieces,
            st.best_moves,
            st.progress,
            st.elapsed_ms,
            u8::from(st.is_sampled),
            u8::from(st.is_hill_climb),
        ));
        if st.level_counts.iter().any(|&c| c != 0) {
            out.push_str("GENLEVELS ");
            for (i, c) in st.level_counts.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&c.to_string());
            }
            out.push_str("\r\n");
        }
        if st.hole_counts.iter().any(|&c| c != 0) {
            out.push_str("GENHOLES ");
            for (i, c) in st.hole_counts.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&c.to_string());
            }
            out.push_str("\r\n");
        }
    }

    if let Some(cp) = &puzzle.generator_state {
        match &cp.kind {
            GeneratorCheckpointKind::ExactCover { items } => {
                out.push_str(&format!(
                    "GENSTATE version=1,kind=exact,fingerprint={},total={},completed={},count={}\r\n",
                    cp.fingerprint,
                    cp.total_weight,
                    cp.completed_weight,
                    items.len(),
                ));
                for it in items {
                    out.push_str(&format!(
                        "{},{},{},{},",
                        it.slot_idx, it.start_idx, it.end_idx, it.weight
                    ));
                    for (pi, &(s, p)) in it.prefix.iter().enumerate() {
                        if pi > 0 {
                            out.push(';');
                        }
                        out.push_str(&format!("{s}:{p}"));
                    }
                    out.push_str("\r\n");
                }
            }
            GeneratorCheckpointKind::FirstMove { items } => {
                out.push_str(&format!(
                    "GENSTATE version=1,kind=firstmove,fingerprint={},total={},completed={},count={}\r\n",
                    cp.fingerprint,
                    cp.total_weight,
                    cp.completed_weight,
                    items.len(),
                ));
                for it in items {
                    out.push_str(&format!(
                        "{},{},{},{},{},{}\r\n",
                        it.task_idx, it.s_start, it.s_end, it.n_start, it.n_end, it.weight
                    ));
                }
            }
            GeneratorCheckpointKind::Sampled {
                attempts_done,
                max_attempts,
                next_seed,
                elites,
            } => {
                out.push_str(&format!(
                    "GENSTATE version=1,kind=sampled,fingerprint={},total={},completed={},attempts_done={},max_attempts={},next_seed={},count={}\r\n",
                    cp.fingerprint,
                    cp.total_weight,
                    cp.completed_weight,
                    attempts_done,
                    max_attempts,
                    next_seed,
                    elites.len(),
                ));
                for (lvl, moves, faces, chosen) in elites {
                    out.push_str(&format!("{lvl},{moves},{faces},"));
                    for (ci, &p) in chosen.iter().enumerate() {
                        if ci > 0 {
                            out.push(';');
                        }
                        out.push_str(&p.to_string());
                    }
                    out.push_str("\r\n");
                }
            }
        }
    }

    if let Some(ref m) = puzzle.movie {
        write_movie_directive(&mut out, m);
        if let Some(ref sol) = m.source_solution {
            let mut clean_sol = (**sol).clone();
            clean_sol.movie = None;
            write_solution_directive(
                &mut out,
                "MOVIESOLUTION",
                &clean_sol,
                clean_sol.placements.len(),
            );
        }
    }

    for sol in &puzzle.generated_solutions {
        write_solution_directive(&mut out, "GENERATED", sol, puzzle.pieces.len());
    }

    out
}

/// Serialize a `Puzzle` to Windows-1252 bytes.
pub fn serialize_puz_bytes(puzzle: &Puzzle) -> Vec<u8> {
    encode_cp1252(&serialize_puz(puzzle))
}

/// Serialize a `Puzzle` to compressed binary-stream `.puzz` bytes (`PUZZ\x01` + DEFLATE).
pub fn serialize_puzz_bytes(puzzle: &Puzzle) -> Vec<u8> {
    compress_puzz_bytes(&serialize_puz_bytes(puzzle))
}

/// Write a `Puzzle` to disk as Windows-1252 `.puz` (or compressed `.puzz` when the path ends in
/// `.puzz`), optionally backing up an existing file to `.~puz` / `.~puzz`.
pub fn write_puz_file(
    path: impl AsRef<Path>,
    puzzle: &Puzzle,
    create_backup: bool,
) -> io::Result<()> {
    let path = path.as_ref();
    let compressed = is_puzz_extension(path);
    if create_backup && path.exists() {
        let backup = path.with_extension(if compressed { "~puzz" } else { "~puz" });
        if backup.exists() {
            let _ = fs::remove_file(&backup);
        }
        fs::rename(path, backup)?;
    }
    let data = if compressed {
        serialize_puzz_bytes(puzzle)
    } else {
        serialize_puz_bytes(puzzle)
    };
    fs::write(path, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_solutions_roundtrip_without_solve_analyzed() {
        let mut puz = Puzzle::new();
        puz.pieces.push(VoxelGrid::new(Int3D::new(2, 1, 1)));
        puz.pieces[0].set(0, 0, 0, 1);
        puz.pieces[0].set(1, 0, 0, 1);
        puz.result = VoxelGrid::new(Int3D::new(2, 1, 1));
        puz.result.set(0, 0, 0, 1);
        puz.result.set(1, 0, 0, 1);

        let mut grid = VoxelGrid::new(Int3D::new(2, 1, 1));
        grid.set(0, 0, 0, 1);
        grid.set(1, 0, 0, 1);
        let placements = vec![PiecePlacement {
            offset: 0,
            rotation: 0,
        }];
        let shifts = vec![
            ShiftEntry {
                delta: Int3D::ZERO,
                pieces: Vec::new(),
                camera: None,
            },
            ShiftEntry {
                delta: Int3D::new(1, 0, 0),
                pieces: vec![1],
                camera: Some(SavedCameraPose::from_f32(1.0, 0.5, 10.0, [0.0, 0.0, 0.0])),
            },
        ];
        let mut gen_sol = PuzzleSolution::new(grid, placements, shifts);
        gen_sol.uniqueness = Some(UniquenessReport {
            target_level: 3,
            disassemblable_count: 1,
            easier_count: 0,
            min_level: Some(3),
            exhaustive: true,
            is_unique_assembly: true,
            has_no_easier_solution: true,
        });
        puz.generated_solutions.push(gen_sol);

        assert!(!puz.solve_analyzed);
        let text = serialize_puz(&puz);
        assert!(text.contains("GENERATED 2,1,1,2,0,0"));
        assert!(text.contains("UNIQUENESS 3,1,0,3,1,1,1"));

        let parsed = parse_puz_bytes(&encode_cp1252(&text)).expect("reparse failed");
        assert!(!parsed.solve_analyzed);
        assert!(parsed.solutions.is_empty());
        assert_eq!(parsed.generated_solutions.len(), 1);
        let got = &parsed.generated_solutions[0];
        assert_eq!(got.grid, puz.generated_solutions[0].grid);
        assert_eq!(got.placements, puz.generated_solutions[0].placements);
        assert_eq!(got.shifts, puz.generated_solutions[0].shifts);
        assert_eq!(got.positions, puz.generated_solutions[0].positions);
        assert_eq!(got.uniqueness, puz.generated_solutions[0].uniqueness);
    }

    #[test]
    fn generator_options_and_stats_roundtrip() {
        let mut puz = Puzzle::new();
        puz.pieces.push(VoxelGrid::new(Int3D::new(1, 1, 1)));
        puz.result = VoxelGrid::new(Int3D::new(1, 1, 1));

        let opts = GeneratorOptions {
            search_mode: puzzlesolver_core::GeneratorSearchMode::HillClimb,
            start_from_solution: true,
            require_connected: false,
            disassemble_only: true,
            notchable_only: false,
            no_overhang_only: true,
            balanced_pieces: true,
            max_piece_diff: 3,
            piece_fills_dimension: true,
            equal_per_dimension: true,
            max_notchable_combinations: 42,
            max_non_notchable_voxels: 18,
            allow_empty: true,
            min_empty_voxels: 2,
            max_empty_voxels: 5,
            min_piece_voxels: 7,
            min_move_level: 3,
            max_saved: 250,
            max_sample_attempts: 99_999,
            verify_unique: true,
            verify_unique_min_level: 6,
            reject_easier_solutions: false,
            auto_refine_unique: true,
            deduplicate: false,
            diverse_moves_only: true,
            sort_by: puzzlesolver_core::GeneratorSortBy::HighestTotalMoves,
            randomized: true,
            seed: 0xdead_beef_cafe_babe,
            use_gpu: true,
            collapse_mirrors: false,
        };
        let mut stats = GeneratorStats {
            checked: 12345,
            pruned: 6789,
            valid_connected: 400,
            valid_disassemblable: 55,
            unique_disassemblable: 30,
            duplicates_skipped: 25,
            uniqueness_checked: 10,
            uniqueness_rejected: 4,
            unique_verified: 6,
            uniqueness_refined: 2,
            best_level: 11,
            best_split_pieces: 3,
            best_moves: 19,
            level_counts: [0; 16],
            hole_counts: [0; 33],
            progress: 75_432,
            progress_ppb: 0,
            elapsed_ms: 88_123,
            is_sampled: true,
            is_hill_climb: true,
            using_gpu: false,
        };
        stats.level_counts[11] = 3;
        stats.level_counts[5] = 12;
        stats.hole_counts[2] = 7;

        puz.generator_options = Some(opts.clone());
        puz.generator_stats = Some(stats.clone());

        let text = serialize_puz(&puz);
        let parsed = parse_puz_bytes(&encode_cp1252(&text)).expect("reparse failed");
        assert_eq!(parsed.generator_options, Some(opts));
        assert_eq!(parsed.generator_stats, Some(stats));
    }

    #[test]
    fn generator_checkpoint_all_kinds_roundtrip() {
        let cases = vec![
            GeneratorCheckpoint {
                fingerprint: 0x1234_5678_9abc_def0,
                total_weight: 1_000_000_000,
                completed_weight: 420_000_000,
                kind: GeneratorCheckpointKind::ExactCover {
                    items: vec![
                        ExactCoverWorkItem {
                            prefix: vec![],
                            slot_idx: 0,
                            start_idx: 5,
                            end_idx: 10,
                            weight: 300_000_000,
                        },
                        ExactCoverWorkItem {
                            prefix: vec![(0, 3), (2, 17)],
                            slot_idx: 4,
                            start_idx: 1,
                            end_idx: 9,
                            weight: 280_000_000,
                        },
                    ],
                },
            },
            GeneratorCheckpoint {
                fingerprint: 0xdead_beef_cafe_babe,
                total_weight: 1_000_000_000,
                completed_weight: 600_000_000,
                kind: GeneratorCheckpointKind::FirstMove {
                    items: vec![FirstMoveWorkItem {
                        task_idx: 7,
                        s_start: 12,
                        s_end: 20,
                        n_start: 128,
                        n_end: 256,
                        weight: 400_000_000,
                    }],
                },
            },
            GeneratorCheckpoint {
                fingerprint: 0xfeed_face_0000_0001,
                total_weight: 500_000,
                completed_weight: 123_456,
                kind: GeneratorCheckpointKind::Sampled {
                    attempts_done: 123_456,
                    max_attempts: 500_000,
                    next_seed: 987_654_321,
                    elites: vec![
                        (9, 16, 384, vec![1, 5, 12, 0, 44, 7]),
                        (8, 15, 372, vec![2, 6, 13, 1, 45, 8]),
                    ],
                },
            },
        ];

        for cp in cases {
            let mut p = Puzzle::new();
            p.result = VoxelGrid::new(Int3D::new(2, 2, 2));
            p.result.set(0, 0, 0, 1);
            p.generator_state = Some(cp.clone());

            let bytes = serialize_puz_bytes(&p);
            let reparsed = parse_puz_bytes(&bytes).expect("reparse GENSTATE");
            assert_eq!(reparsed.generator_state, Some(cp));
        }
    }

    #[test]
    fn cage_directive_roundtrip_and_omission_when_empty() {
        let mut p = Puzzle::new();
        p.result = VoxelGrid::new(Int3D::new(3, 3, 2));
        p.result.set(1, 1, 0, 1);
        let text_no_cage = serialize_puz(&p);
        assert!(
            !text_no_cage.contains("CAGE "),
            "empty cage must not emit a CAGE directive"
        );

        let mut cage = VoxelGrid::new(Int3D::new(3, 3, 2));
        cage.set(0, 0, 0, 1);
        cage.set(2, 2, 1, 1);
        p.cage = cage.clone();

        let text = serialize_puz(&p);
        assert!(text.contains("CAGE 3,3,2"));
        let reparsed = parse_puz_bytes(text.as_bytes()).expect("reparse CAGE");
        assert!(reparsed.has_cage());
        assert_eq!(reparsed.cage, cage);
    }

    #[test]
    fn movie_directive_roundtrip_inside_solution() {
        let mut p = Puzzle::new();
        p.solve_analyzed = true;
        let mut g = VoxelGrid::new(Int3D::new(2, 2, 2));
        g.set(0, 0, 0, 1);
        let mut sol = PuzzleSolution::new(
            g,
            vec![],
            vec![
                ShiftEntry {
                    delta: Int3D::ZERO,
                    pieces: vec![],
                    camera: None,
                },
                ShiftEntry {
                    delta: Int3D::new(1, 0, 0),
                    pieces: vec![1],
                    camera: None,
                },
            ],
        );
        sol.movie = Some(SavedMovieData {
            duration_ms: 4500,
            looping: false,
            speed_pct: 125,
            camera_clips: vec![SavedCameraClip {
                start_ms: 0,
                end_ms: 850,
                ease: 3,
                start_pose: SavedCameraPose::from_f32(0.5, 0.3, 12.0, [0.0, 0.0, 0.0]),
                end_pose: SavedCameraPose::from_f32(1.2, 0.4, 10.5, [0.5, -0.25, 0.1]),
            }],
            step_clips: vec![SavedStepClip {
                start_ms: 850,
                end_ms: 1850,
                ease: 0,
                from_step_milli: 0,
                to_step_milli: 1000,
            }],
            viewport_keys: vec![SavedViewportKey {
                time_ms: 1000,
                ease: 2,
                exploded_milli: 350,
                opacity_milli: 800,
                open_milli: 100,
                edges_milli: 500,
                wood_tint_milli: 250,
                texture_milli: 600,
                shadow_milli: 850,
                checkered_milli: 150,
                chamfer_milli: 40,
                show_inside_milli: 650,
                solid_pieces: true,
                material_tag: 1,
            }],
            visibility_keys: vec![SavedVisibilityKey {
                time_ms: 500,
                fade_ms: 350,
                piece_visible_mask: 0b101,
                show_result_overlay: true,
                show_cage: false,
                show_pieces_grid: true,
            }],
            overlay_clips: vec![SavedOverlayClip {
                start_ms: 0,
                end_ms: 3000,
                fade_in_ms: 300,
                fade_out_ms: 700,
                position: 4,
                font_family: 1,
                font_size_milli: 28_000,
                text_color: [255, 250, 240, 255],
                bg_color: [10, 12, 18, 180],
                show_backdrop: true,
                title: "My Puzzle".to_string(),
                subtitle: "6 pieces".to_string(),
                body: "Line 1\nLine 2 \\ note".to_string(),
            }],
            step_badge_enabled: true,
            step_badge_pos: 2,
            step_badge_font: 0,
            step_badge_size_milli: 20_000,
            step_badge_text_color: [255, 240, 220, 255],
            step_badge_bg_color: [12, 16, 24, 190],
            step_badge_show_backdrop: true,
            show_aspect_guide: true,
            custom_bg: Some([32, 44, 60]),
            source_solution: None,
        });
        p.solutions.push(sol);

        let bytes = serialize_puz_bytes(&p);
        let reparsed = parse_puz_bytes(&bytes).expect("reparse MOVIE");
        let rm = reparsed.solutions[0].movie.as_ref().expect("movie present");
        assert_eq!(rm.duration_ms, 4500);
        assert!(!rm.looping);
        assert_eq!(rm.speed_pct, 125);
        assert_eq!(rm.camera_clips.len(), 1);
        assert_eq!(rm.camera_clips[0].end_ms, 850);
        assert_eq!(rm.camera_clips[0].ease, 3);
        assert!((rm.camera_clips[0].end_pose.yaw() - 1.2).abs() < 1e-3);
        assert_eq!(rm.step_clips.len(), 1);
        assert_eq!(rm.step_clips[0].to_step_milli, 1000);
        assert_eq!(rm.viewport_keys.len(), 1);
        assert_eq!(rm.viewport_keys[0].texture_milli, 600);
        assert_eq!(rm.visibility_keys.len(), 1);
        assert_eq!(rm.visibility_keys[0].piece_visible_mask, 0b101);
        assert!(rm.visibility_keys[0].show_pieces_grid);
        assert_eq!(rm.overlay_clips.len(), 1);
        assert_eq!(rm.overlay_clips[0].title, "My Puzzle");
        assert_eq!(rm.overlay_clips[0].body, "Line 1\nLine 2 \\ note");
        assert!(rm.step_badge_enabled);
        assert!(rm.show_aspect_guide);
        assert_eq!(rm.viewport_keys[0].shadow_milli, 850);
        assert_eq!(rm.custom_bg, Some([32, 44, 60]));
        assert_eq!(rm.step_badge_font, 0);
        assert_eq!(rm.step_badge_text_color, [255, 240, 220, 255]);
        assert!(rm.step_badge_show_backdrop);
    }

    #[test]
    fn piece_name_directive_roundtrip() {
        let mut p = Puzzle::new();
        let mut piece = VoxelGrid::new(Int3D::new(2, 1, 1));
        piece.set(0, 0, 0, 1);
        piece.set(1, 0, 0, 1);
        p.pieces.push(piece.clone());
        piece.force_color(2);
        p.pieces.push(piece);
        p.set_piece_name(0, "Main Frame".to_string());
        p.set_piece_name(1, "Key, Pin 2".to_string());
        p.result = VoxelGrid::new(Int3D::new(2, 2, 1));

        let bytes = serialize_puz_bytes(&p);
        let reparsed = parse_puz_bytes(&bytes).expect("reparse PIECENAME");
        assert_eq!(reparsed.piece_name(0), "Main Frame");
        assert_eq!(reparsed.piece_name(1), "Key, Pin 2");
        assert_eq!(reparsed.piece_display_label(0), "#1 Main Frame");
    }

    #[test]
    fn piece_group_directive_roundtrip() {
        let mut p = Puzzle::new();
        let mut piece = VoxelGrid::new(Int3D::new(2, 1, 1));
        piece.set(0, 0, 0, 1);
        p.pieces.push(piece.clone());
        piece.force_color(2);
        p.pieces.push(piece);
        p.set_piece_group(0, 1);
        p.set_piece_group(1, 3);
        p.result = VoxelGrid::new(Int3D::new(2, 2, 1));

        let bytes = serialize_puz_bytes(&p);
        let reparsed = parse_puz_bytes(&bytes).expect("reparse PIECEGROUP");
        assert_eq!(reparsed.piece_group(0), 1);
        assert_eq!(reparsed.piece_group(1), 3);
    }

    #[test]
    fn piece_weight_directive_roundtrip() {
        let mut p = Puzzle::new();
        let mut piece = VoxelGrid::new(Int3D::new(2, 1, 1));
        piece.set(0, 0, 0, 1);
        p.pieces.push(piece.clone());
        piece.force_color(2);
        p.pieces.push(piece);
        p.set_piece_weight(0, 10);
        p.result = VoxelGrid::new(Int3D::new(2, 2, 1));

        let bytes = serialize_puz_bytes(&p);
        let reparsed = parse_puz_bytes(&bytes).expect("reparse PIECEWEIGHT");
        assert_eq!(reparsed.piece_weight(0), 10);
        assert_eq!(reparsed.piece_weight(1), 1);
    }

    #[test]
    fn high_dim_and_64_pieces_puz_roundtrip() {
        let mut p = Puzzle::new();
        for i in 0..40usize {
            let mut g = VoxelGrid::new(Int3D::new(1, 1, 1));
            g.set(0, 0, 0, (i + 1) as u8);
            p.pieces.push(g);
        }
        let mut res = VoxelGrid::new(Int3D::new(28, 2, 1));
        for x in 0..28 {
            res.set(x, 0, 0, 1);
        }
        for x in 0..12 {
            res.set(x, 1, 0, 1);
        }
        p.result = res;

        let mut sol_grid = VoxelGrid::new(Int3D::new(28, 2, 1));
        for i in 0..28 {
            sol_grid.set(i, 0, 0, (i + 1) as u8);
        }
        for i in 0..12 {
            sol_grid.set(i, 1, 0, (29 + i) as u8);
        }
        p.solutions.push(PuzzleSolution::new(sol_grid.clone(), vec![], vec![]));
        p.solve_analyzed = true;

        let bytes = serialize_puz_bytes(&p);
        let reparsed = parse_puz_bytes(&bytes).expect("reparse 28x2x1 / 40 pieces");
        assert_eq!(reparsed.pieces.len(), 40);
        assert_eq!(reparsed.result.max, Int3D::new(28, 2, 1));
        assert_eq!(reparsed.pieces[39].get(0, 0, 0), 40);
        assert_eq!(reparsed.solutions[0].grid, sol_grid);
    }

    #[test]
    fn info_popup_and_sepinfo_roundtrip() {
        let mut p = Puzzle::new();
        let mut piece = VoxelGrid::new(Int3D::new(1, 1, 1));
        piece.set(0, 0, 0, 1);
        p.pieces.push(piece);
        let mut res = VoxelGrid::new(Int3D::new(1, 1, 1));
        res.set(0, 0, 0, 1);
        p.result = res.clone();
        p.info = vec!["Line 1".to_string(), "Line 2".to_string()];
        p.info_popup = true;
        let mut sol = PuzzleSolution::new(res, vec![], vec![]);
        sol.separation_info = Some("2 2 2 0 0 0".to_string());
        p.solutions.push(sol);
        p.solve_analyzed = true;

        let bytes = serialize_puz_bytes(&p);
        let reparsed = parse_puz_bytes(&bytes).expect("reparse INFOPOPUP and SEPINFO");
        assert!(reparsed.info_popup);
        assert_eq!(reparsed.info, vec!["Line 1", "Line 2"]);
        assert_eq!(
            reparsed.solutions[0].separation_info.as_deref(),
            Some("2 2 2 0 0 0")
        );
    }

    #[test]
    fn legacy_options_zero_clears_must_contain_and_roundtrips() {
        let puz_text = "\
PIECE 1,1,1\r\n\
A\r\n\
RESULT 2,2,1\r\n\
AA\r\n\
AA\r\n\
EDGE 2,2,1\r\n\
BB\r\n\
BB\r\n\
OPTIONS 0,1,1,0\r\n\
";
        let parsed = parse_puz_str(puz_text).expect("parse legacy OPTIONS 0");
        assert!(parsed.edge_edited);
        assert_eq!(parsed.edge.count_nonzero(), 0);

        let serialized = serialize_puz(&parsed);
        assert!(serialized.contains("OPTIONS 0,1,1,0\r\n"));
        let reparsed = parse_puz_str(&serialized).expect("reparse cleared edge");
        assert!(reparsed.edge_edited);
        assert_eq!(reparsed.edge.count_nonzero(), 0);
    }
}
