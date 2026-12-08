//! Video export orchestration: stream copy, re-encode, composite, and audio mix/restore.

use crate::encoders::{h264_safe_output, run_filtered_encode, run_gif_encode};
use crate::ffmpeg::{emit_prog, ffmpeg_bin, off_thread, run_cmd, trim_ffmpeg_err, uuid_like};
use crate::filters::{contain_wh, drawtext_filter, key_filter};
use crate::subtitles::{burn_prefix, path_same, prepare_burn_subs};
use crate::types::{even_dim, ClipDto, ExportPlan, ExportResultDto, MIN_SPAN};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter};

#[tauri::command]
pub(crate) async fn export_video(app: AppHandle, plan: ExportPlan) -> Result<ExportResultDto, String> {
    off_thread(move || export_video_sync(app, plan)).await
}

fn export_video_sync(app: AppHandle, mut plan: ExportPlan) -> Result<ExportResultDto, String> {
    let gif = plan.is_gif();
    if gif {
        // GIF has no sound and is always re-encoded.
        plan.output_path = PathBuf::from(&plan.output_path)
            .with_extension("gif")
            .to_string_lossy()
            .into_owned();
        plan.has_audio = false;
        plan.use_stream_copy = false;
    } else {
        plan.output_path = h264_safe_output(&plan.output_path);
    }
    emit_prog(&app, "Starting export…", 2.0);
    let ffmpeg = ffmpeg_bin(&app, "ffmpeg");
    if plan.clips.is_empty() {
        return Err("Nothing to export.".into());
    }

    let has_gap = plan.clips.iter().any(|c| c.gap)
        || plan
            .audio_clips
            .as_ref()
            .map(|a| a.iter().any(|c| c.gap))
            .unwrap_or(false);

    if plan.use_stream_copy && !has_gap && !plan.burn_subs {
        emit_prog(&app, "Stream copy…", 40.0);
        export_copy(&ffmpeg, &plan)?;
        return Ok(ExportResultDto {
            success: true,
            output_path: plan.output_path.clone(),
            mode: "stream-copy".into(),
            clip_count: plan.clips.len(),
            message: "Saved with stream copy — cut(s) landed on keyframes.".into(),
        });
    }

    emit_prog(&app, "Encoding…", 4.0);
    let used = export_reencode(&app, &ffmpeg, &plan)?;
    if gif {
        return Ok(ExportResultDto {
            success: true,
            output_path: plan.output_path.clone(),
            mode: "gif".into(),
            clip_count: plan.clips.len(),
            message: format!("Saved GIF ({used})."),
        });
    }
    let mut note = String::new();
    if plan.has_audio {
        let ffprobe = ffmpeg_bin(&app, "ffprobe");
        if !output_has_audio(&ffprobe, &plan.output_path) {
            // FFmpeg can finish with exit 0 yet leave the audio branch of a shared
            // filter graph empty, and the container then drops the track silently.
            emit_prog(&app, "Audio missing, adding it back…", 96.0);
            restore_audio(&ffmpeg, &plan)?;
            if !output_has_audio(&ffprobe, &plan.output_path) {
                return Err("The export finished without an audio track and it could not be restored. The video was saved without sound.".into());
            }
            note = " Audio was missing from the first pass and was added back.".into();
        }
    }
    Ok(ExportResultDto {
        success: true,
        output_path: plan.output_path.clone(),
        mode: "reencode".into(),
        clip_count: plan.clips.len(),
        message: format!("Saved with high-quality re-encode for clean cuts. Used {used}.{note}"),
    })
}

fn output_has_audio(ffprobe: &Path, path: &str) -> bool {
    match run_cmd(
        ffprobe,
        &["-v", "error", "-select_streams", "a", "-show_entries", "stream=index", "-of", "csv=p=0", path],
    ) {
        Ok((stdout, _, 0)) => !stdout.trim().is_empty(),
        // If the check itself cannot run, do not fail an otherwise good export.
        _ => true,
    }
}

