//! 无线授权客户端：启动时后台向授权服务器申请授权（机器码 + 项目码），失败不拦截使用
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;
use tauri::Manager;

static MACHINE_CODE_LOCK: Mutex<()> = Mutex::new(());

const LICENSE_SERVER_URL: &str = "http://162.14.99.144:8080";
pub const LICENSE_PROJECT: &str = "fsLogAnalyzer";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LicenseState {
    pub machine_code: String,
    pub license_key: Option<String>,
    pub auth_code: Option<String>,
    pub license_type: Option<String>,
    pub activated_at: Option<String>,
    pub expires_at: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TrialResponse {
    success: bool,
    data: Option<TrialData>,
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TrialData {
    license_key: String,
    auth_code: String,
    license_type: String,
    activated_at: Option<String>,
    expires_at: Option<String>,
}

fn app_data_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(|error| error.to_string())
}

fn machine_code_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(app_data_dir(app)?.join("machine_code"))
}

fn license_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(app_data_dir(app)?.join("license.json"))
}

fn load_state(app: &tauri::AppHandle) -> Option<LicenseState> {
    let text = std::fs::read_to_string(license_path(app).ok()?).ok()?;
    serde_json::from_str(&text).ok()
}

fn save_state(app: &tauri::AppHandle, state: &LicenseState) -> Result<(), String> {
    let path = license_path(app)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let text = serde_json::to_string_pretty(state).map_err(|error| error.to_string())?;
    std::fs::write(path, text).map_err(|error| error.to_string())
}

/// Hash a stable platform identifier; the raw identifier is never persisted or sent.
fn machine_fingerprint() -> String {
    let source = if cfg!(target_os = "macos") {
        Command::new("ioreg")
            .args(["-rd1", "-c", "IOPlatformExpertDevice"])
            .output()
            .ok()
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
            .and_then(|text| {
                text.lines()
                    .find(|line| line.contains("IOPlatformUUID"))
                    .and_then(|line| line.split('=').nth(1))
                    .map(|value| value.trim().trim_matches('"').to_string())
            })
    } else if cfg!(target_os = "windows") {
        Command::new("reg")
            .args([
                "query",
                r"HKLM\SOFTWARE\Microsoft\Cryptography",
                "/v",
                "MachineGuid",
            ])
            .output()
            .ok()
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
            .and_then(|text| {
                text.lines()
                    .find(|line| line.contains("MachineGuid"))
                    .and_then(|line| line.split_whitespace().last())
                    .map(|value| value.to_string())
            })
    } else {
        None
    };
    let seed = source
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    format!("{:x}", Sha256::digest(seed.as_bytes()))
}

/// Persist and reuse one project-specific installation code for license and reporting.
pub fn get_or_create_machine_code(app: &tauri::AppHandle) -> Result<String, String> {
    let _guard = MACHINE_CODE_LOCK
        .lock()
        .map_err(|error| error.to_string())?;
    if let Ok(path) = machine_code_path(app) {
        if let Ok(code) = std::fs::read_to_string(path) {
            let code = code.trim().to_string();
            if !code.is_empty() {
                return Ok(code);
            }
        }
    }
    if let Some(state) = load_state(app).filter(|state| !state.machine_code.is_empty()) {
        return Ok(state.machine_code);
    }

    let machine_code = machine_fingerprint();
    let path = machine_code_path(app)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    std::fs::write(path, &machine_code).map_err(|error| error.to_string())?;
    Ok(machine_code)
}

pub async fn request_license(app: tauri::AppHandle) -> Result<(), String> {
    let machine_code = get_or_create_machine_code(&app)?;
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|error| error.to_string())?;
    let response = client
        .post(format!("{LICENSE_SERVER_URL}/api/license/trial"))
        .query(&[
            ("machine_code", machine_code.as_str()),
            ("project", LICENSE_PROJECT),
        ])
        .send()
        .await
        .map_err(|error| error.to_string())?;

    if !response.status().is_success() {
        return Err(format!("license server returned {}", response.status()));
    }
    let result: TrialResponse = response.json().await.map_err(|error| error.to_string())?;
    if !result.success {
        return Err(result
            .error
            .unwrap_or_else(|| "license request failed".to_string()));
    }
    let data = result
        .data
        .ok_or_else(|| "license response missing data".to_string())?;

    save_state(
        &app,
        &LicenseState {
            machine_code,
            license_key: Some(data.license_key),
            auth_code: Some(data.auth_code),
            license_type: Some(data.license_type),
            activated_at: data.activated_at,
            expires_at: data.expires_at,
        },
    )
}

pub fn start_license_request(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        if let Err(error) = request_license(app).await {
            eprintln!("automatic license request failed: {error}");
        }
    });
}
