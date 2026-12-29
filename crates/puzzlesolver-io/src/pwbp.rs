use std::collections::HashMap;

use puzzlesolver_core::{
    disassembly_stage_levels, Int3D, Puzzle, PuzzleSolution, VoxelGrid, MAX_DIM, MAX_PIECES,
};
use quick_xml::events::Event;
use quick_xml::Reader;

pub const PWBP_BASE_URL: &str = "https://www.puzzlewillbeplayed.com";
pub const PWBP_MAINTAINER_EMAIL: &str = "k16@chiba.email.ne.jp";
pub const PWBP_INDEX_XML_URL: &str = "https://www.puzzlewillbeplayed.com/-/puzzle-index.xml";
pub const PWBP_DESIGNER_XML_URL: &str = "https://www.puzzlewillbeplayed.com/-/puzzle-designer.xml";
pub const PWBP_CATEGORY_XML_URL: &str = "https://www.puzzlewillbeplayed.com/-/puzzle-category.xml";

#[derive(Debug, Clone)]
pub struct PwbpDesigner {
    pub id: String,
    pub name: String,
    pub country: String,
}

#[derive(Debug, Clone)]
pub struct PwbpEntry {
    pub name: String,
    pub cat: String,
    pub subcat: String,
    pub category_label: String,
    pub uri: String,
    pub designer_id: String,
    pub designer_name: String,
    pub date: String,
    pub year: String,
    pub moves: String,
    pub first_moves: u32,
    pub shape: String,
    pub goal: String,
}

impl PwbpEntry {
    pub fn full_url(&self) -> String {
        let u = self.uri.trim_start_matches('/');
        format!("{PWBP_BASE_URL}/{u}")
    }

    /// Resolve the preview image URL (e.g. `0.gif`, `00.gif`, or `../../../goal/15x15.gif`)
    /// relative to this puzzle's URI directory.
    pub fn preview_image_url(&self) -> Option<String> {
        let goal = if self.goal.trim().is_empty() {
            "0.gif"
        } else {
            self.goal.trim()
        };
        if goal.starts_with("http://") || goal.starts_with("https://") {
            return Some(goal.to_string());
        }
        let base_uri = self.uri.split('#').next().unwrap_or(&self.uri);
        let mut segs: Vec<&str> = base_uri
            .trim_start_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        // If uri points to a file (e.g. ends with `.html`), drop the filename.
        if segs.last().is_some_and(|s| s.contains('.')) {
            segs.pop();
        }
        for part in goal.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    segs.pop();
                }
                other => segs.push(other),
            }
        }
        if segs.is_empty() {
            None
        } else {
            Some(format!("{PWBP_BASE_URL}/{}", segs.join("/")))
        }
    }
}

/// Decoded piece + metadata parsed from a single Puzzle Will Be Played HTML page.
#[derive(Debug, Clone)]
pub struct PwbpParsedPiece {
    pub label: String,
    pub grid: VoxelGrid,
    pub source_desc: String,
}

#[derive(Debug, Clone, Default)]
pub struct PwbpParsedDesign {
    pub title: String,
    pub shape_id: Option<String>,
    pub goal_dims: Option<Int3D>,
    pub holes: Option<usize>,
    pub moves: Option<String>,
    pub declared_pieces: Option<String>,
    pub has_cage_or_frame: bool,
    pub pieces: Vec<PwbpParsedPiece>,
    pub undecoded_pieces: Vec<String>,
}

impl PwbpParsedDesign {
    pub fn total_decoded_voxels(&self) -> usize {
        self.pieces.iter().map(|p| p.grid.count_nonzero()).sum()
    }

    pub fn piece_grids(&self) -> Vec<VoxelGrid> {
        self.pieces.iter().map(|p| p.grid.clone()).collect()
    }
}