/// Renders the timeline's audio on its own (that graph has no video branch to
/// starve it) and muxes it into the finished video without re-encoding.
fn restore_audio(ffmpeg: &Path, plan: &ExportPlan) -> Result<(), String> {
    let inputs = collect_inputs(plan);
    let mut seeked: Vec<(String, f64)> = Vec::new();
    let mut fc = String::new();
    append_audio_mix(&mut fc, &inputs, &mut seeked, plan);
    if fc.is_empty() {
        return Err("No audio to restore.".into());
    }
    let out = PathBuf::from(&plan.output_path);
    let ext = out.extension().and_then(|e| e.to_str()).unwrap_or("mp4").to_string();
    let audio_tmp = out.with_extension("grimcut-audio.m4a");
    let muxed = out.with_extension(format!("grimcut-fix.{ext}"));
    let audio_br = plan.audio_bitrate.as_deref().unwrap_or("192k");

    let mut args: Vec<String> = vec!["-hide_banner".into(), "-y".into()];
    for inp in &inputs {
        args.push("-i".into());
        args.push(inp.clone());
    }
    for (inp, ss) in &seeked {
        args.push("-ss".into());
        args.push(format!("{ss:.6}"));
        args.push("-i".into());
        args.push(inp.clone());
    }
    args.extend([
        "-filter_complex".into(),
        fc,
        "-map".into(),
        "[aout]".into(),
        "-vn".into(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        audio_br.into(),
        audio_tmp.to_string_lossy().into_owned(),
    ]);
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let (_, err, code) = run_cmd(ffmpeg, &refs)?;
    if code != 0 {
        let _ = fs::remove_file(&audio_tmp);
        return Err(trim_ffmpeg_err(&err));
    }

    let mut mux: Vec<String> = vec![
        "-hide_banner".into(),
        "-y".into(),
        "-i".into(),
        plan.output_path.clone(),
        "-i".into(),
        audio_tmp.to_string_lossy().into_owned(),
        "-map".into(),
        "0:v:0".into(),
        "-map".into(),
        "1:a:0".into(),
        "-c".into(),
        "copy".into(),
        "-map_chapters".into(),
        "-1".into(),
    ];
    for f in mp4_copy_flags(&plan.output_path) {
        mux.push(f.into());
    }
    mux.push(muxed.to_string_lossy().into_owned());
    let refs: Vec<&str> = mux.iter().map(|s| s.as_str()).collect();
    let res = run_cmd(ffmpeg, &refs);
    let _ = fs::remove_file(&audio_tmp);
    let (_, err, code) = res?;
    if code != 0 {
        let _ = fs::remove_file(&muxed);
        return Err(trim_ffmpeg_err(&err));
    }
    fs::rename(&muxed, &plan.output_path).map_err(|e| {
        let _ = fs::remove_file(&muxed);
        format!("Could not replace the export with the audio-restored copy: {e}")
    })
}

fn mp4_copy_flags(dest: &str) -> Vec<&'static str> {
    let ext = Path::new(dest)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "mp4" || ext == "m4v" || ext == "mov" {
        vec!["-movflags", "+faststart"]
    } else {
        vec![]
    }
}

fn export_copy(ffmpeg: &Path, plan: &ExportPlan) -> Result<(), String> {
    if plan.clips.len() == 1 {
        let src = plan.clips[0]
            .source_path
            .as_deref()
            .unwrap_or(&plan.source_path);
        return extract_copy(
            ffmpeg,
            src,
            &plan.clips[0],
            &plan.output_path,
            plan.has_audio.then(|| audio_spec(plan, src)),
            plan.video_codec.as_deref(),
        );
    }
    let work = std::env::temp_dir().join(format!("grimcut-export-{}", uuid_like()));
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let mut list = String::new();
    for (i, clip) in plan.clips.iter().enumerate() {
        let part = work.join(format!("part_{i:03}.mkv"));
        let src = clip
            .source_path
            .as_deref()
            .unwrap_or(&plan.source_path);
        extract_copy(
            ffmpeg,
            src,
            clip,
            part.to_str().unwrap(),
            plan.has_audio.then(|| audio_spec(plan, src)),
            plan.video_codec.as_deref(),
        )?;
        let escaped = part.to_string_lossy().replace('\'', r"'\''");
        list.push_str(&format!("file '{escaped}'\n"));
    }
    let list_path = work.join("concat.txt");
    fs::write(&list_path, list).map_err(|e| e.to_string())?;
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-y".into(),
        "-f".into(),
        "concat".into(),
        "-safe".into(),
        "0".into(),
        "-i".into(),
        list_path.to_string_lossy().into_owned(),
        "-c".into(),
        "copy".into(),
        "-map".into(),
        "0:v:0".into(),
        "-map_chapters".into(),
        "-1".into(),
        "-dn".into(),
        "-sn".into(),
    ];
    if plan.has_audio {
        args.extend(["-map".into(), "0:a:0".into()]);
    }
    hevc_tag(plan.video_codec.as_deref(), &plan.output_path, &mut args);
    for f in mp4_copy_flags(&plan.output_path) {
        args.push(f.into());
    }
    args.push(plan.output_path.clone());
    let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let (_, err, code) = run_cmd(ffmpeg, &arg_refs)?;
    let _ = fs::remove_dir_all(&work);
    if code != 0 {
        return Err(trim_ffmpeg_err(&err));
    }
    Ok(())
}

