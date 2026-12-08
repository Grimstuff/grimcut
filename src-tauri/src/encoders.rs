//! GPU/CPU encoder selection, quality/CRF mapping, AMD AV1 alignment, and GIF two-pass encoding.

use crate::ffmpeg::{emit_prog, ffmpeg_bin, hidden_command, plan_secs, run_cmd, run_ffmpeg_progress, run_ffmpeg_progress_span, trim_ffmpeg_err};
use crate::types::{ExportCodecDto, ExportPlan};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::AppHandle;

#[derive(Clone)]
pub(crate) struct EncoderOpt {
    pub(crate) id: &'static str,
    pub(crate) label: &'static str,
    pub(crate) args: Vec<&'static str>,
}

fn gpu_adapter_names() -> String {
    let ps = r#"Get-CimInstance Win32_VideoController | ForEach-Object { $_.Name }"#;
    if let Ok(out) = hidden_command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", ps])
        .output()
    {
        return String::from_utf8_lossy(&out.stdout).to_lowercase();
    }
    String::new()
}

fn encoder_priority() -> Vec<&'static str> {
    let gpus = gpu_adapter_names();
    let amd = gpus.contains("amd") || gpus.contains("radeon") || gpus.contains("advanced micro");
    let nvidia = gpus.contains("nvidia") || gpus.contains("geforce") || gpus.contains("quadro");
    let intel = gpus.contains("intel") || gpus.contains("uhd") || gpus.contains("iris");
    let mut order = Vec::new();
    if nvidia {
        order.push("h264_nvenc");
    }
    if amd {
        order.push("h264_amf");
    }
    if intel {
        order.push("h264_qsv");
    }
    for id in ["h264_nvenc", "h264_amf", "h264_qsv"] {
        if !order.contains(&id) {
            order.push(id);
        }
    }
    order.push("libx264");
    order
}

pub(crate) fn encoder_catalog() -> [EncoderOpt; 5] {
    [
        EncoderOpt {
            id: "h264_nvenc",
            label: "NVIDIA NVENC",
            args: vec!["-c:v", "h264_nvenc", "-cq", "19", "-preset", "p4", "-pix_fmt", "yuv420p"],
        },
        EncoderOpt {
            id: "h264_amf",
            label: "AMD AMF",
            args: vec![
                "-c:v",
                "h264_amf",
                "-usage",
                "transcoding",
                "-quality",
                "balanced",
                "-pix_fmt",
                "yuv420p",
            ],
        },
        EncoderOpt {
            id: "h264_qsv",
            label: "Intel Quick Sync",
            args: vec!["-c:v", "h264_qsv", "-global_quality", "22", "-pix_fmt", "yuv420p"],
        },
        EncoderOpt {
            id: "h264_nvenc",
            label: "NVIDIA NVENC",
            args: vec!["-c:v", "h264_nvenc", "-cq", "19", "-preset", "medium", "-pix_fmt", "yuv420p"],
        },
        EncoderOpt {
            id: "libx264",
            label: "CPU (libx264)",
            args: vec!["-c:v", "libx264", "-crf", "18", "-preset", "medium", "-pix_fmt", "yuv420p"],
        },
    ]
}

pub(crate) fn hevc_catalog() -> [EncoderOpt; 4] {
    [
        EncoderOpt {
            id: "hevc_nvenc",
            label: "NVIDIA HEVC",
            args: vec!["-c:v", "hevc_nvenc", "-cq", "22", "-preset", "p4", "-pix_fmt", "yuv420p", "-tag:v", "hvc1"],
        },
        EncoderOpt {
            id: "hevc_amf",
            label: "AMD HEVC",
            args: vec![
                "-c:v",
                "hevc_amf",
                "-usage",
                "transcoding",
                "-quality",
                "balanced",
                "-pix_fmt",
                "yuv420p",
                "-tag:v",
                "hvc1",
            ],
        },
        EncoderOpt {
            id: "hevc_qsv",
            label: "Intel HEVC",
            args: vec!["-c:v", "hevc_qsv", "-global_quality", "22", "-pix_fmt", "yuv420p", "-tag:v", "hvc1"],
        },
        EncoderOpt {
            id: "libx265",
            label: "CPU (libx265)",
            args: vec!["-c:v", "libx265", "-crf", "22", "-preset", "medium", "-pix_fmt", "yuv420p", "-tag:v", "hvc1"],
        },
    ]
}

