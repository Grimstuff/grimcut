//! FFmpeg binary discovery, auto-install, subprocess execution, and progress tracking.

use crate::types::ExportPlan;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::{AppHandle, Emitter, Manager};

fn ffmpeg_ok(dir: &Path) -> bool {
    dir.join("ffmpeg.exe").is_file() && dir.join("ffprobe.exe").is_file()
}

fn find_ffmpeg_dir(app: &AppHandle) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            candidates.push(dir);
        }
    }
    if let Ok(pf) = std::env::var("ProgramFiles") {
        candidates.push(PathBuf::from(&pf).join("ffmpeg").join("bin"));
        candidates.push(PathBuf::from(&pf).join("FFmpeg").join("bin"));
    }
    if let Ok(home) = std::env::var("USERPROFILE") {
        candidates.push(PathBuf::from(&home).join("scoop").join("apps").join("ffmpeg").join("current").join("bin"));
        candidates.push(PathBuf::from(&home).join("scoop").join("shims"));
    }
    if let Ok(data) = app.path().app_local_data_dir() {
        candidates.push(data.join("ffmpeg"));
    }
    if let Ok(la) = std::env::var("LOCALAPPDATA") {
        candidates.push(PathBuf::from(la).join("Grimcut").join("ffmpeg"));
    }
    // Dev checkout only — not shipped.
    let mut dev = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dev.pop();
    candidates.push(dev.join("tools").join("ffmpeg"));
    for c in candidates {
        if ffmpeg_ok(&c) {
            return Some(c);
        }
    }
    None
}

fn offer_ffmpeg_install() -> bool {
    #[cfg(windows)]
    {
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONINFORMATION, MB_YESNO};
        let r = unsafe {
            MessageBoxW(
                None,
                w!("Grimcut needs FFmpeg to open, preview, and export video.\n\nInstall FFmpeg now? (~80 MB download)\n\nThis is like a DirectX runtime for games. You can also install FFmpeg yourself and add it to PATH."),
                w!("Grimcut — FFmpeg required"),
                MB_YESNO | MB_ICONINFORMATION,
            )
        };
        r == IDYES
    }
    #[cfg(not(windows))]
    {
        true
    }
}

pub(crate) fn ffmpeg_bin(app: &AppHandle, name: &str) -> PathBuf {
    let dir = match ensure_ffmpeg(app) {
        Ok(d) => d,
        Err(_) => find_ffmpeg_dir(app).unwrap_or_else(|| PathBuf::from(".")),
    };
    dir.join(format!("{name}.exe"))
}

fn ensure_ffmpeg(app: &AppHandle) -> Result<PathBuf, String> {
    if let Some(dir) = find_ffmpeg_dir(app) {
        return Ok(dir);
    }
    static OFFERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if OFFERED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return Err("FFmpeg is not installed. Restart Grimcut to install, or add ffmpeg.exe and ffprobe.exe to PATH.".into());
    }
    if !offer_ffmpeg_install() {
        return Err("FFmpeg is required. Install it (winget install Gyan.FFmpeg) or restart Grimcut and choose Yes.".into());
    }
    let dest = app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("ffmpeg");
    let _ = app.emit(
        "export-progress",
        serde_json::json!({ "label": "Downloading FFmpeg…", "pct": 8.0 }),
    );
    fetch_ffmpeg(&dest)?;
    if ffmpeg_ok(&dest) {
        let _ = app.emit(
            "export-progress",
            serde_json::json!({ "label": "FFmpeg installed.", "pct": 100.0 }),
        );
        Ok(dest)
    } else {
        Err("FFmpeg download finished but ffmpeg.exe is missing.".into())
    }
}

#[tauri::command]
pub(crate) fn ensure_ffmpeg_cmd(app: AppHandle) -> Result<String, String> {
    ensure_ffmpeg(&app).map(|p| p.to_string_lossy().into_owned())
}

/// Same script the installer runs: picks the newest stable FFmpeg release build.
const INSTALL_FFMPEG_PS1: &str = include_str!("../../scripts/install-ffmpeg.ps1");