fn hevc_tag(codec: Option<&str>, dest: &str, args: &mut Vec<String>) {
    let ext = Path::new(dest)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let hevc = matches!(codec.map(|c| c.to_ascii_lowercase()).as_deref(), Some("hevc" | "h265"));
    if hevc && matches!(ext.as_str(), "mp4" | "m4v" | "mov") {
        args.extend(["-tag:v".into(), "hvc1".into()]);
    }
}

fn extract_copy(
    ffmpeg: &Path,
    src: &str,
    clip: &ClipDto,
    dest: &str,
    audio: Option<String>,
    video_codec: Option<&str>,
) -> Result<(), String> {
    if clip.gap {
        return Err("Stream copy cannot include timeline gaps.".into());
    }
    let start = clip.source_start.max(0.0);
    let end = clip.source_end.max(start + MIN_SPAN);
    let dur = (end - start).max(MIN_SPAN);
    let start_s = format!("{start:.6}");
    let dur_s = format!("{dur:.6}");
    // Input -ss so copy begins at a keyframe. -ss after -i with -c copy often
    // drops the GOP and leaves a black still + audio.
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-y".into(),
        "-ss".into(),
        start_s,
        "-i".into(),
        src.into(),
        "-t".into(),
        dur_s,
        "-c".into(),
        "copy".into(),
        "-map".into(),
        "0:v:0".into(),
        "-map_chapters".into(),
        "-1".into(),
        "-dn".into(),
        "-sn".into(),
        "-avoid_negative_ts".into(),
        "make_zero".into(),
    ];
    if let Some(spec) = audio {
        args.extend(["-map".into(), format!("0:{spec}")]);
    }
    hevc_tag(video_codec, dest, &mut args);
    for f in mp4_copy_flags(dest) {
        args.push(f.into());
    }
    args.push(dest.into());
    let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let (_, err, code) = run_cmd(ffmpeg, &arg_refs)?;
    if code != 0 {
        return Err(trim_ffmpeg_err(&err));
    }
    Ok(())
}


fn collect_inputs(plan: &ExportPlan) -> Vec<String> {
    let mut v = vec![plan.source_path.clone()];
    let push = |v: &mut Vec<String>, p: &str| {
        if !v.iter().any(|x| x == p) {
            v.push(p.to_string());
        }
    };
    for c in plan
        .clips
        .iter()
        .chain(plan.audio_clips.iter().flatten())
        .chain(plan.audio_overlay.iter().flatten())
    {
        if c.gap {
            continue;
        }
        if let Some(p) = &c.source_path {
            push(&mut v, p);
        }
    }
    if let Some(slices) = &plan.comp_slices {
        for s in slices {
            for l in &s.layers {
                push(&mut v, &l.source_path);
            }
        }
    }
    v
}

