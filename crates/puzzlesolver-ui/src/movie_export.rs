#[cfg(not(target_arch = "wasm32"))]
use std::io::Write;
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::process::{Child, ChildStdin, Command, Stdio};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::{self, SyncSender};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::thread::JoinHandle;

#[cfg(not(target_arch = "wasm32"))]
use eframe::egui;
#[cfg(not(target_arch = "wasm32"))]
use puzzlesolver_core::Puzzle;

#[cfg(not(target_arch = "wasm32"))]
use crate::movie::{composite_movie_overlays_rgba, MovieTimeline};
#[cfg(not(target_arch = "wasm32"))]
use crate::renderer_3d::{OrbitCamera, SharedRenderer, VoxelRenderOptions};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExportFormat {
    #[default]
    Mp4H264,
    WebmVp9,
    Gif,
    PngSequence,
}

impl ExportFormat {
    pub const ALL: [ExportFormat; 4] = [
        ExportFormat::Mp4H264,
        ExportFormat::WebmVp9,
        ExportFormat::Gif,
        ExportFormat::PngSequence,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ExportFormat::Mp4H264 => "MP4 (H.264)",
            ExportFormat::WebmVp9 => "WebM (VP9)",
            ExportFormat::Gif => "Animated GIF",
            ExportFormat::PngSequence => "PNG Sequence",
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Mp4H264 => "mp4",
            ExportFormat::WebmVp9 => "webm",
            ExportFormat::Gif => "gif",
            ExportFormat::PngSequence => "png",
        }
    }

    pub fn uses_ffmpeg(self) -> bool {
        !matches!(self, ExportFormat::PngSequence)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResolutionPreset {
    Hd720,
    #[default]
    FullHd1080,
    Qhd1440,
    Uhd4k,
    Square1080,
    Vertical1080,
    Custom,
}

impl ResolutionPreset {
    pub const ALL: [ResolutionPreset; 7] = [
        ResolutionPreset::Hd720,
        ResolutionPreset::FullHd1080,
        ResolutionPreset::Qhd1440,
        ResolutionPreset::Uhd4k,
        ResolutionPreset::Square1080,
        ResolutionPreset::Vertical1080,
        ResolutionPreset::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ResolutionPreset::Hd720 => "HD (1280×720)",
            ResolutionPreset::FullHd1080 => "Full HD (1920×1080)",
            ResolutionPreset::Qhd1440 => "QHD (2560×1440)",
            ResolutionPreset::Uhd4k => "4K UHD (3840×2160)",
            ResolutionPreset::Square1080 => "Square (1080×1080)",
            ResolutionPreset::Vertical1080 => "Vertical 9:16 (1080×1920)",
            ResolutionPreset::Custom => "Custom",
        }
    }

    pub fn dims(self) -> Option<(u32, u32)> {
        match self {
            ResolutionPreset::Hd720 => Some((1280, 720)),
            ResolutionPreset::FullHd1080 => Some((1920, 1080)),
            ResolutionPreset::Qhd1440 => Some((2560, 1440)),
            ResolutionPreset::Uhd4k => Some((3840, 2160)),
            ResolutionPreset::Square1080 => Some((1080, 1080)),
            ResolutionPreset::Vertical1080 => Some((1080, 1920)),
            ResolutionPreset::Custom => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExportQuality {
    Low,
    Medium,
    #[default]
    High,
    Lossless,
}

impl ExportQuality {
    pub const ALL: [ExportQuality; 4] = [
        ExportQuality::Low,
        ExportQuality::Medium,
        ExportQuality::High,
        ExportQuality::Lossless,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ExportQuality::Low => "Low",
            ExportQuality::Medium => "Medium",
            ExportQuality::High => "High",
            ExportQuality::Lossless => "Lossless",
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn h264_crf(self) -> &'static str {
        match self {
            ExportQuality::Low => "28",
            ExportQuality::Medium => "23",
            ExportQuality::High => "18",
            ExportQuality::Lossless => "0",
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn vp9_crf(self) -> &'static str {
        match self {
            ExportQuality::Low => "38",
            ExportQuality::Medium => "31",
            ExportQuality::High => "22",
            ExportQuality::Lossless => "0",
        }
    }
}

#[derive(Debug, Clone)]
pub struct MovieExportSettings {
    pub format: ExportFormat,
    pub preset: ResolutionPreset,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub quality: ExportQuality,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub use_hw_accel: bool,
}

impl Default for MovieExportSettings {
    fn default() -> Self {
        Self {
            format: ExportFormat::Mp4H264,
            preset: ResolutionPreset::FullHd1080,
            width: 1920,
            height: 1080,
            fps: 30,
            quality: ExportQuality::High,
            use_hw_accel: true,
        }
    }
}

impl MovieExportSettings {
    pub fn apply_preset(&mut self, preset: ResolutionPreset) {
        self.preset = preset;
        if let Some((w, h)) = preset.dims() {
            self.width = w;
            self.height = h;
        }
    }

    /// Ensure dimensions are even (required by YUV420p H.264/VP9 encoders) and clamped safely.
    pub fn clamped_dims(&self) -> (u32, u32) {
        let mut w = self.width.clamp(64, 4096);
        let mut h = self.height.clamp(64, 4096);
        if self.format.uses_ffmpeg() && !matches!(self.format, ExportFormat::Gif) {
            w = (w / 2) * 2;
            h = (h / 2) * 2;
        }
        (w, h)
    }

    pub fn total_frames(&self, duration_secs: f32) -> usize {
        ((duration_secs.max(0.1) * self.fps.max(1) as f32).ceil() as usize).max(1)
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn ffmpeg_available() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(target_arch = "wasm32")]
pub fn ffmpeg_available() -> bool {
    false
}

/// Detect the best available hardware-accelerated H.264 encoder supported by `ffmpeg`.
#[cfg(not(target_arch = "wasm32"))]
pub fn detect_hw_h264_encoder() -> Option<&'static str> {
    static DETECTED: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();
    *DETECTED.get_or_init(|| {
        let out = Command::new("ffmpeg")
            .args(["-hide_banner", "-encoders"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let listing = String::from_utf8_lossy(&out.stdout);
        for candidate in [
            "h264_nvenc",
            "h264_videotoolbox",
            "h264_qsv",
            "h264_vaapi",
            "h264_amf",
        ] {
            if !listing.contains(candidate) {
                continue;
            }
            if candidate == "h264_vaapi" && !Path::new("/dev/dri/renderD128").exists() {
                continue;
            }
            return Some(candidate);
        }
        None
    })
}

#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
pub fn detect_hw_h264_encoder() -> Option<&'static str> {
    None
}

/// Number of rendered RGBA frames buffered between the render thread and encoder thread.
#[cfg(not(target_arch = "wasm32"))]
const FRAME_QUEUE_DEPTH: usize = 4;

/// Immutable snapshot of movie/puzzle state cloned once when an export starts so the
/// background render thread never contends with the UI thread.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
pub struct ExportJobSnapshot {
    pub movie: MovieTimeline,
    pub puzzle: Puzzle,
    pub base_camera: OrbitCamera,
    pub base_render_options: VoxelRenderOptions,
    pub selected_solution: usize,
    pub dark_mode: bool,
    pub egui_ctx: egui::Context,
}

#[cfg(not(target_arch = "wasm32"))]
enum ExportWriter {
    Ffmpeg {
        child: Child,
        stdin: Option<ChildStdin>,
    },
    PngDir {
        dir: PathBuf,
        stem: String,
    },
}

#[cfg(not(target_arch = "wasm32"))]
impl ExportWriter {
    fn spawn(
        settings: &MovieExportSettings,
        output_path: &Path,
        width: u32,
        height: u32,
    ) -> Result<(Self, String), String> {
        if matches!(settings.format, ExportFormat::PngSequence) {
            let dir = output_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."));
            let stem = output_path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "movie".to_string());
            std::fs::create_dir_all(&dir)
                .map_err(|e| format!("Failed to create output folder: {e}"))?;
            return Ok((ExportWriter::PngDir { dir, stem }, "PNG".to_string()));
        }

        let mut cmd = Command::new("ffmpeg");
        cmd.arg("-y")
            .arg("-f")
            .arg("rawvideo")
            .arg("-pixel_format")
            .arg("rgba")
            .arg("-video_size")
            .arg(format!("{width}x{height}"))
            .arg("-framerate")
            .arg(settings.fps.to_string())
            .arg("-i")
            .arg("pipe:0");

        let encoder_name: String;
        match settings.format {
            ExportFormat::Mp4H264 => {
                let hw_enc = if settings.use_hw_accel {
                    detect_hw_h264_encoder()
                } else {
                    None
                };
                match hw_enc {
                    Some("h264_nvenc") => {
                        encoder_name = "h264_nvenc".to_string();
                        let cq = match settings.quality {
                            ExportQuality::Low => "30",
                            ExportQuality::Medium => "24",
                            ExportQuality::High => "19",
                            ExportQuality::Lossless => "0",
                        };
                        cmd.args([
                            "-c:v",
                            "h264_nvenc",
                            "-preset",
                            "p4",
                            "-rc",
                            "vbr",
                            "-cq",
                            cq,
                            "-pix_fmt",
                            "yuv420p",
                            "-movflags",
                            "+faststart",
                        ]);
                    }
                    Some("h264_videotoolbox") => {
                        encoder_name = "h264_videotoolbox".to_string();
                        let qv = match settings.quality {
                            ExportQuality::Low => "45",
                            ExportQuality::Medium => "60",
                            ExportQuality::High => "75",
                            ExportQuality::Lossless => "95",
                        };
                        cmd.args([
                            "-c:v",
                            "h264_videotoolbox",
                            "-q:v",
                            qv,
                            "-pix_fmt",
                            "yuv420p",
                            "-movflags",
                            "+faststart",
                        ]);
                    }
                    Some("h264_qsv") => {
                        encoder_name = "h264_qsv".to_string();
                        let gq = match settings.quality {
                            ExportQuality::Low => "30",
                            ExportQuality::Medium => "24",
                            ExportQuality::High => "19",
                            ExportQuality::Lossless => "1",
                        };
                        cmd.args([
                            "-c:v",
                            "h264_qsv",
                            "-global_quality",
                            gq,
                            "-pix_fmt",
                            "nv12",
                            "-movflags",
                            "+faststart",
                        ]);
                    }
                    Some("h264_vaapi") => {
                        encoder_name = "h264_vaapi".to_string();
                        let qp = match settings.quality {
                            ExportQuality::Low => "30",
                            ExportQuality::Medium => "24",
                            ExportQuality::High => "19",
                            ExportQuality::Lossless => "1",
                        };
                        cmd.args([
                            "-vaapi_device",
                            "/dev/dri/renderD128",
                            "-vf",
                            "format=nv12,hwupload",
                            "-c:v",
                            "h264_vaapi",
                            "-qp",
                            qp,
                            "-movflags",
                            "+faststart",
                        ]);
                    }
                    Some("h264_amf") => {
                        encoder_name = "h264_amf".to_string();
                        let qp = match settings.quality {
                            ExportQuality::Low => "30",
                            ExportQuality::Medium => "24",
                            ExportQuality::High => "19",
                            ExportQuality::Lossless => "1",
                        };
                        cmd.args([
                            "-c:v",
                            "h264_amf",
                            "-rc",
                            "cqp",
                            "-qp_i",
                            qp,
                            "-qp_p",
                            qp,
                            "-pix_fmt",
                            "yuv420p",
                            "-movflags",
                            "+faststart",
                        ]);
                    }
                    _ => {
                        encoder_name = "libx264".to_string();
                        cmd.args([
                            "-c:v",
                            "libx264",
                            "-preset",
                            "fast",
                            "-crf",
                            settings.quality.h264_crf(),
                            "-pix_fmt",
                            "yuv420p",
                            "-movflags",
                            "+faststart",
                        ]);
                    }
                }
            }
            ExportFormat::WebmVp9 => {
                encoder_name = "libvpx-vp9".to_string();
                cmd.args([
                    "-c:v",
                    "libvpx-vp9",
                    "-row-mt",
                    "1",
                    "-cpu-used",
                    "4",
                    "-crf",
                    settings.quality.vp9_crf(),
                    "-b:v",
                    "0",
                    "-pix_fmt",
                    "yuv420p",
                ]);
            }
            ExportFormat::Gif => {
                encoder_name = "gif".to_string();
                cmd.args([
                    "-vf",
                    "split[s0][s1];[s0]palettegen=max_colors=128[p];[s1][p]paletteuse=dither=bayer",
                ]);
            }
            ExportFormat::PngSequence => unreachable!(),
        }

        cmd.arg(output_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to start ffmpeg: {e}"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "Failed to open ffmpeg stdin".to_string())?;
        Ok((
            ExportWriter::Ffmpeg {
                child,
                stdin: Some(stdin),
            },
            encoder_name,
        ))
    }

    fn write_frame(&mut self, frame_idx: usize, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
        match self {
            ExportWriter::Ffmpeg { stdin, .. } => {
                if let Some(pipe) = stdin.as_mut() {
                    pipe.write_all(rgba)
                        .map_err(|e| format!("ffmpeg write failed: {e}"))?;
                }
            }
            ExportWriter::PngDir { dir, stem } => {
                let frame_path = dir.join(format!("{stem}_{:05}.png", frame_idx + 1));
                let file = std::fs::File::create(&frame_path)
                    .map_err(|e| format!("Failed to create {}: {e}", frame_path.display()))?;
                let buf = std::io::BufWriter::new(file);
                let mut encoder = png::Encoder::new(buf, width, height);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                let mut writer = encoder
                    .write_header()
                    .map_err(|e| format!("PNG header error: {e}"))?;
                writer
                    .write_image_data(rgba)
                    .map_err(|e| format!("PNG write error: {e}"))?;
            }
        }
        Ok(())
    }

    fn finish(
        mut self,
        format: ExportFormat,
        encoder_name: &str,
        encoded_frames: usize,
        output_path: &Path,
    ) -> Result<String, String> {
        match &mut self {
            ExportWriter::Ffmpeg { child, stdin } => {
                drop(stdin.take());
                let status = child
                    .wait()
                    .map_err(|e| format!("ffmpeg wait failed: {e}"))?;
                if !status.success() {
                    return Err(format!("ffmpeg exited with status {status}"));
                }
                Ok(format!(
                    "Exported {} ({encoder_name}, {encoded_frames} frames) to {}",
                    format.label(),
                    output_path.display()
                ))
            }
            ExportWriter::PngDir { dir, stem } => Ok(format!(
                "Exported {encoded_frames} PNG frames ({stem}_00001.png…) to {}",
                dir.display()
            )),
        }
    }

    fn cancel(mut self) {
        if let ExportWriter::Ffmpeg { child, stdin } = &mut self {
            drop(stdin.take());
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(target_os = "linux")]
struct HeadlessGlGuard {
    _ctx: glutin::context::PossiblyCurrentContext,
    _pbuffer: Option<glutin::surface::Surface<glutin::surface::PbufferSurface>>,
    _display: glutin::api::egl::display::Display,
}

#[cfg(target_os = "linux")]
fn create_headless_gl_context() -> Result<(Arc<eframe::glow::Context>, HeadlessGlGuard), String> {
    use glutin::api::egl::device::Device;
    use glutin::api::egl::display::Display as EglDisplay;
    use glutin::config::{Api, ConfigSurfaceTypes, ConfigTemplateBuilder};
    use glutin::context::{ContextApi, ContextAttributesBuilder, Version};
    use glutin::prelude::*;
    use glutin::surface::SurfaceAttributesBuilder;
    use std::ffi::CString;
    use std::num::NonZeroU32;

    let mut devices: Vec<_> = Device::query_devices()
        .map_err(|e| format!("EGL query_devices failed: {e}"))?
        .collect();
    // Prefer hardware GPU devices over software rasterizers (llvmpipe / swrast).
    devices.sort_by_key(|d| {
        let name = d.name().unwrap_or("").to_ascii_lowercase();
        usize::from(name.contains("llvmpipe") || name.contains("swrast") || name.contains("software"))
    });

    let mut last_err = "No usable EGL device found".to_string();
    for device in devices {
        let display = match unsafe { EglDisplay::with_device(&device, None) } {
            Ok(d) => d,
            Err(e) => {
                last_err = format!("EGL with_device failed: {e}");
                continue;
            }
        };
        // EGL device platforms (including NVIDIA) expose PBUFFER / surfaceless configs, NOT WINDOW.
        let config = [
            ConfigTemplateBuilder::new()
                .with_api(Api::OPENGL)
                .with_surface_type(ConfigSurfaceTypes::PBUFFER)
                .with_depth_size(24)
                .build(),
            ConfigTemplateBuilder::new()
                .with_api(Api::OPENGL)
                .with_surface_type(ConfigSurfaceTypes::PBUFFER)
                .build(),
            ConfigTemplateBuilder::new()
                .with_api(Api::OPENGL)
                .with_surface_type(ConfigSurfaceTypes::empty())
                .build(),
        ]
        .into_iter()
        .find_map(|tmpl| unsafe { display.find_configs(tmpl) }.ok().and_then(|mut it| it.next()));

        let Some(config) = config else {
            last_err = "No matching EGL OpenGL config".to_string();
            continue;
        };
        let ctx_attrs = ContextAttributesBuilder::new()
            .with_context_api(ContextApi::OpenGl(Some(Version::new(3, 3))))
            .build(None);
        let not_current = match unsafe { display.create_context(&config, &ctx_attrs) } {
            Ok(c) => c,
            Err(_) => {
                let fallback_attrs = ContextAttributesBuilder::new()
                    .with_context_api(ContextApi::OpenGl(None))
                    .build(None);
                match unsafe { display.create_context(&config, &fallback_attrs) } {
                    Ok(c) => c,
                    Err(e) => {
                        last_err = format!("EGL create_context failed: {e}");
                        continue;
                    }
                }
            }
        };

        // Try surfaceless first; if the driver requires a surface, bind a tiny 1x1 pbuffer.
        let (current, pbuffer) = match not_current.make_current_surfaceless() {
            Ok(c) => (glutin::context::PossiblyCurrentContext::Egl(c), None),
            Err(_) => {
                // Recreate not-current context and bind to a 1x1 PbufferSurface.
                let nc2 = match unsafe { display.create_context(&config, &ctx_attrs) } {
                    Ok(c) => c,
                    Err(e) => {
                        last_err = format!("EGL create_context (pbuffer) failed: {e}");
                        continue;
                    }
                };
                let pb_attrs = SurfaceAttributesBuilder::<glutin::surface::PbufferSurface>::new()
                    .build(NonZeroU32::new(1).unwrap(), NonZeroU32::new(1).unwrap());
                let pb = match unsafe { display.create_pbuffer_surface(&config, &pb_attrs) } {
                    Ok(s) => glutin::surface::Surface::Egl(s),
                    Err(e) => {
                        last_err = format!("EGL create_pbuffer_surface failed: {e}");
                        continue;
                    }
                };
                let glutin::surface::Surface::Egl(ref pb_egl) = pb else {
                    unreachable!();
                };
                match nc2.make_current(pb_egl) {
                    Ok(c) => (glutin::context::PossiblyCurrentContext::Egl(c), Some(pb)),
                    Err(e) => {
                        last_err = format!("EGL make_current (pbuffer) failed: {e}");
                        continue;
                    }
                }
            }
        };

        let gl = unsafe {
            eframe::glow::Context::from_loader_function(|s| {
                if let Ok(c) = CString::new(s) {
                    display.get_proc_address(&c) as *const _
                } else {
                    std::ptr::null()
                }
            })
        };
        return Ok((
            Arc::new(gl),
            HeadlessGlGuard {
                _ctx: current,
                _pbuffer: pbuffer,
                _display: display,
            },
        ));
    }
    Err(last_err)
}

#[cfg(not(target_os = "linux"))]
#[cfg(not(target_arch = "wasm32"))]
struct HeadlessGlGuard;

#[cfg(not(target_os = "linux"))]
#[cfg(not(target_arch = "wasm32"))]
fn create_headless_gl_context() -> Result<(Arc<eframe::glow::Context>, HeadlessGlGuard), String> {
    Err("Headless EGL context is only implemented on Linux".to_string())
}

#[cfg(not(target_arch = "wasm32"))]
pub struct ActiveMovieExport {
    pub settings: MovieExportSettings,
    pub width: u32,
    pub height: u32,
    pub duration: f32,
    pub total_frames: usize,
    pub encoder_name: String,
    rendered_counter: Arc<AtomicUsize>,
    encoded_counter: Arc<AtomicUsize>,
    cancel_flag: Arc<AtomicBool>,
    result_slot: Arc<Mutex<Option<Result<String, String>>>>,
    /// `Some(tx)` only when falling back to UI-thread rendering; `None` when the dedicated
    /// headless render thread is running independently of the UI thread.
    ui_frame_tx: Option<SyncSender<Vec<u8>>>,
    ui_next_frame: usize,
    render_thread: Option<JoinHandle<()>>,
    encoder_thread: Option<JoinHandle<()>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl ActiveMovieExport {
    pub fn start(
        settings: MovieExportSettings,
        output_path: PathBuf,
        duration: f32,
        snapshot: ExportJobSnapshot,
    ) -> Result<Self, String> {
        let (width, height) = settings.clamped_dims();
        let total_frames = settings.total_frames(duration);
        let writer = ExportWriter::spawn(&settings, &output_path, width, height)?;
        let (mut writer, encoder_name) = writer;

        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(FRAME_QUEUE_DEPTH);
        let rendered_counter = Arc::new(AtomicUsize::new(0));
        let encoded_counter = Arc::new(AtomicUsize::new(0));
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let result_slot: Arc<Mutex<Option<Result<String, String>>>> = Arc::new(Mutex::new(None));

        // Thread 2: dedicated Encoder Thread (consumes frames from the 4-frame bounded channel).
        let enc_cancel = Arc::clone(&cancel_flag);
        let enc_counter = Arc::clone(&encoded_counter);
        let enc_result = Arc::clone(&result_slot);
        let enc_ctx = snapshot.egui_ctx.clone();
        let enc_format = settings.format;
        let enc_name = encoder_name.clone();
        let enc_path = output_path.clone();

        let encoder_thread = std::thread::Builder::new()
            .name("movie-encoder".to_string())
            .spawn(move || {
                let mut encoded = 0usize;
                let mut write_err: Option<String> = None;
                while let Ok(rgba) = rx.recv() {
                    if enc_cancel.load(Ordering::Relaxed) {
                        writer.cancel();
                        enc_ctx.request_repaint();
                        return;
                    }
                    if let Err(err) = writer.write_frame(encoded, width, height, &rgba) {
                        write_err = Some(err);
                        enc_cancel.store(true, Ordering::Relaxed);
                        break;
                    }
                    encoded += 1;
                    enc_counter.store(encoded, Ordering::Relaxed);
                    enc_ctx.request_repaint();
                }

                let outcome = if enc_cancel.load(Ordering::Relaxed) {
                    writer.cancel();
                    if let Some(err) = write_err {
                        Err(err)
                    } else {
                        Err("Export cancelled".to_string())
                    }
                } else {
                    writer.finish(enc_format, &enc_name, encoded, &enc_path)
                };
                if let Ok(mut slot) = enc_result.lock() {
                    *slot = Some(outcome);
                }
                enc_ctx.request_repaint();
            })
            .map_err(|e| format!("Failed to spawn encoder thread: {e}"))?;

        // Thread 1: attempt to spawn a dedicated headless GL Render Thread so export runs
        // at full speed even when the window is on another virtual desktop or minimized.
        let (gl_ready_tx, gl_ready_rx) = mpsc::channel::<Result<(), String>>();
        let ren_cancel = Arc::clone(&cancel_flag);
        let ren_counter = Arc::clone(&rendered_counter);
        let ren_tx = tx.clone();
        let fps = settings.fps.max(1) as f32;

        let render_thread = std::thread::Builder::new()
            .name("movie-renderer".to_string())
            .spawn(move || {
                let (gl, _guard) = match create_headless_gl_context() {
                    Ok(ok) => {
                        let _ = gl_ready_tx.send(Ok(()));
                        ok
                    }
                    Err(err) => {
                        let _ = gl_ready_tx.send(Err(err));
                        return;
                    }
                };
                let renderer = SharedRenderer::new(&gl);
                let mut movie = snapshot.movie;
                let puzzle = snapshot.puzzle;
                let base_opts = snapshot.base_render_options;
                let selected_sol = snapshot.selected_solution;
                let dark_mode = snapshot.dark_mode;
                let egui_ctx = snapshot.egui_ctx;

                for frame_idx in 0..total_frames {
                    if ren_cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let t = if total_frames <= 1 {
                        0.0
                    } else {
                        (frame_idx as f32 / fps).min(duration)
                    };
                    movie.playhead = t;
                    let mut cam_snap = snapshot.base_camera.clone();
                    movie.apply_camera_to(&mut cam_snap);
                    let (scene, max_step) = crate::app::build_movie_export_scene(
                        &puzzle,
                        &movie,
                        &base_opts,
                        selected_sol,
                        dark_mode,
                    );
                    let hide_badge = scene.piece_grid.is_some() || movie.step_clips.is_empty();
                    let mut rgba =
                        renderer.render_offscreen_rgba(&gl, width, height, &scene, &cam_snap);
                    let cur_step = movie.evaluate_step(t);
                    composite_movie_overlays_rgba(
                        &egui_ctx,
                        &mut rgba,
                        width,
                        height,
                        &movie,
                        cur_step,
                        max_step,
                        hide_badge,
                    );
                    ren_counter.store(frame_idx + 1, Ordering::Relaxed);
                    if ren_tx.send(rgba).is_err() {
                        break;
                    }
                    egui_ctx.request_repaint();
                }
                drop(ren_tx);
            })
            .ok();

        let headless_ok = match (render_thread.is_some(), gl_ready_rx.recv()) {
            (true, Ok(Ok(()))) => true,
            _ => false,
        };

        let (render_thread, ui_frame_tx) = if headless_ok {
            drop(tx);
            (render_thread, None)
        } else {
            if let Some(h) = render_thread {
                let _ = h.join();
            }
            (None, Some(tx))
        };

        Ok(Self {
            settings,
            width,
            height,
            duration,
            total_frames,
            encoder_name,
            rendered_counter,
            encoded_counter,
            cancel_flag,
            result_slot,
            ui_frame_tx,
            ui_next_frame: 0,
            render_thread,
            encoder_thread: Some(encoder_thread),
        })
    }

    pub fn is_background(&self) -> bool {
        self.ui_frame_tx.is_none()
    }

    pub fn rendered_frame(&self) -> usize {
        self.rendered_counter.load(Ordering::Relaxed)
    }

    pub fn encoded_frame(&self) -> usize {
        self.encoded_counter.load(Ordering::Relaxed)
    }

    pub fn current_time(&self) -> f32 {
        if self.total_frames <= 1 {
            0.0
        } else {
            (self.ui_next_frame as f32 / self.settings.fps.max(1) as f32).min(self.duration)
        }
    }

    /// Submit one UI-rendered frame into the encoder thread (used only in non-headless fallback mode).
    pub fn push_ui_frame(&mut self, rgba: Vec<u8>) -> Result<(), String> {
        let Some(ref tx) = self.ui_frame_tx else {
            return Ok(());
        };
        tx.send(rgba)
            .map_err(|_| "Movie encoder thread stopped unexpectedly".to_string())?;
        self.ui_next_frame += 1;
        self.rendered_counter
            .store(self.ui_next_frame, Ordering::Relaxed);
        if self.ui_next_frame >= self.total_frames {
            self.ui_frame_tx.take();
        }
        Ok(())
    }

    pub fn poll_finished(&self) -> Option<Result<String, String>> {
        self.result_slot.lock().ok().and_then(|mut s| s.take())
    }

    pub fn cancel(mut self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
        self.ui_frame_tx.take();
        if let Some(h) = self.render_thread.take() {
            let _ = h.join();
        }
        if let Some(h) = self.encoder_thread.take() {
            let _ = h.join();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for ActiveMovieExport {
    fn drop(&mut self) {
        self.ui_frame_tx.take();
        if let Some(h) = self.render_thread.take() {
            let _ = h.join();
        }
        if let Some(h) = self.encoder_thread.take() {
            let _ = h.join();
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn headless_gl_context_initializes() {
        let res = create_headless_gl_context();
        match res {
            Ok((gl, _guard)) => {
                let ver = unsafe {
                    use eframe::glow::HasContext;
                    gl.get_parameter_string(eframe::glow::VERSION)
                };
                println!("Headless GL OK: {ver}");
            }
            Err(err) => {
                panic!("Headless GL failed: {err}");
            }
        }
    }
}
