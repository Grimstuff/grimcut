//! Subtitle discovery, SRT/ASS parsing, extraction, and burn-in preparation.

use crate::ffmpeg::{ffmpeg_bin, off_thread, run_cmd, trim_ffmpeg_err, uuid_like};
use crate::types::{ExportPlan, SubCueDto, SubtitleTrackDto};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::AppHandle;

pub(crate) fn is_text_sub(codec: &str) -> bool {
    matches!(
        codec.to_ascii_lowercase().as_str(),
        "ass" | "ssa" | "subrip" | "srt" | "mov_text" | "webvtt" | "text" | "ttml"
    )
}

pub(crate) fn sidecar_subs(video_path: &str) -> Vec<SubtitleTrackDto> {
    let p = Path::new(video_path);
    let mut out = Vec::new();
    for ext in ["srt", "vtt", "ass", "ssa"] {
        let cand = p.with_extension(ext);
        if cand.is_file() {
            let codec = if ext == "vtt" { "webvtt" } else if ext == "ass" || ext == "ssa" { ext } else { "subrip" };
            out.push(SubtitleTrackDto {
                index: -1 - out.len() as i32,
                codec: codec.into(),
                language: None,
                title: Some(format!("sidecar .{ext}")),
                text: true,
                sidecar: Some(cand.to_string_lossy().into_owned()),
            });
        }
    }
    out
}

pub(crate) fn path_same(a: &str, b: &str) -> bool {
    let na = a.replace('\\', "/").to_ascii_lowercase();
    let nb = b.replace('\\', "/").to_ascii_lowercase();
    na == nb
}

fn ass_color(hex: &str) -> String {
    let h = hex.trim_start_matches('#');
    if h.len() < 6 {
        return "&H00FFFFFF".into();
    }
    let r = &h[0..2];
    let g = &h[2..4];
    let b = &h[4..6];
    format!("&H00{b}{g}{r}")
}

fn subtitles_expr(ass: &Path, plan: &ExportPlan) -> String {
    let s = ass.to_string_lossy().replace('\\', "/");
    let escaped = s.replace('\'', r"\'").replace(':', r"\:");
    let font = plan
        .subtitle_font
        .as_deref()
        .unwrap_or("Segoe UI")
        .replace('\\', "")
        .replace('\'', "")
        .replace(',', " ");
    let h = plan.height.unwrap_or(1080) as f64;
    let px = plan.subtitle_size.unwrap_or(48.0).clamp(6.0, 400.0);
    let size = (px * 288.0 / h).clamp(8.0, 120.0);
    let color = ass_color(plan.subtitle_color.as_deref().unwrap_or("#ffffff"));
    let outline = if plan.subtitle_stroke.unwrap_or(true) { 1.8 } else { 0.0 };
    let shadow = if plan.subtitle_shadow.unwrap_or(true) { 0.8 } else { 0.0 };
    format!(
        "subtitles='{escaped}':force_style='Fontname={font},Fontsize={size:.1},PrimaryColour={color},OutlineColour=&H00101010,BorderStyle=1,Outline={outline},Shadow={shadow},Alignment=2,MarginV=28'"
    )
}

/// Extract text subs to ASS (or use a sidecar). Applied *before* trim so cue times match source PTS.
pub(crate) fn prepare_burn_subs(
    ffmpeg: &Path,
    plan: &ExportPlan,
    work: &Path,
) -> Result<Option<(String, PathBuf)>, String> {
    if !plan.burn_subs {
        return Ok(None);
    }
    if let Some(file) = plan.subtitle_file.as_deref() {
        if Path::new(file).is_file() {
            return Ok(Some((plan.source_path.clone(), PathBuf::from(file))));
        }
        return Err(format!("Subtitle file not found: {file}"));
    }
    let Some(idx) = plan.subtitle_stream else {
        return Err("No subtitle track selected.".into());
    };
    if idx < 0 {
        return Err("No subtitle track selected.".into());
    }
    fs::create_dir_all(work).map_err(|e| e.to_string())?;
    let dest = work.join("burn.ass");
    let map = format!("0:{idx}");
    let dest_s = dest.to_string_lossy().into_owned();
    let try_extract = |codec: &str| -> Result<i32, String> {
        let args = [
            "-hide_banner",
            "-y",
            "-i",
            &plan.source_path,
            "-map",
            &map,
            "-c:s",
            codec,
            &dest_s,
        ];
        let (_, err, code) = run_cmd(ffmpeg, &args)?;
        if code != 0 {
            Err(trim_ffmpeg_err(&err))
        } else {
            Ok(code)
        }
    };
    if try_extract("ass").is_err() {
        let srt = work.join("burn.srt");
        let srt_s = srt.to_string_lossy().into_owned();
        let args = [
            "-hide_banner",
            "-y",
            "-i",
            &plan.source_path,
            "-map",
            &map,
            "-c:s",
            "srt",
            &srt_s,
        ];
        let (_, err, code) = run_cmd(ffmpeg, &args)?;
        if code != 0 {
            return Err(format!("Could not extract subtitles: {}", trim_ffmpeg_err(&err)));
        }
        return Ok(Some((plan.source_path.clone(), srt)));
    }
    Ok(Some((plan.source_path.clone(), dest)))
}

pub(crate) fn burn_prefix(src: &str, burn: &Option<(String, PathBuf)>, plan: &ExportPlan) -> String {
    match burn {
        Some((from, file)) if path_same(src, from) => format!("{},", subtitles_expr(file, plan)),
        _ => String::new(),
    }
}