fn append_audio_concat(
    fc: &mut String,
    inputs: &[String],
    seeked: &mut Vec<(String, f64)>,
    plan: &ExportPlan,
    clips: &[ClipDto],
    out: &str,
) {
    let mut pads = String::new();
    for (i, clip) in clips.iter().enumerate() {
        let lab = format!("{out}{i}");
        if clip.gap {
            let d = clip.duration.max(MIN_SPAN);
            fc.push_str(&format!(
                "anullsrc=r=48000:cl=stereo:d={d:.6},aformat=sample_fmts=fltp:channel_layouts=stereo[{lab}];"
            ));
        } else {
            let start = clip.source_start.max(0.0);
            let end = clip.source_end.max(start + MIN_SPAN);
            let idx = clip_input_index(inputs, plan, clip);
            let src = clip.source_path.as_deref().unwrap_or(&plan.source_path);
            let (idx, shift) = seek_input(inputs, seeked, idx, src, start);
            let shift = shift.map(|s| format!("asetpts=PTS+{s:.6}/TB,")).unwrap_or_default();
            let gain = if clip.gain_db.abs() > 0.05 {
                format!(",volume={:.2}dB", clip.gain_db)
            } else {
                String::new()
            };
            let pick = audio_spec(plan, src);
            fc.push_str(&format!(
                "[{idx}:{pick}]{shift}atrim=start={start:.6}:end={end:.6},asetpts=PTS-STARTPTS,aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo{gain}[{lab}];"
            ));
        }
        pads.push_str(&format!("[{lab}]"));
    }
    fc.push_str(&format!("{}concat=n={}:v=0:a=1[{out}];", pads, clips.len()));
}

/// Stream specifier for a source's audio: the chosen track for the main
/// source, otherwise the first audio stream.
fn audio_spec(plan: &ExportPlan, src: &str) -> String {
    match plan.audio_stream {
        Some(i) if i >= 0 && path_same(src, &plan.source_path) => i.to_string(),
        _ => "a:0".into(),
    }
}

fn append_audio_mix(
    fc: &mut String,
    inputs: &[String],
    seeked: &mut Vec<(String, f64)>,
    plan: &ExportPlan,
) {
    if !plan.has_audio {
        if fc.ends_with(';') {
            fc.pop();
        }
        return;
    }
    let base = plan.audio_clips.as_ref().unwrap_or(&plan.clips);
    if base.is_empty() {
        if fc.ends_with(';') {
            fc.pop();
        }
        return;
    }
    let over = plan
        .audio_overlay
        .as_ref()
        .filter(|v| v.iter().any(|c| !c.gap));
    if let Some(over) = over {
        append_audio_concat(fc, inputs, seeked, plan, base, "ab");
        append_audio_concat(fc, inputs, seeked, plan, over, "ao");
        fc.push_str("[ab][ao]amix=inputs=2:duration=longest:dropout_transition=0:normalize=0[aout]");
    } else {
        append_audio_concat(fc, inputs, seeked, plan, base, "aout");
        if fc.ends_with(';') {
            fc.pop();
        }
    }
}

/// Gives a segment that starts later in its source its own input, opened
/// with `-ss` so FFmpeg jumps there instead of reading and decoding (and
/// burning subtitles into) everything before the in-point. Without this a cut
/// that starts 30 minutes in sits at 0% while FFmpeg chews through those
/// minutes. Video and audio of the same cut share one seeked input.
/// Returns the input index to use and, for a seeked input, the in-point:
/// its timestamps start at 0, so the filter shifts them back to source time
/// first and burned subtitles and `trim` keep working unchanged.
fn seek_input(
    inputs: &[String],
    seeked: &mut Vec<(String, f64)>,
    idx: usize,
    path: &str,
    start: f64,
) -> (usize, Option<f64>) {
    if start < SEEK_MIN_SEC {
        return (idx, None);
    }
    let pos = match seeked.iter().position(|(p, ss)| p == path && (ss - start).abs() < 1e-6) {
        Some(k) => k,
        None => {
            seeked.push((path.to_string(), start));
            seeked.len() - 1
        }
    };
    (inputs.len() + pos, Some(start))
}

/// `seek_input` for a video segment: also returns the filter prefix to put
/// before `trim` (timestamp shift, then any subtitle burn).
fn seek_video_input(
    inputs: &[String],
    seeked: &mut Vec<(String, f64)>,
    idx: usize,
    path: &str,
    start: f64,
    sub: &str,
) -> (usize, String) {
    match seek_input(inputs, seeked, idx, path, start) {
        (n, Some(s)) => (n, format!("setpts=PTS+{s:.6}/TB,{sub}")),
        (n, None) => (n, sub.to_string()),
    }
}

const SEEK_MIN_SEC: f64 = 2.0;

/// Shortest span an export segment is padded to. Below one frame even at 120 fps, so a
/// one-frame clip is not stretched into its neighbour's frame (0.02s was 2 frames at 60 fps).

