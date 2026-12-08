//! Shared Tauri IPC DTOs for Grimcut.

use serde::{Deserialize, Serialize};

pub(crate) const MIN_SPAN: f64 = 0.005;

pub(crate) fn even_dim(n: i32, fallback: i32) -> i32 {
    let v = if n > 1 { n } else { fallback };
    v - (v % 2)
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct MediaInfoDto {
    pub path: String,
    pub duration: f64,
    pub container: Option<String>,
    pub video_codec: Option<String>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub audio_codec: Option<String>,
    pub frame_rate: Option<f64>,
    pub has_audio: bool,
    pub keyframe_times: Vec<f64>,
    #[serde(default)]
    pub subtitles: Vec<SubtitleTrackDto>,
    #[serde(default)]
    pub audio_tracks: Vec<AudioTrackDto>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AudioTrackDto {
    /// Absolute stream index in the file (what `-map 0:N` takes).
    pub index: i32,
    pub codec: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub channels: Option<i32>,
    pub default: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleTrackDto {
    pub index: i32,
    pub codec: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub text: bool,
    pub sidecar: Option<String>,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ClipDto {
    #[serde(default)]
    pub gap: bool,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub source_start: f64,
    #[serde(default)]
    pub source_end: f64,
    #[serde(default)]
    pub source_path: Option<String>,
    #[serde(default)]
    pub gain_db: f64,
}

fn default_one() -> f64 {
    1.0
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CompLayerDto {
    pub source_path: String,
    pub source_start: f64,
    pub source_end: f64,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default = "default_one")]
    pub scale: f64,
    #[serde(default)]
    pub scale_x: Option<f64>,
    #[serde(default)]
    pub scale_y: Option<f64>,
    #[serde(default)]
    pub rotation: f64,
    #[serde(default)]
    pub end_x: Option<f64>,
    #[serde(default)]
    pub end_y: Option<f64>,
    #[serde(default)]
    pub end_scale_x: Option<f64>,
    #[serde(default)]
    pub end_scale_y: Option<f64>,
    #[serde(default)]
    pub end_rotation: Option<f64>,
    #[serde(default)]
    pub src_width: i32,
    #[serde(default)]
    pub src_height: i32,
    #[serde(default)]
    pub blur: f64,
    #[serde(default)]
    pub key: Option<KeyDto>,
}

/// Chroma key settings, same meaning as `KeyParams` in src/core/types.ts.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct KeyDto {
    pub color: String,
    #[serde(default)]
    pub similarity: f64,
    #[serde(default)]
    pub blend: f64,
    #[serde(default)]
    pub choke: f64,
    #[serde(default)]
    pub feather: f64,
    #[serde(default)]
    pub spill: f64,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CompSliceDto {
    pub duration: f64,
    #[serde(default)]
    pub layers: Vec<CompLayerDto>,
    #[serde(default)]
    pub texts: Vec<CompTextDto>,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CompTextDto {
    pub text: String,
    #[serde(default)]
    pub font_family: String,
    #[serde(default)]
    pub font_size: f64,
    #[serde(default)]
    pub align: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub end_x: Option<f64>,
    #[serde(default)]
    pub end_y: Option<f64>,
    #[serde(default)]
    pub rotation: f64,
    #[serde(default)]
    pub box_w: f64,
    #[serde(default)]
    pub box_h: f64,
    #[serde(default)]
    pub shadow: bool,
    #[serde(default)]
    pub stroke: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportPlan {
    pub source_path: String,
    pub output_path: String,
    pub clips: Vec<ClipDto>,
    pub audio_clips: Option<Vec<ClipDto>>,
    #[serde(default)]
    pub audio_overlay: Option<Vec<ClipDto>>,
    pub has_audio: bool,
    /// Absolute stream index of the audio track to use from `source_path`
    /// (None = the file's first audio stream). Other files keep their first.
    #[serde(default)]
    pub audio_stream: Option<i32>,
    pub video_codec: Option<String>,
    pub use_stream_copy: bool,
    #[serde(default)]
    pub width: Option<i32>,
    #[serde(default)]
    pub height: Option<i32>,
    #[serde(default)]
    pub frame_rate: Option<f64>,
    #[serde(default)]
    pub comp_slices: Option<Vec<CompSliceDto>>,
    #[serde(default)]
    pub burn_subs: bool,
    #[serde(default)]
    pub subtitle_stream: Option<i32>,
    #[serde(default)]
    pub subtitle_file: Option<String>,
    #[serde(default)]
    pub subtitle_font: Option<String>,
    #[serde(default)]
    pub subtitle_color: Option<String>,
    #[serde(default)]
    pub subtitle_size: Option<f64>,
    #[serde(default)]
    pub subtitle_shadow: Option<bool>,
    #[serde(default)]
    pub subtitle_stroke: Option<bool>,
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub video_bitrate: Option<String>,
    #[serde(default)]
    pub audio_bitrate: Option<String>,
    #[serde(default)]
    pub crf: Option<i32>,
    #[serde(default)]
    pub encoder: Option<String>,
    #[serde(default)]
    pub x264_preset: Option<String>,
    /// GIF export: frames per second (default 15).
    #[serde(default)]
    pub gif_fps: Option<f64>,
    /// GIF export: output width in pixels, height follows the aspect
    /// (None = canvas width).
    #[serde(default)]
    pub gif_width: Option<i32>,
}

impl ExportPlan {
    pub(crate) fn is_gif(&self) -> bool {
        self.encoder.as_deref() == Some("gif")
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResultDto {
    pub success: bool,
    pub output_path: String,
    pub mode: String,
    pub clip_count: usize,
    pub message: String,
}


#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ExportCodecDto {
    pub id: String,
    pub label: String,
}


#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SubCueDto {
    pub start: f64,
    pub end: f64,
    pub text: String,
}


#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PreviewProxyDto {
    pub video: String,
    pub audio: Option<String>,
}

