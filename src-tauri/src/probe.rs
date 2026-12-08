//! Media probing, rotation detection, GOP keyframe discovery, and audio waveforms.

use crate::ffmpeg::{emit_prog, ffmpeg_bin, hidden_command, off_thread, run_cmd};
use crate::subtitles::{is_text_sub, sidecar_subs};
use crate::types::{AudioTrackDto, MediaInfoDto, SubtitleTrackDto};
use std::path::Path;
use tauri::AppHandle;

fn parse_rate(s: &str) -> Option<f64> {
    if s == "0/0" || s.is_empty() {
        return None;
    }
    if let Some((n, d)) = s.split_once('/') {
        let num: f64 = n.parse().ok()?;
        let den: f64 = d.parse().ok()?;
        if den != 0.0 {
            return Some(num / den);
        }
    }
    s.parse().ok()
}

#[tauri::command]
pub(crate) async fn probe(app: AppHandle, path: String) -> Result<MediaInfoDto, String> {
    off_thread(move || probe_sync(app, path)).await
}

#[tauri::command]
pub(crate) async fn probe_quick(app: AppHandle, path: String) -> Result<f64, String> {
    off_thread(move || probe_quick_sync(app, path)).await
}

fn probe_quick_sync(app: AppHandle, path: String) -> Result<f64, String> {
    if !Path::new(&path).is_file() {
        return Err(format!("File not found: {path}"));
    }
    let ffprobe = ffmpeg_bin(&app, "ffprobe");
    let (stdout, _, code) = run_cmd(
        &ffprobe,
        &[
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
            &path,
        ],
    )?;
    if code != 0 {
        return Err("Could not read duration.".into());
    }
    stdout
        .trim()
        .parse::<f64>()
        .map_err(|_| "Could not read duration.".into())
}