fn clip_input_index(inputs: &[String], plan: &ExportPlan, clip: &ClipDto) -> usize {
    let src = clip.source_path.as_deref().unwrap_or(&plan.source_path);
    inputs.iter().position(|p| p == src).unwrap_or(0)
}


fn export_composite(app: &AppHandle, ffmpeg: &Path, plan: &ExportPlan) -> Result<String, String> {
    let w = even_dim(plan.width.unwrap_or(1920), 1920);
    let h = even_dim(plan.height.unwrap_or(1080), 1080);
    let fps = plan.frame_rate.filter(|f| *f > 1.0 && *f < 240.0).unwrap_or(30.0);
    let inputs = collect_inputs(plan);
    let work = std::env::temp_dir().join(format!("grimcut-comp-{}", uuid_like()));
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let burn = match prepare_burn_subs(ffmpeg, plan, &work) {
        Ok(b) => b,
        Err(e) => {
            let _ = fs::remove_dir_all(&work);
            return Err(e);
        }
    };
    if burn.is_some() {
        let _ = app.emit("export-progress", "Burning subtitles…");
    }
    let slices = plan.comp_slices.as_ref().unwrap();
    let mut seeked: Vec<(String, f64)> = Vec::new();
    let mut fc = String::new();
    let mut vpads = String::new();
    for (i, slice) in slices.iter().enumerate() {
        let d = slice.duration.max(MIN_SPAN);
        if slice.layers.is_empty() {
            fc.push_str(&format!(
                "color=c=black:s={w}x{h}:r={fps}:d={d:.6},format=rgba,setsar=1[v{i}];"
            ));
        } else {
        fc.push_str(&format!(
            "color=c=black:s={w}x{h}:r={fps}:d={d:.6},format=rgba,setsar=1[bg{i}];"
        ));
        let mut prev = format!("bg{i}");
        for (j, layer) in slice.layers.iter().enumerate() {
            let idx = inputs
                .iter()
                .position(|p| p == &layer.source_path)
                .unwrap_or(0);
            let start = layer.source_start.max(0.0);
            let end = layer.source_end.max(start + MIN_SPAN);
            let sx = layer.scale_x.unwrap_or(layer.scale);
            let sy = layer.scale_y.unwrap_or(layer.scale);
            let (dw, dh) = contain_wh(layer.src_width, layer.src_height, w, h, sx, sy);
            let lab = format!("l{i}_{j}");
            let rot = layer.rotation;
            let blur = if layer.blur > 0.05 {
                format!(",gblur=sigma={:.2}", layer.blur.max(0.3))
            } else {
                String::new()
            };
            let sub = burn_prefix(&layer.source_path, &burn, plan);
            let (idx, sub) = seek_video_input(&inputs, &mut seeked, idx, &layer.source_path, start, &sub);
            let key = layer.key.as_ref().map(|k| key_filter(k, &lab)).unwrap_or_default();
            if rot.abs() > 0.05 {
                fc.push_str(&format!(
                    "[{idx}:v]{sub}trim=start={start:.6}:end={end:.6},setpts=PTS-STARTPTS{key},scale={dw}:{dh}:flags=bicubic,format=rgba,rotate={rad:.6}:ow=rotw(iw):oh=roth(ih):c=none{blur}[{lab}];",
                    rad = rot * std::f64::consts::PI / 180.0
                ));
            } else if !blur.is_empty() {
                fc.push_str(&format!(
                    "[{idx}:v]{sub}trim=start={start:.6}:end={end:.6},setpts=PTS-STARTPTS{key},scale={dw}:{dh}:flags=bicubic,format=rgba{blur}[{lab}];"
                ));
            } else {
                fc.push_str(&format!(
                    "[{idx}:v]{sub}trim=start={start:.6}:end={end:.6},setpts=PTS-STARTPTS{key},scale={dw}:{dh}:flags=bicubic,format=rgba[{lab}];"
                ));
            }
            let out = if j + 1 == slice.layers.len() {
                format!("v{i}")
            } else {
                format!("t{i}_{j}")
            };
            fc.push_str(&format!(
                "[{prev}][{lab}]overlay=x=(main_w-overlay_w)/2+{x:.2}:y=(main_h-overlay_h)/2+{y:.2}:shortest=1:format=auto[{out}];",
                x = layer.x,
                y = layer.y
            ));
            prev = out;
        }
        } // else layers
        let mut vlab = format!("v{i}");
        for (k, tx) in slice.texts.iter().enumerate() {
            if tx.text.trim().is_empty() {
                continue;
            }
            let nxt = format!("vtx{i}_{k}");
            fc.push_str(&drawtext_filter(&vlab, &nxt, tx, w, h));
            vlab = nxt;
        }
        vpads.push_str(&format!("[{vlab}]"));
    }
    fc.push_str(&format!(
        "{}concat=n={}:v=1:a=0,format=yuv420p,setsar=1[vout];",
        vpads,
        slices.len()
    ));

    append_audio_mix(&mut fc, &inputs, &mut seeked, plan);
    if plan.is_gif() {
        return run_gif_encode(app, ffmpeg, plan, &inputs, &seeked, &fc, &work, w, fps);
    }

    let filter_path = work.join("filter.txt");
    fs::write(&filter_path, &fc).map_err(|e| e.to_string())?;
    let filter_arg = filter_path.to_string_lossy().into_owned();
    run_filtered_encode(app, ffmpeg, plan, &inputs, &seeked, &filter_arg, &work, fps, (w, h))
}