pub(crate) fn av1_catalog() -> [EncoderOpt; 4] {
    [
        EncoderOpt {
            id: "av1_nvenc",
            label: "NVIDIA AV1",
            args: vec!["-c:v", "av1_nvenc", "-cq", "28", "-preset", "p4", "-pix_fmt", "yuv420p"],
        },
        EncoderOpt {
            id: "av1_amf",
            label: "AMD AV1",
            args: vec![
                "-c:v",
                "av1_amf",
                "-usage",
                "transcoding",
                "-quality",
                "balanced",
                "-pix_fmt",
                "yuv420p",
            ],
        },
        EncoderOpt {
            id: "av1_qsv",
            label: "Intel AV1",
            args: vec!["-c:v", "av1_qsv", "-global_quality", "28", "-pix_fmt", "yuv420p"],
        },
        EncoderOpt {
            id: "libsvtav1",
            label: "CPU (SVT-AV1)",
            args: vec!["-c:v", "libsvtav1", "-crf", "28", "-preset", "6", "-pix_fmt", "yuv420p"],
        },
    ]
}

fn sibling_encoder(h264_id: &str, family: &str) -> Option<&'static str> {
    Some(match (h264_id, family) {
        ("h264_nvenc", "hevc") => "hevc_nvenc",
        ("h264_amf", "hevc") => "hevc_amf",
        ("h264_qsv", "hevc") => "hevc_qsv",
        ("libx264", "hevc") => "libx265",
        ("h264_nvenc", "av1") => "av1_nvenc",
        ("h264_amf", "av1") => "av1_amf",
        ("h264_qsv", "av1") => "av1_qsv",
        ("libx264", "av1") => "libsvtav1",
        _ => return None,
    })
}

fn strip_av_flag(args: &mut Vec<String>, keys: &[&str]) {
    let mut i = 0;
    while i < args.len() {
        if keys.contains(&args[i].as_str()) {
            args.remove(i);
            if i < args.len() && !args[i].starts_with('-') {
                args.remove(i);
            }
        } else {
            i += 1;
        }
    }
}

fn bufsize_of(br: &str) -> String {
    let s = br.trim().to_ascii_lowercase();
    let (n, k) = if let Some(v) = s.strip_suffix('k') {
        (v.parse::<f64>().unwrap_or(2500.0), "k")
    } else if let Some(v) = s.strip_suffix('m') {
        (v.parse::<f64>().unwrap_or(8.0), "M")
    } else {
        (s.parse::<f64>().unwrap_or(2_500_000.0), "")
    };
    if k.is_empty() {
        format!("{}", (n * 2.0).round() as i64)
    } else {
        format!("{}{k}", (n * 2.0).round() as i64)
    }
}

fn map_nvenc_preset(p: &str) -> &'static str {
    match p {
        "ultrafast" | "superfast" | "veryfast" => "p1",
        "faster" => "p2",
        "fast" => "p3",
        "slow" => "p6",
        "slower" | "veryslow" => "p7",
        _ => "p4",
    }
}

