use eframe::egui::{self, Color32, RichText, Vec2};
use puzzlesolver_core::Puzzle;
use puzzlesolver_io::{
    cage_candidate_slots, export_burrtools_with_report, grid_type_name, import_burrtools_problem,
    parse_burrtools_bytes, BurrToolsDocument, BurrToolsError, BurrToolsExportOptions,
    BurrToolsImportOptions, CompatibilityKind, ConversionReport, RangeImportMode,
};

use crate::icons::{checkbox_row_info, info_icon};

fn suggested_stem(file_name: &str) -> String {
    let lower = file_name.to_ascii_lowercase();
    for ext in [".xmpuzzle", ".xml", ".puz", ".puzzle", ".puzzel"] {
        if lower.ends_with(ext) && file_name.len() > ext.len() {
            return file_name[..file_name.len() - ext.len()].to_string();
        }
    }
    if file_name.is_empty() {
        "puzzle".to_string()
    } else {
        file_name.to_string()
    }
}

fn render_compatibility_report(ui: &mut egui::Ui, report: &ConversionReport, id_salt: &str) {
    ui.separator();
    ui.label(RichText::new("Compatibility Report").strong());

    for line in &report.summary {
        ui.label(line);
    }

    let adapted: Vec<_> = report
        .notes
        .iter()
        .filter(|n| n.kind == CompatibilityKind::Adapted)
        .collect();
    let omitted: Vec<_> = report
        .notes
        .iter()
        .filter(|n| n.kind == CompatibilityKind::Omitted)
        .collect();

    egui::ScrollArea::vertical()
        .id_salt(id_salt)
        .max_height(220.0)
        .show(ui, |ui| {
            if !adapted.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("Adapted ({})", adapted.len()))
                        .strong()
                        .color(Color32::from_rgb(100, 175, 255)),
                );
                for note in &adapted {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("• {}:", note.feature))
                                .strong()
                                .color(Color32::from_rgb(130, 190, 255)),
                        );
                        ui.label(&note.detail);
                    });
                }
            }

            ui.add_space(6.0);
            if omitted.is_empty() {
                ui.label(
                    RichText::new("✓ All features supported — nothing omitted.")
                        .strong()
                        .color(Color32::from_rgb(90, 200, 120)),
                );
            } else {
                ui.label(
                    RichText::new(format!("Omitted ({})", omitted.len()))
                        .strong()
                        .color(Color32::from_rgb(245, 170, 70)),
                );
                for note in &omitted {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("• {}:", note.feature))
                                .strong()
                                .color(Color32::from_rgb(245, 190, 95)),
                        );
                        ui.label(&note.detail);
                    });
                }
            }
        });
}

pub enum ImportDialogAction {
    None,
    Cancel,
    Confirm {
        puzzle: Box<Puzzle>,
        suggested_name: String,
        report_summary: String,
    },
}

pub struct BurrToolsImportDialog {
    pub file_name: String,
    parsed: Result<BurrToolsDocument, BurrToolsError>,
    options: BurrToolsImportOptions,
    preview: Option<Result<(Puzzle, ConversionReport), BurrToolsError>>,
    sol_num_1based: usize,
}

impl BurrToolsImportDialog {
    pub fn from_bytes(file_name: String, bytes: &[u8]) -> Self {
        let parsed = parse_burrtools_bytes(bytes);
        let options = match &parsed {
            Ok(doc) => BurrToolsImportOptions::default_for_problem(doc, 0),
            Err(_) => BurrToolsImportOptions::default(),
        };
        let sol_num_1based = match options.range_mode {
            RangeImportMode::FromSolution(i) => i + 1,
            RangeImportMode::FixedCounts => 1,
        };
        let mut dlg = Self {
            file_name,
            parsed,
            options,
            preview: None,
            sol_num_1based,
        };
        dlg.refresh_preview();
        dlg
    }

    fn refresh_preview(&mut self) {
        self.preview = match &self.parsed {
            Ok(doc) => Some(import_burrtools_problem(doc, &self.options)),
            Err(_) => None,
        };
    }

