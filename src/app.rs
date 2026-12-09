use crate::idle_mode::{ColorPrecision, VideoRenderMode};
use crate::lyrics::LyricLine;
use crate::security::{read_file_limited, sanitize_display_text};
use crate::wallpaper::HomeWallpaper;
use dirs::audio_dir;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub struct DownloadJob {
    pub path: String,
    pub title: String,
    pub state: DownloadState,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum DownloadState {
    Queued,
    Downloading,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct PersistedSettings {
    lyrics_enabled: bool,
    live_sync_enabled: bool,
    pronunciations_enabled: bool,
    idle_video_enabled: bool,
    spectrum_visualizer_enabled: bool,
    spectrum_rgb: [u8; 3],
    idle_video_render_mode: String,
    color_precision: String,
    idle_video_fps: u16,
    hardware_acceleration_enabled: bool,
    autoplay_enabled: bool,
    discord_presence_enabled: bool,
}

impl Default for PersistedSettings {
    fn default() -> Self {
        Self {
            lyrics_enabled: true,
            live_sync_enabled: true,
            pronunciations_enabled: true,
            idle_video_enabled: true,
            spectrum_visualizer_enabled: true,
            spectrum_rgb: [35, 213, 127],
            idle_video_render_mode: "ascii_fast".to_string(),
            color_precision: "high".to_string(),
            idle_video_fps: 15,
            hardware_acceleration_enabled: false,
            autoplay_enabled: false,
            discord_presence_enabled: false,
        }
    }
}

pub struct App {
    pub input: String,
    pub results: Vec<(String, String)>,
    pub selected: usize,
    pub searching: bool,
    pub error: Option<String>,
    pub library: Vec<(String, String)>,
    library_paths: HashSet<String>,
    available_library_paths: HashSet<String>,
    pub show_library: bool,
    pub lyrics: Vec<LyricLine>,
    pub lyrics_message: String,
    pub lyrics_synced: bool,
    pub lyrics_active: Option<usize>,
    pub lyrics_scroll: u16,
    pub lyrics_enabled: bool,
    pub live_sync_enabled: bool,
    pub pronunciations_enabled: bool,
    pub idle_video_enabled: bool,
    pub spectrum_visualizer_enabled: bool,
    pub spectrum_rgb: [u8; 3],
    pub idle_video_render_mode: VideoRenderMode,
    pub color_precision: ColorPrecision,
    pub idle_video_fps: u16,
    pub hardware_acceleration_enabled: bool,
    pub autoplay_enabled: bool,
    pub discord_presence_enabled: bool,
    pub downloads: Vec<DownloadJob>,
    cancelled_downloads: HashSet<String>,
    pub home_wallpaper: Option<HomeWallpaper>,
}

impl App {
    pub fn new() -> Self {
        let settings = load_settings();
        let library = load_library();
        let library_paths = library.iter().map(|(_, path)| path.clone()).collect();
        let available_library_paths = library
            .iter()
            .filter(|(_, path)| std::path::Path::new(path).is_file())
            .map(|(_, path)| path.clone())
            .collect();
        Self {
            input: String::new(),
            results: Vec::new(),
            selected: 0,
            searching: false,
            error: None,
            library,
            library_paths,
            available_library_paths,
            show_library: false,
            lyrics: Vec::new(),
            lyrics_message: "Play a song to load lyrics.".to_string(),
            lyrics_synced: false,
            lyrics_active: None,
            lyrics_scroll: 0,
            lyrics_enabled: settings.lyrics_enabled,
            live_sync_enabled: settings.live_sync_enabled,
            pronunciations_enabled: settings.pronunciations_enabled,
            idle_video_enabled: settings.idle_video_enabled,
            spectrum_visualizer_enabled: settings.spectrum_visualizer_enabled,
            spectrum_rgb: settings.spectrum_rgb,
            idle_video_render_mode: match settings.idle_video_render_mode.as_str() {
                "ascii_detailed" => VideoRenderMode::AsciiDetailed,
                "color_pixels" => VideoRenderMode::ColorPixels,
                _ => VideoRenderMode::AsciiFast,
            },
            color_precision: match settings.color_precision.as_str() {
                "low" => ColorPrecision::Low,
                "medium" => ColorPrecision::Medium,
                _ => ColorPrecision::High,
            },
            idle_video_fps: match settings.idle_video_fps {
                0 | 15 | 24 | 30 | 60 => settings.idle_video_fps,
                _ => 15,
            },
            hardware_acceleration_enabled: settings.hardware_acceleration_enabled,
            autoplay_enabled: settings.autoplay_enabled,
            discord_presence_enabled: settings.discord_presence_enabled,
            downloads: Vec::new(),
            cancelled_downloads: HashSet::new(),
            home_wallpaper: HomeWallpaper::load(),
        }
    }

    pub fn is_library_path(&self, path: &str) -> bool {
        self.library_paths.contains(path)
    }

    pub fn is_library_file_available(&self, path: &str) -> bool {
        self.available_library_paths.contains(path)
    }

    pub fn add_library_track(&mut self, title: String, path: String) {
        let path = normalize_existing_path(path);
        self.library_paths.insert(path.clone());
        self.available_library_paths.insert(path.clone());
        if let Some(track) = self
            .library
            .iter_mut()
            .find(|(_, library_path)| library_path == &path)
        {
            *track = (title, path);
        } else {
            self.library.push((title, path));
        }
    }

    pub fn remove_library_track(&mut self, path: &str) -> std::io::Result<()> {
        let path = validated_library_media_path(path)?;
        let video_cache = validated_library_media_path(path.with_extension("crestvid"))?;
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        match std::fs::remove_file(video_cache) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        self.library
            .retain(|(_, library_path)| std::path::Path::new(library_path) != path);
        let path = path.to_string_lossy();
        self.library_paths.remove(path.as_ref());
        self.available_library_paths.remove(path.as_ref());
        Ok(())
    }

    pub fn start_download(&mut self, path: String, title: String) {
        self.downloads.push(DownloadJob {
            path,
            title,
            state: DownloadState::Downloading,
        });
    }

    pub fn start_queued_download(&mut self, path: String, title: String) {
        self.downloads.push(DownloadJob {
            path,
            title,
            state: DownloadState::Queued,
        });
    }

    pub fn mark_download_started(&mut self, path: &str) {
        if let Some(job) = self.downloads.iter_mut().find(|job| job.path == path) {
            job.state = DownloadState::Downloading;
        }
    }

    /// Remove a completed job and report whether cleanup cancelled it.
    pub fn finish_download(&mut self, path: &str) -> bool {
        self.downloads.retain(|job| job.path != path);
        self.cancelled_downloads.remove(path)
    }

    pub fn has_active_downloads(&self) -> bool {
        !self.downloads.is_empty()
    }

    pub fn is_downloading(&self, path: &str) -> bool {
        self.downloads.iter().any(|job| job.path == path)
    }

    pub fn cancel_active_downloads(&mut self) {
        self.cancelled_downloads
            .extend(self.downloads.iter().map(|job| job.path.clone()));
        self.downloads.clear();
    }

    /// Remove only files explicitly recorded in Crest Player's library index.
    pub fn delete_all_library_media(&mut self) -> Vec<String> {
        let paths: Vec<String> = self.library.iter().map(|(_, path)| path.clone()).collect();
        let mut errors = Vec::new();
        for path in paths {
            if let Err(error) = self.remove_library_track(&path) {
                errors.push(format!("{}: {error}", sanitize_display_text(&path)));
            }
        }
        errors
    }
}

fn normalize_existing_path(path: String) -> String {
    std::fs::canonicalize(&path)
        .map(|canonical| canonical.to_string_lossy().into_owned())
        .unwrap_or(path)
}

fn validated_library_media_path(
    path: impl AsRef<std::path::Path>,
) -> std::io::Result<std::path::PathBuf> {
    let root = audio_dir()
        .ok_or_else(|| std::io::Error::other("music directory is unavailable"))?
        .canonicalize()?;
    let candidate = path.as_ref();
    let parent = candidate.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "media path has no parent")
    })?;
    if parent.canonicalize()? != root {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "refusing to delete media outside the Music directory",
        ));
    }
    if candidate.exists() {
        let canonical = candidate.canonicalize()?;
        if canonical.parent() != Some(root.as_path()) || !canonical.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "refusing to delete an untrusted media path",
            ));
        }
    }
    Ok(candidate.to_path_buf())
}