fn pick_family(ffmpeg: &Path, family: &str, gpu_only: bool) -> Vec<EncoderOpt> {
    let catalog: Vec<EncoderOpt> = match family {
        "hevc" => hevc_catalog().into_iter().collect(),
        "av1" => av1_catalog().into_iter().collect(),
        _ => working_encoders(ffmpeg),
    };
    let mut out = Vec::new();
    for h264_id in encoder_priority() {
        let Some(id) = sibling_encoder(h264_id, family) else { continue };
        if gpu_only && (id.starts_with("lib") || id == "libsvtav1") {
            continue;
        }
        if let Some(opt) = catalog.iter().find(|e| e.id == id) {
            if out.iter().any(|p: &EncoderOpt| p.id == opt.id) {
                continue;
            }
            if encoder_smoke_test(ffmpeg, &opt.args) {
                out.push(opt.clone());
            }
        }
    }
    if !gpu_only {
        let cpu_id = if family == "hevc" {
            "libx265"
        } else if family == "av1" {
            "libsvtav1"
        } else {
            "libx264"
        };
        if let Some(opt) = catalog.iter().find(|e| e.id == cpu_id) {
            if !out.iter().any(|p| p.id == opt.id) && encoder_smoke_test(ffmpeg, &opt.args) {
                out.push(opt.clone());
            }
        }
    }
    out
}

pub(crate) fn pick_encoders(ffmpeg: &Path, plan: &ExportPlan) -> Vec<EncoderOpt> {
    match plan.encoder.as_deref().unwrap_or("auto") {
        "auto" | "h264" | "libx264" => working_encoders(ffmpeg),
        "hevc" | "libx265" => pick_family(ffmpeg, "hevc", false),
        "av1" | "libsvtav1" => pick_family(ffmpeg, "av1", false),
        other => working_encoders(ffmpeg)
            .into_iter()
            .filter(|e| e.id == other)
            .collect(),
    }
}

fn codec_row(id: &str, name: &str, encoders: &[EncoderOpt]) -> Option<ExportCodecDto> {
    if encoders.is_empty() {
        return None;
    }
    let hw = encoders.iter().any(|e| !e.id.starts_with("lib"));
    Some(ExportCodecDto {
        id: id.into(),
        label: if hw {
            name.into()
        } else {
            format!("{name}*")
        },
    })
}

fn probe_export_codecs(ffmpeg: &Path) -> Vec<ExportCodecDto> {
    let mut out = Vec::new();
    if let Some(row) = codec_row("h264", "H.264", &working_encoders(ffmpeg)) {
        out.push(row);
    }
    if let Some(row) = codec_row("hevc", "H.265", &pick_family(ffmpeg, "hevc", false)) {
        out.push(row);
    }
    if let Some(row) = codec_row("av1", "AV1", &pick_family(ffmpeg, "av1", false)) {
        out.push(row);
    }
    out
}

#[tauri::command]
pub(crate) async fn list_export_codecs(app: AppHandle) -> Result<Vec<ExportCodecDto>, String> {
    static CACHE: std::sync::OnceLock<Vec<ExportCodecDto>> = std::sync::OnceLock::new();
    if let Some(c) = CACHE.get() {
        return Ok(c.clone());
    }
    let ffmpeg = ffmpeg_bin(&app, "ffmpeg");
    let list = tauri::async_runtime::spawn_blocking(move || probe_export_codecs(&ffmpeg))
        .await
        .map_err(|e| e.to_string())?;
    let _ = CACHE.set(list.clone());
    Ok(list)
}

