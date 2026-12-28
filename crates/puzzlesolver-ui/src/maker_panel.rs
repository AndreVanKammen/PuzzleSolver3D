//! Maker section panel: Woodworking cut sheet, 3D printing (STL), and Blender / Unreal Engine
//! glTF 2.0 (`.glb`) export with animation support.

use eframe::egui::{self, Align, Color32, Layout, RichText, Stroke, StrokeKind, Vec2};
use puzzlesolver_core::Puzzle;
use puzzlesolver_io::{analyze_piece_woodworking, GltfTargetPreset, WoodworkingUnit};

use crate::icons::{checkbox_row_info, info_icon, is_mobile_ui};
use crate::palette::piece_color;
use crate::samples::WOOD_TEXTURES;
use crate::theme::UiPalette;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MakerStlTarget {
    #[default]
    PrintBed,
    SelectedPiece,
    Assembled,
}

impl MakerStlTarget {
    pub fn label(self) -> &'static str {
        match self {
            MakerStlTarget::PrintBed => "All pieces (print bed)",
            MakerStlTarget::SelectedPiece => "Selected piece",
            MakerStlTarget::Assembled => "Assembled puzzle",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MakerGltfMaterial {
    #[default]
    WoodTextures,
    SolidColors,
}

impl MakerGltfMaterial {
    pub fn label(self) -> &'static str {
        match self {
            MakerGltfMaterial::WoodTextures => "Wood textures (embedded)",
            MakerGltfMaterial::SolidColors => "Solid piece colors",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MakerGltfAnimChoice {
    #[default]
    Disassembly,
    Movie,
    None,
}

impl MakerGltfAnimChoice {
    pub fn label(self) -> &'static str {
        match self {
            MakerGltfAnimChoice::Disassembly => "Disassembly sequence",
            MakerGltfAnimChoice::Movie => "Movie timeline",
            MakerGltfAnimChoice::None => "None (static)",
        }
    }
}

pub struct MakerState {
    pub selected_piece: Option<usize>,
    pub isolate_piece: bool,

    // Woodworking
    pub wood_unit: WoodworkingUnit,
    pub wood_voxel_size_mm: f32,

    // 3D Printing (STL)
    pub stl_voxel_size_mm: f32,
    pub stl_margin_mm: f32,
    pub stl_chamfer_mm: f32,
    pub stl_bed_spacing_mm: f32,
    pub stl_target: MakerStlTarget,
    pub stl_auto_orient_flat: bool,
    pub stl_solid_pieces: bool,
    pub stl_include_cage: bool,

    // 3D Export (Blender & Unreal Engine)
    pub gltf_preset: GltfTargetPreset,
    pub gltf_voxel_size_mm: f32,
    pub gltf_margin_mm: f32,
    pub gltf_chamfer_mm: f32,
    pub gltf_solid_pieces: bool,
    pub gltf_material: MakerGltfMaterial,
    pub gltf_per_piece_wood: bool,
    pub gltf_wood_index: usize,
    pub gltf_wood_tint: f32,
    pub gltf_anim: MakerGltfAnimChoice,
    pub gltf_seconds_per_step: f32,
    pub gltf_fps: u32,
    pub gltf_smooth_ease: bool,
    pub gltf_include_camera: bool,
    pub gltf_hide_removed: bool,
    pub gltf_include_cage: bool,
}

impl Default for MakerState {
    fn default() -> Self {
        Self {
            selected_piece: None,
            isolate_piece: false,

            wood_unit: WoodworkingUnit::Millimeters,
            wood_voxel_size_mm: 15.0,

            stl_voxel_size_mm: 15.0,
            stl_margin_mm: 0.15,
            stl_chamfer_mm: 0.40,
            stl_bed_spacing_mm: 4.0,
            stl_target: MakerStlTarget::PrintBed,
            stl_auto_orient_flat: true,
            stl_solid_pieces: true,
            stl_include_cage: true,

            gltf_preset: GltfTargetPreset::Blender,
            gltf_voxel_size_mm: 15.0,
            gltf_margin_mm: 0.05,
            gltf_chamfer_mm: 0.40,
            gltf_solid_pieces: true,
            gltf_material: MakerGltfMaterial::WoodTextures,
            gltf_per_piece_wood: true,
            gltf_wood_index: 0,
            gltf_wood_tint: 0.0,
            gltf_anim: MakerGltfAnimChoice::Disassembly,
            gltf_seconds_per_step: 1.0,
            gltf_fps: 30,
            gltf_smooth_ease: true,
            gltf_include_camera: true,
            gltf_hide_removed: false,
            gltf_include_cage: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MakerAction {
    ExportCutSheet,
    ExportStl,
    ExportGltf,
}

fn primary_button_style(label: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(label.to_string()).color(Color32::WHITE))
        .fill(Color32::from_rgb(24, 108, 152))
}

/// Right-aligned labeled row with optional mobile leading `(i)` icon and desktop hover tooltip.
fn labeled_row(
    ui: &mut egui::Ui,
    label: &str,
    tooltip: &str,
    add_control: impl FnOnce(&mut egui::Ui),
) {
    let mobile = is_mobile_ui(ui);
    let h = if mobile { 32.0 } else { 24.0 };
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), h),
        Layout::left_to_right(Align::Center),
        |ui| {
            if mobile {
                info_icon(ui, tooltip);
            }
            ui.label(label).on_hover_text(tooltip);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                add_control(ui);
            });
        },
    );
}

