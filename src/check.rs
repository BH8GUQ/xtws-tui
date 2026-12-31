//! `--check` 自检：配置、rigctld、音频设备、日志目录与 Lua 脚本语法。

use crate::audio;
use crate::config::Config;
use std::net::TcpStream;
use std::process::Command;
use std::time::Duration;

fn report(results: &mut Vec<(String, bool)>, name: &str, ok: bool, detail: &str) {
    results.push((name.to_string(), ok));
    println!("[{}] {name}: {detail}", if ok { "PASS" } else { "FAIL" });
}

/// 运行全部自检；全部通过返回 true。
pub fn run_check(config: &Config) -> bool {
    let mut results = Vec::new();
    let config_ok = config.validate().is_ok();
    report(
        &mut results,
        "config",
        config_ok,
        &format!(
            "callsign={} grid={} protocol={}",
            config.station.callsign, config.station.grid, config.frequency.protocol
        ),
    );

    let address = format!(
        "{}:{}",
        config.radio.network_host, config.radio.network_port
    );
    let rig_detail = match std::net::ToSocketAddrs::to_socket_addrs(&address)
        .ok()
        .and_then(|mut addrs| addrs.next())
        .ok_or_else(|| "cannot resolve".to_string())
        .and_then(|addr| {
            TcpStream::connect_timeout(&addr, Duration::from_millis(1500))
                .map_err(|error| error.to_string())
        }) {
        Ok(_) => Ok(format!("connected to {address}")),
        Err(error) => Err(format!("{address}: {error}")),
    };
    report(
        &mut results,
        "rigctld",
        rig_detail.is_ok(),
        rig_detail.as_ref().unwrap_or_else(|e| e),
    );

    let audio_detail = match audio::AudioIo::new(&config.audio.backend) {
        Ok(audio_io) => {
            let inputs = audio_io.input_device_names();
            let outputs = audio_io.output_device_names();
            let capture = audio_io.start_capture(
                config.tx.sample_rate,
                config.audio.soundcard_input.as_deref(),
            );
            let input_ok = !inputs.is_empty() && capture.is_ok();
            let output_ok = !outputs.is_empty();
            if input_ok && output_ok {
                Ok(format!(
                    "backend={} inputs={} outputs={}",
                    audio_io.backend_name(),
                    inputs.len(),
                    outputs.len()
                ))
            } else if !input_ok && !output_ok {
                Err(format!(
                    "no usable audio devices (backend={})",
                    audio_io.backend_name()
                ))
            } else if !input_ok {
                Err(format!(
                    "input unavailable ({})",
                    capture.err().map(|e| e.to_string()).unwrap_or_default()
                ))
            } else {
                Err("no output devices".into())
            }
        }
        Err(error) => Err(error.to_string()),
    };
    report(
        &mut results,
        "audio",
        audio_detail.is_ok(),
        audio_detail.as_ref().unwrap_or_else(|e| e),
    );

    let log_dir = std::path::Path::new(&config.logging.run_log_dir);
    let adif_dir = std::path::Path::new(&config.logging.adif_log_dir);
    let log_detail = (|| -> Result<(), String> {
        std::fs::create_dir_all(log_dir)
            .map_err(|error| format!("{}: {error}", log_dir.display()))?;
        std::fs::create_dir_all(adif_dir)
            .map_err(|error| format!("{}: {error}", adif_dir.display()))?;
        let probe = log_dir.join(".check-write");
        std::fs::write(&probe, b"ok").map_err(|error| error.to_string())?;
        let _ = std::fs::remove_file(&probe);
        Ok(())
    })();
    report(
        &mut results,
        "logs",
        log_detail.is_ok(),
        &match &log_detail {
            Ok(()) => format!("{} and {} writable", log_dir.display(), adif_dir.display()),
            Err(error) => error.clone(),
        },
    );

    let script_path = config.auto_reply.script_path.trim();
    let script_detail = if script_path.is_empty() {
        if config.auto_reply.script_enabled {
            Err("script_enabled=true but script_path is empty".to_string())
        } else {
            Ok("no script configured".to_string())
        }
    } else {
        check_lua_syntax(script_path)
    };
    report(
        &mut results,
        "lua",
        script_detail.is_ok(),
        script_detail.as_ref().unwrap_or_else(|e| e),
    );

    results.iter().all(|(_, ok)| *ok)
}

fn check_lua_syntax(path: &str) -> Result<String, String> {
    if !std::path::Path::new(path).is_file() {
        return Err(format!("script not found: {path}"));
    }
    let output = Command::new("lua")
        .env("XTWS_LUA_CHECK_PATH", path)
        .arg("-e")
        .arg("local f,e=loadfile(os.getenv('XTWS_LUA_CHECK_PATH')); if not f then io.stderr:write(tostring(e)); os.exit(1) end")
        .output()
        .map_err(|error| format!("lua not found in PATH: {error}"))?;
    if output.status.success() {
        Ok(format!("syntax ok: {path}"))
    } else {
        Err(format!(
            "syntax error: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lua_syntax_check_reports_missing_file() {
        assert!(check_lua_syntax("/definitely/missing/script.lua").is_err());
    }
}