pub(crate) fn video_encode_args(enc: &EncoderOpt, plan: &ExportPlan, fps: f64) -> Vec<String> {
    let mut args: Vec<String> = enc.args.iter().map(|s| (*s).to_string()).collect();
    let profile = plan.profile.as_deref().unwrap_or("quick");
    if let Some(br) = plan.video_bitrate.as_deref() {
        strip_av_flag(
            &mut args,
            &["-cq", "-crf", "-global_quality", "-b:v", "-maxrate", "-bufsize", "-rc"],
        );
        if enc.id.contains("nvenc") {
            args.extend(["-rc".into(), "vbr".into()]);
        }
        args.extend([
            "-b:v".into(),
            br.into(),
            "-maxrate".into(),
            br.into(),
            "-bufsize".into(),
            bufsize_of(br),
        ]);
    } else if let Some(crf) = plan.crf {
        strip_av_flag(&mut args, &["-cq", "-crf", "-global_quality"]);
        if enc.id.contains("nvenc") {
            // -b:v 0 lifts NVENC's default 2M target so -cq alone sets quality.
            strip_av_flag(&mut args, &["-rc", "-b:v"]);
            args.extend(["-rc".into(), "vbr".into(), "-cq".into(), crf.to_string(), "-b:v".into(), "0".into()]);
        } else if enc.id.contains("amf") {
            // AMF ignores -crf; constant-QP is its quality knob. AV1 QP runs 0-255.
            strip_av_flag(&mut args, &["-rc", "-qp_i", "-qp_p", "-qp_b"]);
            let qp = if enc.id.starts_with("av1") { (crf * 4).clamp(0, 255) } else { crf.clamp(0, 51) };
            args.extend(["-rc".into(), "cqp".into(), "-qp_i".into(), qp.to_string(), "-qp_p".into(), qp.to_string()]);
            if enc.id.starts_with("h264") {
                args.extend(["-qp_b".into(), qp.to_string()]);
            }
        } else if enc.id.contains("qsv") {
            args.extend(["-global_quality".into(), crf.to_string()]);
        } else {
            args.extend(["-crf".into(), crf.to_string()]);
        }
    }
    if let Some(p) = plan.x264_preset.as_deref() {
        strip_av_flag(&mut args, &["-preset", "-quality"]);
        if enc.id.contains("nvenc") {
            args.extend(["-preset".into(), map_nvenc_preset(p).into()]);
        } else if enc.id.contains("amf") {
            let q = if p.contains("fast") { "speed" } else if p.contains("slow") { "quality" } else { "balanced" };
            args.extend(["-quality".into(), q.into()]);
        } else {
            args.extend(["-preset".into(), p.into()]);
        }
    }
    if profile == "youtube" {
        args.extend(["-profile:v".into(), "high".into()]);
        let g = ((fps.max(24.0)) * 2.0).round() as i32;
        args.extend(["-g".into(), g.to_string(), "-bf".into(), "2".into()]);
    }
    if !args.windows(2).any(|w| w[0] == "-movflags") {
        args.extend(["-movflags".into(), "+faststart".into()]);
    }
    args
}

pub(crate) fn h264_safe_output(path: &str) -> String {
    let p = PathBuf::from(path);
    match p
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("mp4")
        .to_ascii_lowercase()
        .as_str()
    {
        "webm" | "gif" | "webp" => p.with_extension("mp4").to_string_lossy().into_owned(),
        _ => path.to_string(),
    }
}

