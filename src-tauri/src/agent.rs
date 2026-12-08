//! Grimcut agent bridge wrapper over `grimdeck_core::agent` + Grimcut-specific `grab_frame`.

use grimdeck_core::agent::{self, AgentConfig};
use tauri::AppHandle;

pub fn start_agent_server(app: AppHandle) {
    let mut cfg = AgentConfig::new("grimcut", "Grimcut", env!("CARGO_PKG_VERSION"));
    // Video exports send progress heartbeats via `grimdeck_core::agent::send_heartbeat`.
    cfg.default_timeout_secs = 300;
    cfg.max_timeout_secs = 7200;
    agent::start_agent_server(app, cfg);
}

pub fn clear_agent_file() {
    agent::clear_agent_file();
}

#[tauri::command]
pub fn grab_frame(app: AppHandle, path: String, time: f64) -> Result<String, String> {
    let ffmpeg = crate::ffmpeg_bin(&app, "ffmpeg");
    let dest = std::env::temp_dir().join(format!("grimcut-frame-{}.jpg", crate::uuid_like()));
    let dest_s = dest.to_string_lossy().into_owned();
    let t = format!("{:.3}", time.max(0.0));
    let args = [
        "-hide_banner",
        "-y",
        "-ss",
        &t,
        "-i",
        &path,
        "-frames:v",
        "1",
        "-q:v",
        "3",
        &dest_s,
    ];
    let (_, err, code) = crate::run_cmd(&ffmpeg, &args)?;
    if code != 0 {
        return Err(crate::trim_ffmpeg_err(&err));
    }
    Ok(dest_s)
}
