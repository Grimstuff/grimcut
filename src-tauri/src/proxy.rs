//! Video preview proxies and alternate audio track proxy preparation.

use crate::ffmpeg::{ffmpeg_bin, off_thread, run_cmd, trim_ffmpeg_err};
use crate::types::PreviewProxyDto;
use std::fs;
use std::path::Path;
use tauri::{AppHandle, Emitter};

#[tauri::command]
pub(crate) async fn drop_preview_cache() -> Result<(), String> {
    off_thread(drop_preview_cache_sync).await
}

fn drop_preview_cache_sync() -> Result<(), String> {
    let dir = std::env::temp_dir();
    if let Ok(rd) = fs::read_dir(&dir) {
        for ent in rd.flatten() {
            let name = ent.file_name();
            let n = name.to_string_lossy();
            if n.starts_with("grimcut-proxy-") || n.starts_with("grimcut-px-") {
                let _ = fs::remove_file(ent.path());
            }
        }
    }
    Ok(())
}


#[tauri::command]
pub(crate) async fn make_proxy(app: AppHandle, path: String, video_codec: Option<String>) -> Result<PreviewProxyDto, String> {
    off_thread(move || make_proxy_sync(app, path, video_codec)).await
}

fn make_proxy_sync(app: AppHandle, path: String, video_codec: Option<String>) -> Result<PreviewProxyDto, String> {
    let ffmpeg = ffmpeg_bin(&app, "ffmpeg");
    let stem = Path::new(&path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("v")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(48)
        .collect::<String>();
    let video = std::env::temp_dir().join(format!("grimcut-px-vo-{stem}.mp4"));
    let audio = std::env::temp_dir().join(format!("grimcut-px-a-{stem}.m4a"));
    let fresh = |p: &Path| {
        if !p.exists() {
            return false;
        }
        if let (Ok(src), Ok(dst)) = (fs::metadata(&path), fs::metadata(p)) {
            dst.len() > 400 && dst.modified().ok() >= src.modified().ok()
        } else {
            false
        }
    };
    if fresh(&video) && fresh(&audio) {
        return Ok(PreviewProxyDto {
            video: video.to_string_lossy().into_owned(),
            audio: Some(audio.to_string_lossy().into_owned()),
        });
    }
    let video_s = video.to_string_lossy().into_owned();
    let audio_s = audio.to_string_lossy().into_owned();
    let hevc = matches!(
        video_codec
            .as_deref()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "hevc" | "h265" | "hev1" | "hvc1"
    );
    let _ = app.emit("export-progress", "Remuxing preview…");

    // Picture: video-only mp4. Sound is a separate m4a — never mux source AAC onto
    // <video>; WebView decodes it even when muted and one bad packet kills the picture.
    let mut vargs: Vec<String> = vec![
        "-hide_banner".into(),
        "-y".into(),
        "-fflags".into(),
        "+genpts".into(),
        "-i".into(),
        path.clone(),
        "-map".into(),
        "0:v:0".into(),
        "-an".into(),
        "-sn".into(),
        "-dn".into(),
        "-c:v".into(),
        "copy".into(),
        "-avoid_negative_ts".into(),
        "make_zero".into(),
    ];
    if hevc {
        vargs.extend(["-tag:v".into(), "hvc1".into()]);
    }
    vargs.extend(["-movflags".into(), "+faststart".into(), video_s.clone()]);
    let vrefs: Vec<&str> = vargs.iter().map(|s| s.as_str()).collect();
    let (_, verr, vcode) = run_cmd(&ffmpeg, &vrefs)?;
    if vcode != 0 || !fresh(&video) {
        let _ = fs::remove_file(&video);
        return Err(if verr.trim().is_empty() {
            "Preview remux failed.".into()
        } else {
            trim_ffmpeg_err(&verr)
        });
    }

    let aargs = [
        "-hide_banner",
        "-y",
        "-i",
        &path,
        "-map",
        "0:a:0?",
        "-vn",
        "-sn",
        "-c:a",
        "aac",
        "-b:a",
        "160k",
        "-ac",
        "2",
        &audio_s,
    ];
    let (_, _, acode) = run_cmd(&ffmpeg, &aargs)?;
    let audio_out = if acode == 0 && fresh(&audio) {
        Some(audio_s)
    } else {
        let _ = fs::remove_file(&audio);
        None
    };
    Ok(PreviewProxyDto { video: video_s, audio: audio_out })
}

/// Preview sound for one chosen audio stream (e.g. a dub that is not the
/// file's first track): decoded to a cached stereo m4a the preview plays.
#[tauri::command]
pub(crate) async fn make_audio_proxy(app: AppHandle, path: String, stream: i32, codec: Option<String>) -> Result<String, String> {
    off_thread(move || make_audio_proxy_sync(app, path, stream, codec)).await
}

/// Container the webview can play a stream-copied track in, for codecs it
/// decodes itself. Others (AC-3, E-AC-3, DTS, TrueHD…) get re-encoded.
fn audio_copy_ext(codec: &str) -> Option<&'static str> {
    match codec.to_ascii_lowercase().as_str() {
        "aac" => Some("m4a"),
        "mp3" => Some("mp3"),
        "opus" | "vorbis" => Some("ogg"),
        "flac" => Some("flac"),
        _ => None,
    }
}

fn make_audio_proxy_sync(app: AppHandle, path: String, stream: i32, codec: Option<String>) -> Result<String, String> {
    let ffmpeg = ffmpeg_bin(&app, "ffmpeg");
    let stem = Path::new(&path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("v")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(48)
        .collect::<String>();
    // Hash the full path too so two same-named files in different folders
    // don't share a cached track.
    let mut h: u64 = 1469598103934665603;
    for b in path.to_ascii_lowercase().bytes() {
        h = (h ^ b as u64).wrapping_mul(1099511628211);
    }
    let base = format!("grimcut-px-a{stream}-{stem}-{:08x}", h as u32);
    let fresh = |out: &Path| match (fs::metadata(&path), fs::metadata(out)) {
        (Ok(src), Ok(dst)) => dst.len() > 400 && dst.modified().ok() >= src.modified().ok(),
        _ => false,
    };
    let map = format!("0:{stream}");
    // Copying the track only reads the file, which takes seconds; re-encoding
    // a whole episode's track can take a minute.
    let copy_ext = codec.as_deref().and_then(audio_copy_ext);
    let mut last_err = String::new();
    for copy in [true, false] {
        let ext = match (copy, copy_ext) {
            (true, Some(e)) => e,
            (true, None) => continue,
            (false, _) => "m4a",
        };
        let out = std::env::temp_dir().join(format!("{base}{}.{ext}", if copy { "-c" } else { "" }));
        if fresh(&out) {
            return Ok(out.to_string_lossy().into_owned());
        }
        let out_s = out.to_string_lossy().into_owned();
        let mut args: Vec<&str> = vec!["-hide_banner", "-y", "-nostdin", "-i", &path, "-map", &map, "-vn", "-sn", "-dn"];
        if copy {
            args.extend(["-c:a", "copy"]);
        } else {
            args.extend(["-c:a", "aac", "-b:a", "160k", "-ac", "2"]);
        }
        args.push(&out_s);
        let (_, err, code) = run_cmd(&ffmpeg, &args)?;
        if code == 0 && fresh(&out) {
            return Ok(out_s);
        }
        let _ = fs::remove_file(&out);
        last_err = err;
    }
    Err(if last_err.trim().is_empty() {
        "Could not prepare that audio track.".into()
    } else {
        trim_ffmpeg_err(&last_err)
    })
}