pub(crate) fn run_filtered_encode(
    app: &AppHandle,
    ffmpeg: &Path,
    plan: &ExportPlan,
    inputs: &[String],
    seeked: &[(String, f64)],
    filter_arg: &str,
    work: &Path,
    fps: f64,
    size: (i32, i32),
) -> Result<String, String> {
    let attempts = pick_encoders(ffmpeg, plan);
    if attempts.is_empty() {
        let _ = fs::remove_dir_all(work);
        return Err("No matching encoder available.".into());
    }
    let audio_br = plan.audio_bitrate.as_deref().unwrap_or("192k");
    let dur = plan_secs(plan).max(0.05);
    // Only WebMs that really carry an alpha layer get the libvpx decoder;
    // everything else uses FFmpeg's native VP8/VP9 decoder, which accepts
    // streams libvpx rejects ("Invalid frame size in index").
    let ffprobe = ffmpeg_bin(app, "ffprobe");
    let all: Vec<(&String, f64)> = inputs
        .iter()
        .map(|p| (p, 0.0))
        .chain(seeked.iter().map(|(p, ss)| (p, *ss)))
        .collect();
    let mut alpha_dec: std::collections::HashMap<String, Option<&'static str>> =
        std::collections::HashMap::new();
    for (inp, _) in &all {
        if !alpha_dec.contains_key(inp.as_str()) {
            alpha_dec.insert((*inp).clone(), vpx_alpha_decoder(&ffprobe, inp));
        }
    }
    let mut use_libvpx = alpha_dec.values().any(|d| d.is_some());
    let mut last_err = String::from("encode failed");
    let mut i = 0;
    while i < attempts.len() {
        let enc = &attempts[i];
        let label = format!("Encoding {}…", enc.label);
        emit_prog(app, &label, 0.0);
        let mut args: Vec<String> = vec!["-hide_banner".into(), "-y".into()];
        for (inp, ss) in &all {
            if use_libvpx {
                if let Some(dec) = alpha_dec.get(inp.as_str()).copied().flatten() {
                    // libvpx keeps VP8/VP9 WebM alpha (alpha_mode=1); the native
                    // decoder drops it.
                    args.push("-c:v".into());
                    args.push(dec.into());
                }
            }
            if *ss > 0.0 {
                args.push("-ss".into());
                args.push(format!("{ss:.6}"));
            }
            args.push("-i".into());
            args.push((*inp).clone());
        }
        let mut graph = filter_arg.to_string();
        let mut vmap = "[vout]";
        if enc.id == "av1_amf" {
            let (aw, ah) = amf_av1_size(size.0, size.1);
            if (aw, ah) != size {
                // AMD's AV1 encoder pads frames to 64x16 blocks and writes the
                // padded size into the file (1440x1080 came out 1472x1082 with
                // black bars, and X turned it green). Hand it an aligned size.
                let amf = work.join("filter_av1_amf.txt");
                let base = fs::read_to_string(filter_arg).map_err(|e| e.to_string())?;
                let fc = format!("{base}[vout]scale={aw}:{ah}:flags=lanczos,setsar=1[vamf];");
                fs::write(&amf, fc).map_err(|e| e.to_string())?;
                graph = amf.to_string_lossy().into_owned();
                vmap = "[vamf]";
            }
        }
        args.extend([
            "-/filter_complex".into(),
            graph,
            "-map".into(),
            vmap.into(),
        ]);
        if plan.has_audio {
            args.extend([
                "-map".into(),
                "[aout]".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                audio_br.into(),
            ]);
        } else {
            args.push("-an".into());
        }
        args.extend(video_encode_args(enc, plan, fps));
        // Source chapter markers keep their episode timestamps and stretch the
        // seek bar past the cut. Subs are burned, not copied as a stream.
        args.extend(["-map_chapters".into(), "-1".into(), "-dn".into(), "-sn".into()]);
        args.push(plan.output_path.clone());
        let (err, code) = run_ffmpeg_progress(app, ffmpeg, &args, dur, &label)?;
        if code == 0 {
            emit_prog(app, &format!("Encoded with {}.", enc.label), 100.0);
            let _ = fs::remove_dir_all(work);
            return Ok(enc.label.to_string());
        }
        last_err = trim_ffmpeg_err(&err);
        if last_err.to_ascii_lowercase().contains("cancel") {
            let _ = fs::remove_dir_all(work);
            return Err(last_err);
        }
        if use_libvpx && is_decoder_failure(&err) {
            // The encoder never got a frame, so trying the next one would fail
            // the same way. Retry this encoder with the native decoder instead
            // (transparency is lost, the export is not).
            use_libvpx = false;
            emit_prog(
                app,
                "WebM alpha decode failed, retrying without transparency…",
                0.0,
            );
            continue;
        }
        let next = attempts.get(i + 1).map(|e| e.label).unwrap_or("give up");
        emit_prog(
            app,
            &format!("{} failed, encoding with {next}…", enc.label),
            0.0,
        );
        i += 1;
    }
    let _ = fs::remove_dir_all(work);
    Err(last_err)
}