fn parse_sub_ts(raw: &str) -> Option<f64> {
    let s = raw.trim().replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() == 3 {
        let h: f64 = parts[0].parse().ok()?;
        let m: f64 = parts[1].parse().ok()?;
        let sec: f64 = parts[2].parse().ok()?;
        Some(h * 3600.0 + m * 60.0 + sec)
    } else if parts.len() == 2 {
        let m: f64 = parts[0].parse().ok()?;
        let sec: f64 = parts[1].parse().ok()?;
        Some(m * 60.0 + sec)
    } else {
        s.parse().ok()
    }
}

fn strip_sub_markup(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            while let Some(n) = chars.next() {
                if n == '>' {
                    break;
                }
            }
            continue;
        }
        if c == '{' {
            while let Some(n) = chars.next() {
                if n == '}' {
                    break;
                }
            }
            continue;
        }
        out.push(c);
    }
    out.replace("\\N", "\n").replace("\\n", "\n")
}

fn parse_arrow_times(line: &str) -> Option<(f64, f64)> {
    let idx = line.find("-->")?;
    let a = line[..idx].trim();
    let a = a.split_whitespace().last().unwrap_or(a);
    let b = line[idx + 3..].trim().split_whitespace().next()?;
    let s = parse_sub_ts(a)?;
    let e = parse_sub_ts(b)?;
    if e > s {
        Some((s, e))
    } else {
        None
    }
}

fn parse_ass_dialogue(line: &str) -> Option<SubCueDto> {
    let rest = line.strip_prefix("Dialogue:")?.trim();
    let mut start = 0;
    let mut fields: Vec<&str> = Vec::new();
    for _ in 0..9 {
        let rel = rest[start..].find(',')?;
        fields.push(rest[start..start + rel].trim());
        start += rel + 1;
    }
    if fields.len() < 3 {
        return None;
    }
    let s = parse_sub_ts(fields[1])?;
    let e = parse_sub_ts(fields[2])?;
    let t = strip_sub_markup(rest[start..].trim()).trim().to_string();
    if t.is_empty() || e <= s {
        return None;
    }
    Some(SubCueDto { start: s, end: e, text: t })
}

fn parse_srt_like(body: &str) -> Vec<SubCueDto> {
    let body = body.replace("\r\n", "\n").replace('\r', "\n");
    if body.contains("Dialogue:") {
        let ass: Vec<_> = body.lines().filter_map(parse_ass_dialogue).collect();
        if ass.len() > 1 {
            return ass;
        }
    }
    let mut cues = Vec::new();
    let lines: Vec<&str> = body.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if let Some((s, e)) = parse_arrow_times(trimmed) {
            i += 1;
            let mut text: Vec<String> = Vec::new();
            while i < lines.len() {
                let t = lines[i].trim();
                if parse_arrow_times(t).is_some() {
                    break;
                }
                if t.is_empty() {
                    i += 1;
                    break;
                }
                if t.eq_ignore_ascii_case("webvtt") || t.starts_with("NOTE ") {
                    i += 1;
                    continue;
                }
                if t.chars().all(|c| c.is_ascii_digit()) && text.is_empty() {
                    i += 1;
                    continue;
                }
                text.push(t.to_string());
                i += 1;
            }
            let t = strip_sub_markup(&text.join("\n")).trim().to_string();
            if !t.is_empty() {
                cues.push(SubCueDto { start: s, end: e, text: t });
            }
            continue;
        }
        i += 1;
    }
    cues
}

#[tauri::command]
pub(crate) async fn extract_subtitles(
    app: AppHandle,
    path: String,
    stream: Option<i32>,
    sidecar: Option<String>,
) -> Result<Vec<SubCueDto>, String> {
    off_thread(move || extract_subtitles_sync(app, path, stream, sidecar)).await
}

fn extract_subtitles_sync(
    app: AppHandle,
    path: String,
    stream: Option<i32>,
    sidecar: Option<String>,
) -> Result<Vec<SubCueDto>, String> {
    if let Some(file) = sidecar.as_deref() {
        let p = Path::new(file);
        if !p.is_file() {
            return Err(format!("Subtitle file not found: {file}"));
        }
        let ext = p
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "srt" || ext == "vtt" {
            let body = fs::read_to_string(p).map_err(|e| e.to_string())?;
            return Ok(parse_srt_like(&body));
        }
    }
    let ffmpeg = ffmpeg_bin(&app, "ffmpeg");
    let dest = std::env::temp_dir().join(format!("grimcut-subs-{}.srt", uuid_like()));
    let dest_s = dest.to_string_lossy().into_owned();
    let input = sidecar.as_deref().unwrap_or(&path);
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-y".into(),
        "-i".into(),
        input.into(),
    ];
    if sidecar.is_none() {
        if let Some(idx) = stream {
            if idx >= 0 {
                args.extend(["-map".into(), format!("0:{idx}")]);
            } else {
                args.extend(["-map".into(), "0:s:0".into()]);
            }
        } else {
            args.extend(["-map".into(), "0:s:0".into()]);
        }
    }
    args.extend(["-f".into(), "srt".into(), dest_s.clone()]);
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let (_, err, code) = run_cmd(&ffmpeg, &refs)?;
    if code != 0 {
        let _ = fs::remove_file(&dest);
        return Err(format!("Could not extract subtitles: {}", trim_ffmpeg_err(&err)));
    }
    let body = fs::read_to_string(&dest).unwrap_or_default();
    let _ = fs::remove_file(&dest);
    Ok(parse_srt_like(&body))
}

