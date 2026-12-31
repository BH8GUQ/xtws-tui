//! Logbook of The World (LoTW) helpers: TQSL signing, upload and QSL download.
//!
//! The actual network and TQSL calls are wrapped behind small command builders so
//! they can be unit-tested without touching a real LoTW account.

use crate::config::LotwConfig;
use std::fs;
use std::path::Path;
use std::process::Command;

pub const LOTW_UPLOAD_URL: &str = "https://lotw.arrl.org/lotw/upload";
pub const LOTW_REPORT_URL: &str = "https://lotw.arrl.org/lotwuser/lotwreport.adi";
const TQSL_VERSION_FLAG: &str = "-v";
const UPLOAD_ACCEPTED_MARKER: &str = ".UPL. accepted";

pub struct LotwStatus {
    pub configured: bool,
    pub tqsl_available: bool,
    pub tqsl_path: String,
}

/// Checks whether the LoTW credentials and TQSL binary look usable.
pub fn status(config: &LotwConfig) -> LotwStatus {
    let tqsl_available = Command::new(&config.tqsl_path)
        .arg(TQSL_VERSION_FLAG)
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    let configured = !config.username.is_empty() && !config.station_location.is_empty();
    LotwStatus {
        configured,
        tqsl_available,
        tqsl_path: config.tqsl_path.clone(),
    }
}

/// Arguments for `tqsl` when signing an ADIF file into a `.tq8` file.
pub fn sign_args(config: &LotwConfig, adif: &Path, tq8: &Path) -> Vec<String> {
    vec![
        "-a".into(),
        "compliant".into(),
        "-l".into(),
        config.station_location.clone(),
        "-x".into(),
        "-o".into(),
        tq8.display().to_string(),
        adif.display().to_string(),
    ]
}

/// Arguments for `curl` when uploading a signed `.tq8` file.
pub fn upload_args(tq8: &Path) -> Vec<String> {
    vec![
        "-sS".into(),
        "--fail-with-body".into(),
        "--max-time".into(),
        "120".into(),
        "-F".into(),
        format!("upfile=@{}", tq8.display()),
        LOTW_UPLOAD_URL.into(),
    ]
}

/// Arguments for `curl` when downloading confirmed QSL records as ADIF.
pub fn download_args(config: &LotwConfig, since_date: &str, target: &Path) -> Vec<String> {
    vec![
        "-sS".into(),
        "--fail".into(),
        "--max-time".into(),
        "120".into(),
        "-G".into(),
        "-o".into(),
        target.display().to_string(),
        LOTW_REPORT_URL.into(),
        "--data-urlencode".into(),
        format!("login={}", config.username),
        "--data-urlencode".into(),
        format!("password={}", config.password),
        "--data-urlencode".into(),
        "qso_query=1".into(),
        "--data-urlencode".into(),
        "qso_qsl=yes".into(),
        "--data-urlencode".into(),
        "qso_qsldetail=yes".into(),
        "--data-urlencode".into(),
        format!("qso_qslsince={since_date}"),
        "--data-urlencode".into(),
        format!("qso_owncall={}", config.username),
    ]
}

