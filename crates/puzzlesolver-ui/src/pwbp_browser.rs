use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use eframe::egui::{self, Color32, RichText, Sense, Stroke, StrokeKind, Vec2};
use puzzlesolver_core::Puzzle;
use puzzlesolver_io::{
    build_puzzle_from_pwbp, parse_pwbp_categories_xml, parse_pwbp_designers_xml,
    parse_pwbp_index_xml, parse_pwbp_puzzle_html, PwbpEntry, PwbpParsedDesign,
    PWBP_CATEGORY_XML_URL, PWBP_DESIGNER_XML_URL, PWBP_INDEX_XML_URL,
};

use crate::preferences::native_config_dir;
use crate::shape_gallery::ShapeGalleryState;
use crate::theme::UiPalette;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PwbpSortCol {
    Name,
    Designer,
    Category,
    Shape,
    Moves,
    Year,
}

enum CatalogMsg {
    Loaded {
        entries: Vec<PwbpEntry>,
        from_cache: bool,
    },
    Error(String),
}

enum PageFetchMsg {
    Loaded {
        entry: PwbpEntry,
        design: PwbpParsedDesign,
    },
    Error {
        entry_name: String,
        error: String,
    },
}

struct PendingPwbpImport {
    entry: PwbpEntry,
    design: PwbpParsedDesign,
    gallery: ShapeGalleryState,
}

struct PreviewMsg {
    url: String,
    rgba: Option<(usize, usize, Vec<u8>)>,
}

enum PreviewState {
    Loading,
    Loaded(egui::TextureHandle),
    Failed,
}

pub enum PwbpAction {
    None,
    ImportPuzzle { name: String, puzzle: Box<Puzzle> },
}

pub struct PwbpBrowser {
    entries: Vec<PwbpEntry>,
    loaded: bool,
    loading_catalog: bool,
    catalog_rx: Option<Receiver<CatalogMsg>>,
    status_note: String,
    error: Option<String>,

    // Filters & sorting
    search: String,
    category_filter: String,
    moves_search: String,
    min_moves: String,
    sort_col: PwbpSortCol,
    sort_asc: bool,
    selected_idx: Option<usize>,

    // Bottom-left preview image cache & async loader
    previews: HashMap<String, PreviewState>,
    preview_tx: Sender<PreviewMsg>,
    preview_rx: Receiver<PreviewMsg>,

    // On-demand puzzle page fetch & import dialog
    fetching_page: Option<String>,
    page_rx: Option<Receiver<PageFetchMsg>>,
    page_error: Option<String>,
    pending_import: Option<PendingPwbpImport>,
}

impl Default for PwbpBrowser {
    fn default() -> Self {
        let (preview_tx, preview_rx) = mpsc::channel();
        Self {
            entries: Vec::new(),
            loaded: false,
            loading_catalog: false,
            catalog_rx: None,
            status_note: String::new(),
            error: None,
            search: String::new(),
            category_filter: String::new(),
            moves_search: String::new(),
            min_moves: String::new(),
            sort_col: PwbpSortCol::Moves,
            sort_asc: false,
            selected_idx: None,
            previews: HashMap::new(),
            preview_tx,
            preview_rx,
            fetching_page: None,
            page_rx: None,
            page_error: None,
            pending_import: None,
        }
    }
}

fn pwbp_cache_dir() -> Option<PathBuf> {
    native_config_dir().map(|d| d.join("pwbp_cache"))
}

fn fetch_url_text(url: &str) -> Result<String, String> {
    let mut resp = ureq::get(url)
        .header("User-Agent", "PuzzleSolver3D/2.0")
        .call()
        .map_err(|e| format!("HTTP error fetching {url}: {e}"))?;
    resp.body_mut()
        .read_to_string()
        .map_err(|e| format!("Failed reading {url}: {e}"))
}