    pub fn show(&mut self, ctx: &egui::Context) -> ImportDialogAction {
        let mut open = true;
        let mut action = ImportDialogAction::None;

        egui::Window::new("Import BurrTools (.xmpuzzle)")
            .open(&mut open)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_size([520.0, 440.0])
            .min_width(340.0)
            .show(ctx, |ui| {
                ui.label(RichText::new(format!("File: {}", self.file_name)).strong());
                ui.add_space(4.0);

                let doc = match &self.parsed {
                    Ok(doc) => doc,
                    Err(err) => {
                        ui.colored_label(Color32::from_rgb(240, 100, 90), format!("{err}"));
                        ui.add_space(8.0);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(egui::Button::new("Close").min_size(Vec2::new(72.0, 26.0)))
                                .on_hover_text("Close this import dialog")
                                .clicked()
                            {
                                action = ImportDialogAction::Cancel;
                            }
                        });
                        return;
                    }
                };

                if doc.grid_type != 0 {
                    ui.colored_label(
                        Color32::from_rgb(240, 100, 90),
                        format!(
                            "Unsupported grid type {} ({}). PuzzleSolver3D only supports Brick / Cube grids (type 0).",
                            doc.grid_type,
                            grid_type_name(doc.grid_type)
                        ),
                    );
                    ui.add_space(8.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(egui::Button::new("Close").min_size(Vec2::new(72.0, 26.0)))
                            .on_hover_text("Close this import dialog")
                            .clicked()
                        {
                            action = ImportDialogAction::Cancel;
                        }
                    });
                    return;
                }

