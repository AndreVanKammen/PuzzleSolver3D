//! Woodworking piece analysis and self-contained printable HTML/SVG cut-sheet generator.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;

use puzzlesolver_core::{grid_is_notchable, Puzzle, VoxelGrid};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WoodworkingUnit {
    #[default]
    Millimeters,
    Inches,
}

impl WoodworkingUnit {
    pub fn suffix(self) -> &'static str {
        match self {
            WoodworkingUnit::Millimeters => "mm",
            WoodworkingUnit::Inches => "in",
        }
    }

    pub fn volume_suffix(self) -> &'static str {
        match self {
            WoodworkingUnit::Millimeters => "cm³",
            WoodworkingUnit::Inches => "in³",
        }
    }

    pub fn mm_to_unit(self, mm: f32) -> f32 {
        match self {
            WoodworkingUnit::Millimeters => mm,
            WoodworkingUnit::Inches => mm / 25.4,
        }
    }

    pub fn unit_to_mm(self, val: f32) -> f32 {
        match self {
            WoodworkingUnit::Millimeters => val,
            WoodworkingUnit::Inches => val * 25.4,
        }
    }

    pub fn format_len(self, mm: f32) -> String {
        match self {
            WoodworkingUnit::Millimeters => {
                if (mm - mm.round()).abs() < 0.05 {
                    format!("{:.0} mm", mm.round())
                } else {
                    format!("{mm:.1} mm")
                }
            }
            WoodworkingUnit::Inches => format!("{:.2} in", mm / 25.4),
        }
    }

    pub fn format_dims(self, dims_mm: [f32; 3]) -> String {
        let f = |v: f32| match self {
            WoodworkingUnit::Millimeters => {
                if (v - v.round()).abs() < 0.05 {
                    format!("{:.0}", v.round())
                } else {
                    format!("{v:.1}")
                }
            }
            WoodworkingUnit::Inches => format!("{:.2}", v / 25.4),
        };
        format!(
            "{} × {} × {} {}",
            f(dims_mm[0]),
            f(dims_mm[1]),
            f(dims_mm[2]),
            self.suffix()
        )
    }

    pub fn format_volume(self, volume_mm3: f64) -> String {
        match self {
            WoodworkingUnit::Millimeters => format!("{:.1} cm³", volume_mm3 / 1000.0),
            WoodworkingUnit::Inches => format!("{:.2} in³", volume_mm3 / (25.4_f64.powi(3))),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PieceCraftInfo {
    /// 0-based index in `puzzle.pieces`.
    pub piece_index: usize,
    pub voxel_count: usize,
    pub bbox_min: [i16; 3],
    pub bbox_max: [i16; 3],
    pub blank_voxels: [i16; 3],
    /// Longest axis of the finished blank (`0 = X`, `1 = Y`, `2 = Z`).
    pub grain_axis: usize,
    pub saw_cuttable: bool,
    pub is_connected: bool,
    /// Voxels acting as 1×1 structural bridges whose removal splits the piece into ≥2 parts of size ≥2.
    pub thin_neck_voxels: Vec<[i16; 3]>,
    /// Degree-1 voxels whose single neighbor is perpendicular to `grain_axis` (short-grain fragile tabs).
    pub cross_grain_spurs: Vec<[i16; 3]>,
    pub warnings: Vec<String>,
}

impl PieceCraftInfo {
    pub fn grain_axis_label(&self) -> &'static str {
        match self.grain_axis {
            0 => "X",
            1 => "Y",
            _ => "Z",
        }
    }

    pub fn blank_mm(&self, voxel_size_mm: f32) -> [f32; 3] {
        [
            self.blank_voxels[0] as f32 * voxel_size_mm,
            self.blank_voxels[1] as f32 * voxel_size_mm,
            self.blank_voxels[2] as f32 * voxel_size_mm,
        ]
    }
}

/// Analyze a single puzzle piece for woodworking feasibility, grain orientation, and fragile geometry.
pub fn analyze_piece_woodworking(piece_index: usize, grid: &VoxelGrid) -> PieceCraftInfo {
    let mut voxels: Vec<[i16; 3]> = Vec::new();
    let mut bbox_min = [i16::MAX; 3];
    let mut bbox_max = [i16::MIN; 3];

    for z in 0..grid.max.z {
        for y in 0..grid.max.y {
            for x in 0..grid.max.x {
                if grid.get(x, y, z) != 0 {
                    voxels.push([x, y, z]);
                    bbox_min[0] = bbox_min[0].min(x);
                    bbox_min[1] = bbox_min[1].min(y);
                    bbox_min[2] = bbox_min[2].min(z);
                    bbox_max[0] = bbox_max[0].max(x);
                    bbox_max[1] = bbox_max[1].max(y);
                    bbox_max[2] = bbox_max[2].max(z);
                }
            }
        }
    }

    if voxels.is_empty() {
        return PieceCraftInfo {
            piece_index,
            voxel_count: 0,
            bbox_min: [0; 3],
            bbox_max: [0; 3],
            blank_voxels: [0; 3],
            grain_axis: 0,
            saw_cuttable: false,
            is_connected: true,
            thin_neck_voxels: Vec::new(),
            cross_grain_spurs: Vec::new(),
            warnings: vec!["Piece is empty.".to_string()],
        };
    }

    let blank_voxels = [
        bbox_max[0] - bbox_min[0] + 1,
        bbox_max[1] - bbox_min[1] + 1,
        bbox_max[2] - bbox_min[2] + 1,
    ];
    let grain_axis = if blank_voxels[0] >= blank_voxels[1] && blank_voxels[0] >= blank_voxels[2] {
        0
    } else if blank_voxels[1] >= blank_voxels[2] {
        1
    } else {
        2
    };

    let saw_cuttable = grid_is_notchable(grid);

    // Build 6-connected adjacency graph.
    let n = voxels.len();
    let mut index_map: HashMap<[i16; 3], usize> = HashMap::with_capacity(n);
    for (i, &v) in voxels.iter().enumerate() {
        index_map.insert(v, i);
    }
    const DIRS: [[i16; 3]; 6] = [
        [1, 0, 0],
        [-1, 0, 0],
        [0, 1, 0],
        [0, -1, 0],
        [0, 0, 1],
        [0, 0, -1],
    ];
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, &v) in voxels.iter().enumerate() {
        for d in DIRS {
            let nb = [v[0] + d[0], v[1] + d[1], v[2] + d[2]];
            if let Some(&j) = index_map.get(&nb) {
                adj[i].push(j);
            }
        }
    }

    // Check connectivity via BFS.
    let mut visited = vec![false; n];
    let mut queue = VecDeque::new();
    visited[0] = true;
    queue.push_back(0usize);
    let mut seen_count = 1usize;
    while let Some(u) = queue.pop_front() {
        for &w in &adj[u] {
            if !visited[w] {
                visited[w] = true;
                seen_count += 1;
                queue.push_back(w);
            }
        }
    }
    let is_connected = seen_count == n;

    // Detect thin 1-voxel necks: removing vertex `skip` leaves >= 2 components of size >= 2.
    let mut thin_neck_voxels = Vec::new();
    let mut cross_grain_spurs = Vec::new();
    let mut comp_vis = vec![0u32; n];
    let mut stamp = 0u32;

    for skip in 0..n {
        if adj[skip].len() == 1 {
            let nb = voxels[adj[skip][0]];
            let v = voxels[skip];
            let along_grain = match grain_axis {
                0 => nb[0] != v[0],
                1 => nb[1] != v[1],
                _ => nb[2] != v[2],
            };
            if !along_grain {
                cross_grain_spurs.push(v);
            }
            continue;
        }
        if adj[skip].len() < 2 {
            continue;
        }
        stamp += 1;
        comp_vis[skip] = stamp;
        let mut large_comps = 0usize;
        for &start in &adj[skip] {
            if comp_vis[start] == stamp {
                continue;
            }
            comp_vis[start] = stamp;
            queue.clear();
            queue.push_back(start);
            let mut size = 1usize;
            while let Some(u) = queue.pop_front() {
                for &w in &adj[u] {
                    if comp_vis[w] != stamp {
                        comp_vis[w] = stamp;
                        size += 1;
                        queue.push_back(w);
                    }
                }
            }
            if size >= 2 {
                large_comps += 1;
                if large_comps >= 2 {
                    thin_neck_voxels.push(voxels[skip]);
                    break;
                }
            }
        }
    }

    let mut warnings = Vec::new();
    if !is_connected {
        warnings.push("Disconnected voxels: piece must be split or glued onto a backing.".to_string());
    }
    if !saw_cuttable {
        warnings.push(
            "Enclosed pocket: cannot be cut purely with straight saw passes (use chisel, router, or glue-up)."
                .to_string(),
        );
    }
    if !thin_neck_voxels.is_empty() {
        let count = thin_neck_voxels.len();
        let plural = if count == 1 { "voxel" } else { "voxels" };
        warnings.push(format!(
            "{count} thin 1-voxel neck {plural}: fragile bridge — align wood grain cleanly or reinforce."
        ));
    }
    if !cross_grain_spurs.is_empty() {
        let count = cross_grain_spurs.len();
        let plural = if count == 1 { "tab" } else { "tabs" };
        warnings.push(format!(
            "{count} short cross-grain {plural}: prone to splitting across the grain if dropped."
        ));
    }

    PieceCraftInfo {
        piece_index,
        voxel_count: n,
        bbox_min,
        bbox_max,
        blank_voxels,
        grain_axis,
        saw_cuttable,
        is_connected,
        thin_neck_voxels,
        cross_grain_spurs,
        warnings,
    }
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Generate a self-contained printable HTML workshop cut sheet with embedded SVG layer diagrams.
pub fn generate_cut_sheet_html(
    puzzle: &Puzzle,
    puzzle_name: &str,
    voxel_size_mm: f32,
    unit: WoodworkingUnit,
    piece_colors: &[[u8; 3]],
) -> String {
    let voxel_mm = voxel_size_mm.max(0.5);
    let infos: Vec<PieceCraftInfo> = puzzle
        .pieces
        .iter()
        .enumerate()
        .map(|(i, p)| analyze_piece_woodworking(i, p))
        .collect();

    let total_voxels: usize = infos.iter().map(|i| i.voxel_count).sum();
    let total_vol_mm3 = total_voxels as f64 * (voxel_mm as f64).powi(3);
    let res_dims_mm = [
        puzzle.result.max.x.max(0) as f32 * voxel_mm,
        puzzle.result.max.y.max(0) as f32 * voxel_mm,
        puzzle.result.max.z.max(0) as f32 * voxel_mm,
    ];
    let title = escape_html(puzzle_name);

    let mut html = String::with_capacity(16 * 1024);
    let _ = write!(
        html,
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>{title} — Workshop Cut Sheet</title>
<style>
  :root {{ color-scheme: light; }}
  * {{ box-sizing: border-box; }}
  body {{
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
    margin: 24px auto;
    max-width: 960px;
    padding: 0 20px;
    color: #1f242c;
    background: #fff;
    line-height: 1.45;
  }}
  h1 {{ margin: 0 0 6px; font-size: 24px; }}
  h2 {{ margin: 22px 0 10px; font-size: 16px; border-bottom: 1.5px solid #d0d7de; padding-bottom: 4px; }}
  .meta {{ color: #525c6a; font-size: 13px; margin-bottom: 18px; }}
  table {{ width: 100%; border-collapse: collapse; font-size: 13px; margin-bottom: 20px; }}
  th, td {{ border: 1px solid #d0d7de; padding: 6px 8px; text-align: left; vertical-align: middle; }}
  th {{ background: #f3f5f8; font-weight: 600; }}
  .swatch {{ display: inline-block; width: 12px; height: 12px; border-radius: 2px; border: 1px solid rgba(0,0,0,0.3); vertical-align: middle; margin-right: 6px; }}
  .badge {{ display: inline-block; padding: 2px 6px; border-radius: 4px; font-size: 11px; font-weight: 600; }}
  .ok {{ background: #e3f5ea; color: #196b38; border: 1px solid #9fd4b2; }}
  .warn {{ background: #fff3d6; color: #7d5600; border: 1px solid #e6c373; }}
  .err {{ background: #fdeaea; color: #8c2323; border: 1px solid #e5a3a3; }}
  .cards {{ display: grid; grid-template-columns: 1fr; gap: 16px; }}
  .card {{
    border: 1px solid #d0d7de;
    border-radius: 8px;
    padding: 12px 14px;
    break-inside: avoid;
    page-break-inside: avoid;
    background: #fcfdff;
  }}
  .card-head {{ display: flex; justify-content: space-between; align-items: baseline; flex-wrap: wrap; gap: 8px; margin-bottom: 8px; }}
  .card-title {{ font-weight: 700; font-size: 15px; }}
  .card-dims {{ font-size: 12.5px; color: #444d5b; }}
  .layers {{ display: flex; flex-wrap: wrap; gap: 14px; align-items: flex-start; margin-top: 8px; }}
  .layer-box {{ display: flex; flex-direction: column; align-items: center; gap: 3px; font-size: 11px; color: #525c6a; }}
  .note-list {{ margin: 8px 0 0; padding-left: 18px; font-size: 12px; color: #7d5600; }}
  .legend {{ font-size: 11.5px; color: #525c6a; margin-top: 10px; display: flex; gap: 16px; flex-wrap: wrap; }}
  .leg-dot {{ display: inline-block; width: 10px; height: 10px; vertical-align: middle; margin-right: 4px; }}
  @media print {{
    body {{ margin: 0; max-width: none; }}
    .no-print {{ display: none; }}
  }}
</style>
</head>
<body>
<h1>{title} — Workshop Cut Sheet</h1>
<div class="meta">
  Scale: <strong>1 voxel = {scale}</strong> &bull;
  Assembled box: <strong>{asm_dims}</strong> &bull;
  Pieces: <strong>{piece_count}</strong> &bull;
  Total wood volume: <strong>{vol}</strong>
</div>
<p class="no-print" style="font-size:12px;color:#525c6a;margin-top:-10px;">
  Tip: Use your browser's Print dialog (Ctrl+P / Cmd+P) to print or save as PDF.
</p>

<h2>Stock Cut List</h2>
<table>
  <thead>
    <tr>
      <th>Piece</th>
      <th>Finished Blank ({unit_suf})</th>
      <th>Voxels</th>
      <th>Grain</th>
      <th>Cut Method</th>
      <th>Notes</th>
    </tr>
  </thead>
  <tbody>
"#,
        scale = unit.format_len(voxel_mm),
        asm_dims = unit.format_dims(res_dims_mm),
        piece_count = infos.len(),
        vol = unit.format_volume(total_vol_mm3),
        unit_suf = unit.suffix(),
    );

    for info in &infos {
        let rgb = piece_colors
            .get(info.piece_index)
            .copied()
            .unwrap_or([160, 120, 80]);
        let hex = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
        let cut_badge = if info.voxel_count == 0 {
            "<span class=\"badge err\">Empty</span>"
        } else if info.saw_cuttable {
            "<span class=\"badge ok\">Saw-cuttable &#10003;</span>"
        } else {
            "<span class=\"badge warn\">Chisel / Glue-up</span>"
        };
        let notes = if !info.is_connected {
            "<span class=\"badge err\">Disconnected</span>".to_string()
        } else if !info.thin_neck_voxels.is_empty() {
            format!(
                "<span class=\"badge warn\">{} thin neck(s)</span>",
                info.thin_neck_voxels.len()
            )
        } else if !info.cross_grain_spurs.is_empty() {
            format!(
                "<span class=\"badge warn\">{} short-grain tab(s)</span>",
                info.cross_grain_spurs.len()
            )
        } else {
            "OK".to_string()
        };
        let _ = writeln!(
            html,
            "    <tr><td><span class=\"swatch\" style=\"background:{hex}\"></span>Piece {}</td>\
             <td>{}</td><td>{}</td><td>{}</td><td>{cut_badge}</td><td>{notes}</td></tr>",
            info.piece_index + 1,
            unit.format_dims(info.blank_mm(voxel_mm)),
            info.voxel_count,
            info.grain_axis_label(),
        );
    }

    html.push_str(
        r#"  </tbody>
</table>

<h2>Piece Layer Diagrams</h2>
<div class="legend">
  <span><span class="leg-dot" style="background:#d9dde3;border:1px dashed #8a94a6"></span>Cutaway / notch</span>
  <span><span class="leg-dot" style="background:#ffd87a;border:2px solid #b86b00"></span>Thin 1-voxel neck</span>
  <span><span class="leg-dot" style="background:#ffe7d6;border:2px dashed #c05621"></span>Short-grain tab</span>
</div>
<div class="cards" style="margin-top:10px;">
"#,
    );

    for (info, grid) in infos.iter().zip(puzzle.pieces.iter()) {
        if info.voxel_count == 0 {
            continue;
        }
        let rgb = piece_colors
            .get(info.piece_index)
            .copied()
            .unwrap_or([160, 120, 80]);
        let hex = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);

        // Slice along the shortest blank axis so there are as few layers as possible.
        let slice_axis = if info.blank_voxels[2] <= info.blank_voxels[1]
            && info.blank_voxels[2] <= info.blank_voxels[0]
        {
            2
        } else if info.blank_voxels[1] <= info.blank_voxels[0] {
            1
        } else {
            0
        };
        let (u_axis, v_axis, slice_name) = match slice_axis {
            0 => (2, 1, "X"),
            1 => (0, 2, "Y"),
            _ => (0, 1, "Z"),
        };
        let axis_name = |a: usize| match a {
            0 => "X",
            1 => "Y",
            _ => "Z",
        };
        let cols = (info.bbox_max[u_axis] - info.bbox_min[u_axis] + 1).max(1);
        let rows = (info.bbox_max[v_axis] - info.bbox_min[v_axis] + 1).max(1);
        let layers = (info.bbox_max[slice_axis] - info.bbox_min[slice_axis] + 1).max(1);

        let cell = (160.0 / cols.max(rows) as f32).clamp(16.0, 28.0);
        let pad_l = 10.0;
        let pad_t = 10.0;
        let svg_w = pad_l + cols as f32 * cell + 28.0;
        let svg_h = pad_t + rows as f32 * cell + 24.0;

        let cut_badge = if info.saw_cuttable {
            "<span class=\"badge ok\">Saw-cuttable &#10003;</span>"
        } else {
            "<span class=\"badge warn\">Chisel / Glue-up</span>"
        };

        let _ = write!(
            html,
            "  <div class=\"card\">\n    <div class=\"card-head\">\n      \
             <div class=\"card-title\"><span class=\"swatch\" style=\"background:{hex}\"></span>Piece {} {cut_badge}</div>\n      \
             <div class=\"card-dims\">Blank: <strong>{}</strong> &bull; {} voxels &bull; Grain along <strong>{}</strong></div>\n    </div>\n    \
             <div class=\"layers\">\n",
            info.piece_index + 1,
            unit.format_dims(info.blank_mm(voxel_mm)),
            info.voxel_count,
            info.grain_axis_label(),
        );

        for l in 0..layers {
            let s_coord = info.bbox_min[slice_axis] + l;
            let _ = write!(
                html,
                "      <div class=\"layer-box\"><svg width=\"{svg_w:.0}\" height=\"{svg_h:.0}\" viewBox=\"0 0 {svg_w:.0} {svg_h:.0}\" xmlns=\"http://www.w3.org/2000/svg\">\n"
            );
            for r in 0..rows {
                for c in 0..cols {
                    let mut p = [0i16; 3];
                    p[slice_axis] = s_coord;
                    p[u_axis] = info.bbox_min[u_axis] + c;
                    p[v_axis] = info.bbox_min[v_axis] + r;
                    let filled = grid.in_bounds(p[0], p[1], p[2]) && grid.get(p[0], p[1], p[2]) != 0;
                    let x = pad_l + c as f32 * cell;
                    let y = pad_t + r as f32 * cell;
                    if filled {
                        let is_neck = info.thin_neck_voxels.contains(&p);
                        let is_spur = info.cross_grain_spurs.contains(&p);
                        let stroke = if is_neck {
                            "#b86b00"
                        } else if is_spur {
                            "#c05621"
                        } else {
                            "#262d36"
                        };
                        let sw = if is_neck || is_spur { "2.2" } else { "1" };
                        let dash = if is_spur { " stroke-dasharray=\"3 2\"" } else { "" };
                        let _ = writeln!(
                            html,
                            "        <rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{cell:.1}\" height=\"{cell:.1}\" fill=\"{hex}\" fill-opacity=\"0.88\" stroke=\"{stroke}\" stroke-width=\"{sw}\"{dash}/>"
                        );
                        if is_neck {
                            let cx = x + cell * 0.5;
                            let cy = y + cell * 0.5;
                            let _ = writeln!(
                                html,
                                "        <circle cx=\"{cx:.1}\" cy=\"{cy:.1}\" r=\"{:.1}\" fill=\"#ffd87a\" stroke=\"#b86b00\" stroke-width=\"1\"/>",
                                (cell * 0.18).max(2.5)
                            );
                        }
                    } else {
                        let _ = writeln!(
                            html,
                            "        <rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{cell:.1}\" height=\"{cell:.1}\" fill=\"#eef1f5\" stroke=\"#b8c2cf\" stroke-width=\"0.8\" stroke-dasharray=\"3 2\"/>"
                        );
                    }
                }
            }
            // Width & height dimension labels
            let u_len = unit.format_len(cols as f32 * voxel_mm);
            let v_len = unit.format_len(rows as f32 * voxel_mm);
            let tx = pad_l + cols as f32 * cell * 0.5;
            let ty = pad_t + rows as f32 * cell + 14.0;
            let ry = pad_t + rows as f32 * cell * 0.5;
            let rx = pad_l + cols as f32 * cell + 5.0;
            let _ = writeln!(
                html,
                "        <text x=\"{tx:.1}\" y=\"{ty:.1}\" text-anchor=\"middle\" font-size=\"9.5\" fill=\"#444d5b\">{u_len} ({})</text>",
                axis_name(u_axis)
            );
            let _ = writeln!(
                html,
                "        <text x=\"{rx:.1}\" y=\"{ry:.1}\" text-anchor=\"start\" font-size=\"9\" fill=\"#444d5b\" transform=\"rotate(90 {rx:.1} {ry:.1})\">{v_len}</text>"
            );
            let _ = writeln!(
                html,
                "      </svg><span>Layer {slice_name} = {} ({})</span></div>",
                l + 1,
                unit.format_len(voxel_mm)
            );
        }
        html.push_str("    </div>\n");

        if !info.warnings.is_empty() {
            html.push_str("    <ul class=\"note-list\">\n");
            for w in &info.warnings {
                let _ = writeln!(html, "      <li>{}</li>", escape_html(w));
            }
            html.push_str("    </ul>\n");
        }
        html.push_str("  </div>\n");
    }

    html.push_str("</div>\n</body>\n</html>\n");
    html
}

#[cfg(test)]
mod tests {
    use super::*;
    use puzzlesolver_core::Int3D;

    #[test]
    fn solid_rod_is_saw_cuttable_without_warnings() {
        let mut g = VoxelGrid::new(Int3D::new(6, 2, 2));
        for x in 0..6 {
            for y in 0..2 {
                for z in 0..2 {
                    g.set(x, y, z, 1);
                }
            }
        }
        let info = analyze_piece_woodworking(0, &g);
        assert_eq!(info.voxel_count, 24);
        assert_eq!(info.blank_voxels, [6, 2, 2]);
        assert_eq!(info.grain_axis, 0);
        assert!(info.saw_cuttable);
        assert!(info.is_connected);
        assert!(info.thin_neck_voxels.is_empty());
        assert!(info.warnings.is_empty());
    }

    #[test]
    fn notched_rod_detects_thin_neck_voxel() {
        // Two 2x2 ends connected by a single 1x1 bridge voxel at (2, 0, 0).
        let mut g = VoxelGrid::new(Int3D::new(5, 2, 2));
        for y in 0..2 {
            for z in 0..2 {
                g.set(0, y, z, 1);
                g.set(1, y, z, 1);
                g.set(3, y, z, 1);
                g.set(4, y, z, 1);
            }
        }
        g.set(2, 0, 0, 1);
        let info = analyze_piece_woodworking(0, &g);
        assert!(info.saw_cuttable);
        assert!(info.is_connected);
        assert!(info.thin_neck_voxels.contains(&[2, 0, 0]));
        assert!(info.warnings.iter().any(|w| w.contains("thin 1-voxel neck")));
    }

    #[test]
    fn enclosed_pocket_is_not_saw_cuttable() {
        // 3x3x6 solid rod with the center voxel (1, 1, 2) hollowed out completely on all 4 transverse sides.
        let mut g = VoxelGrid::new(Int3D::new(3, 3, 6));
        for z in 0..6 {
            for y in 0..3 {
                for x in 0..3 {
                    g.set(x, y, z, 1);
                }
            }
        }
        g.set(1, 1, 2, 0);
        let info = analyze_piece_woodworking(0, &g);
        assert!(!info.saw_cuttable);
        assert!(info.warnings.iter().any(|w| w.contains("Enclosed pocket")));
    }

    #[test]
    fn cut_sheet_html_contains_svg_and_dimensions() {
        let mut p = Puzzle::new();
        p.result = VoxelGrid::new(Int3D::new(4, 2, 2));
        p.pieces.push(VoxelGrid::new(Int3D::new(4, 2, 2)));
        for x in 0..4 {
            p.pieces[0].set(x, 0, 0, 1);
            p.pieces[0].set(x, 1, 0, 1);
        }
        p.pieces[0].set(1, 0, 1, 1);
        let html = generate_cut_sheet_html(
            &p,
            "Workshop Test",
            15.0,
            WoodworkingUnit::Millimeters,
            &[[200, 140, 80]],
        );
        assert!(html.contains("Workshop Test"));
        assert!(html.contains("<svg"));
        assert!(html.contains("60 × 30 × 30 mm"));
    }
}
