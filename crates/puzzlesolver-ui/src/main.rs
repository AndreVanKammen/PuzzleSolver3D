mod app;
mod editor_2d;
mod file_dialog;
mod generator_runner;
mod icons;
mod palette;
mod renderer_3d;
mod samples;
mod solver_runner;

use app::PuzzleSolverApp;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("PuzzleSolver 3D")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([360.0, 520.0]),
        renderer: eframe::Renderer::Glow,
        depth_buffer: 24,
        ..Default::default()
    };
    eframe::run_native(
        "PuzzleSolver 3D",
        options,
        Box::new(|cc| Ok(Box::new(PuzzleSolverApp::new(cc)))),
    )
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
