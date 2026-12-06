use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(windows)]
use windows::Win32::Foundation::{HLOCAL, LocalFree};
#[cfg(windows)]
use windows::Win32::Security::Cryptography::{
    CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB, CryptProtectData, CryptUnprotectData,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopSettings {
    #[serde(default)]
    pub close_to_tray: bool,
    #[serde(default)]
    pub bit_perfect: bool,
    #[serde(default)]
    pub output_device_id: Option<String>,
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            close_to_tray: cfg!(target_os = "macos"),
            bit_perfect: false,
            output_device_id: None,
        }
    }
}

pub fn app_data_root() -> PathBuf {
    let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("BitChord")
}

pub fn config_dir() -> PathBuf {
    app_data_root().join("config")
}

pub fn secrets_dir() -> PathBuf {
    app_data_root().join("secrets")
}

pub fn listening_dir() -> PathBuf {
    app_data_root().join("listening")
}

pub fn listening_peers_dir() -> PathBuf {
    app_data_root().join("listening-peers")
}

pub fn listening_synced_dir() -> PathBuf {
    app_data_root().join("listening-synced")
}

pub fn listening_phone_synced_dir() -> PathBuf {
    app_data_root().join("listening-phone-synced")
}

pub fn audio_cache_dir() -> PathBuf {
    app_data_root().join("audio-cache")
}

pub fn ensure_dirs() -> Result<()> {
    for dir in [
        app_data_root(),
        config_dir(),
        secrets_dir(),
        listening_dir(),
        listening_peers_dir(),
        listening_synced_dir(),
        listening_phone_synced_dir(),
        audio_cache_dir(),
    ] {
        fs::create_dir_all(&dir)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(secrets_dir(), fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path).context("atomic rename failed")?;
    Ok(())
}

#[cfg(windows)]
pub fn dpapi_protect(plaintext: &[u8]) -> Result<Vec<u8>> {
    unsafe {
        let mut input = CRYPT_INTEGER_BLOB {
            cbData: plaintext.len() as u32,
            pbData: plaintext.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(
            &mut input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .context("CryptProtectData failed")?;
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(HLOCAL(output.pbData as *mut _));
        Ok(slice)
    }
}

#[cfg(windows)]
pub fn dpapi_unprotect(ciphertext: &[u8]) -> Result<Vec<u8>> {
    unsafe {
        let mut input = CRYPT_INTEGER_BLOB {
            cbData: ciphertext.len() as u32,
            pbData: ciphertext.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(
            &mut input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .context("CryptUnprotectData failed")?;
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(HLOCAL(output.pbData as *mut _));
        Ok(slice)
    }
}

#[cfg(not(windows))]
pub fn dpapi_protect(plaintext: &[u8]) -> Result<Vec<u8>> {
    Ok(plaintext.to_vec())
}

#[cfg(not(windows))]
pub fn dpapi_unprotect(ciphertext: &[u8]) -> Result<Vec<u8>> {
    Ok(ciphertext.to_vec())
}

pub fn read_secret_json<T: for<'de> Deserialize<'de>>(name: &str) -> Option<T> {
    let path = secrets_dir().join(format!("{name}.dpapi"));
    let raw = fs::read(path).ok()?;
    let plain = dpapi_unprotect(&raw).ok()?;
    serde_json::from_slice(&plain).ok()
}

pub fn write_secret_json<T: Serialize>(name: &str, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec(value)?;
    let sealed = dpapi_protect(&bytes)?;
    let dest = secrets_dir().join(format!("{name}.dpapi"));
    atomic_write(&dest, &sealed)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dest, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn delete_secret(name: &str) {
    let path = secrets_dir().join(format!("{name}.dpapi"));
    if path.exists() {
        let _ = fs::remove_file(path);
    }
}

pub fn load_desktop_settings() -> DesktopSettings {
    let path = config_dir().join("desktop-settings.json");
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save_desktop_settings(settings: &DesktopSettings) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(settings)?;
    atomic_write(&config_dir().join("desktop-settings.json"), &bytes)
}

pub fn load_config_json() -> serde_json::Value {
    let path = config_dir().join("app-config.json");
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_else(|| serde_json::json!({}))
}

pub fn patch_config_json(patch: serde_json::Value) -> Result<serde_json::Value> {
    let mut current = load_config_json();
    if let (Some(dst), Some(src)) = (current.as_object_mut(), patch.as_object()) {
        for (k, v) in src {
            if v.is_null() {
                dst.remove(k);
            } else {
                dst.insert(k.clone(), v.clone());
            }
        }
    }
    let bytes = serde_json::to_vec_pretty(&current)?;
    atomic_write(&config_dir().join("app-config.json"), &bytes)?;
    Ok(current)
}

pub fn load_saved_playback() -> Option<serde_json::Value> {
    let path = config_dir().join("playback.json");
    fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

pub fn save_playback(state: &serde_json::Value) -> Result<()> {
    let bytes = serde_json::to_vec(state)?;
    atomic_write(&config_dir().join("playback.json"), &bytes)
}
