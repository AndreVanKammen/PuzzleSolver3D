use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use puzzlesolver_core::{
    Int3D, PiecePlacement, Puzzle, PuzzleSolution, SavedCameraPose, ShiftEntry, VoxelGrid,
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

fn parse_i64(line: usize, tok: &str) -> Result<i64, ParseError> {
    tok.trim().parse::<i64>().map_err(|_| ParseError::InvalidNumber {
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
    let up = ch.to_ascii_uppercase();
    if up.is_ascii_uppercase() {
        (up as u8) - b'A' + 1
    } else if up.is_ascii_digit() {
        27 + (up as u8) - b'0'
    } else {
        0
    }
}

fn encode_voxel_value(val: u8) -> char {
    if val == 0 || val == 255 {
        ' '
    } else if val <= 26 {
        (b'A' + val - 1) as char
    } else if val <= 36 {
        (b'0' + (val - 27)) as char
    } else {
        ' '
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

/// Parse a `.puz` file from raw Windows-1252 bytes.
pub fn parse_puz_bytes(bytes: &[u8]) -> Result<Puzzle, ParseError> {
    let text = decode_cp1252(bytes);
    parse_puz_str(&text)
}

/// Parse a `.puz` file from a decoded UTF-8 string.
pub fn parse_puz_str(text: &str) -> Result<Puzzle, ParseError> {
    let lines = split_puz_lines(text);
    let mut cursor = 0usize;
    let mut puzzle = Puzzle::new();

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
                if tokens.len() < 5 {
                    return Err(ParseError::InvalidSyntax {
                        line: line_no,
                        message: "SOLUTION requires X,Y,Z,OplCount".to_string(),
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

                let grid = read_grid(&lines, &mut cursor, dims, 0)?;

                let mut shifts = Vec::with_capacity(opl_count);
                for _ in 0..opl_count {
                    if cursor >= lines.len() {
                        return Err(ParseError::UnexpectedEof {
                            line: cursor + 1,
                            context: "solution shift line",
                        });
                    }
                    let shift_line_no = cursor + 1;
                    let sline = lines[cursor];
                    cursor += 1;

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
                if cursor < lines.len() {
                    let peek_tokens: Vec<&str> = lines[cursor]
                        .split(|c: char| c == ' ' || c == '\t' || c == ',')
                        .filter(|s| !s.is_empty())
                        .collect();
                    if peek_tokens
                        .first()
                        .is_some_and(|t| t.eq_ignore_ascii_case("CAMERAS"))
                    {
                        let cam_header_line = cursor + 1;
                        cursor += 1;
                        let cam_count = if peek_tokens.len() >= 2 {
                            parse_usize(cam_header_line, peek_tokens[1])?
                        } else {
                            0
                        };
                        for _ in 0..cam_count {
                            if cursor >= lines.len() {
                                return Err(ParseError::UnexpectedEof {
                                    line: cursor + 1,
                                    context: "CAMERAS entry",
                                });
                            }
                            let cline_no = cursor + 1;
                            let cline = lines[cursor];
                            cursor += 1;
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

                let mut sol = PuzzleSolution::new(grid, placements, shifts);
                sol.make_positions_from_shifts();
                puzzle.solutions.push(sol);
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
                puzzle.options.outer_limits = parse_u8(line_no, tokens[1])? != 0;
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

    write_grid(&mut out, "RESULT", &puzzle.result, 1, "");

    if puzzle.edge_edited {
        write_grid(&mut out, "EDGE", &puzzle.edge, 2, "");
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
    }

    out.push_str(&format!(
        "OPTIONS {},{},{},{}\r\n",
        u8::from(puzzle.options.outer_limits),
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
            let mut extra = sol.shifts.len().to_string();
            if sol.has_placement_metadata() {
                for pl in sol.placements.iter().take(puzzle.pieces.len()) {
                    extra.push_str(&format!(",{},{}", pl.rotation, pl.offset));
                }
            }
            write_grid(&mut out, "SOLUTION", &sol.grid, 0, &extra);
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
        }

        if !puzzle.solve_log.is_empty() {
            out.push_str(&format!("SOLVELOG {}\r\n", puzzle.solve_log.len()));
            for line in &puzzle.solve_log {
                out.push_str(line);
                out.push_str("\r\n");
            }
        }
    }

    out
}

/// Serialize a `Puzzle` to Windows-1252 bytes.
pub fn serialize_puz_bytes(puzzle: &Puzzle) -> Vec<u8> {
    encode_cp1252(&serialize_puz(puzzle))
}

/// Write a `Puzzle` to disk as Windows-1252 `.puz`, optionally backing up an existing file to `.~puz`.
pub fn write_puz_file(
    path: impl AsRef<Path>,
    puzzle: &Puzzle,
    create_backup: bool,
) -> io::Result<()> {
    let path = path.as_ref();
    if create_backup && path.exists() {
        let backup = path.with_extension("~puz");
        if backup.exists() {
            let _ = fs::remove_file(&backup);
        }
        fs::rename(path, backup)?;
    }
    fs::write(path, serialize_puz_bytes(puzzle))
}