fn export_reencode(app: &AppHandle, ffmpeg: &Path, plan: &ExportPlan) -> Result<String, String> {
    if plan
        .comp_slices
        .as_ref()
        .map(|s| !s.is_empty())
        .unwrap_or(false)
    {
        return export_composite(app, ffmpeg, plan);
    }
    let w = even_dim(plan.width.unwrap_or(1920), 1920);
    let h = even_dim(plan.height.unwrap_or(1080), 1080);
    let fps = plan.frame_rate.filter(|f| *f > 1.0 && *f < 240.0).unwrap_or(30.0);
    let inputs = collect_inputs(plan);

    let work = std::env::temp_dir().join(format!("grimcut-export-{}", uuid_like()));
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let burn = match prepare_burn_subs(ffmpeg, plan, &work) {
        Ok(b) => b,
        Err(e) => {
            let _ = fs::remove_dir_all(&work);
            return Err(e);
        }
    };
    if burn.is_some() {
        let _ = app.emit("export-progress", "Burning subtitles…");
    }

    let mut seeked: Vec<(String, f64)> = Vec::new();
    let mut fc = String::new();
    let mut vpads = String::new();
    for (i, clip) in plan.clips.iter().enumerate() {
        if clip.gap {
            let d = clip.duration.max(MIN_SPAN);
            fc.push_str(&format!(
                "color=c=black:s={w}x{h}:r={fps}:d={d:.6},format=yuv420p,setsar=1[v{i}];"
            ));
        } else {
            let start = clip.source_start.max(0.0);
            let end = clip.source_end.max(start + MIN_SPAN);
            let idx = clip_input_index(&inputs, plan, clip);
            let src = clip.source_path.as_deref().unwrap_or(&plan.source_path);
            let sub = burn_prefix(src, &burn, plan);
            let (idx, sub) = seek_video_input(&inputs, &mut seeked, idx, src, start, &sub);
            fc.push_str(&format!(
                "[{idx}:v]{sub}trim=start={start:.6}:end={end:.6},setpts=PTS-STARTPTS,scale={w}:{h}:flags=bicubic,format=yuv420p,setsar=1[v{i}];"
            ));
        }
        vpads.push_str(&format!("[v{i}]"));
    }
    fc.push_str(&format!(
        "{}concat=n={}:v=1:a=0[vout];",
        vpads,
        plan.clips.len()
    ));

    append_audio_mix(&mut fc, &inputs, &mut seeked, plan);
    if plan.is_gif() {
        return run_gif_encode(app, ffmpeg, plan, &inputs, &seeked, &fc, &work, w, fps);
    }

    let filter_path = work.join("filter.txt");
    fs::write(&filter_path, &fc).map_err(|e| e.to_string())?;
    let filter_arg = filter_path.to_string_lossy().into_owned();
    run_filtered_encode(app, ffmpeg, plan, &inputs, &seeked, &filter_arg, &work, fps, (w, h))
}

