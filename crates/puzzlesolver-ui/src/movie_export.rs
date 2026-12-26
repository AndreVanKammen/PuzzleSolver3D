#[cfg(not(target_arch = "wasm32"))]
use std::io::Write;
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::process::{Child, ChildStdin, Command, Stdio};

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
pub struct ActiveMovieExport {
    pub settings: MovieExportSettings,
    pub output_path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub duration: f32,
    pub current_frame: usize,
    pub total_frames: usize,
    writer: ExportWriter,
}

#[cfg(not(target_arch = "wasm32"))]
impl ActiveMovieExport {
    pub fn start(
        settings: MovieExportSettings,
        output_path: PathBuf,
        duration: f32,
    ) -> Result<Self, String> {
        let (width, height) = settings.clamped_dims();
        let total_frames = settings.total_frames(duration);

        let writer = if matches!(settings.format, ExportFormat::PngSequence) {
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
            ExportWriter::PngDir { dir, stem }
        } else {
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

            match settings.format {
                ExportFormat::Mp4H264 => {
                    cmd.args([
                        "-c:v",
                        "libx264",
                        "-preset",
                        "medium",
                        "-crf",
                        settings.quality.h264_crf(),
                        "-pix_fmt",
                        "yuv420p",
                        "-movflags",
                        "+faststart",
                    ]);
                }
                ExportFormat::WebmVp9 => {
                    cmd.args([
                        "-c:v",
                        "libvpx-vp9",
                        "-crf",
                        settings.quality.vp9_crf(),
                        "-b:v",
                        "0",
                        "-pix_fmt",
                        "yuv420p",
                    ]);
                }
                ExportFormat::Gif => {
                    cmd.args([
                        "-vf",
                        "split[s0][s1];[s0]palettegen=max_colors=128[p];[s1][p]paletteuse=dither=bayer",
                    ]);
                }
                ExportFormat::PngSequence => unreachable!(),
            }

            cmd.arg(&output_path)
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
            ExportWriter::Ffmpeg {
                child,
                stdin: Some(stdin),
            }
        };

        Ok(Self {
            settings,
            output_path,
            width,
            height,
            duration,
            current_frame: 0,
            total_frames,
            writer,
        })
    }

    pub fn current_time(&self) -> f32 {
        if self.total_frames <= 1 {
            0.0
        } else {
            (self.current_frame as f32 / self.settings.fps.max(1) as f32).min(self.duration)
        }
    }

    pub fn write_frame(&mut self, rgba: &[u8]) -> Result<(), String> {
        match &mut self.writer {
            ExportWriter::Ffmpeg { stdin, .. } => {
                if let Some(pipe) = stdin.as_mut() {
                    pipe.write_all(rgba)
                        .map_err(|e| format!("ffmpeg write failed: {e}"))?;
                }
            }
            ExportWriter::PngDir { dir, stem } => {
                let frame_path = dir.join(format!("{stem}_{:05}.png", self.current_frame + 1));
                let file = std::fs::File::create(&frame_path)
                    .map_err(|e| format!("Failed to create {}: {e}", frame_path.display()))?;
                let buf = std::io::BufWriter::new(file);
                let mut encoder = png::Encoder::new(buf, self.width, self.height);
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
        self.current_frame += 1;
        Ok(())
    }

    pub fn is_finished(&self) -> bool {
        self.current_frame >= self.total_frames
    }

    pub fn finish(mut self) -> Result<String, String> {
        match &mut self.writer {
            ExportWriter::Ffmpeg { child, stdin } => {
                drop(stdin.take());
                let status = child
                    .wait()
                    .map_err(|e| format!("ffmpeg wait failed: {e}"))?;
                if !status.success() {
                    return Err(format!("ffmpeg exited with status {status}"));
                }
                Ok(format!(
                    "Exported {} ({} frames) to {}",
                    self.settings.format.label(),
                    self.current_frame,
                    self.output_path.display()
                ))
            }
            ExportWriter::PngDir { dir, stem } => Ok(format!(
                "Exported {} PNG frames ({stem}_00001.png…) to {}",
                self.current_frame,
                dir.display()
            )),
        }
    }

    pub fn cancel(mut self) {
        if let ExportWriter::Ffmpeg { child, stdin } = &mut self.writer {
            drop(stdin.take());
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