                if doc.problems.is_empty() {
                    ui.colored_label(
                        Color32::from_rgb(240, 100, 90),
                        "This BurrTools file contains no <problem> definitions.",
                    );
                    ui.add_space(8.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(egui::Button::new("Close").min_size(Vec2::new(72.0, 26.0)))
                            .on_hover_text("Close this import dialog")
                            .clicked()
                        {
                            action = ImportDialogAction::Cancel;
                        }
                    });
                    return;
                }

                let mut changed = false;

                if doc.problems.len() > 1 {
                    const INFO_BT_PROBLEM: &str =
                        "BurrTools files can contain multiple problems; choose which one to import.";
                    ui.horizontal(|ui| {
                        info_icon(ui, INFO_BT_PROBLEM);
                        ui.label("Problem").on_hover_text(INFO_BT_PROBLEM);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let current_label = problem_label(&doc.problems[self.options.problem_index], self.options.problem_index);
                            egui::ComboBox::from_id_salt("bt_import_problem")
                                .width(240.0)
                                .selected_text(current_label)
                                .show_ui(ui, |ui| {
                                    for (i, p) in doc.problems.iter().enumerate() {
                                        let label = problem_label(p, i);
                                        if ui
                                            .selectable_value(&mut self.options.problem_index, i, label)
                                            .changed()
                                        {
                                            self.options = BurrToolsImportOptions::default_for_problem(doc, i);
                                            self.sol_num_1based = match self.options.range_mode {
                                                RangeImportMode::FromSolution(idx) => idx + 1,
                                                RangeImportMode::FixedCounts => 1,
                                            };
                                            changed = true;
                                        }
                                    }
                                });
                        });
                    });
                } else {
                    let lbl = problem_label(&doc.problems[0], 0);
                    ui.label(format!("Problem: {lbl}"));
                }

                let prob = &doc.problems[self.options.problem_index];

                if prob.has_variable_ranges() {
                    const INFO_BT_RANGES: &str =
                        "BurrTools allows min..max piece counts per shape; import the exact pieces used in one solution or expand fixed counts.";
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        info_icon(ui, INFO_BT_RANGES);
                        ui.label(RichText::new("Variable piece ranges detected").strong())
                            .on_hover_text(INFO_BT_RANGES);
                    });
                    let mut use_sol = matches!(self.options.range_mode, RangeImportMode::FromSolution(_));
                    if !prob.solutions.is_empty() {
                        ui.horizontal(|ui| {
                            if ui
                                .radio_value(&mut use_sol, true, "Pieces from Solution #")
                                .changed()
                            {
                                let idx = self.sol_num_1based.clamp(1, prob.solutions.len()) - 1;
                                self.options.range_mode = RangeImportMode::FromSolution(idx);
                                changed = true;
                            }
                            let max_sol = prob.solutions.len();
                            if ui
                                .add_enabled(
                                    use_sol,
                                    egui::DragValue::new(&mut self.sol_num_1based)
                                        .range(1..=max_sol),
                                )
                                .changed()
                            {
                                let idx = self.sol_num_1based.clamp(1, max_sol) - 1;
                                self.options.range_mode = RangeImportMode::FromSolution(idx);
                                changed = true;
                            }
                            ui.weak(format!("of {max_sol}"));
                        });
                    }
                    if ui
                        .radio_value(
                            &mut use_sol,
                            false,
                            format!(
                                "Fixed shape counts (max {} pieces)",
                                puzzlesolver_core::MAX_PIECES
                            ),
                        )
                        .changed()
                    {
                        self.options.range_mode = RangeImportMode::FixedCounts;
                        changed = true;
                    }
                }

                ui.add_space(4.0);
                ui.spacing_mut().item_spacing.y = 4.0;
                if !prob.solutions.is_empty()
                    && checkbox_row_info(
                        ui,
                        &mut self.options.include_solutions,
                        format!("Import solutions ({})", prob.solutions.len()),
                        "Include saved BurrTools assemblies and disassembly moves in the imported puzzle.",
                        true,
                    )
                    .changed()
                {
                    changed = true;
                }

                let cage_candidates = cage_candidate_slots(doc, self.options.problem_index);
                if !cage_candidates.is_empty() && !prob.has_variable_ranges() {
                    const INFO_BT_CAGE: &str =
                        "Treat a stationary frame/box piece as an immovable Cage so pieces cannot pass through or overlap it.";
                    let format_candidate = |slot_idx: usize, shape_id: usize| {
                        let sh = &doc.shapes[shape_id];
                        let name_part = sh
                            .name
                            .as_deref()
                            .filter(|n| !n.trim().is_empty())
                            .map(|n| format!(" \"{n}\""))
                            .unwrap_or_default();
                        let weight_part = if sh.weight > 1 {
                            format!(" (weight {})", sh.weight)
                        } else {
                            String::new()
                        };
                        format!("Piece #{}{name_part}{weight_part}", slot_idx + 1)
                    };
                    let current_text = match self.options.cage_slot {
                        None => "None (all movable pieces)".to_string(),
                        Some(cs) => cage_candidates
                            .iter()
                            .find(|&&(s, _)| s == cs)
                            .map(|&(s, sid)| format_candidate(s, sid))
                            .unwrap_or_else(|| format!("Piece #{}", cs + 1)),
                    };
                    ui.horizontal(|ui| {
                        info_icon(ui, INFO_BT_CAGE);
                        ui.label("Immovable Cage").on_hover_text(INFO_BT_CAGE);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            egui::ComboBox::from_id_salt("bt_import_cage_slot")
                                .width(220.0)
                                .selected_text(current_text)
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_value(
                                            &mut self.options.cage_slot,
                                            None,
                                            "None (all movable pieces)",
                                        )
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                    for &(slot_idx, shape_id) in &cage_candidates {
                                        let lbl = format_candidate(slot_idx, shape_id);
                                        if ui
                                            .selectable_value(
                                                &mut self.options.cage_slot,
                                                Some(slot_idx),
                                                lbl,
                                            )
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    }
                                });
                        });
                    });
                }

                if changed {
                    self.refresh_preview();
                }

                let mut can_import = false;
                if let Some(ref preview) = self.preview {
                    match preview {
                        Ok((_, report)) => {
                            can_import = true;
                            render_compatibility_report(ui, report, "bt_import_report_scroll");
                        }
                        Err(err) => {
                            ui.separator();
                            ui.colored_label(Color32::from_rgb(240, 100, 90), format!("{err}"));
                        }
                    }
                }

                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let import_btn = egui::Button::new(RichText::new("Import").color(Color32::WHITE))
                        .fill(Color32::from_rgb(24, 108, 152))
                        .min_size(Vec2::new(80.0, 28.0));
                    if ui
                        .add_enabled(can_import, import_btn)
                        .on_hover_text("Load the selected BurrTools problem into PuzzleSolver 3D")
                        .on_disabled_hover_text("Fix the reported compatibility error before importing")
                        .clicked()
                    {
                        if let Some(Ok((puzzle, report))) = self.preview.take() {
                            let stem = suggested_stem(&self.file_name);
                            let omitted = report.omitted().count();
                            let report_summary = if omitted > 0 {
                                format!(
                                    "Imported {} ({} pieces, {} solutions; {omitted} feature(s) omitted)",
                                    self.file_name,
                                    puzzle.pieces.len(),
                                    puzzle.solutions.len()
                                )
                            } else {
                                format!(
                                    "Imported {} ({} pieces, {} solutions)",
                                    self.file_name,
                                    puzzle.pieces.len(),
                                    puzzle.solutions.len()
                                )
                            };
                            action = ImportDialogAction::Confirm {
                                puzzle: Box::new(puzzle),
                                suggested_name: format!("{stem}.puz"),
                                report_summary,
                            };
                        }
                    }
                    if ui
                        .add(egui::Button::new("Cancel").min_size(Vec2::new(72.0, 28.0)))
                        .on_hover_text("Cancel import without changing the current puzzle")
                        .clicked()
                    {
                        action = ImportDialogAction::Cancel;
                    }
                });
            });

        if !open && matches!(action, ImportDialogAction::None) {
            action = ImportDialogAction::Cancel;
        }
        action
    }
}

fn problem_label(prob: &puzzlesolver_io::BtProblem, idx: usize) -> String {
    let base = prob
        .name
        .as_deref()
        .filter(|n| !n.trim().is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| format!("Problem {}", idx + 1));
    if prob.solutions.is_empty() {
        base
    } else {
        format!("{base} ({} sol)", prob.solutions.len())
    }
}