fn fetch_ffmpeg(dest: &Path) -> Result<(), String> {
    let script = std::env::temp_dir().join("grimcut-install-ffmpeg.ps1");
    // BOM so Windows PowerShell reads the script as UTF-8.
    fs::write(&script, format!("\u{feff}{INSTALL_FFMPEG_PS1}")).map_err(|e| e.to_string())?;
    let mut cmd = hidden_command("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .arg("-Dest")
        .arg(dest);
    let status = cmd.status().map_err(|e| format!("Could not start download: {e}"));
    let _ = fs::remove_file(&script);
    if !status?.success() {
        return Err("FFmpeg download failed. Get a Windows GPL build from https://www.gyan.dev/ffmpeg/builds/ or https://github.com/BtbN/FFmpeg-Builds/releases and put ffmpeg.exe + ffprobe.exe (and DLLs) next to Grimcut.exe in an ffmpeg folder.".into());
    }
    Ok(())
}

pub(crate) fn hidden_command(bin: impl AsRef<Path>) -> Command {
    let mut cmd = Command::new(bin.as_ref());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub(crate) async fn off_thread<T, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

pub(crate) static CANCEL: AtomicBool = AtomicBool::new(false);
pub(crate) static JOB: Mutex<Option<std::process::Child>> = Mutex::new(None);

#[derive(Clone, Serialize)]
struct ProgressEvt {
    label: String,
    pct: f64,
}

pub(crate) fn emit_prog(app: &AppHandle, label: &str, pct: f64) {
    grimdeck_core::agent::send_heartbeat(None);
    let _ = app.emit(
        "export-progress",
        ProgressEvt {
            label: label.into(),
            pct: pct.clamp(0.0, 99.5),
        },
    );
}

pub(crate) fn kill_job() {
    CANCEL.store(true, Ordering::SeqCst);
    if let Ok(mut g) = JOB.lock() {
        if let Some(mut c) = g.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

#[tauri::command]
pub(crate) fn cancel_export() {
    kill_job();
}

pub(crate) fn run_ffmpeg_progress(
    app: &AppHandle,
    ffmpeg: &Path,
    args: &[String],
    total_sec: f64,
    label: &str,
) -> Result<(String, i32), String> {
    run_ffmpeg_progress_span(app, ffmpeg, args, total_sec, label, 0.0, 100.0)
}

/// Like `run_ffmpeg_progress`, but maps the run onto `lo..hi` of the bar
/// (for exports that take more than one FFmpeg pass).
pub(crate) fn run_ffmpeg_progress_span(
    app: &AppHandle,
    ffmpeg: &Path,
    args: &[String],
    total_sec: f64,
    label: &str,
    lo: f64,
    hi: f64,
) -> Result<(String, i32), String> {
    let span = |sec: f64| lo + (sec / total_sec).clamp(0.0, 1.0) * (hi - lo);
    CANCEL.store(false, Ordering::SeqCst);
    kill_job();
    CANCEL.store(false, Ordering::SeqCst);
    let mut argv = args.to_vec();
    if let Some(out) = argv.pop() {
        argv.push("-progress".into());
        argv.push("pipe:1".into());
        argv.push("-nostats".into());
        argv.push(out);
    }
    // FFmpeg must never wait on stdin (it reads keys like "q" from it).
    argv.insert(0, "-nostdin".into());
    let mut cmd = hidden_command(ffmpeg);
    cmd.args(&argv)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start {}: {e}", ffmpeg.display()))?;
    let stdout = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    {
        *JOB.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
    }
    // Drain stderr on its own thread. Reading it only after stdout closes
    // would deadlock if FFmpeg ever filled the stderr pipe (lots of
    // warnings): it would block on stderr and stop writing progress.
    let stderr_reader = stderr_pipe.map(|s| {
        std::thread::spawn(move || {
            let mut tail: std::collections::VecDeque<String> = std::collections::VecDeque::new();
            for line in BufReader::new(s).lines().map_while(Result::ok) {
                if tail.len() >= 400 {
                    tail.pop_front();
                }
                tail.push_back(line);
            }
            tail.into_iter().collect::<Vec<_>>().join("\n")
        })
    });
    if let Some(out) = stdout {
        let r = BufReader::new(out);
        for line in r.lines().map_while(Result::ok) {
            if CANCEL.load(Ordering::SeqCst) {
                break;
            }
            let line = line.trim();
            if let Some(v) = line.strip_prefix("out_time_ms=") {
                if let Ok(raw) = v.parse::<f64>() {
                    if total_sec > 0.05 {
                        let sec = if raw > total_sec * 2000.0 {
                            raw / 1_000_000.0
                        } else {
                            raw / 1000.0
                        };
                        emit_prog(app, label, span(sec));
                    }
                }
            } else if let Some(v) = line.strip_prefix("out_time=") {
                // HH:MM:SS.micro
                if let Some(sec) = parse_out_time(v) {
                    if total_sec > 0.05 {
                        emit_prog(app, label, span(sec));
                    }
                }
            }
        }
    }
    let cancelled = CANCEL.load(Ordering::SeqCst);
    let code = {
        let mut g = JOB.lock().unwrap_or_else(|e| e.into_inner());
        if cancelled {
            if let Some(c) = g.as_mut() {
                let _ = c.kill();
            }
        }
        match g.take() {
            Some(mut c) => c.wait().ok().and_then(|s| s.code()).unwrap_or(-1),
            None => -1,
        }
    };
    let err = stderr_reader
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    if cancelled {
        return Err("Export cancelled.".into());
    }
    Ok((err, code))
}

fn parse_out_time(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() || s == "N/A" {
        return None;
    }
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() == 3 {
        let h: f64 = parts[0].parse().ok()?;
        let m: f64 = parts[1].parse().ok()?;
        let sec: f64 = parts[2].parse().ok()?;
        Some(h * 3600.0 + m * 60.0 + sec)
    } else {
        s.parse().ok()
    }
}

pub(crate) fn plan_secs(plan: &ExportPlan) -> f64 {
    plan.clips
        .iter()
        .map(|c| {
            if c.gap {
                c.duration.max(0.02)
            } else {
                (c.source_end - c.source_start).max(c.duration).max(0.02)
            }
        })
        .sum()
}

pub(crate) fn run_cmd(bin: &Path, args: &[&str]) -> Result<(String, String, i32), String> {
    let out = hidden_command(bin)
        .args(args)
        .output()
        .map_err(|e| format!("Failed to start {}: {e}", bin.display()))?;
    let code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    Ok((stdout, stderr, code))
}


pub(crate) fn trim_ffmpeg_err(stderr: &str) -> String {
    let useful: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| {
            !l.is_empty()
                && !l.starts_with("ffmpeg version")
                && !l.starts_with("Copyright")
                && !l.starts_with("built with")
                && !l.starts_with("configuration:")
                && !l.starts_with("  lib")
                && !l.starts_with("libav")
        })
        .collect();
    let take = useful.iter().rev().take(18).rev().cloned().collect::<Vec<_>>();
    if take.is_empty() {
        stderr.chars().take(1200).collect()
    } else {
        take.join("\n")
    }
}


pub(crate) fn uuid_like() -> String {
    format!(
        "{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    )
}

