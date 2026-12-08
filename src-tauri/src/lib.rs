mod agent;
mod ck;
mod encoders;
mod export;
mod ffmpeg;
mod filmstrip;
mod filters;
mod probe;
mod proxy;
mod subtitles;
mod types;

pub(crate) use ffmpeg::{ffmpeg_bin, hidden_command, off_thread, run_cmd, trim_ffmpeg_err, uuid_like};
pub(crate) use filters::{key_filter, key_is_blue};
pub(crate) use types::KeyDto;

use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

#[tauri::command]
fn set_aspect_lock(aspect: f64, extra: f64, enabled: bool) {
    grimdeck_core::window::aspect_lock::set_lock(aspect, extra, enabled);
}

#[tauri::command]
fn suggest_save(path: String) -> String {
    let p = PathBuf::from(&path);
    let dir = p.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    let stem = p
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    let ext = "mp4";
    let candidate = dir.join(format!("{stem}_edited.{ext}"));
    if !candidate.exists() {
        return candidate.to_string_lossy().into_owned();
    }
    for i in 2..1000 {
        let c = dir.join(format!("{stem}_edited_{i}.{ext}"));
        if !c.exists() {
            return c.to_string_lossy().into_owned();
        }
    }
    candidate.to_string_lossy().into_owned()
}


#[tauri::command]
fn log_frontend_error(app: AppHandle, message: String) -> Result<String, String> {
    use std::io::Write;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let stamp = format!(
        "{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    );
    let body = format!("\n===== {ts} ({stamp}) =====\n{message}\n");

    let mut written: Option<PathBuf> = None;
    let mut last_err = String::from("could not write crash log");

    let mut targets: Vec<PathBuf> = Vec::new();
    if let Ok(dir) = app.path().app_log_dir() {
        let _ = fs::create_dir_all(&dir);
        targets.push(dir.join("crash.log"));
    }
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("logs")
        .join("grimcut-crash.log");
    if let Some(parent) = dev.parent() {
        let _ = fs::create_dir_all(parent);
    }
    targets.push(dev);

    for path in targets {
        match fs::OpenOptions::new().create(true).append(true).open(&path) {
            Ok(mut f) => {
                if f.write_all(body.as_bytes()).is_ok() {
                    written = Some(path);
                }
            }
            Err(e) => last_err = e.to_string(),
        }
    }
    written
        .map(|p| p.to_string_lossy().into_owned())
        .ok_or(last_err)
}

#[tauri::command]
fn append_play_log(app: AppHandle, line: String) -> Result<(), String> {
    use std::io::Write;
    let mut paths = Vec::new();
    if let Ok(dir) = app.path().app_log_dir() {
        let _ = fs::create_dir_all(&dir);
        paths.push(dir.join("playback.log"));
    }
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("logs")
        .join("playback.log");
    if let Some(parent) = dev.parent() {
        let _ = fs::create_dir_all(parent);
    }
    paths.push(dev);
    let body = format!("{line}\n");
    for path in paths {
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = f.write_all(body.as_bytes());
        }
    }
    Ok(())
}


#[tauri::command]
fn write_text_file(path: String, content: String) -> Result<(), String> {
    let target = PathBuf::from(&path);
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            fs::create_dir_all(parent).map_err(|e| format!("Could not create folder: {e}"))?;
        }
    }
    let tmp = PathBuf::from(format!("{path}.tmp"));
    fs::write(&tmp, content.as_bytes()).map_err(|e| format!("Could not write project file: {e}"))?;
    fs::rename(&tmp, &target).or_else(|_| {
        let _ = fs::remove_file(&tmp);
        fs::write(&target, content.as_bytes())
            .map_err(|e| format!("Could not save project file: {e}"))
    })
}

#[tauri::command]
fn read_text_file(path: String) -> Result<String, String> {
    fs::read_to_string(&path).map_err(|e| format!("Could not read project file: {e}"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
            if let Some(win) = app.get_webview_window("main") {
                grimdeck_core::window::aspect_lock::set_app(app.handle().clone());
                grimdeck_core::window::aspect_lock::install_hook(&win);
            }
            agent::start_agent_server(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            ck::ck_status,
            ck::ck_install,
            ck::ck_run,
            ck::ck_cancel,
            ck::ck_uninstall,
            probe::probe,
            probe::waveform,
            suggest_save,
            write_text_file,
            read_text_file,
            proxy::make_proxy,
            proxy::drop_preview_cache,
            subtitles::extract_subtitles,
            proxy::make_audio_proxy,
            encoders::list_export_codecs,
            export::export_video,
            ffmpeg::cancel_export,
            probe::probe_quick,
            probe::probe_keyframes,
            set_aspect_lock,
            log_frontend_error,
            append_play_log,
            grimdeck_core::theme::get_system_accent,
            ffmpeg::ensure_ffmpeg_cmd,
            grimdeck_core::install::is_installed_copy,
            grimdeck_core::agent::agent_reply,
            grimdeck_core::agent::agent_heartbeat,
            agent::grab_frame,
            filmstrip::filmstrip_luma,
            filmstrip::filmstrip_thumbs
        ])
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|_app, event| {
            if let tauri::RunEvent::Exit = event {
                agent::clear_agent_file();
            }
        });
}