/// Parse `/-/puzzle-designer.xml` into a map of `designer_id -> PwbpDesigner`.
pub fn parse_pwbp_designers_xml(xml: &str) -> HashMap<String, PwbpDesigner> {
    let mut map = HashMap::new();
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) | Ok(Event::Start(ref e))
                if e.name().as_ref() == b"designer" =>
            {
                let mut id = String::new();
                let mut ename = String::new();
                let mut country = String::new();
                for attr in e.attributes().flatten() {
                    let key = attr.key.as_ref();
                    let val = attr
                        .decoded_and_normalized_value(quick_xml::XmlVersion::Explicit1_0, reader.decoder())
                        .unwrap_or_default()
                        .into_owned();
                    match key {
                        b"id" => id = val,
                        b"ename" => ename = val,
                        b"country" => country = val,
                        _ => {}
                    }
                }
                if !id.is_empty() {
                    let name = if ename.is_empty() { id.clone() } else { ename };
                    map.insert(id.clone(), PwbpDesigner { id, name, country });
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    map
}

/// Parse `/-/puzzle-category.xml` into maps `(cat_abbr, subcat_abbr) -> "Category / Subcategory"`
/// and `cat_abbr -> Category`.
pub fn parse_pwbp_categories_xml(
    xml: &str,
) -> (HashMap<(String, String), String>, HashMap<String, String>) {
    let mut sub_map = HashMap::new();
    let mut cat_map = HashMap::new();
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut cur_cat_abbr = String::new();
    let mut cur_cat_name = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) if e.name().as_ref() == b"category" => {
                cur_cat_abbr.clear();
                cur_cat_name.clear();
                for attr in e.attributes().flatten() {
                    let key = attr.key.as_ref();
                    let val = attr
                        .decoded_and_normalized_value(quick_xml::XmlVersion::Explicit1_0, reader.decoder())
                        .unwrap_or_default()
                        .into_owned();
                    match key {
                        b"abbr" => cur_cat_abbr = val,
                        b"name" => cur_cat_name = val,
                        _ => {}
                    }
                }
                if !cur_cat_abbr.is_empty() && !cur_cat_name.is_empty() {
                    cat_map.insert(cur_cat_abbr.clone(), cur_cat_name.clone());
                }
            }
            Ok(Event::Empty(ref e)) | Ok(Event::Start(ref e))
                if e.name().as_ref() == b"subcategory" =>
            {
                let mut abbr = String::new();
                let mut name = String::new();
                for attr in e.attributes().flatten() {
                    let key = attr.key.as_ref();
                    let val = attr
                        .decoded_and_normalized_value(quick_xml::XmlVersion::Explicit1_0, reader.decoder())
                        .unwrap_or_default()
                        .into_owned();
                    match key {
                        b"abbr" => abbr = val,
                        b"name" => name = val,
                        _ => {}
                    }
                }
                if !cur_cat_abbr.is_empty() && !abbr.is_empty() && !name.is_empty() {
                    let label = if cur_cat_name.is_empty() {
                        name
                    } else {
                        format!("{cur_cat_name}: {name}")
                    };
                    sub_map.insert((cur_cat_abbr.clone(), abbr), label);
                }
            }
            Ok(Event::End(ref e)) if e.name().as_ref() == b"category" => {
                cur_cat_abbr.clear();
                cur_cat_name.clear();
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    (sub_map, cat_map)
}

/// Parse `/-/puzzle-index.xml` and resolve designer/category labels.
pub fn parse_pwbp_index_xml(
    index_xml: &str,
    designers: &HashMap<String, PwbpDesigner>,
    subcats: &HashMap<(String, String), String>,
    cats: &HashMap<String, String>,
) -> Vec<PwbpEntry> {
    let mut entries = Vec::with_capacity(8_000);
    let mut reader = Reader::from_str(index_xml);
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) | Ok(Event::Start(ref e))
                if e.name().as_ref() == b"puzzle" =>
            {
                let mut ename = String::new();
                let mut cat = String::new();
                let mut subcat = String::new();
                let mut uri = String::new();
                let mut dsgn = String::new();
                let mut date = String::new();
                let mut inv = String::new();
                let mut moves = String::new();
                let mut shape = String::new();
                let mut goal = String::new();
                let mut status = String::new();

                for attr in e.attributes().flatten() {
                    let key = attr.key.as_ref();
                    let val = attr
                        .decoded_and_normalized_value(quick_xml::XmlVersion::Explicit1_0, reader.decoder())
                        .unwrap_or_default()
                        .into_owned();
                    match key {
                        b"ename" => ename = val,
                        b"cat" => cat = val,
                        b"subcat" => subcat = val,
                        b"uri" => uri = val,
                        b"dsgn" => dsgn = val,
                        b"date" => date = val,
                        b"inv" => inv = val,
                        b"moves" => moves = val.trim().to_string(),
                        b"shape" => shape = val,
                        b"goal" => goal = val,
                        b"status" => status = val,
                        _ => {}
                    }
                }

                // Skip hidden/nomenu/unlinked entries without a public page.
                if matches!(status.as_str(), "hidden" | "nomenu" | "unlink")
                    || uri.is_empty()
                    || ename.is_empty()
                {
                    buf.clear();
                    continue;
                }

                let designer_name = if dsgn.is_empty() {
                    String::new()
                } else {
                    dsgn.split(',')
                        .map(|id| {
                            let id = id.trim();
                            designers
                                .get(id)
                                .map(|d| d.name.as_str())
                                .unwrap_or(id)
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                };

                let category_label = subcats
                    .get(&(cat.clone(), subcat.clone()))
                    .cloned()
                    .or_else(|| cats.get(&cat).cloned())
                    .unwrap_or_else(|| {
                        if subcat.is_empty() {
                            cat.clone()
                        } else {
                            format!("{cat}/{subcat}")
                        }
                    });

                let first_moves = parse_first_moves(&moves);

                entries.push(PwbpEntry {
                    name: ename,
                    cat,
                    subcat,
                    category_label,
                    uri,
                    designer_id: dsgn,
                    designer_name,
                    date,
                    year: inv,
                    moves,
                    first_moves,
                    shape,
                    goal,
                });
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    entries
}

fn parse_first_moves(moves: &str) -> u32 {
    let first = moves.split('.').next().unwrap_or("").trim();
    let digits: String = first.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u32>().unwrap_or(0)
}

/// Decode a `<pre class="piece">` ASCII 3D voxel block.
/// Z-slices are separated by `|`, Y-rows by newlines, `.` / space = empty, any other char = filled.
pub fn decode_ascii_piece_pre(pre_text: &str) -> Option<VoxelGrid> {
    let lines: Vec<&str> = pre_text
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }

    let dy = lines.len();
    let first_slices: Vec<&str> = lines[0].split('|').collect();
    let dz = first_slices.len();
    let dx = first_slices.iter().map(|s| s.len()).max().unwrap_or(0);
    if dx == 0 || dy == 0 || dz == 0 || dx > MAX_DIM || dy > MAX_DIM || dz > MAX_DIM {
        return None;
    }

    let mut grid = VoxelGrid::new(Int3D::new(dx as i16, dy as i16, dz as i16));
    for (y, line) in lines.iter().enumerate() {
        for (z, slice) in line.split('|').enumerate() {
            if z >= dz {
                break;
            }
            for (x, ch) in slice.chars().enumerate() {
                if x < dx && ch != '.' && ch != ' ' {
                    grid.set(x as i16, y as i16, z as i16, 1);
                }
            }
        }
    }
    if grid.count_nonzero() == 0 {
        return None;
    }
    grid.trim();
    Some(grid)
}

/// Decode a PWBP `W.H.D-<HEX>.gif` image filename into a 3D `VoxelGrid`.
/// Example: `../../Burrs/9x33/9.3.3-FF80FD80EF80C580C580C380E180E080E080.gif`
/// or `../../Polyominoes/33E2/8.6.3-C38381FF81C3000101808000000301C08000.gif`.
pub fn decode_whd_hex_gif(src: &str) -> Option<VoxelGrid> {
    let fname = src.rsplit('/').next()?;
    let stem = fname.strip_suffix(".gif")?;
    let (dims_part, hex_part) = stem.split_once('-')?;
    let dims: Vec<usize> = dims_part
        .split('.')
        .map(|s| s.parse::<usize>().ok())
        .collect::<Option<Vec<_>>>()?;
    if dims.len() != 3 {
        return None;
    }
    let (dx, dy, dz) = (dims[0], dims[1], dims[2]);
    if dx == 0 || dy == 0 || dz == 0 || dx > MAX_DIM || dy > MAX_DIM || dz > MAX_DIM {
        return None;
    }
    let bytes = decode_hex_bytes(hex_part)?;
    let row_bytes = dx.div_ceil(8);
    if bytes.len() < dz * dy * row_bytes {
        return None;
    }

    let mut grid = VoxelGrid::new(Int3D::new(dx as i16, dy as i16, dz as i16));
    let mut off = 0usize;
    for z in 0..dz {
        for y in 0..dy {
            for x in 0..dx {
                let b = bytes[off + (x / 8)];
                if (b & (0x80 >> (x % 8))) != 0 {
                    grid.set(x as i16, y as i16, z as i16, 1);
                }
            }
            off += row_bytes;
        }
    }
    if grid.count_nonzero() == 0 {
        return None;
    }
    grid.trim();
    Some(grid)
}

/// Decode a PWBP `Boards/<L>x<H>/<HEX>.gif` 1-voxel-thick board image filename.
/// Example: `../../Boards/9x3/060FFF.gif` or `../../../Boards/6x4/0959.gif`.
pub fn decode_board_hex_gif(src: &str) -> Option<VoxelGrid> {
    let parts: Vec<&str> = src.split('/').collect();
    let boards_idx = parts.iter().position(|&p| p.eq_ignore_ascii_case("Boards"))?;
    let dim_dir = *parts.get(boards_idx + 1)?;
    let fname = *parts.get(boards_idx + 2)?;
    let (l_str, h_str) = dim_dir.split_once('x')?;
    let dx: usize = l_str.parse().ok()?;
    let dy: usize = h_str.parse().ok()?;
    if dx == 0 || dy == 0 || dx > MAX_DIM || dy > MAX_DIM {
        return None;
    }
    let hex_part = fname.strip_suffix(".gif")?;
    let bits_val = u128::from_str_radix(hex_part, 16).ok()?;
    let total = dx * dy;
    if total > 128 {
        return None;
    }
    let mut grid = VoxelGrid::new(Int3D::new(dx as i16, dy as i16, 1));
    // Boards hex packs `dy` rows of `dx` bits (MSB = row 0 col 0, LSB = last cell).
    for y in 0..dy {
        for x in 0..dx {
            let bit_idx = total - 1 - (y * dx + x);
            if ((bits_val >> bit_idx) & 1) != 0 {
                grid.set(x as i16, y as i16, 0, 1);
            }
        }
    }
    if grid.count_nonzero() == 0 {
        return None;
    }
    grid.trim();
    Some(grid)
}

fn decode_hex_bytes(hex: &str) -> Option<Vec<u8>> {
    if !hex.len().is_multiple_of(2) || hex.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    let b = hex.as_bytes();
    for i in (0..b.len()).step_by(2) {
        let hi = hex_nibble(b[i])?;
        let lo = hex_nibble(b[i + 1])?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Parse an individual Puzzle Will Be Played HTML page (`https://www.puzzlewillbeplayed.com/<uri>`),
/// extracting all decodable 3D pieces, goal/shape statistics, and reporting any undecoded pieces.
pub fn parse_pwbp_puzzle_html(html: &str) -> PwbpParsedDesign {
    let mut design = PwbpParsedDesign::default();

    // Title
    if let Some(t) = extract_between(html, "<title>", "</title>") {
        design.title = strip_html_tags(t).trim().to_string();
    }

    // Shape link: `-/shape/<id>.xml`
    if let Some(pos) = html.find("-/shape/") {
        let rest = &html[pos + 8..];
        if let Some(end) = rest.find(".xml") {
            let sid = rest[..end].trim();
            if !sid.is_empty() {
                design.shape_id = Some(sid.to_string());
            }
        }
    }

    // Statistics table
    if let Some(stat_pos) = html.find("class=\"statistics\"") {
        let stat_tail = &html[stat_pos..];
        let stat_block = stat_tail
            .find("</table>")
            .map(|e| &stat_tail[..e])
            .unwrap_or(stat_tail);
        for row in stat_block.split("<tr>").skip(1) {
            let cells: Vec<String> = row
                .split("<td>")
                .skip(1)
                .map(|c| {
                    let inner = c.split("</td>").next().unwrap_or(c);
                    strip_html_tags(inner).trim().to_string()
                })
                .collect();
            if cells.len() >= 2 {
                let k = cells[0].to_ascii_lowercase();
                let v = &cells[1];
                match k.as_str() {
                    "pieces" => {
                        design.declared_pieces = Some(v.clone());
                        let vl = v.to_ascii_lowercase();
                        if vl.contains("frame") || vl.contains("box") || vl.contains("cage") {
                            design.has_cage_or_frame = true;
                        }
                    }
                    "goal" => {
                        design.goal_dims = parse_goal_dims(v);
                    }
                    "holes" => {
                        let digits: String = v.chars().filter(|c| c.is_ascii_digit()).collect();
                        design.holes = digits.parse().ok();
                    }
                    "moves" => {
                        design.moves = Some(v.clone());
                    }
                    _ => {}
                }
            }
        }
    }

    // Piece section (`class="pieces"` up to `class="statistics"` or `<hr`)
    let piece_section = if let Some(p_start) = html.find("class=\"pieces\"") {
        let tail = &html[p_start..];
        let end = tail
            .find("class=\"statistics\"")
            .or_else(|| tail.find("<hr"))
            .unwrap_or(tail.len());
        &tail[..end]
    } else {
        html
    };

    if piece_section.contains("/Cages/") {
        design.has_cage_or_frame = true;
    }

    // Parse piece entries by scanning `<th>LABEL</th>` or `<b>LABEL</b>` tokens inside piece_section.
    // First collect all standalone `<pre class="piece">...</pre>` blocks (with their byte offsets).
    let mut pre_blocks: Vec<(usize, usize, String)> = Vec::new();
    let mut scan = 0usize;
    while let Some(rel) = piece_section[scan..].find("<pre class=\"piece\">") {
        let start = scan + rel;
        let content_start = start + "<pre class=\"piece\">".len();
        if let Some(end_rel) = piece_section[content_start..].find("</pre>") {
            let end = content_start + end_rel + "</pre>".len();
            pre_blocks.push((
                start,
                end,
                piece_section[content_start..content_start + end_rel].to_string(),
            ));
            scan = end;
        } else {
            break;
        }
    }
    let mut pre_used = vec![false; pre_blocks.len()];

    // Collect piece markers (`<th>X</th>` or `<b>X</b>` immediately followed by `<img src=...`)
    let mut markers: Vec<(usize, String, usize)> = Vec::new();
    for (open_tag, close_tag) in [("<th>", "</th>"), ("<b>", "</b>")] {
        let mut s = 0usize;
        while let Some(rel) = piece_section[s..].find(open_tag) {
            let pos = s + rel;
            let cstart = pos + open_tag.len();
            if let Some(cend_rel) = piece_section[cstart..].find(close_tag) {
                let label = strip_html_tags(&piece_section[cstart..cstart + cend_rel])
                    .trim()
                    .to_string();
                let after = cstart + cend_rel + close_tag.len();
                if !label.is_empty() && label.len() <= 4 && label.chars().all(|c| c.is_ascii_alphanumeric()) {
                    markers.push((pos, label, after));
                }
                s = after;
            } else {
                break;
            }
        }
    }
    markers.sort_by_key(|m| m.0);

    for idx in 0..markers.len() {
        let (_, ref label, after_tag) = markers[idx];
        let next_pos = markers
            .get(idx + 1)
            .map(|m| m.0)
            .unwrap_or(piece_section.len());
        let chunk = &piece_section[after_tag..next_pos];

        // Find `<img src="...">` in this piece's chunk.
        let img_src = extract_between(chunk, "src=\"", "\"").map(|s| s.to_string());

        // Check if there is a `<pre class="piece">` inside this chunk.
        let mut decoded_grid: Option<(VoxelGrid, String)> = None;
        for (pi, &(ps, pe, ref txt)) in pre_blocks.iter().enumerate() {
            if !pre_used[pi] && ps >= after_tag && pe <= next_pos {
                if let Some(g) = decode_ascii_piece_pre(txt) {
                    pre_used[pi] = true;
                    decoded_grid = Some((g, "ASCII grid".to_string()));
                    break;
                }
            }
        }

        // Otherwise try decoding from the GIF filename (`W.H.D-<HEX>.gif` or `Boards/LxH/<HEX>.gif`).
        if decoded_grid.is_none() {
            if let Some(ref src) = img_src {
                if let Some(g) = decode_whd_hex_gif(src) {
                    decoded_grid = Some((g, "3D bitmap GIF".to_string()));
                } else if let Some(g) = decode_board_hex_gif(src) {
                    decoded_grid = Some((g, "Board bitmap GIF".to_string()));
                }
            }
        }

        if let Some((grid, source_desc)) = decoded_grid {
            if design.pieces.len() < MAX_PIECES {
                design.pieces.push(PwbpParsedPiece {
                    label: label.clone(),
                    grid,
                    source_desc,
                });
            }
        } else if let Some(src) = img_src {
            if !src.contains("/Cages/") {
                let short = src.rsplit('/').take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("/");
                design
                    .undecoded_pieces
                    .push(format!("{label} ({short})"));
            }
        }
    }

    // Fallback: if no `<th>`/`<b>` markers matched but `<pre class="piece">` blocks exist, decode them directly.
    if design.pieces.is_empty() && !pre_blocks.is_empty() {
        for (i, (_, _, txt)) in pre_blocks.iter().enumerate() {
            if let Some(g) = decode_ascii_piece_pre(txt) {
                if design.pieces.len() < MAX_PIECES {
                    design.pieces.push(PwbpParsedPiece {
                        label: format!("{}", (b'A' + (i as u8 % 26)) as char),
                        grid: g,
                        source_desc: "ASCII grid".to_string(),
                    });
                }
            }
        }
    }

    design
}

/// Build a `Puzzle` from a PWBP catalog entry, its parsed page design, and a user-selected `Result` grid.
pub fn build_puzzle_from_pwbp(
    entry: &PwbpEntry,
    design: &PwbpParsedDesign,
    result_grid: VoxelGrid,
) -> Puzzle {
    let mut puzzle = Puzzle::new();
    puzzle.result = result_grid;
    puzzle.pieces = design.piece_grids();
    puzzle.piece_groups = vec![0; puzzle.pieces.len()];
    puzzle.piece_weights = vec![1; puzzle.pieces.len()];

    puzzle.info.push(format!(
        "{} — {}",
        entry.name,
        if entry.designer_name.is_empty() {
            "Unknown designer"
        } else {
            &entry.designer_name
        }
    ));
    if !entry.year.is_empty() {
        puzzle.info.push(format!("Year: {}", entry.year));
    }
    if !entry.moves.is_empty() {
        puzzle.info.push(format!("PWBP Moves: {}", entry.moves));
    }
    if !entry.shape.is_empty() {
        puzzle.info.push(format!("PWBP Shape: {}", entry.shape));
    }
    puzzle
        .info
        .push(format!("Source: {}", entry.full_url()));

    puzzle
}

/// Metadata supplied by the user when preparing a submission to Puzzle Will Be Played.
#[derive(Debug, Clone)]
pub struct PwbpSubmissionInfo {
    pub name: String,
    pub designer: String,
    pub year: String,
    pub favorite_point: String,
    pub include_share_url: bool,
    pub attached_xmpuzzle_name: Option<String>,
}

/// Format a ready-to-send `(subject, body)` email for submitting a puzzle to
/// Keiichiro Ishino (`k16@chiba.email.ne.jp`) at puzzlewillbeplayed.com.
pub fn format_pwbp_submission_email(
    puzzle: &Puzzle,
    active_sol: Option<&PuzzleSolution>,
    info: &PwbpSubmissionInfo,
) -> (String, String) {
    let title = if info.name.trim().is_empty() {
        "Untitled Puzzle"
    } else {
        info.name.trim()
    };
    let subject = format!("Puzzle submission: {title}");

    let mut body = String::new();
    body.push_str("Dear Keiichiro Ishino,\n\n");
    body.push_str("I would like to submit the following puzzle for Puzzle Will Be Played:\n\n");
    body.push_str(&format!("Name: {title}\n"));
    if !info.designer.trim().is_empty() {
        body.push_str(&format!("Designer / Copyright: {}\n", info.designer.trim()));
    }
    if !info.year.trim().is_empty() {
        body.push_str(&format!("Year: {}\n", info.year.trim()));
    }

    let eff_res = puzzle.effective_result_without_cage();
    let rmax = eff_res.max;
    let res_vox = eff_res.count_nonzero();
    let piece_count = puzzle.pieces.len();
    let piece_vox: usize = puzzle.pieces.iter().map(|p| p.count_nonzero()).sum();
    let holes = res_vox.saturating_sub(piece_vox);

    if puzzle.has_cage() {
        body.push_str(&format!("Pieces: {piece_count} + cage\n"));
    } else {
        body.push_str(&format!("Pieces: {piece_count}\n"));
    }
    if rmax.x > 0 && rmax.y > 0 && rmax.z > 0 {
        body.push_str(&format!(
            "Goal: {}x{}x{} ({res_vox} voxels, {holes} holes)\n",
            rmax.x, rmax.y, rmax.z
        ));
    }
    if puzzle.stats.solutions_disassembled > 0 || puzzle.stats.solutions_assembled > 0 {
        body.push_str(&format!(
            "Solutions: {} disassemblable / {} assembled\n",
            puzzle.stats.solutions_disassembled, puzzle.stats.solutions_assembled
        ));
    }
    if let Some(sol) = active_sol {
        if !sol.shifts.is_empty() {
            let stages = disassembly_stage_levels(&sol.shifts, sol.grid.max);
            if !stages.is_empty() {
                let stage_str = stages
                    .iter()
                    .map(|n| n.to_string())
                    .collect::<Vec<_>>()
                    .join(".");
                body.push_str(&format!("Moves: {stage_str}\n"));
            }
        }
    }

    if !info.favorite_point.trim().is_empty() {
        body.push_str("\nFavorite point / notes:\n");
        body.push_str(info.favorite_point.trim());
        body.push('\n');
    }

    if let Some(ref fname) = info.attached_xmpuzzle_name {
        body.push_str(&format!("\nAttached BurrTools file: {fname}\n"));
    } else {
        body.push_str("\n(Please find the BurrTools .xmpuzzle file attached.)\n");
    }

    if info.include_share_url {
        if let Some(sol) = active_sol {
            if let Ok(url) = crate::url_share::encode_solution_url(puzzle, sol) {
                body.push_str(&format!("\nInteractive 3D view (PuzzleSolver 3D):\n{url}\n"));
            }
        }
    }

    body.push_str("\nBest regards");
    if !info.designer.trim().is_empty() {
        body.push_str(&format!(",\n{}\n", info.designer.trim()));
    } else {
        body.push('\n');
    }

    (subject, body)
}

/// Build a percent-encoded `mailto:` URI addressed to `k16@chiba.email.ne.jp`.
pub fn build_pwbp_mailto_url(subject: &str, body: &str) -> String {
    format!(
        "mailto:{PWBP_MAINTAINER_EMAIL}?subject={}&body={}",
        percent_encode_query(subject),
        percent_encode_query(body)
    )
}

fn percent_encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b'\n' => out.push_str("%0D%0A"),
            b'\r' => {}
            other => {
                out.push('%');
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                out.push(HEX[(other >> 4) as usize] as char);
                out.push(HEX[(other & 0x0F) as usize] as char);
            }
        }
    }
    out
}

fn parse_goal_dims(s: &str) -> Option<Int3D> {
    let norm = s
        .replace("&times;", "x")
        .replace('×', "x")
        .replace('X', "x");
    let nums: Vec<i16> = norm
        .split('x')
        .map(|p| {
            let d: String = p.chars().filter(|c| c.is_ascii_digit()).collect();
            d.parse::<i16>().ok()
        })
        .collect::<Option<Vec<_>>>()?;
    if nums.len() == 3
        && nums.iter().all(|&n| n >= 1 && (n as usize) <= MAX_DIM)
    {
        Some(Int3D::new(nums[0], nums[1], nums[2]))
    } else {
        None
    }
}

fn extract_between<'a>(s: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let p = s.find(start)?;
    let tail = &s[p + start.len()..];
    let e = tail.find(end)?;
    Some(&tail[..e])
}

