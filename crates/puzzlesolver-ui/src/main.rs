mod app;
mod burrtools_dialog;
mod editor_2d;
mod file_dialog;
mod generator_runner;
mod icons;
mod library;
mod maker_panel;
mod movie;
mod movie_export;
mod palette;
mod preferences;
#[cfg(not(target_arch = "wasm32"))]
mod pwbp_browser;
mod renderer_3d;
mod samples;
mod shape_gallery;
mod solver_runner;
mod theme;

use app::PuzzleSolverApp;

#[cfg(target_os = "linux")]
const LINUX_APP_ID: &str = "puzzlesolver-3d";

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    #[cfg(target_os = "linux")]
    ensure_linux_desktop_icon();

    let saved_win = preferences::load_window_state();
    let init_size = saved_win
        .map(|s| [s.width.max(360.0), s.height.max(520.0)])
        .unwrap_or([1280.0, 800.0]);
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("PuzzleSolver 3D")
        .with_inner_size(init_size)
        .with_min_inner_size([360.0, 520.0]);
    if let Some(state) = saved_win {
        if let (Some(x), Some(y)) = (state.x, state.y) {
            viewport = viewport.with_position([x, y]);
        }
        if state.maximized {
            viewport = viewport.with_maximized(true);
        }
    }
    #[cfg(target_os = "linux")]
    {
        viewport = viewport.with_app_id(LINUX_APP_ID);
    }
    if let Some(icon) = icons::load_app_icon_data() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        depth_buffer: 24,
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "PuzzleSolver 3D",
        options,
        Box::new(|cc| Ok(Box::new(PuzzleSolverApp::new(cc)))),
    )
}

/// On Linux Wayland, `winit` does not transmit window icons over the protocol; compositors
/// (KDE KWin, GNOME Mutter, etc.) look up the icon via `<app_id>.desktop` in `$XDG_DATA_HOME`.
/// Best-effort install the embedded icon and a matching desktop entry before creating the window.
#[cfg(target_os = "linux")]
fn ensure_linux_desktop_icon() {
    use std::fs;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};

    const MANAGED_MARKER: &str = "# Managed by PuzzleSolver 3D";

    let data_dir = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    let Some(data_dir) = data_dir else {
        return;
    };

    let icon_dir = data_dir.join("icons/hicolor/64x64/apps");
    let icon_path = icon_dir.join(format!("{LINUX_APP_ID}.png"));
    let mut changed = false;

    let icon_needs_write = fs::read(&icon_path)
        .map(|existing| existing != icons::APP_ICON_PNG)
        .unwrap_or(true);
    if icon_needs_write
        && fs::create_dir_all(&icon_dir).is_ok()
        && fs::write(&icon_path, icons::APP_ICON_PNG).is_ok()
    {
        changed = true;
    }

    let apps_dir = data_dir.join("applications");
    let desktop_path = apps_dir.join(format!("{LINUX_APP_ID}.desktop"));
    let exe_str = std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "puzzlesolver-ui".to_string());
    let exec_escaped = format!(
        "\"{}\"",
        exe_str.replace('\\', "\\\\").replace('"', "\\\"")
    );
    let desired_desktop = format!(
        "[Desktop Entry]\n\
         {MANAGED_MARKER}\n\
         Type=Application\n\
         Name=PuzzleSolver 3D\n\
         Comment=3D interlocking and burr puzzle solver and generator\n\
         Icon={}\n\
         Exec={exec_escaped}\n\
         Terminal=false\n\
         Categories=Game;LogicGame;\n\
         StartupWMClass={LINUX_APP_ID}\n",
        icon_path.display()
    );

    let desktop_needs_write = match fs::read_to_string(&desktop_path) {
        Ok(existing) => existing.contains(MANAGED_MARKER) && existing != desired_desktop,
        Err(_) => true,
    };
    if desktop_needs_write
        && fs::create_dir_all(&apps_dir).is_ok()
        && fs::write(&desktop_path, &desired_desktop).is_ok()
    {
        changed = true;
    }

    if changed {
        // Refresh KDE Plasma / Freedesktop caches so KWin resolves the icon on the very first run.
        let _ = Command::new("kbuildsycoca6")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = Command::new("update-desktop-database")
            .arg(&apps_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use wasm_bindgen_futures::wasm_bindgen::JsCast;

    let web_options = eframe::WebOptions {
        renderer: eframe::Renderer::Glow,
        depth_buffer: 24,
        ..Default::default()
    };

    wasm_bindgen_futures::spawn_local(async {
        let document = web_sys::window()
            .expect("no window")
            .document()
            .expect("no document");

        let canvas = document
            .get_element_by_id("the_canvas_id")
            .expect("failed to find #the_canvas_id")
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .expect("#the_canvas_id is not a canvas");

        let start_result = eframe::WebRunner::new()
            .start(
                canvas,
                web_options,
                Box::new(|cc| Ok(Box::new(PuzzleSolverApp::new(cc)))),
            )
            .await;

        if let Some(loading) = document.get_element_by_id("loading") {
            match start_result {
                Ok(()) => loading.remove(),
                Err(e) => {
                    loading.set_inner_html(&format!(
                        "<p>Failed to start PuzzleSolver 3D: {e:?}</p>"
                    ));
                }
            }
        }
    });
}
