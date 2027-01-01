use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use eframe::egui;

#[derive(Debug)]
pub enum FileEvent {
    Opened {
        name: String,
        path: Option<PathBuf>,
        bytes: Vec<u8>,
    },
    Saved {
        name: String,
        path: Option<PathBuf>,
    },
    BurrToolsOpened {
        name: String,
        bytes: Vec<u8>,
    },
    BurrToolsExported {
        name: String,
    },
    Exported {
        name: String,
    },
    Error(String),
}

#[derive(Clone, Default)]
pub struct FileDialogBridge {
    inbox: Arc<Mutex<Vec<FileEvent>>>,
}

impl FileDialogBridge {
    pub fn poll(&self) -> Vec<FileEvent> {
        let mut guard = self.inbox.lock().unwrap();
        std::mem::take(&mut *guard)
    }

    #[cfg(target_arch = "wasm32")]
    pub fn push_opened(&self, name: String, bytes: Vec<u8>) {
        self.inbox.lock().unwrap().push(FileEvent::Opened {
            name,
            path: None,
            bytes,
        });
    }

    #[cfg(target_arch = "wasm32")]
    pub fn push_burrtools_opened(&self, name: String, bytes: Vec<u8>) {
        self.inbox
            .lock()
            .unwrap()
            .push(FileEvent::BurrToolsOpened { name, bytes });
    }

    #[cfg(target_arch = "wasm32")]
    pub fn push_error(&self, msg: String) {
        self.inbox.lock().unwrap().push(FileEvent::Error(msg));
    }