/// GIF frame rate and width for a plan: 25 fps and the canvas width unless
/// the plan asks otherwise, never above the timeline's own rate or size.
fn gif_dims(plan: &ExportPlan, canvas_w: i32, fps: f64) -> (f64, i32) {
    let want = plan.gif_fps.filter(|f| *f >= 1.0).unwrap_or(25.0).min(fps.max(1.0));
    let gif_fps = gif_exact_fps(want);
    let width = plan
        .gif_width
        .filter(|w| *w >= 16)
        .unwrap_or(canvas_w)
        .min(canvas_w.max(16));
    (gif_fps, width)
}

/// GIF stores each frame's delay in whole hundredths of a second, so 30 fps
/// (3.33 cs) plays as an uneven 3-3-4 cs judder. Round the delay up to a
/// whole number of hundredths (never faster than asked): 30 -> 25, 15 -> 14.3,
/// while 10, 20, 25, 33.3 and 50 stay exact.
fn gif_exact_fps(want: f64) -> f64 {
    let cs = (100.0 / want.max(1.0) - 1e-6).ceil().clamp(2.0, 100.0);
    100.0 / cs
}

/// The filter chain that turns the timeline's `[vout]` into GIF-sized frames.
/// `framerate` places each GIF frame at its real time and blends the two
/// nearest timeline frames, so motion stays even when the rates don't divide
/// (60 -> 25). `fps` (nearest frame) was not safe even for whole ratios: the
/// canvas composite can land its 60 fps frames half a frame off the source,
/// and fps=30 then hit the repeated half of doubled frames every third frame.
fn gif_frames_chain(gif_fps: f64, width: i32) -> String {
    format!("[vout]framerate=fps={gif_fps:.4},scale={width}:-1:flags=lanczos")
}

/// Two-pass GIF: pass 1 builds one 256-colour palette from the whole
/// timeline (palettegen, weighted to moving areas), pass 2 maps every frame
/// onto it with error-diffusion dithering (paletteuse). One pass with
/// `split` would hold every frame in memory until the palette is ready.
pub(crate) fn run_gif_encode(
    app: &AppHandle,
    ffmpeg: &Path,
    plan: &ExportPlan,
    inputs: &[String],
    seeked: &[(String, f64)],
    fc: &str,
    work: &Path,
    canvas_w: i32,
    fps: f64,
) -> Result<String, String> {
    let result = gif_passes(app, ffmpeg, plan, inputs, seeked, fc, work, canvas_w, fps);
    let _ = fs::remove_dir_all(work);
    result
}