fn settings_path() -> Option<std::path::PathBuf> {
    dirs::config_dir().map(|directory| directory.join("crest-player/settings.json"))
}

fn load_settings() -> PersistedSettings {
    settings_path()
        .and_then(|path| read_file_limited(path, 1024 * 1024).ok())
        .and_then(|contents| serde_json::from_slice(&contents).ok())
        .unwrap_or_default()
}

pub fn save_settings(app: &App) {
    let Some(path) = settings_path() else { return };
    let settings = PersistedSettings {
        lyrics_enabled: app.lyrics_enabled,
        live_sync_enabled: app.live_sync_enabled,
        pronunciations_enabled: app.pronunciations_enabled,
        idle_video_enabled: app.idle_video_enabled,
        spectrum_visualizer_enabled: app.spectrum_visualizer_enabled,
        spectrum_rgb: app.spectrum_rgb,
        idle_video_render_mode: match app.idle_video_render_mode {
            VideoRenderMode::AsciiFast => "ascii_fast",
            VideoRenderMode::AsciiDetailed => "ascii_detailed",
            VideoRenderMode::ColorPixels => "color_pixels",
        }
        .to_string(),
        color_precision: match app.color_precision {
            ColorPrecision::Low => "low",
            ColorPrecision::Medium => "medium",
            ColorPrecision::High => "high",
        }
        .to_string(),
        idle_video_fps: app.idle_video_fps,
        hardware_acceleration_enabled: app.hardware_acceleration_enabled,
        autoplay_enabled: app.autoplay_enabled,
        discord_presence_enabled: app.discord_presence_enabled,
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(&settings) {
        let _ = std::fs::write(path, json);
    }
}

pub fn save_library(library: &[(String, String)]) {
    if let Some(dir) = audio_dir() {
        let path = dir.join("ytmusic_library.csv");
        let _ = std::fs::write(
            path,
            library
                .iter()
                .map(|(t, p)| format!("{}|{}\n", sanitize_display_text(t).replace('|', "_"), p))
                .collect::<String>(),
        );
    }
}

pub fn load_library() -> Vec<(String, String)> {
    if let Some(dir) = audio_dir() {
        let path = dir.join("ytmusic_library.csv");
        if let Ok(data) = read_file_limited(path, 16 * 1024 * 1024) {
            return String::from_utf8_lossy(&data)
                .lines()
                .filter_map(|l| {
                    l.split_once('|').map(|(t, p)| {
                        (
                            sanitize_display_text(t),
                            normalize_existing_path(p.to_string()),
                        )
                    })
                })
                .collect();
        }
    }
    Vec::new()
}