fn probe_sync(app: AppHandle, path: String) -> Result<MediaInfoDto, String> {
    if !Path::new(&path).is_file() {
        return Err(format!("File not found: {path}"));
    }
    emit_prog(&app, "Reading media…", 12.0);
    let ffprobe = ffmpeg_bin(&app, "ffprobe");
    let (stdout, stderr, code) = run_cmd(
        &ffprobe,
        &[
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
            &path,
        ],
    )?;
    if code != 0 {
        return Err(if stderr.trim().is_empty() {
            format!("ffprobe failed ({code})")
        } else {
            stderr
        });
    }
    let v: serde_json::Value =
        serde_json::from_str(&stdout).map_err(|e| format!("ffprobe json: {e}"))?;

    let mut duration = v["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.0);
    let container = v["format"]["format_name"]
        .as_str()
        .map(|s| s.split(',').next().unwrap_or(s).to_string());

    let mut video_codec = None;
    let mut width = None;
    let mut height = None;
    let mut frame_rate = None;
    let mut audio_codec = None;
    let mut has_audio = false;
    let mut subtitles: Vec<SubtitleTrackDto> = Vec::new();
    let mut audio_tracks: Vec<AudioTrackDto> = Vec::new();

    if let Some(streams) = v["streams"].as_array() {
        for s in streams {
            match s["codec_type"].as_str() {
                Some("subtitle") => {
                    let codec = s["codec_name"].as_str().unwrap_or("unknown").to_string();
                    let index = s["index"].as_i64().unwrap_or(0) as i32;
                    let language = s["tags"]["language"].as_str().map(|x| x.to_string());
                    let title = s["tags"]["title"].as_str().map(|x| x.to_string());
                    subtitles.push(SubtitleTrackDto {
                        index,
                        codec: codec.clone(),
                        language,
                        title,
                        text: is_text_sub(&codec),
                        sidecar: None,
                    });
                }
                Some("video") if video_codec.is_none() => {
                    video_codec = s["codec_name"].as_str().map(|x| x.to_string());
                    width = s["width"].as_i64().map(|x| x as i32);
                    height = s["height"].as_i64().map(|x| x as i32);
                    // Phones store portrait video as landscape frames plus a rotation flag.
                    // FFmpeg and the webview both apply it, so report the size as displayed.
                    if is_quarter_turn(s) {
                        std::mem::swap(&mut width, &mut height);
                    }
                    frame_rate = s["avg_frame_rate"]
                        .as_str()
                        .and_then(parse_rate)
                        .or_else(|| s["r_frame_rate"].as_str().and_then(parse_rate));
                    if duration <= 0.0 {
                        if let Some(d) = s["duration"].as_str().and_then(|x| x.parse().ok()) {
                            duration = d;
                        }
                    }
                }
                Some("audio") => {
                    has_audio = true;
                    if audio_codec.is_none() {
                        audio_codec = s["codec_name"].as_str().map(|x| x.to_string());
                    }
                    audio_tracks.push(AudioTrackDto {
                        index: s["index"].as_i64().unwrap_or(0) as i32,
                        codec: s["codec_name"].as_str().unwrap_or("unknown").to_string(),
                        language: s["tags"]["language"].as_str().map(|x| x.to_string()),
                        title: s["tags"]["title"].as_str().map(|x| x.to_string()),
                        channels: s["channels"].as_i64().map(|x| x as i32),
                        default: s["disposition"]["default"].as_i64() == Some(1),
                    });
                }
                _ => {}
            }
        }
    }

    subtitles.extend(sidecar_subs(&path));

    Ok(MediaInfoDto {
        path,
        duration,
        container,
        video_codec,
        width,
        height,
        audio_codec,
        frame_rate,
        has_audio,
        keyframe_times: vec![],
        subtitles,
        audio_tracks,
    })
}

/// Rotation of a probed video stream, from the display matrix (current FFmpeg) or the
/// legacy `rotate` tag (older FFmpeg).
pub(crate) fn stream_rotation(s: &serde_json::Value) -> i64 {
    let from_side = s["side_data_list"].as_array().and_then(|list| {
        list.iter().find_map(|d| d["rotation"].as_f64())
    });
    let from_tag = || s["tags"]["rotate"].as_str().and_then(|x| x.trim().parse::<f64>().ok());
    from_side.or_else(from_tag).map(|r| r.round() as i64).unwrap_or(0)
}

pub(crate) fn is_quarter_turn(s: &serde_json::Value) -> bool {
    stream_rotation(s).rem_euclid(180) == 90
}


#[tauri::command]
pub(crate) async fn probe_keyframes(app: AppHandle, path: String) -> Result<Vec<f64>, String> {
    off_thread(move || {
        let ffprobe = ffmpeg_bin(&app, "ffprobe");
        Ok(load_keyframes(&ffprobe, &path))
    })
    .await
}

fn load_keyframes(ffprobe: &Path, path: &str) -> Vec<f64> {
    // Keyframes only — listing every packet on a 40‑min episode is very slow.
    let Ok((stdout, _, code)) = run_cmd(
        ffprobe,
        &[
            "-v",
            "error",
            "-skip_frame",
            "nokey",
            "-select_streams",
            "v:0",
            "-show_entries",
            "frame=pts_time",
            "-of",
            "csv=p=0",
            path,
        ],
    ) else {
        return vec![];
    };
    if code != 0 {
        return vec![];
    }
    let mut times = Vec::new();
    for line in stdout.lines() {
        let line = line.trim().trim_end_matches(',');
        if line.is_empty() {
            continue;
        }
        let pts = line.split(',').next().unwrap_or(line);
        if let Ok(sec) = pts.parse::<f64>() {
            if sec >= 0.0 {
                times.push(sec);
            }
        }
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    times.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    times
}


#[tauri::command]
pub(crate) async fn waveform(app: AppHandle, path: String, stream: Option<i32>) -> Result<Vec<f32>, String> {
    off_thread(move || waveform_sync(app, path, stream)).await
}

fn waveform_sync(app: AppHandle, path: String, stream: Option<i32>) -> Result<Vec<f32>, String> {
    let ffmpeg = ffmpeg_bin(&app, "ffmpeg");
    let map = match stream {
        Some(i) if i >= 0 => format!("0:{i}"),
        _ => "0:a:0?".into(),
    };
    let out = hidden_command(&ffmpeg)
        .args([
            "-hide_banner",
            "-nostdin",
            "-i",
            &path,
            "-map",
            &map,
            "-vn",
            "-ac",
            "1",
            "-ar",
            "4000",
            "-f",
            "s16le",
            "-acodec",
            "pcm_s16le",
            "pipe:1",
        ])
        .output()
        .map_err(|e| format!("waveform ffmpeg: {e}"))?;
    if !out.status.success() && out.stdout.is_empty() {
        return Ok(vec![]);
    }
    let raw = out.stdout;
    if raw.is_empty() {
        return Ok(vec![]);
    }
    // Dense enough that zooming in still has a peak per pixel or two.
    const MAX: usize = 40000;
    // 16-bit samples: u8 left quiet speech only a step or two of resolution.
    let n = raw.len() / 2;
    let bucket = (n / MAX).max(1);
    let mut peaks = Vec::with_capacity(n / bucket + 1);
    for chunk in raw[..n * 2].chunks(bucket * 2) {
        let peak = chunk
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs())
            .max()
            .unwrap_or(0);
        peaks.push(peak as f32 / 32768.0);
    }
    Ok(peaks)
}