fn fetch_url_bytes(url: &str) -> Result<Vec<u8>, String> {
    let mut resp = ureq::get(url)
        .header("User-Agent", "PuzzleSolver3D/2.0")
        .call()
        .map_err(|e| format!("HTTP error fetching {url}: {e}"))?;
    resp.body_mut()
        .read_to_vec()
        .map_err(|e| format!("Failed reading {url}: {e}"))
}

impl PwbpBrowser {
    /// Ensure catalog is loaded (from local disk cache if available, else fetched over HTTPS).
    pub fn ensure_loaded(&mut self, force_refresh: bool) {
        if self.loading_catalog || (self.loaded && !force_refresh) {
            return;
        }
        self.loading_catalog = true;
        self.error = None;
        self.status_note = if force_refresh {
            "Refreshing catalog from puzzlewillbeplayed.com…".to_string()
        } else {
            "Loading catalog…".to_string()
        };

        let (tx, rx) = mpsc::channel();
        self.catalog_rx = Some(rx);

        thread::spawn(move || {
            let cache_dir = pwbp_cache_dir();
            let read_cached = |fname: &str| -> Option<String> {
                if force_refresh {
                    return None;
                }
                let p = cache_dir.as_ref()?.join(fname);
                fs::read_to_string(p).ok()
            };

            let (index_xml, designer_xml, category_xml, from_cache) = if let (
                Some(ix),
                Some(dx),
                Some(cx),
            ) = (
                read_cached("puzzle-index.xml"),
                read_cached("puzzle-designer.xml"),
                read_cached("puzzle-category.xml"),
            ) {
                (ix, dx, cx, true)
            } else {
                let ix = match fetch_url_text(PWBP_INDEX_XML_URL) {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = tx.send(CatalogMsg::Error(e));
                        return;
                    }
                };
                let dx = fetch_url_text(PWBP_DESIGNER_XML_URL).unwrap_or_default();
                let cx = fetch_url_text(PWBP_CATEGORY_XML_URL).unwrap_or_default();
                if let Some(ref dir) = cache_dir {
                    let _ = fs::create_dir_all(dir);
                    let _ = fs::write(dir.join("puzzle-index.xml"), &ix);
                    if !dx.is_empty() {
                        let _ = fs::write(dir.join("puzzle-designer.xml"), &dx);
                    }
                    if !cx.is_empty() {
                        let _ = fs::write(dir.join("puzzle-category.xml"), &cx);
                    }
                }
                (ix, dx, cx, false)
            };

            let designers = parse_pwbp_designers_xml(&designer_xml);
            let (subcats, cats) = parse_pwbp_categories_xml(&category_xml);
            let entries = parse_pwbp_index_xml(&index_xml, &designers, &subcats, &cats);
            let _ = tx.send(CatalogMsg::Loaded {
                entries,
                from_cache,
            });
        });
    }

    fn start_page_fetch(&mut self, entry: PwbpEntry) {
        if self.fetching_page.is_some() {
            return;
        }
        self.page_error = None;
        self.fetching_page = Some(entry.name.clone());
        let (tx, rx) = mpsc::channel();
        self.page_rx = Some(rx);

        thread::spawn(move || {
            let url = entry.full_url();
            match fetch_url_text(&url) {
                Ok(html) => {
                    let design = parse_pwbp_puzzle_html(&html);
                    let _ = tx.send(PageFetchMsg::Loaded { entry, design });
                }
                Err(error) => {
                    let _ = tx.send(PageFetchMsg::Error {
                        entry_name: entry.name,
                        error,
                    });
                }
            }
        });
    }

    fn ensure_preview_loaded(&mut self, url: &str) {
        if self.previews.contains_key(url) {
            return;
        }
        // Keep texture cache bounded so browsing thousands of puzzles stays light on VRAM.
        if self.previews.len() > 64 {
            self.previews.clear();
        }
        self.previews
            .insert(url.to_string(), PreviewState::Loading);
        let url_owned = url.to_string();
        let tx = self.preview_tx.clone();
        thread::spawn(move || {
            let rgba = fetch_url_bytes(&url_owned).ok().and_then(|bytes| {
                let img = image::load_from_memory(&bytes).ok()?;
                let rgba8 = img.to_rgba8();
                let (w, h) = rgba8.dimensions();
                Some((w as usize, h as usize, rgba8.into_raw()))
            });
            let _ = tx.send(PreviewMsg {
                url: url_owned,
                rgba,
            });
        });
    }

    pub fn poll_background(&mut self, ctx: &egui::Context) {
        let any_preview_loading = self
            .previews
            .values()
            .any(|s| matches!(s, PreviewState::Loading));
        if self.loading_catalog || self.fetching_page.is_some() || any_preview_loading {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }
        while let Ok(msg) = self.preview_rx.try_recv() {
            if let Some((w, h, rgba)) = msg.rgba {
                let color_img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                let tex = ctx.load_texture(
                    format!("pwbp_preview_{}", msg.url),
                    color_img,
                    egui::TextureOptions::LINEAR,
                );
                self.previews.insert(msg.url, PreviewState::Loaded(tex));
            } else {
                self.previews.insert(msg.url, PreviewState::Failed);
            }
        }
        if let Some(ref rx) = self.catalog_rx {
            if let Ok(msg) = rx.try_recv() {
                self.loading_catalog = false;
                self.catalog_rx = None;
                match msg {
                    CatalogMsg::Loaded {
                        entries,
                        from_cache,
                    } => {
                        let n = entries.len();
                        self.entries = entries;
                        self.loaded = true;
                        self.error = None;
                        self.status_note = if from_cache {
                            format!("{n} puzzles (cached locally — click Refresh to update)")
                        } else {
                            format!("{n} puzzles fetched from puzzlewillbeplayed.com")
                        };
                    }
                    CatalogMsg::Error(e) => {
                        self.error = Some(e);
                        self.status_note.clear();
                    }
                }
            }
        }
        if let Some(ref rx) = self.page_rx {
            if let Ok(msg) = rx.try_recv() {
                self.fetching_page = None;
                self.page_rx = None;
                match msg {
                    PageFetchMsg::Loaded { entry, design } => {
                        let mut gallery = ShapeGalleryState::default();
                        let piece_grids = design.piece_grids();
                        let shape_hint = design
                            .shape_id
                            .as_deref()
                            .or((!entry.shape.is_empty()).then_some(entry.shape.as_str()));
                        gallery.prepare_for_pieces(&piece_grids, shape_hint, design.goal_dims);
                        self.pending_import = Some(PendingPwbpImport {
                            entry,
                            design,
                            gallery,
                        });
                    }
                    PageFetchMsg::Error { entry_name, error } => {
                        self.page_error = Some(format!("Failed to fetch {entry_name}: {error}"));
                    }
                }
            }
        }
    }

    /// Render the Puzzle Will Be Played browser inside the second tab of the Puzzle Library window.
    pub fn show_tab_ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        current_puzzle_moves: Option<&str>,
        close_clicked: &mut bool,
    ) {
        self.ensure_loaded(false);
        self.poll_background(ctx);
        let pal = UiPalette::from_ui(ui);

        // Top search & filter bar
        ui.horizontal(|ui| {
            ui.label("Search:");
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Name, designer, shape (e.g. 999-350, 444)…")
                    .desired_width(210.0),
            );
            ui.label("Moves:");
            ui.add(
                egui::TextEdit::singleline(&mut self.moves_search)
                    .hint_text("e.g. 17.2.2")
                    .desired_width(88.0),
            )
            .on_hover_text("Filter by move sequence (e.g. 17.2.2.5.2) to check if a puzzle already exists on PWBP");
            if let Some(cur_mv) = current_puzzle_moves.filter(|m| !m.is_empty()) {
                if ui
                    .small_button("Current")
                    .on_hover_text(format!("Fill with current puzzle's moves ({cur_mv})"))
                    .clicked()
                {
                    self.moves_search = cur_mv.to_string();
                }
            }
            ui.label("Cat:");
            egui::ComboBox::from_id_salt("pwbp_cat_filter")
                .width(105.0)
                .selected_text(match self.category_filter.as_str() {
                    "" => "All",
                    "I" => "Interlocking",
                    "P" => "Put-Together",
                    "D" => "Disentanglement",
                    "S" => "Sequential",
                    other => other,
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.category_filter, String::new(), "All");
                    ui.selectable_value(&mut self.category_filter, "I".to_string(), "Interlocking");
                    ui.selectable_value(&mut self.category_filter, "P".to_string(), "Put-Together");
                    ui.selectable_value(&mut self.category_filter, "S".to_string(), "Sequential");
                });
            ui.label("Min:");
            ui.add(
                egui::TextEdit::singleline(&mut self.min_moves)
                    .hint_text("lvl")
                    .desired_width(38.0),
            )
            .on_hover_text("Minimum first-stage moves");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(!self.loading_catalog, egui::Button::new("Refresh"))
                    .on_hover_text("Re-download the latest XML catalog from puzzlewillbeplayed.com")
                    .clicked()
                {
                    self.ensure_loaded(true);
                }
                if !self.search.is_empty()
                    || !self.moves_search.is_empty()
                    || !self.category_filter.is_empty()
                    || !self.min_moves.is_empty()
                {
                    if ui.button("Clear").clicked() {
                        self.search.clear();
                        self.moves_search.clear();
                        self.category_filter.clear();
                        self.min_moves.clear();
                    }
                }
            });
        });

        if self.loading_catalog {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(&self.status_note);
            });
            return;
        }
        if let Some(ref err) = self.error {
            egui::Frame::NONE
                .fill(pal.banner_error.fill)
                .stroke(Stroke::new(1.0, pal.banner_error.stroke))
                .corner_radius(4.0)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.colored_label(pal.banner_error.text, err);
                });
            return;
        }
        if let Some(ref perr) = self.page_error {
            egui::Frame::NONE
                .fill(pal.banner_warn.fill)
                .stroke(Stroke::new(1.0, pal.banner_warn.stroke))
                .corner_radius(4.0)
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.colored_label(pal.banner_warn.text, perr);
                });
        }

        // Filter & sort indices
        let q_terms: Vec<String> = self
            .search
            .to_ascii_lowercase()
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let min_mv: u32 = self.min_moves.trim().parse().unwrap_or(0);
        let moves_q = self.moves_search.trim().replace('-', ".");

        let mut filtered: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                if !self.category_filter.is_empty() && e.cat != self.category_filter {
                    return false;
                }
                if min_mv > 0 && e.first_moves < min_mv {
                    return false;
                }
                if !moves_q.is_empty() && !e.moves.contains(&moves_q) {
                    return false;
                }
                for term in &q_terms {
                    let hit = e.name.to_ascii_lowercase().contains(term)
                        || e.designer_name.to_ascii_lowercase().contains(term)
                        || e.category_label.to_ascii_lowercase().contains(term)
                        || e.shape.to_ascii_lowercase().contains(term)
                        || e.uri.to_ascii_lowercase().contains(term)
                        || e.year.contains(term);
                    if !hit {
                        return false;
                    }
                }
                true
            })
            .map(|(i, _)| i)
            .collect();

        let sort_col = self.sort_col;
        let sort_asc = self.sort_asc;
        filtered.sort_by(|&a, &b| {
            let ea = &self.entries[a];
            let eb = &self.entries[b];
            let ord = match sort_col {
                PwbpSortCol::Name => ea
                    .name
                    .to_ascii_lowercase()
                    .cmp(&eb.name.to_ascii_lowercase()),
                PwbpSortCol::Designer => ea
                    .designer_name
                    .to_ascii_lowercase()
                    .cmp(&eb.designer_name.to_ascii_lowercase()),
                PwbpSortCol::Category => ea
                    .category_label
                    .to_ascii_lowercase()
                    .cmp(&eb.category_label.to_ascii_lowercase()),
                PwbpSortCol::Shape => ea.shape.cmp(&eb.shape),
                PwbpSortCol::Moves => ea.first_moves.cmp(&eb.first_moves),
                PwbpSortCol::Year => ea.year.cmp(&eb.year),
            };
            if sort_asc {
                ord.then_with(|| ea.name.cmp(&eb.name))
            } else {
                ord.reverse().then_with(|| ea.name.cmp(&eb.name))
            }
        });

        ui.horizontal(|ui| {
            ui.weak(format!(
                "Showing {} of {} puzzles — {}",
                filtered.len(),
                self.entries.len(),
                self.status_note
            ));
        });
        ui.separator();

        // Column header row
        let col_widths = [200.0, 145.0, 175.0, 90.0, 115.0, 48.0];
        let link_col_w = 48.0;
        let headers = [
            ("Name", PwbpSortCol::Name),
            ("Designer", PwbpSortCol::Designer),
            ("Category", PwbpSortCol::Category),
            ("Shape", PwbpSortCol::Shape),
            ("Moves", PwbpSortCol::Moves),
            ("Year", PwbpSortCol::Year),
        ];
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (idx, (label, col)) in headers.iter().enumerate() {
                let arrow = if self.sort_col == *col {
                    if self.sort_asc {
                        " ^"
                    } else {
                        " v"
                    }
                } else {
                    ""
                };
                if ui
                    .add_sized(
                        [col_widths[idx], 22.0],
                        egui::Button::new(RichText::new(format!("{label}{arrow}")).strong())
                            .frame(false),
                    )
                    .clicked()
                {
                    if self.sort_col == *col {
                        self.sort_asc = !self.sort_asc;
                    } else {
                        self.sort_col = *col;
                        self.sort_asc = !matches!(*col, PwbpSortCol::Moves | PwbpSortCol::Year);
                    }
                }
            }
            ui.add_sized([link_col_w, 22.0], egui::Label::new(RichText::new("Link").strong()));
        });
        ui.separator();

        // Virtualized row list (7,400+ rows at 60 FPS using `show_rows`)
        // Reserve strictly more than the fixed-height footer below and disable auto_shrink
        // so the Library window never jumps or shrinks when filtered down to 0 or 1 rows.
        let footer_reserve = 132.0;
        let table_h = (ui.available_height() - footer_reserve).max(160.0);
        let row_h = 24.0;
        let mut trigger_fetch: Option<PwbpEntry> = None;
        let mut scroll_to_sel_vis: Option<usize> = None;

        // Keyboard Up/Down/PageUp/PageDown/Home/End navigation over filtered rows.
        if !filtered.is_empty() {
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
                let cur_pos = self
                    .selected_idx
                    .and_then(|ei| filtered.iter().position(|&f| f == ei));
                let last = filtered.len() - 1;
                let next_pos = match (cur_pos, delta) {
                    (_, isize::MIN) => 0,
                    (_, isize::MAX) => last,
                    (None, d) if d > 0 => 0,
                    (None, _) => last,
                    (Some(p), d) => (p as isize + d).clamp(0, last as isize) as usize,
                };
                self.selected_idx = Some(filtered[next_pos]);
                scroll_to_sel_vis = Some(next_pos);
            }
        }

        let mut scroll_area = egui::ScrollArea::vertical()
            .id_salt("pwbp_table_scroll")
            .max_height(table_h)
            .min_scrolled_height(table_h)
            .auto_shrink([false, false]);
        if let Some(vis_pos) = scroll_to_sel_vis {
            let target_y = (vis_pos as f32 * row_h - table_h * 0.4).max(0.0);
            scroll_area = scroll_area.vertical_scroll_offset(target_y);
        }

        scroll_area.show_rows(ui, row_h, filtered.len(), |ui, row_range| {
            for vis_i in row_range {
                let ei = filtered[vis_i];
                let e = &self.entries[ei];
                let selected = self.selected_idx == Some(ei);
                let row_w = ui.available_width().max(860.0);
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::click());
                let painter = ui.painter();
                // Exact same row coloring as Local Library.
                if selected {
                    painter.rect_filled(rect, 3.0, pal.accent_bg);
                } else if resp.hovered() {
                    painter.rect_filled(rect, 3.0, pal.list_row_bg);
                } else if vis_i % 2 == 1 {
                    painter.rect_filled(rect, 2.0, pal.subtle_stripe);
                }

                let text_col = if selected {
                    pal.accent_fg
                } else {
                    pal.list_row_text
                };
                let font = egui::FontId::proportional(12.0);
                let cells = [
                    e.name.as_str(),
                    e.designer_name.as_str(),
                    e.category_label.as_str(),
                    e.shape.as_str(),
                    e.moves.as_str(),
                    e.year.as_str(),
                ];
                let mut x = rect.min.x + 4.0;
                for (ci, val) in cells.iter().enumerate() {
                    let cw = col_widths[ci];
                    let clip = egui::Rect::from_min_max(
                        egui::pos2(x, rect.min.y),
                        egui::pos2((x + cw).min(rect.max.x), rect.max.y),
                    );
                    painter.with_clip_rect(clip).text(
                        egui::pos2(x, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        *val,
                        font.clone(),
                        text_col,
                    );
                    x += cw + 6.0;
                }

                // Per-row clickable link to open the puzzle's puzzlewillbeplayed.com page.
                let link_rect = egui::Rect::from_min_size(
                    egui::pos2(x, rect.min.y + 1.0),
                    Vec2::new(link_col_w, row_h - 2.0),
                );
                let link_resp = ui
                    .interact(
                        link_rect,
                        ui.scope_id().with(("pwbp_row_link", ei)),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(e.full_url());
                let link_col = if selected {
                    pal.accent_fg
                } else if link_resp.hovered() {
                    pal.accent_border
                } else {
                    pal.info_text
                };
                painter.text(
                    link_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Web",
                    egui::FontId::proportional(12.0),
                    link_col,
                );
                if link_resp.hovered() {
                    let u_y = link_rect.center().y + 6.5;
                    painter.line_segment(
                        [
                            egui::pos2(link_rect.center().x - 13.0, u_y),
                            egui::pos2(link_rect.center().x + 13.0, u_y),
                        ],
                        Stroke::new(1.0, link_col),
                    );
                }

                if link_resp.clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(e.full_url()));
                } else if resp.clicked() {
                    self.selected_idx = Some(ei);
                } else if resp.double_clicked() {
                    self.selected_idx = Some(ei);
                    trigger_fetch = Some(e.clone());
                }
            }
        });

        ui.separator();

        // Bottom footer: 104x104 preview image on the left + details & action buttons on the right
        // (matching Local Library's fixed-height footer layout).
        let sel_entry = self.selected_idx.and_then(|i| self.entries.get(i)).cloned();
        let preview_url = sel_entry.as_ref().and_then(|e| e.preview_image_url());
        if let Some(ref url) = preview_url {
            self.ensure_preview_loaded(url);
        }

        let fetching = self.fetching_page.is_some();
        let footer_h = 108.0;
        let thumb_sz = 104.0;
        ui.allocate_ui(Vec2::new(ui.available_width(), footer_h), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;

                // Left: 104x104 PWBP preview image box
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
                if let Some(ref url) = preview_url {
                    match self.previews.get(url) {
                        Some(PreviewState::Loaded(tex)) => {
                            let inner = thumb_rect.shrink(4.0);
                            let sz = tex.resolution_vec2();
                            let scale = (inner.width() / sz.x.max(1.0))
                                .min(inner.height() / sz.y.max(1.0));
                            let draw_sz = sz * scale;
                            let draw_rect =
                                egui::Rect::from_center_size(inner.center(), draw_sz);
                            p.image(
                                tex.id(),
                                draw_rect,
                                egui::Rect::from_min_max(
                                    egui::pos2(0.0, 0.0),
                                    egui::pos2(1.0, 1.0),
                                ),
                                Color32::WHITE,
                            );
                            thumb_resp.on_hover_text(url);
                        }
                        Some(PreviewState::Loading) => {
                            p.text(
                                thumb_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "Loading…",
                                egui::FontId::proportional(11.0),
                                pal.list_row_text.linear_multiply(0.6),
                            );
                        }
                        _ => {
                            p.text(
                                thumb_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "No preview",
                                egui::FontId::proportional(11.0),
                                pal.list_row_text.linear_multiply(0.45),
                            );
                        }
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

                // Right: details + action buttons
                let right_w = ui.available_width().max(240.0);
                ui.allocate_ui(Vec2::new(right_w, footer_h), |ui| {
                    ui.vertical(|ui| {
                        if let Some(ref name) = self.fetching_page {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(format!("Fetching {name}…"));
                            });
                        } else if let Some(ref e) = sel_entry {
                            ui.label(RichText::new(&e.name).strong());
                            let meta = [
                                (!e.designer_name.is_empty())
                                    .then(|| format!("Designer: {}", e.designer_name)),
                                (!e.year.is_empty()).then(|| format!("Year: {}", e.year)),
                                (!e.shape.is_empty()).then(|| format!("Shape: {}", e.shape)),
                                (!e.moves.is_empty()).then(|| format!("Moves: {}", e.moves)),
                            ]
                            .into_iter()
                            .flatten()
                            .collect::<Vec<_>>()
                            .join("  •  ");
                            ui.weak(meta);
                            ui.weak(&e.category_label);
                        } else {
                            ui.weak("Select a puzzle (click or Up/Down arrows) to preview or import.");
                        }

                        ui.add_space(6.0);
                        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                            ui.allocate_ui_with_layout(
                                Vec2::new(ui.available_width(), 28.0),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add_enabled(
                                            sel_entry.is_some() && !fetching,
                                            egui::Button::new(
                                                RichText::new("Import Puzzle…")
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(Color32::from_rgb(24, 108, 152)),
                                        )
                                        .on_hover_text(
                                            "Fetch the puzzle page, decode its 3D pieces, and choose a Result shape",
                                        )
                                        .clicked()
                                    {
                                        if let Some(e) = sel_entry.clone() {
                                            trigger_fetch = Some(e);
                                        }
                                    }
                                    if ui
                                        .add_enabled(
                                            sel_entry.is_some(),
                                            egui::Button::new("Open in Browser"),
                                        )
                                        .on_hover_text(
                                            "Open this puzzle's page on puzzlewillbeplayed.com",
                                        )
                                        .clicked()
                                    {
                                        if let Some(ref e) = sel_entry {
                                            ctx.open_url(egui::OpenUrl::new_tab(e.full_url()));
                                        }
                                    }
                                    if ui.button("Close").clicked() {
                                        *close_clicked = true;
                                    }
                                },
                            );
                        });
                    });
                });
            });
        });

        if let Some(entry) = trigger_fetch {
            self.start_page_fetch(entry);
        }
    }

    /// Render the centered "Import from Puzzle Will Be Played" dialog when a page has been fetched.
    pub fn show_import_modal(&mut self, ctx: &egui::Context) -> PwbpAction {
        let Some(ref mut pending) = self.pending_import else {
            return PwbpAction::None;
        };

        let mut open = true;
        let mut do_import = false;
        let mut cancel = false;

        let avail = ctx.content_rect();
        let dlg_w = (avail.width() - 32.0).clamp(360.0, 680.0);
        let max_scroll_h = (avail.height() - 300.0).clamp(180.0, 360.0);
        let row_h = 28.0;

        let title = format!("Import from Puzzle Will Be Played — {}", pending.entry.name);
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_min_width(dlg_w);
                ui.set_max_width(dlg_w);
                let pal = UiPalette::from_ui(ui);

                let n_decoded = pending.design.pieces.len();
                let n_undecoded = pending.design.undecoded_pieces.len();
                let total_vox = pending.design.total_decoded_voxels();

                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&pending.entry.name).strong());
                    if !pending.entry.designer_name.is_empty() {
                        ui.label(format!("by {}", pending.entry.designer_name));
                    }
                    if !pending.entry.year.is_empty() {
                        ui.weak(format!("({})", pending.entry.year));
                    }
                    if !pending.entry.moves.is_empty() {
                        ui.weak(format!("· Moves: {}", pending.entry.moves));
                    }
                });

                let summary = format!(
                    "Decoded {n_decoded} piece(s) ({total_vox} voxels){}{}",
                    pending
                        .design
                        .goal_dims
                        .map(|d| format!(" · Goal: {}×{}×{}", d.x, d.y, d.z))
                        .unwrap_or_default(),
                    pending
                        .design
                        .holes
                        .map(|h| format!(" · {h} holes"))
                        .unwrap_or_default(),
                );
                let banner = if n_decoded == 0 {
                    pal.banner_error
                } else if n_undecoded > 0 || pending.design.has_cage_or_frame {
                    pal.banner_warn
                } else {
                    pal.banner_success
                };
                egui::Frame::NONE
                    .fill(banner.fill)
                    .stroke(Stroke::new(1.0, banner.stroke))
                    .corner_radius(4.0)
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ui.colored_label(banner.text, summary);
                        if n_undecoded > 0 {
                            ui.colored_label(
                                banner.text,
                                format!(
                                    "Could not auto-decode {n_undecoded} piece(s) (catalog IDs without inline bitmap): {}",
                                    pending.design.undecoded_pieces.join(", ")
                                ),
                            );
                        }
                        if pending.design.has_cage_or_frame {
                            ui.colored_label(
                                banner.text,
                                "Note: this puzzle uses a frame/box cage image that must be edited manually in the Result → Cage tab.",
                            );
                        }
                    });

                ui.add_space(6.0);
                ui.label(RichText::new("Choose Result Shape:").strong());
                let piece_grids = pending.design.piece_grids();
                let shape_hint = pending.design.shape_id.as_deref().or(
                    (!pending.entry.shape.is_empty()).then_some(pending.entry.shape.as_str()),
                );
                if pending.gallery.show_grid_ui(
                    ui,
                    &piece_grids,
                    shape_hint,
                    pending.design.goal_dims,
                    max_scroll_h,
                ) {
                    do_import = true;
                }

                ui.add_space(8.0);
                let can_import = n_decoded > 0 && pending.gallery.selected_grid().is_some();
                ui.allocate_ui_with_layout(
                    Vec2::new(dlg_w, row_h),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        if ui
                            .button("Open Page in Browser")
                            .on_hover_text("View the original puzzle page on puzzlewillbeplayed.com")
                            .clicked()
                        {
                            ctx.open_url(egui::OpenUrl::new_tab(pending.entry.full_url()));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled(
                                    can_import,
                                    egui::Button::new(
                                        RichText::new("Import Puzzle").color(Color32::WHITE),
                                    )
                                    .fill(Color32::from_rgb(24, 108, 152))
                                    .min_size(Vec2::new(112.0, row_h)),
                                )
                                .on_hover_text("Load the decoded pieces and selected Result shape into PuzzleSolver 3D")
                                .clicked()
                            {
                                do_import = true;
                            }
                            if ui
                                .add(egui::Button::new("Cancel").min_size(Vec2::new(76.0, row_h)))
                                .clicked()
                            {
                                cancel = true;
                            }
                        });
                    },
                );
            });

        if do_import {
            if let Some(p) = self.pending_import.take() {
                if let Some((_, result_grid)) = p.gallery.selected_grid() {
                    let puzzle = build_puzzle_from_pwbp(&p.entry, &p.design, result_grid);
                    let safe_name: String = p
                        .entry
                        .name
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
                        .collect();
                    return PwbpAction::ImportPuzzle {
                        name: format!("{safe_name}.puz"),
                        puzzle: Box::new(puzzle),
                    };
                }
            }
        } else if cancel || !open {
            self.pending_import = None;
        }

        PwbpAction::None
    }
}