fn gif_passes(
    app: &AppHandle,
    ffmpeg: &Path,
    plan: &ExportPlan,
    inputs: &[String],
    seeked: &[(String, f64)],
    fc: &str,
    work: &Path,
    canvas_w: i32,
    fps: f64,
) -> Result<String, String> {
    let dur = plan_secs(plan).max(0.05);
    let (gif_fps, width) = gif_dims(plan, canvas_w, fps);
    let base = fc.trim_end_matches(';');
    let frames = gif_frames_chain(gif_fps, width);
    let mut input_args: Vec<String> = Vec::new();
    for (inp, ss) in inputs
        .iter()
        .map(|p| (p, 0.0))
        .chain(seeked.iter().map(|(p, ss)| (p, *ss)))
    {
        if ss > 0.0 {
            input_args.push("-ss".into());
            input_args.push(format!("{ss:.6}"));
        }
        input_args.push("-i".into());
        input_args.push(inp.clone());
    }
    let palette_idx = inputs.len() + seeked.len();
    let palette = work.join("palette.png");

    // Pass 1: palette. The null output only keeps the progress bar moving
    // (the palette itself is written once, at the end).
    let f1 = work.join("gif-palette.txt");
    fs::write(
        &f1,
        format!("{base};{frames},split[gp][gn];[gp]palettegen=stats_mode=diff[pal]"),
    )
    .map_err(|e| e.to_string())?;
    let label1 = "GIF: building colour palette…";
    emit_prog(app, label1, 0.0);
    let mut args: Vec<String> = vec!["-hide_banner".into(), "-y".into()];
    args.extend(input_args.iter().cloned());
    args.extend([
        "-/filter_complex".into(),
        f1.to_string_lossy().into_owned(),
        "-map".into(),
        "[pal]".into(),
        "-frames:v".into(),
        "1".into(),
        "-update".into(),
        "1".into(),
        palette.to_string_lossy().into_owned(),
        "-map".into(),
        "[gn]".into(),
        "-f".into(),
        "null".into(),
        "-".into(),
    ]);
    let (err, code) = run_ffmpeg_progress_span(app, ffmpeg, &args, dur, label1, 0.0, 40.0)?;
    if code != 0 || !palette.exists() {
        return Err(trim_ffmpeg_err(&err));
    }

    // Pass 2: frames mapped onto the palette.
    let f2 = work.join("gif-encode.txt");
    fs::write(
        &f2,
        format!(
            "{base};{frames}[gx];[gx][{palette_idx}:v]paletteuse=dither=sierra2_4a:diff_mode=rectangle[vgif]"
        ),
    )
    .map_err(|e| e.to_string())?;
    let label2 = "GIF: encoding…";
    emit_prog(app, label2, 40.0);
    let mut args: Vec<String> = vec!["-hide_banner".into(), "-y".into()];
    args.extend(input_args);
    args.extend([
        "-i".into(),
        palette.to_string_lossy().into_owned(),
        "-/filter_complex".into(),
        f2.to_string_lossy().into_owned(),
        "-map".into(),
        "[vgif]".into(),
        "-an".into(),
        "-sn".into(),
        "-dn".into(),
        "-map_chapters".into(),
        "-1".into(),
        "-c:v".into(),
        "gif".into(),
        "-loop".into(),
        "0".into(),
        plan.output_path.clone(),
    ]);
    let (err, code) = run_ffmpeg_progress_span(app, ffmpeg, &args, dur, label2, 40.0, 100.0)?;
    if code != 0 {
        return Err(trim_ffmpeg_err(&err));
    }
    emit_prog(app, "GIF saved.", 100.0);
    Ok(format!("{width} px wide, {} fps", fmt_fps(gif_fps)))
}

fn fmt_fps(f: f64) -> String {
    if (f - f.round()).abs() < 0.01 {
        format!("{}", f.round() as i64)
    } else {
        format!("{f:.2}")
    }
}

/// The libvpx decoder to force for a WebM whose first video stream has an
/// alpha layer, or None to let FFmpeg pick its native decoder.
fn vpx_alpha_decoder(ffprobe: &Path, path: &str) -> Option<&'static str> {
    if !path.to_ascii_lowercase().ends_with(".webm") {
        return None;
    }
    let (stdout, _, code) = run_cmd(
        ffprobe,
        &[
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=codec_name:stream_tags",
            "-of",
            "json",
            path,
        ],
    )
    .ok()?;
    if code != 0 {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(&stdout).ok()?;
    vpx_alpha_decoder_from_probe(&v["streams"][0])
}

pub(crate) fn vpx_alpha_decoder_from_probe(stream: &serde_json::Value) -> Option<&'static str> {
    let alpha = stream["tags"]
        .as_object()?
        .iter()
        .any(|(k, val)| k.eq_ignore_ascii_case("alpha_mode") && val.as_str().map(str::trim) == Some("1"));
    if !alpha {
        return None;
    }
    match stream["codec_name"].as_str()? {
        "vp9" => Some("libvpx-vp9"),
        "vp8" => Some("libvpx"),
        _ => None,
    }
}

pub(crate) fn is_decoder_failure(stderr: &str) -> bool {
    let l = stderr.to_ascii_lowercase();
    l.contains("failed to decode frame")
        || l.contains("error submitting packet to decoder")
        || l.contains("decode error rate")
        || l.contains("[dec:libvpx")
}