fn draw_badge(
    ui: &mut egui::Ui,
    text: &str,
    style: crate::theme::BannerStyle,
    tip: &str,
) {
    let resp = egui::Frame::NONE
        .fill(style.fill)
        .stroke(Stroke::new(1.0, style.stroke))
        .corner_radius(3.0)
        .inner_margin(egui::Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(text).small().strong().color(style.text));
        })
        .response;
    let _ = resp.on_hover_text(tip);
}

pub fn show_maker_panel(
    ui: &mut egui::Ui,
    state: &mut MakerState,
    puzzle: &Puzzle,
    has_solution: bool,
    has_movie: bool,
    movie_duration: f32,
) -> Option<MakerAction> {
    let mut action = None;
    let compact = !is_mobile_ui(ui);
    let pal = UiPalette::from_ui(ui);
    let btn_h = if compact { 28.0 } else { 38.0 };
    let piece_count = puzzle.pieces.len();

    // Ensure selected piece stays in bounds.
    if let Some(sel) = state.selected_piece {
        if sel >= piece_count {
            state.selected_piece = None;
            state.isolate_piece = false;
        }
    }

    // Header summary
    let dims = puzzle.result.max;
    ui.label(
        RichText::new(format!(
            "{piece_count} pieces  •  {} × {} × {} voxels",
            dims.x, dims.y, dims.z
        ))
        .strong(),
    );
    if state.selected_piece.is_some() {
        checkbox_row_info(
            ui,
            &mut state.isolate_piece,
            "Isolate selected piece in 3D",
            "Show only the selected piece in the 3D view so you can inspect its notches and weak spots closely.",
            compact,
        );
    }

    ui.add_space(6.0);

    // ------------------------------------------------------------------
    // 1. Woodworking
    // ------------------------------------------------------------------
    egui::CollapsingHeader::new(RichText::new("Woodworking").strong())
        .id_salt("maker_woodworking")
        .default_open(true)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;

            labeled_row(
                ui,
                "Units",
                "Display real-world blank sizes and cut-sheet measurements in millimeters (mm) or inches (in).",
                |ui| {
                    ui.selectable_value(
                        &mut state.wood_unit,
                        WoodworkingUnit::Inches,
                        "in",
                    )
                    .on_hover_text("Display dimensions in inches");
                    ui.selectable_value(
                        &mut state.wood_unit,
                        WoodworkingUnit::Millimeters,
                        "mm",
                    )
                    .on_hover_text("Display dimensions in millimeters");
                },
            );

            let suffix = state.wood_unit.suffix();
            let mut disp_size = state.wood_unit.mm_to_unit(state.wood_voxel_size_mm);
            labeled_row(
                ui,
                "Voxel size",
                "Physical width of one puzzle cube. Typical wooden burr puzzles use 12–20 mm (about 1/2\" to 3/4\") stock.",
                |ui| {
                    let min_v = state.wood_unit.mm_to_unit(2.0);
                    let max_v = state.wood_unit.mm_to_unit(100.0);
                    let speed = state.wood_unit.mm_to_unit(0.5) as f64;
                    if ui
                        .add(
                            egui::DragValue::new(&mut disp_size)
                                .range(min_v..=max_v)
                                .speed(speed)
                                .suffix(format!(" {suffix}")),
                        )
                        .on_hover_text("Edge length of a single voxel cube")
                        .changed()
                    {
                        state.wood_voxel_size_mm =
                            state.wood_unit.unit_to_mm(disp_size).clamp(2.0, 100.0);
                    }
                },
            );

            let asm_dims_mm = [
                dims.x.max(0) as f32 * state.wood_voxel_size_mm,
                dims.y.max(0) as f32 * state.wood_voxel_size_mm,
                dims.z.max(0) as f32 * state.wood_voxel_size_mm,
            ];
            ui.label(
                RichText::new(format!(
                    "Finished puzzle: {}",
                    state.wood_unit.format_dims(asm_dims_mm)
                ))
                .small()
                .color(pal.text_muted),
            );

            if piece_count == 0 {
                ui.label(
                    RichText::new("No pieces yet. Add or generate pieces first.")
                        .small()
                        .color(pal.text_muted),
                );
            } else {
                ui.add_space(2.0);
                let mut total_warnings = 0usize;
                let mut saw_ok_count = 0usize;
                for (i, grid) in puzzle.pieces.iter().enumerate() {
                    let info = analyze_piece_woodworking(i, grid);
                    if info.saw_cuttable {
                        saw_ok_count += 1;
                    }
                    total_warnings += info.warnings.len();
                    let is_sel = state.selected_piece == Some(i);
                    let rgb = piece_color((i + 1) as u8);
                    let fill = if is_sel { pal.accent_bg } else { pal.row_bg };
                    let border = if is_sel {
                        pal.accent_border
                    } else {
                        pal.row_border
                    };
                    let fg = if is_sel { pal.accent_fg } else { pal.ctrl_fg };

                    let resp = egui::Frame::NONE
                        .fill(fill)
                        .stroke(Stroke::new(1.0, border))
                        .corner_radius(4.0)
                        .inner_margin(egui::Margin::symmetric(7, 5))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (sw, _) =
                                    ui.allocate_exact_size(Vec2::splat(11.0), egui::Sense::hover());
                                ui.painter().rect_filled(sw, 2.0, rgb);
                                ui.painter().rect_stroke(
                                    sw,
                                    2.0,
                                    Stroke::new(1.0, Color32::from_black_alpha(90)),
                                    StrokeKind::Inside,
                                );
                                ui.label(RichText::new(format!("Piece {}", i + 1)).strong().color(fg));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if info.voxel_count == 0 {
                                        draw_badge(
                                            ui,
                                            "Empty",
                                            pal.banner_neutral,
                                            "This piece has no voxels.",
                                        );
                                    } else if info.saw_cuttable {
                                        draw_badge(
                                            ui,
                                            "Saw OK",
                                            pal.banner_success,
                                            "Saw-cuttable: every notch can be cut from the outside with straight saw passes.",
                                        );
                                    } else {
                                        draw_badge(
                                            ui,
                                            "Chisel",
                                            pal.banner_warn,
                                            "Has an enclosed pocket that requires a chisel, router, or glue-up.",
                                        );
                                    }
                                    if !info.is_connected {
                                        draw_badge(
                                            ui,
                                            "Split!",
                                            pal.banner_error,
                                            "Disconnected voxels — cannot be made from one solid block.",
                                        );
                                    } else if !info.thin_neck_voxels.is_empty() {
                                        draw_badge(
                                            ui,
                                            "Thin neck",
                                            pal.banner_warn,
                                            &info.warnings.join("\n"),
                                        );
                                    } else if !info.cross_grain_spurs.is_empty() {
                                        draw_badge(
                                            ui,
                                            "Short grain",
                                            pal.banner_warn,
                                            &info.warnings.join("\n"),
                                        );
                                    }
                                });
                            });
                            if info.voxel_count > 0 {
                                ui.label(
                                    RichText::new(format!(
                                        "Blank: {}  •  {} vox  •  Grain {}",
                                        state
                                            .wood_unit
                                            .format_dims(info.blank_mm(state.wood_voxel_size_mm)),
                                        info.voxel_count,
                                        info.grain_axis_label()
                                    ))
                                    .small()
                                    .color(if is_sel {
                                        pal.accent_fg
                                    } else {
                                        pal.text_muted
                                    }),
                                );
                            }
                        })
                        .response
                        .interact(egui::Sense::click())
                        .on_hover_text(if info.warnings.is_empty() {
                            "Click to highlight this piece in 3D (click again to clear)."
                                .to_string()
                        } else {
                            format!(
                                "{}\n\nClick to highlight this piece in 3D.",
                                info.warnings.join("\n")
                            )
                        });

                    if resp.clicked() {
                        if state.selected_piece == Some(i) {
                            state.selected_piece = None;
                            state.isolate_piece = false;
                        } else {
                            state.selected_piece = Some(i);
                        }
                    }
                }

                ui.add_space(2.0);
                let summary_color = if total_warnings == 0 {
                    pal.banner_success.text
                } else {
                    pal.banner_warn.text
                };
                ui.label(
                    RichText::new(format!(
                        "{saw_ok_count}/{piece_count} saw-cuttable  •  {total_warnings} workshop note(s)"
                    ))
                    .small()
                    .color(summary_color),
                );
            }

            ui.add_space(4.0);
            if ui
                .add_enabled(
                    piece_count > 0,
                    egui::Button::new("Export Cut Sheet (.html)…")
                        .min_size(Vec2::new(ui.available_width(), btn_h)),
                )
                .on_hover_text(
                    "Save a printable workshop cut sheet with a stock list, layer-by-layer SVG diagrams, real-world dimensions, and weak-spot warnings.",
                )
                .on_disabled_hover_text("Add puzzle pieces first to export a cut sheet.")
                .clicked()
            {
                action = Some(MakerAction::ExportCutSheet);
            }
        });

    ui.add_space(6.0);

    // ------------------------------------------------------------------
    // 2. 3D Printing (STL)
    // ------------------------------------------------------------------
    egui::CollapsingHeader::new(RichText::new("3D Printing (STL)").strong())
        .id_salt("maker_stl")
        .default_open(true)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;

            labeled_row(
                ui,
                "Layout",
                "Choose whether to export all pieces laid out flat on a print bed, only the selected piece, or the assembled puzzle.",
                |ui| {
                    egui::ComboBox::from_id_salt("maker_stl_target")
                        .selected_text(state.stl_target.label())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut state.stl_target,
                                MakerStlTarget::PrintBed,
                                MakerStlTarget::PrintBed.label(),
                            );
                            ui.selectable_value(
                                &mut state.stl_target,
                                MakerStlTarget::SelectedPiece,
                                MakerStlTarget::SelectedPiece.label(),
                            );
                            ui.selectable_value(
                                &mut state.stl_target,
                                MakerStlTarget::Assembled,
                                MakerStlTarget::Assembled.label(),
                            );
                        });
                },
            );

            labeled_row(
                ui,
                "Voxel size",
                "Physical edge length of one cube in millimeters (15 mm gives a comfortable handheld burr puzzle).",
                |ui| {
                    ui.add(
                        egui::DragValue::new(&mut state.stl_voxel_size_mm)
                            .range(2.0..=100.0)
                            .speed(0.5)
                            .suffix(" mm"),
                    )
                    .on_hover_text("Cube size in millimeters");
                },
            );

            let max_margin = (state.stl_voxel_size_mm * 0.35).max(0.1);
            let total_gap = state.stl_margin_mm * 2.0;
            labeled_row(
                ui,
                "Margin / clearance",
                &format!(
                    "Shrinks each outer face inward for sliding tolerance. Current gap between two touching pieces: {total_gap:.2} mm (0.10–0.20 mm is typical for FDM printers)."
                ),
                |ui| {
                    ui.add(
                        egui::DragValue::new(&mut state.stl_margin_mm)
                            .range(0.0..=max_margin)
                            .speed(0.02)
                            .fixed_decimals(2)
                            .suffix(" mm"),
                    )
                    .on_hover_text("Per-face inward offset (clearance)");
                },
            );

            let max_chamfer = (state.stl_voxel_size_mm * 0.5 - state.stl_margin_mm - 0.1).max(0.0);
            labeled_row(
                ui,
                "Chamfer",
                "45° bevel added along convex outer edges for smooth sliding and clean elephant-foot-free prints.",
                |ui| {
                    ui.add(
                        egui::DragValue::new(&mut state.stl_chamfer_mm)
                            .range(0.0..=max_chamfer)
                            .speed(0.05)
                            .fixed_decimals(2)
                            .suffix(" mm"),
                    )
                    .on_hover_text("Outer edge bevel width in millimeters");
                },
            );

            if state.stl_target == MakerStlTarget::PrintBed {
                labeled_row(
                    ui,
                    "Bed spacing",
                    "Empty gap between pieces when arranged side-by-side on the print bed.",
                    |ui| {
                        ui.add(
                            egui::DragValue::new(&mut state.stl_bed_spacing_mm)
                                .range(0.5..=40.0)
                                .speed(0.5)
                                .suffix(" mm"),
                        )
                        .on_hover_text("Gap between parts on the print bed");
                    },
                );
            }

            if state.stl_target != MakerStlTarget::Assembled {
                checkbox_row_info(
                    ui,
                    &mut state.stl_auto_orient_flat,
                    "Auto-orient flat (no overhangs)",
                    "Rotate each piece automatically into a no-overhang orientation (fewest overhangs first, then flattest Z height and largest bed contact on Z=0).",
                    compact,
                );
            }
            checkbox_row_info(
                ui,
                &mut state.stl_solid_pieces,
                "Solid watertight pieces",
                "Merge touching cubes inside each piece into one solid manifold body ready for 3D slicing.",
                compact,
            );
            if puzzle.has_cage() && state.stl_target != MakerStlTarget::SelectedPiece {
                checkbox_row_info(
                    ui,
                    &mut state.stl_include_cage,
                    "Include cage",
                    "Also export the puzzle's outer cage/frame mesh.",
                    compact,
                );
            }

            let stl_enabled = match state.stl_target {
                MakerStlTarget::PrintBed => piece_count > 0,
                MakerStlTarget::SelectedPiece => state.selected_piece.is_some(),
                MakerStlTarget::Assembled => has_solution || puzzle.result.count_nonzero() > 0,
            };
            let disabled_tip = match state.stl_target {
                MakerStlTarget::SelectedPiece => "Select a piece in the Woodworking list above first.",
                _ => "Add pieces or a target shape first.",
            };

            ui.add_space(4.0);
            if ui
                .add_enabled(
                    stl_enabled,
                    primary_button_style("Export STL (.stl)…")
                        .min_size(Vec2::new(ui.available_width(), btn_h)),
                )
                .on_hover_text(
                    "Export a watertight binary STL file ready for PrusaSlicer, Bambu Studio, Cura, or OrcaSlicer.",
                )
                .on_disabled_hover_text(disabled_tip)
                .clicked()
            {
                action = Some(MakerAction::ExportStl);
            }
        });

    ui.add_space(6.0);

    // ------------------------------------------------------------------
    // 3. 3D Export (Blender & Unreal Engine)
    // ------------------------------------------------------------------
    egui::CollapsingHeader::new(RichText::new("3D Export (Blender & Unreal Engine)").strong())
        .id_salt("maker_3d_export")
        .default_open(true)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;

            labeled_row(
                ui,
                "Target preset",
                "Blender uses standard glTF meters & Y-up naming (Piece_01). Unreal Engine uses UE5 Interchange naming (SM_Piece_01, CineCamera) and tuned PBR roughness; UE5 automatically converts meters/Y-up to cm/Z-up.",
                |ui| {
                    ui.selectable_value(
                        &mut state.gltf_preset,
                        GltfTargetPreset::UnrealEngine,
                        "Unreal Engine",
                    )
                    .on_hover_text("UE5 Interchange friendly naming & PBR roughness");
                    ui.selectable_value(
                        &mut state.gltf_preset,
                        GltfTargetPreset::Blender,
                        "Blender",
                    )
                    .on_hover_text("Standard Blender glTF 2.0 naming & PBR roughness");
                },
            );

            labeled_row(
                ui,
                "Voxel size",
                "Physical cube size (exported in meters inside the .glb so Blender and Unreal match real-world scale).",
                |ui| {
                    ui.add(
                        egui::DragValue::new(&mut state.gltf_voxel_size_mm)
                            .range(2.0..=100.0)
                            .speed(0.5)
                            .suffix(" mm"),
                    )
                    .on_hover_text("Real-world cube size in millimeters");
                },
            );

            let max_gm = (state.gltf_voxel_size_mm * 0.35).max(0.1);
            labeled_row(
                ui,
                "Margin",
                "Optional subtle per-face gap so piece seams catch light realistically in renders.",
                |ui| {
                    ui.add(
                        egui::DragValue::new(&mut state.gltf_margin_mm)
                            .range(0.0..=max_gm)
                            .speed(0.02)
                            .fixed_decimals(2)
                            .suffix(" mm"),
                    )
                    .on_hover_text("Seam clearance in millimeters");
                },
            );

            let max_gc = (state.gltf_voxel_size_mm * 0.5 - state.gltf_margin_mm - 0.1).max(0.0);
            labeled_row(
                ui,
                "Chamfer",
                "45° outer bevel so edges catch specular highlights nicely in Blender & Unreal Engine.",
                |ui| {
                    ui.add(
                        egui::DragValue::new(&mut state.gltf_chamfer_mm)
                            .range(0.0..=max_gc)
                            .speed(0.05)
                            .fixed_decimals(2)
                            .suffix(" mm"),
                    )
                    .on_hover_text("Edge bevel width in millimeters");
                },
            );

            checkbox_row_info(
                ui,
                &mut state.gltf_solid_pieces,
                "Solid pieces",
                "Merge touching cubes of each piece into a single smooth mesh.",
                compact,
            );

            labeled_row(
                ui,
                "Materials",
                "Embed PuzzleSolver3D's wood grain PNG textures directly inside the .glb, or export clean solid PBR piece colors.",
                |ui| {
                    egui::ComboBox::from_id_salt("maker_gltf_mat")
                        .selected_text(state.gltf_material.label())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut state.gltf_material,
                                MakerGltfMaterial::WoodTextures,
                                MakerGltfMaterial::WoodTextures.label(),
                            );
                            ui.selectable_value(
                                &mut state.gltf_material,
                                MakerGltfMaterial::SolidColors,
                                MakerGltfMaterial::SolidColors.label(),
                            );
                        });
                },
            );

            if state.gltf_material == MakerGltfMaterial::WoodTextures {
                checkbox_row_info(
                    ui,
                    &mut state.gltf_per_piece_wood,
                    "Different wood per piece",
                    "Cycle through all embedded wood species so each piece has a distinct natural finish.",
                    compact,
                );
                if !state.gltf_per_piece_wood {
                    let cur_name = WOOD_TEXTURES
                        .get(state.gltf_wood_index)
                        .map_or("Wood", |w| w.name);
                    labeled_row(
                        ui,
                        "Wood texture",
                        "Choose which wood grain texture is embedded and applied to every piece.",
                        |ui| {
                            egui::ComboBox::from_id_salt("maker_gltf_wood")
                                .selected_text(cur_name)
                                .show_ui(ui, |ui| {
                                    for (i, w) in WOOD_TEXTURES.iter().enumerate() {
                                        ui.selectable_value(&mut state.gltf_wood_index, i, w.name);
                                    }
                                });
                        },
                    );
                }
                labeled_row(
                    ui,
                    "Wood tint",
                    "Blend each piece's distinct puzzle color into its wood grain texture (0 = natural wood, 1 = full color tint).",
                    |ui| {
                        ui.add(
                            egui::Slider::new(&mut state.gltf_wood_tint, 0.0..=1.0)
                                .show_value(true)
                                .fixed_decimals(2),
                        )
                        .on_hover_text("Tint strength applied over wood textures");
                    },
                );
            }

            // Fall back cleanly if the user chose an animation requiring a solution/movie.
            if !has_solution && state.gltf_anim != MakerGltfAnimChoice::None {
                // Keep choice visible as disabled info below.
            }
            labeled_row(
                ui,
                "Animation",
                "Export keyframe animation inside the .glb: the full disassembly sequence, your edited Movie timeline (with optional camera), or a static scene.",
                |ui| {
                    egui::ComboBox::from_id_salt("maker_gltf_anim")
                        .selected_text(state.gltf_anim.label())
                        .show_ui(ui, |ui| {
                            ui.add_enabled(
                                has_solution,
                                egui::Button::selectable(
                                    state.gltf_anim == MakerGltfAnimChoice::Disassembly,
                                    MakerGltfAnimChoice::Disassembly.label(),
                                ),
                            )
                            .on_disabled_hover_text("Solve the puzzle first to export disassembly animation.")
                            .clicked()
                            .then(|| state.gltf_anim = MakerGltfAnimChoice::Disassembly);

                            ui.add_enabled(
                                has_solution && has_movie,
                                egui::Button::selectable(
                                    state.gltf_anim == MakerGltfAnimChoice::Movie,
                                    MakerGltfAnimChoice::Movie.label(),
                                ),
                            )
                            .on_disabled_hover_text("Open the Movie section with a solved puzzle to create a timeline first.")
                            .clicked()
                            .then(|| state.gltf_anim = MakerGltfAnimChoice::Movie);

                            if ui
                                .selectable_label(
                                    state.gltf_anim == MakerGltfAnimChoice::None,
                                    MakerGltfAnimChoice::None.label(),
                                )
                                .clicked()
                            {
                                state.gltf_anim = MakerGltfAnimChoice::None;
                            }
                        });
                },
            );

            let active_anim = match state.gltf_anim {
                MakerGltfAnimChoice::Disassembly if has_solution => {
                    MakerGltfAnimChoice::Disassembly
                }
                MakerGltfAnimChoice::Movie if has_solution && has_movie => {
                    MakerGltfAnimChoice::Movie
                }
                _ => MakerGltfAnimChoice::None,
            };

            match active_anim {
                MakerGltfAnimChoice::Disassembly => {
                    labeled_row(
                        ui,
                        "Seconds / step",
                        "Duration of each disassembly step in the exported animation clip.",
                        |ui| {
                            ui.add(
                                egui::DragValue::new(&mut state.gltf_seconds_per_step)
                                    .range(0.2..=5.0)
                                    .speed(0.1)
                                    .fixed_decimals(1)
                                    .suffix(" s"),
                            );
                        },
                    );
                    labeled_row(
                        ui,
                        "Sample rate",
                        "Keyframes per second baked into the glTF animation clip.",
                        |ui| {
                            ui.add(
                                egui::DragValue::new(&mut state.gltf_fps)
                                    .range(10..=60)
                                    .suffix(" fps"),
                            );
                        },
                    );
                    checkbox_row_info(
                        ui,
                        &mut state.gltf_smooth_ease,
                        "Smooth ease in/out",
                        "Accelerate and decelerate smoothly during each piece move.",
                        compact,
                    );
                }
                MakerGltfAnimChoice::Movie => {
                    ui.label(
                        RichText::new(format!("Timeline duration: {movie_duration:.1} s"))
                            .small()
                            .color(pal.text_muted),
                    );
                    labeled_row(
                        ui,
                        "Sample rate",
                        "Keyframes per second baked from the Movie timeline.",
                        |ui| {
                            ui.add(
                                egui::DragValue::new(&mut state.gltf_fps)
                                    .range(10..=60)
                                    .suffix(" fps"),
                            );
                        },
                    );
                    checkbox_row_info(
                        ui,
                        &mut state.gltf_include_camera,
                        "Include animated camera",
                        "Export the Movie timeline's camera track as a perspective camera node with translation and rotation keyframes.",
                        compact,
                    );
                }
                MakerGltfAnimChoice::None => {
                    if !has_solution && state.gltf_anim != MakerGltfAnimChoice::None {
                        ui.label(
                            RichText::new("No solution yet — exporting static geometry.")
                                .small()
                                .color(pal.text_muted),
                        );
                    }
                }
            }

            if active_anim != MakerGltfAnimChoice::None {
                checkbox_row_info(
                    ui,
                    &mut state.gltf_hide_removed,
                    "Shrink & hide removed pieces",
                    "Scale exited pieces down to zero after they slide out, matching the viewer fade-out. Disable to keep them parked outside the puzzle.",
                    compact,
                );
            }
            if puzzle.has_cage() {
                checkbox_row_info(
                    ui,
                    &mut state.gltf_include_cage,
                    "Include cage",
                    "Export the puzzle's outer cage mesh alongside the pieces.",
                    compact,
                );
            }

            let gltf_enabled = piece_count > 0 || puzzle.result.count_nonzero() > 0 || has_solution;
            ui.add_space(4.0);
            if ui
                .add_enabled(
                    gltf_enabled,
                    primary_button_style("Export glTF (.glb)…")
                        .min_size(Vec2::new(ui.available_width(), btn_h)),
                )
                .on_hover_text(
                    "Export a single self-contained glTF 2.0 binary (.glb) file with meshes, PBR materials, embedded wood textures, and keyframe animation — imports directly into Blender and Unreal Engine.",
                )
                .on_disabled_hover_text("Add puzzle pieces or a result shape first.")
                .clicked()
            {
                action = Some(MakerAction::ExportGltf);
            }
        });

    action
}