/// Signs one ADIF file with TQSL and uploads the resulting `.tq8`.
pub fn sign_and_upload(config: &LotwConfig, adif: &Path) -> Result<String, String> {
    if !config.enabled {
        return Err("LoTW is disabled in config".into());
    }
    if config.username.is_empty() || config.station_location.is_empty() {
        return Err("LoTW username or station location is empty".into());
    }
    if !adif.exists() {
        return Err(format!("ADIF file not found: {}", adif.display()));
    }
    let tq8 = adif.with_extension("tq8");
    let output = Command::new(&config.tqsl_path)
        .args(sign_args(config, adif, &tq8))
        .output()
        .map_err(|error| format!("failed to run TQSL: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "TQSL failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    upload_tq8(&tq8)
}

/// Checks the LoTW upload response for the acceptance marker.
pub fn parse_upload_response(output: &str) -> Result<String, String> {
    let trimmed = output.trim();
    if trimmed.contains(UPLOAD_ACCEPTED_MARKER) {
        Ok(trimmed.to_string())
    } else {
        Err(format!("LoTW upload was not accepted: {trimmed}"))
    }
}

/// Validates downloaded LoTW report content as ADIF with an `<eoh>` header.
pub fn validate_download_content(content: &str) -> Result<(), String> {
    let lower = content.to_ascii_lowercase();
    if lower.contains("<html") || lower.contains("<!doctype") {
        return Err("LoTW download returned HTML instead of ADIF".into());
    }
    if !lower.contains("<eoh>") {
        return Err("LoTW download is missing ADIF <eoh>".into());
    }
    Ok(())
}

/// Uploads a signed `.tq8` file to LoTW.
pub fn upload_tq8(tq8: &Path) -> Result<String, String> {
    let output = Command::new("curl")
        .args(upload_args(tq8))
        .output()
        .map_err(|error| format!("failed to run curl: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "upload failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    parse_upload_response(&String::from_utf8_lossy(&output.stdout))
}

/// Downloads confirmed QSL records into `target` as ADIF.
pub fn download_confirmed(
    config: &LotwConfig,
    since_date: &str,
    target: &Path,
) -> Result<(), String> {
    if !config.enabled {
        return Err("LoTW is disabled in config".into());
    }
    if config.username.is_empty() || config.password.is_empty() {
        return Err("LoTW username or password is empty".into());
    }
    let output = Command::new("curl")
        .args(download_args(config, since_date, target))
        .output()
        .map_err(|error| format!("failed to run curl: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "download failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let bytes =
        fs::read(target).map_err(|error| format!("read downloaded LoTW report: {error}"))?;
    validate_download_content(&String::from_utf8_lossy(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> LotwConfig {
        LotwConfig {
            enabled: true,
            username: "N0CALL".into(),
            password: "secret".into(),
            station_location: "Home".into(),
            tqsl_path: "tqsl".into(),
            auto_upload: false,
            auto_download: false,
        }
    }

    #[test]
    fn sign_args_include_location_and_paths() {
        let args = sign_args(&config(), Path::new("in.adi"), Path::new("out.tq8"));
        assert!(args.contains(&"Home".to_string()));
        assert!(args.contains(&"out.tq8".to_string()));
        assert!(args.contains(&"in.adi".to_string()));
    }

    #[test]
    fn upload_args_target_upload_endpoint() {
        let args = upload_args(Path::new("qso.adi.tq8"));
        assert!(args.contains(&"upfile=@qso.adi.tq8".to_string()));
        assert!(args.contains(&LOTW_UPLOAD_URL.to_string()));
        assert!(args.contains(&"--fail-with-body".to_string()));
    }

    #[test]
    fn upload_response_requires_accepted_marker() {
        let ok = "2024/01/01 00:00:00 <url> .UPL. accepted: qso.adi.tq8";
        assert!(parse_upload_response(ok).is_ok());
        assert!(parse_upload_response("HTTP 500 internal error").is_err());
        assert!(parse_upload_response("").is_err());
    }

    #[test]
    fn download_content_requires_adif_eoh_and_rejects_html() {
        assert!(validate_download_content("<eoh>\n<call:6>JA1ABC <eor>").is_ok());
        assert!(validate_download_content("<html><body>login</body></html>").is_err());
        assert!(validate_download_content("<!DOCTYPE html><html></html>").is_err());
        assert!(validate_download_content("not adif at all").is_err());
    }

    #[test]
    fn upload_and_download_args_include_fail_flags() {
        let upload = upload_args(Path::new("x.tq8"));
        assert!(upload.contains(&"--fail-with-body".to_string()));
        let download = download_args(&config(), "2024-01-01", Path::new("lotw.adi"));
        assert!(download.contains(&"--fail".to_string()));
    }

    #[cfg(unix)]
    #[test]
    fn status_checks_tqsl_version_flag() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("xtws-lotw-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("fake-tqsl");
        fs::write(&path, "#!/bin/sh\n[ \"$1\" = \"-v\" ] || exit 1\nexit 0\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        let mut cfg = config();
        cfg.tqsl_path = path.display().to_string();
        assert!(status(&cfg).tqsl_available);
        cfg.tqsl_path = "/nonexistent/tqsl".into();
        assert!(!status(&cfg).tqsl_available);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_args_include_query_parameters() {
        let args = download_args(&config(), "2024-01-01", Path::new("lotw.adi"));
        assert!(args.contains(&"login=N0CALL".to_string()));
        assert!(args.contains(&"password=secret".to_string()));
        assert!(args.contains(&"qso_qslsince=2024-01-01".to_string()));
        assert!(args.contains(&"qso_qsl=yes".to_string()));
    }

    #[test]
    fn disabled_config_is_rejected() {
        let mut cfg = config();
        cfg.enabled = false;
        assert!(sign_and_upload(&cfg, Path::new("missing.adi")).is_err());
        assert!(download_confirmed(&cfg, "2024-01-01", Path::new("x.adi")).is_err());
    }
}