fn encoder_smoke_test(ffmpeg: &Path, args: &[&str]) -> bool {
    // AMD VCN/AMF rejects tiny frames (128x72 → Init error 5). 640x360 is safe
    // for AMF, NVENC, and QSV.
    let mut cmd = vec![
        "-hide_banner",
        "-nostdin",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "color=c=black:s=640x360:d=0.25:r=30",
    ];
    cmd.extend_from_slice(args);
    cmd.extend_from_slice(&["-frames:v", "8", "-f", "null", "-"]);
    matches!(run_cmd(ffmpeg, &cmd), Ok((_, _, 0)))
}

/// Encoders that actually work on this machine, GPU-first (not merely compiled into FFmpeg).
fn working_encoders(ffmpeg: &Path) -> Vec<EncoderOpt> {
    static CACHE: std::sync::OnceLock<Vec<EncoderOpt>> = std::sync::OnceLock::new();
    if let Some(c) = CACHE.get() {
        return c.clone();
    }
    let catalog = encoder_catalog();
    let mut picked: Vec<EncoderOpt> = Vec::new();
    for id in encoder_priority() {
        for opt in catalog.iter() {
            if opt.id != id {
                continue;
            }
            if picked.iter().any(|p| p.args == opt.args) {
                continue;
            }
            if encoder_smoke_test(ffmpeg, &opt.args) {
                picked.push(EncoderOpt {
                    id: opt.id,
                    label: opt.label,
                    args: opt.args.clone(),
                });
            }
        }
    }
    if !picked.iter().any(|p| p.id == "libx264") {
        if let Some(cpu) = catalog.iter().find(|o| o.id == "libx264") {
            picked.push(EncoderOpt {
                id: cpu.id,
                label: cpu.label,
                args: cpu.args.clone(),
            });
        }
    }
    CACHE.get_or_init(|| picked.clone()).clone()
}


/// AMD's AV1 hardware encodes in 64x16 blocks and, instead of cropping the
/// padding away, ships it as picture (bars on the right/bottom, odd sizes like
/// 1082 that upload sites mangle). Pick the 64x16-aligned size nearest in shape
/// to `w`x`h`; the stretch stays under 1% at 720p and up.
pub(crate) fn amf_av1_size(w: i32, h: i32) -> (i32, i32) {
    if w % 64 == 0 && h % 16 == 0 {
        return (w, h);
    }
    let aspect = w as f64 / h.max(1) as f64;
    let mut best = (w, h);
    let mut best_score = f64::MAX;
    let base = (w as f64 / 64.0).round() as i32;
    for k in (base - 1).max(1)..=base + 1 {
        let aw = k * 64;
        let ah = ((aw as f64 / aspect / 16.0).round() as i32).max(1) * 16;
        let shape = ((aw as f64 / ah as f64) / aspect - 1.0).abs();
        // Growing a little beats throwing pixels away.
        let grow = (aw * ah) as f64 / (w * h).max(1) as f64 - 1.0;
        let score = shape * 10.0 + if grow < 0.0 { -grow * 2.0 } else { grow };
        if score < best_score {
            best_score = score;
            best = (aw, ah);
        }
    }
    best
}


#[cfg(test)]
mod gif_tests {
    use super::*;

    #[test]
    fn gif_rates_land_on_whole_hundredths() {
        assert_eq!(gif_exact_fps(10.0), 10.0);
        assert_eq!(gif_exact_fps(20.0), 20.0);
        assert_eq!(gif_exact_fps(25.0), 25.0);
        assert_eq!(gif_exact_fps(50.0), 50.0);
        assert_eq!(gif_exact_fps(30.0), 25.0);
        assert!((gif_exact_fps(100.0 / 3.0 + 0.001) - 100.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn gif_frames_are_resampled_by_time() {
        assert_eq!(
            gif_frames_chain(25.0, 480),
            "[vout]framerate=fps=25.0000,scale=480:-1:flags=lanczos"
        );
    }
}