#[cfg(test)]
mod tests {
    use crate::encoders::{amf_av1_size, av1_catalog, encoder_catalog, hevc_catalog, is_decoder_failure, video_encode_args, vpx_alpha_decoder_from_probe, EncoderOpt};
    use crate::probe::{is_quarter_turn, stream_rotation};
    use crate::types::ExportPlan;

    fn crf_args(enc: &EncoderOpt, crf: i32) -> Vec<String> {
        let plan: ExportPlan = serde_json::from_value(serde_json::json!({
            "sourcePath": "a.mp4", "outputPath": "b.mp4", "clips": [],
            "hasAudio": false, "videoCodec": null, "useStreamCopy": false, "crf": crf,
        }))
        .unwrap();
        video_encode_args(enc, &plan, 30.0)
    }

    fn val<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
        args.windows(2).find(|w| w[0] == key).map(|w| w[1].as_str())
    }

    #[test]
    fn amf_av1_size_is_block_aligned() {
        assert_eq!(amf_av1_size(1920, 1088), (1920, 1088));
        assert_eq!(amf_av1_size(1440, 1080), (1472, 1104));
        for (w, h) in [(1920, 1080), (1280, 720), (1080, 1920), (1470, 1082), (642, 360), (1000, 1000)] {
            let (aw, ah) = amf_av1_size(w, h);
            assert!(aw % 64 == 0 && ah % 16 == 0, "{w}x{h} -> {aw}x{ah}");
            let drift = ((aw as f64 / ah as f64) / (w as f64 / h as f64) - 1.0).abs();
            assert!(drift < 0.025, "{w}x{h} -> {aw}x{ah} drift {drift}");
        }
    }

    #[test]
    fn crf_reaches_every_encoder() {
        let all: Vec<EncoderOpt> =
            encoder_catalog().into_iter().chain(hevc_catalog()).chain(av1_catalog()).collect();
        for enc in &all {
            let a = crf_args(enc, 30);
            let key = if enc.id.contains("nvenc") {
                "-cq"
            } else if enc.id.contains("amf") {
                "-qp_i"
            } else if enc.id.contains("qsv") {
                "-global_quality"
            } else {
                "-crf"
            };
            let want = if enc.id == "av1_amf" { "120" } else { "30" };
            assert_eq!(val(&a, key), Some(want), "{} {:?}", enc.id, a);
            if enc.id.contains("amf") {
                assert_eq!(val(&a, "-rc"), Some("cqp"));
                assert!(!a.iter().any(|s| s == "-crf"));
            }
            if enc.id.contains("nvenc") {
                assert_eq!(val(&a, "-b:v"), Some("0"));
            }
        }
    }

    #[test]
    fn libvpx_forced_only_for_alpha_webm() {
        let j = |s: &str| serde_json::from_str::<serde_json::Value>(s).unwrap();
        assert_eq!(
            vpx_alpha_decoder_from_probe(&j(r#"{"codec_name":"vp9","tags":{"alpha_mode":"1"}}"#)),
            Some("libvpx-vp9")
        );
        assert_eq!(
            vpx_alpha_decoder_from_probe(&j(r#"{"codec_name":"vp8","tags":{"ALPHA_MODE":"1"}}"#)),
            Some("libvpx")
        );
        assert_eq!(
            vpx_alpha_decoder_from_probe(&j(r#"{"codec_name":"vp9","tags":{"ENCODER":"x"}}"#)),
            None
        );
        assert_eq!(vpx_alpha_decoder_from_probe(&j(r#"{"codec_name":"vp9"}"#)), None);
        assert_eq!(
            vpx_alpha_decoder_from_probe(&j(r#"{"codec_name":"av1","tags":{"alpha_mode":"1"}}"#)),
            None
        );
    }

    #[test]
    fn detects_libvpx_decode_failure() {
        assert!(is_decoder_failure(
            "[libvpx-vp9 @ 0x1] Failed to decode frame: Bitstream not supported by this decoder\n\
             [vist#0:1/vp9 @ 0x2] [dec:libvpx-vp9 @ 0x3] Error submitting packet to decoder"
        ));
        assert!(!is_decoder_failure("[h264_amf @ 0x1] Init error 5"));
    }
    use serde_json::json;

    #[test]
    fn display_matrix_rotation_is_a_quarter_turn() {
        let s = json!({ "width": 1280, "height": 720,
            "side_data_list": [{ "side_data_type": "Display Matrix", "rotation": -90 }] });
        assert_eq!(stream_rotation(&s), -90);
        assert!(is_quarter_turn(&s));
    }

    #[test]
    fn legacy_rotate_tag_is_read() {
        let s = json!({ "tags": { "rotate": "270" } });
        assert!(is_quarter_turn(&s));
    }

    #[test]
    fn upright_and_upside_down_keep_their_size() {
        assert!(!is_quarter_turn(&json!({})));
        assert!(!is_quarter_turn(&json!({ "side_data_list": [{ "rotation": 180 }] })));
        assert!(!is_quarter_turn(&json!({ "side_data_list": [{ "side_data_type": "CPB" }] })));
    }
}