pub enum ExportDialogAction {
    None,
    Cancel,
    Confirm {
        default_name: String,
        bytes: Vec<u8>,
    },
}

pub struct BurrToolsExportDialog {
    pub default_file_name: String,
    puzzle_snapshot: Puzzle,
    options: BurrToolsExportOptions,
    preview: Result<(Vec<u8>, ConversionReport), BurrToolsError>,
}

impl BurrToolsExportDialog {
    pub fn new(puzzle_name: &str, puzzle_snapshot: Puzzle) -> Self {
        let stem = suggested_stem(puzzle_name);
        let options = BurrToolsExportOptions {
            problem_name: stem.clone(),
            ..BurrToolsExportOptions::default()
        };
        let preview = export_burrtools_with_report(&puzzle_snapshot, &options);
        Self {
            default_file_name: format!("{stem}.xmpuzzle"),
            puzzle_snapshot,
            options,
            preview,
        }
    }

    fn refresh_preview(&mut self) {
        self.preview = export_burrtools_with_report(&self.puzzle_snapshot, &self.options);
    }

    pub fn show(&mut self, ctx: &egui::Context) -> ExportDialogAction {
        let mut open = true;
        let mut action = ExportDialogAction::None;

        egui::Window::new("Export BurrTools (.xmpuzzle)")
            .open(&mut open)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_size([520.0, 440.0])
            .min_width(340.0)
            .show(ctx, |ui| {
                ui.label(RichText::new(format!("Target: {}", self.default_file_name)).strong());
                ui.add_space(4.0);

                let mut changed = false;
                ui.spacing_mut().item_spacing.y = 4.0;
                if checkbox_row_info(
                    ui,
                    &mut self.options.compress,
                    "Compress with gzip (standard .xmpuzzle)",
                    "Save as a compressed .xmpuzzle archive (recommended for BurrTools). Turn off for plain readable .xml.",
                    true,
                )
                .changed()
                {
                    let stem = suggested_stem(&self.default_file_name);
                    self.default_file_name = if self.options.compress {
                        format!("{stem}.xmpuzzle")
                    } else {
                        format!("{stem}.xml")
                    };
                    changed = true;
                }

                let sol_count = self.puzzle_snapshot.solutions.len();
                if sol_count > 0 {
                    if checkbox_row_info(
                        ui,
                        &mut self.options.include_solutions,
                        format!("Include solutions ({sol_count})"),
                        "Export solved piece placements into the BurrTools file.",
                        true,
                    )
                    .changed()
                    {
                        changed = true;
                    }
                    ui.add_enabled_ui(self.options.include_solutions, |ui| {
                        if checkbox_row_info(
                            ui,
                            &mut self.options.include_disassembly,
                            "Include disassembly move trees",
                            "Export step-by-step piece separation moves so BurrTools can animate disassembly.",
                            true,
                        )
                        .changed()
                        {
                            changed = true;
                        }
                    });
                }

                if checkbox_row_info(
                    ui,
                    &mut self.options.deduplicate_pieces,
                    "Deduplicate identical piece shapes",
                    "Combine identical pieces into a single BurrTools shape with a count instead of repeating duplicate shapes.",
                    true,
                )
                .changed()
                {
                    changed = true;
                }

                if changed {
                    self.refresh_preview();
                }

                let mut can_export = false;
                match &self.preview {
                    Ok((_, report)) => {
                        can_export = true;
                        render_compatibility_report(ui, report, "bt_export_report_scroll");
                    }
                    Err(err) => {
                        ui.separator();
                        ui.colored_label(Color32::from_rgb(240, 100, 90), format!("{err}"));
                    }
                }

                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let export_btn = egui::Button::new(RichText::new("Export…").color(Color32::WHITE))
                        .fill(Color32::from_rgb(24, 108, 152))
                        .min_size(Vec2::new(84.0, 28.0));
                    if ui
                        .add_enabled(can_export, export_btn)
                        .on_hover_text("Choose a file name and save the BurrTools export")
                        .on_disabled_hover_text("Fix the reported compatibility error before exporting")
                        .clicked()
                    {
                        if let Ok((bytes, _)) = &self.preview {
                            action = ExportDialogAction::Confirm {
                                default_name: self.default_file_name.clone(),
                                bytes: bytes.clone(),
                            };
                        }
                    }
                    if ui
                        .add(egui::Button::new("Cancel").min_size(Vec2::new(72.0, 28.0)))
                        .on_hover_text("Close export dialog without saving")
                        .clicked()
                    {
                        action = ExportDialogAction::Cancel;
                    }
                });
            });

        if !open && matches!(action, ExportDialogAction::None) {
            action = ExportDialogAction::Cancel;
        }
        action
    }
}