fn strip_html_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&times;", "×")
        .replace("&amp;", "&")
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallace_ascii_and_hex_gif_decode_to_identical_voxels() {
        let pre = "\nAAAAAAAAA|AA...A.AA|AAA....AA\nAAAAAA.AA|AA...A.AA|AAA.....A\nAAA.AAAAA|AA....AAA|AAA.....A\n";
        let g_pre = decode_ascii_piece_pre(pre).expect("decode pre");
        let g_hex = decode_whd_hex_gif(
            "../../Burrs/9x33/9.3.3-FF80FD80EF80C580C580C380E180E080E080.gif",
        )
        .expect("decode hex gif");
        assert_eq!(g_pre.max, Int3D::new(9, 3, 3));
        assert_eq!(g_pre, g_hex);
    }

    #[test]
    fn parses_pwbp_index_designer_and_category_xml() {
        let d_xml = r#"<puzzle-designer><designer id="Baumegger" ename="Stephan Baumegger" country="AT"/></puzzle-designer>"#;
        let c_xml = r#"<puzzle-category><category name="Interlocking" abbr="I"><subcategory name="6-piece burr" abbr="6"/></category></puzzle-category>"#;
        let i_xml = r#"<puzzle-index><puzzle ename="Wallace" cat="I" subcat="6" uri="6PieceBurr/Wallace/" dsgn="Baumegger" date="20150514" inv="2015" moves="17.2.2.5.2" shape="999-350"/><puzzle ename="Hidden" cat="I" subcat="6" uri="6PieceBurr/H/" status="hidden"/></puzzle-index>"#;

        let designers = parse_pwbp_designers_xml(d_xml);
        let (subcats, cats) = parse_pwbp_categories_xml(c_xml);
        let entries = parse_pwbp_index_xml(i_xml, &designers, &subcats, &cats);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "Wallace");
        assert_eq!(entries[0].designer_name, "Stephan Baumegger");
        assert_eq!(entries[0].category_label, "Interlocking: 6-piece burr");
        assert_eq!(entries[0].first_moves, 17);
        assert_eq!(entries[0].shape, "999-350");
    }

    #[test]
    fn parses_wallace_html_snippet() {
        let html = r#"
        <html><head><title>Wallace</title></head><body>
        [<a href="../../-/shape/999-350.xml">shape</a>]
        <table summary="pieces" class="pieces"><tr>
        <th>A</th><td><img src="../../Burrs/9x33/9.3.3-FF80FD80EF80C580C580C380E180E080E080.gif"/></td>
        <td><pre class="piece">
AAAAAAAAA|AA...A.AA|AAA....AA
AAAAAA.AA|AA...A.AA|AAA.....A
AAA.AAAAA|AA....AAA|AAA.....A
        </pre></td>
        </tr><tr>
        <th>B</th><td><img src="../../Burrs/9x33/9.3.3-FF80E180E380C580C180C780C180E180EF80.gif"/></td>
        </tr></table>
        <table class="statistics">
        <tr><td>Pieces</td><td> 6 </td></tr>
        <tr><td>Goal</td><td> 9&times;9&times;9 </td></tr>
        <tr><td>Holes</td><td> 56 </td></tr>
        <tr><td>Moves</td><td> 17.2.2.5.2 </td></tr>
        </table></body></html>"#;

        let parsed = parse_pwbp_puzzle_html(html);
        assert_eq!(parsed.title, "Wallace");
        assert_eq!(parsed.shape_id.as_deref(), Some("999-350"));
        assert_eq!(parsed.goal_dims, Some(Int3D::new(9, 9, 9)));
        assert_eq!(parsed.holes, Some(56));
        assert_eq!(parsed.pieces.len(), 2);
        assert!(parsed.undecoded_pieces.is_empty());
        assert_eq!(parsed.pieces[0].grid.max, Int3D::new(9, 3, 3));
        assert_eq!(parsed.pieces[1].grid.max, Int3D::new(9, 3, 3));
    }

    #[test]
    fn formats_pwbp_submission_email_and_mailto_url() {
        let mut puz = Puzzle::new();
        puz.result = VoxelGrid::new(Int3D::new(3, 3, 3));
        puz.result.data.fill(1);
        let mut p1 = VoxelGrid::new(Int3D::new(3, 1, 1));
        p1.data.fill(1);
        puz.pieces.push(p1);
        let info = PwbpSubmissionInfo {
            name: "My Burr".to_string(),
            designer: "Andre".to_string(),
            year: "2026".to_string(),
            favorite_point: "High level with clean notchable pieces!".to_string(),
            include_share_url: false,
            attached_xmpuzzle_name: Some("My_Burr.xmpuzzle".to_string()),
        };
        let (subj, body) = format_pwbp_submission_email(&puz, None, &info);
        assert_eq!(subj, "Puzzle submission: My Burr");
        assert!(body.contains("Designer / Copyright: Andre"));
        assert!(body.contains("My_Burr.xmpuzzle"));
        assert!(body.contains("High level with clean notchable pieces!"));

        let mailto = build_pwbp_mailto_url(&subj, &body);
        assert!(mailto.starts_with("mailto:k16@chiba.email.ne.jp?subject=Puzzle%20submission"));
    }
}