    pub fn open_puz(&self, ctx: &egui::Context) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let inbox = self.inbox.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Puzzle files", &["puz", "puzz", "puzzle", "puzzel"])
                    .pick_file()
                {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| path.display().to_string());
                    match std::fs::read(&path) {
                        Ok(bytes) => {
                            inbox.lock().unwrap().push(FileEvent::Opened {
                                name,
                                path: Some(path),
                                bytes,
                            });
                        }
                        Err(e) => {
                            inbox
                                .lock()
                                .unwrap()
                                .push(FileEvent::Error(format!("Failed to read {name}: {e}")));
                        }
                    }
                    ctx.request_repaint();
                }
            });
        }

        #[cfg(target_arch = "wasm32")]
        {
            let inbox = self.inbox.clone();
            let ctx = ctx.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if let Some(handle) = rfd::AsyncFileDialog::new()
                    .add_filter("Puzzle files", &["puz", "puzz", "puzzle", "puzzel"])
                    .pick_file()
                    .await
                {
                    let name = handle.file_name();
                    let bytes = handle.read().await;
                    inbox.lock().unwrap().push(FileEvent::Opened {
                        name,
                        path: None,
                        bytes,
                    });
                    ctx.request_repaint();
                }
            });
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_puz_to_path(&self, ctx: &egui::Context, path: PathBuf, bytes: Vec<u8>) {
        let inbox = self.inbox.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| path.display().to_string());
            match std::fs::write(&path, &bytes) {
                Ok(()) => {
                    inbox.lock().unwrap().push(FileEvent::Saved {
                        name,
                        path: Some(path),
                    });
                }
                Err(e) => {
                    inbox
                        .lock()
                        .unwrap()
                        .push(FileEvent::Error(format!("Failed to save {name}: {e}")));
                }
            }
            ctx.request_repaint();
        });
    }

    pub fn save_puz(&self, ctx: &egui::Context, default_name: String, bytes: Vec<u8>) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let inbox = self.inbox.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name(&default_name)
                    .add_filter("Puzzle file (.puz)", &["puz"])
                    .add_filter("Compressed Puzzle (.puzz)", &["puzz"])
                    .save_file()
                {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| path.display().to_string());
                    let out_bytes = if puzzlesolver_io::is_puzz_extension(&path) {
                        puzzlesolver_io::compress_puzz_bytes(&bytes)
                    } else {
                        bytes
                    };
                    match std::fs::write(&path, &out_bytes) {
                        Ok(()) => {
                            inbox.lock().unwrap().push(FileEvent::Saved {
                                name,
                                path: Some(path),
                            });
                        }
                        Err(e) => {
                            inbox
                                .lock()
                                .unwrap()
                                .push(FileEvent::Error(format!("Failed to save {name}: {e}")));
                        }
                    }
                    ctx.request_repaint();
                }
            });
        }

        #[cfg(target_arch = "wasm32")]
        {
            let inbox = self.inbox.clone();
            let ctx = ctx.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if let Some(handle) = rfd::AsyncFileDialog::new()
                    .set_file_name(&default_name)
                    .add_filter("Puzzle file (.puz)", &["puz"])
                    .add_filter("Compressed Puzzle (.puzz)", &["puzz"])
                    .save_file()
                    .await
                {
                    let name = handle.file_name();
                    let out_bytes = if name.to_ascii_lowercase().ends_with(".puzz") {
                        puzzlesolver_io::compress_puzz_bytes(&bytes)
                    } else {
                        bytes
                    };
                    match handle.write(&out_bytes).await {
                        Ok(()) => {
                            inbox.lock().unwrap().push(FileEvent::Saved { name, path: None });
                        }
                        Err(e) => {
                            inbox
                                .lock()
                                .unwrap()
                                .push(FileEvent::Error(format!("Failed to save {name}: {e}")));
                        }
                    }
                    ctx.request_repaint();
                }
            });
        }
    }

    pub fn open_burrtools(&self, ctx: &egui::Context) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let inbox = self.inbox.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("BurrTools files", &["xmpuzzle", "xml"])
                    .pick_file()
                {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| path.display().to_string());
                    match std::fs::read(&path) {
                        Ok(bytes) => {
                            inbox
                                .lock()
                                .unwrap()
                                .push(FileEvent::BurrToolsOpened { name, bytes });
                        }
                        Err(e) => {
                            inbox
                                .lock()
                                .unwrap()
                                .push(FileEvent::Error(format!("Failed to read {name}: {e}")));
                        }
                    }
                    ctx.request_repaint();
                }
            });
        }

        #[cfg(target_arch = "wasm32")]
        {
            let inbox = self.inbox.clone();
            let ctx = ctx.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if let Some(handle) = rfd::AsyncFileDialog::new()
                    .add_filter("BurrTools files", &["xmpuzzle", "xml"])
                    .pick_file()
                    .await
                {
                    let name = handle.file_name();
                    let bytes = handle.read().await;
                    inbox
                        .lock()
                        .unwrap()
                        .push(FileEvent::BurrToolsOpened { name, bytes });
                    ctx.request_repaint();
                }
            });
        }
    }

    pub fn save_burrtools(&self, ctx: &egui::Context, default_name: String, bytes: Vec<u8>) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let inbox = self.inbox.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name(&default_name)
                    .add_filter("BurrTools files", &["xmpuzzle", "xml"])
                    .save_file()
                {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| path.display().to_string());
                    match std::fs::write(&path, &bytes) {
                        Ok(()) => {
                            inbox
                                .lock()
                                .unwrap()
                                .push(FileEvent::BurrToolsExported { name });
                        }
                        Err(e) => {
                            inbox
                                .lock()
                                .unwrap()
                                .push(FileEvent::Error(format!("Failed to export {name}: {e}")));
                        }
                    }
                    ctx.request_repaint();
                }
            });
        }

        #[cfg(target_arch = "wasm32")]
        {
            let inbox = self.inbox.clone();
            let ctx = ctx.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if let Some(handle) = rfd::AsyncFileDialog::new()
                    .set_file_name(&default_name)
                    .add_filter("BurrTools files", &["xmpuzzle", "xml"])
                    .save_file()
                    .await
                {
                    let name = handle.file_name();
                    match handle.write(&bytes).await {
                        Ok(()) => {
                            inbox
                                .lock()
                                .unwrap()
                                .push(FileEvent::BurrToolsExported { name });
                        }
                        Err(e) => {
                            inbox
                                .lock()
                                .unwrap()
                                .push(FileEvent::Error(format!("Failed to export {name}: {e}")));
                        }
                    }
                    ctx.request_repaint();
                }
            });
        }
    }

    pub fn save_exported_file(
        &self,
        ctx: &egui::Context,
        default_name: String,
        filter_name: &'static str,
        extensions: &'static [&'static str],
        bytes: Vec<u8>,
    ) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let inbox = self.inbox.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name(&default_name)
                    .add_filter(filter_name, extensions)
                    .save_file()
                {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| path.display().to_string());
                    match std::fs::write(&path, &bytes) {
                        Ok(()) => {
                            inbox.lock().unwrap().push(FileEvent::Exported { name });
                        }
                        Err(e) => {
                            inbox
                                .lock()
                                .unwrap()
                                .push(FileEvent::Error(format!("Failed to export {name}: {e}")));
                        }
                    }
                    ctx.request_repaint();
                }
            });
        }

        #[cfg(target_arch = "wasm32")]
        {
            let inbox = self.inbox.clone();
            let ctx = ctx.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if let Some(handle) = rfd::AsyncFileDialog::new()
                    .set_file_name(&default_name)
                    .add_filter(filter_name, extensions)
                    .save_file()
                    .await
                {
                    let name = handle.file_name();
                    match handle.write(&bytes).await {
                        Ok(()) => {
                            inbox.lock().unwrap().push(FileEvent::Exported { name });
                        }
                        Err(e) => {
                            inbox
                                .lock()
                                .unwrap()
                                .push(FileEvent::Error(format!("Failed to export {name}: {e}")));
                        }
                    }
                    ctx.request_repaint();
                }
            });
        }
    }
}
