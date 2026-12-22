//! Backend der "MC Utilities"-Seite: Server-Status, Items & Blockmodelle, Sounds,
//! Resource-Pack-Creator und -Konverter.
//!
//! Items, Texturen und Sounds kommen aus den Dateien, die der Launcher für den Spieler
//! ohnehin lädt (Client-JAR und Asset-Index). Der Launcher liefert keine Mojang-Inhalte mit.

pub mod catalog;
pub mod packs;
pub mod sounds;

use base64::{engine::general_purpose, Engine as _};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

// ── Datei speichern ─────────────────────────────────────────────────────────

/// Speichert Daten (Base64 bzw. Data-URL oder Text) über einen Speichern-Dialog.
/// Gibt den gewählten Pfad zurück, `None` bei Abbruch.
#[tauri::command]
pub async fn mcutils_save_file(
    file_name: String,
    data_base64: Option<String>,
    text: Option<String>,
) -> Result<Option<String>, String> {
    let bytes = match (data_base64, text) {
        (Some(data), _) => decode_base64(&data)?,
        (None, Some(text)) => text.into_bytes(),
        (None, None) => return Err("Keine Daten zum Speichern".to_string()),
    };

    let Some(path) = save_dialog(file_name).await? else {
        return Ok(None);
    };
    tokio::fs::write(&path, bytes)
        .await
        .map_err(|e| format!("Datei konnte nicht gespeichert werden: {e}"))?;
    Ok(Some(path.to_string_lossy().to_string()))
}

/// Base64 oder Data-URL (`data:image/png;base64,…`) dekodieren.
pub(crate) fn decode_base64(data: &str) -> Result<Vec<u8>, String> {
    let payload = data.split_once(',').map(|(_, d)| d).unwrap_or(data);
    general_purpose::STANDARD
        .decode(payload.trim())
        .map_err(|e| format!("Ungültige Daten: {e}"))
}

pub(crate) async fn save_dialog(file_name: String) -> Result<Option<PathBuf>, String> {
    tokio::task::spawn_blocking(move || {
        let extension = Path::new(&file_name)
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_string);
        let mut dialog = rfd::FileDialog::new().set_file_name(&file_name);
        if let Some(ext) = extension {
            dialog = dialog.add_filter(ext.to_uppercase(), &[ext.as_str()]);
        }
        dialog.save_file()
    })
    .await
    .map_err(|e| e.to_string())
}

// ── Server-Status ───────────────────────────────────────────────────────────

fn valid_server_address(address: &str) -> bool {
    !address.is_empty()
        && address.len() <= 255
        && address
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-.:_[]".contains(c))
}

/// Status eines Servers über die mcsrvstat.us-API (Java oder Bedrock), unverändert als JSON.
#[tauri::command]
pub async fn mcutils_server_info(address: String, bedrock: bool) -> Result<serde_json::Value, String> {
    let address = address.trim().trim_end_matches('/');
    if !valid_server_address(address) {
        return Err("Ungültige Serveradresse".to_string());
    }
    let url = format!(
        "https://api.mcsrvstat.us/{}3/{}",
        if bedrock { "bedrock/" } else { "" },
        address
    );
    crate::core::http::HTTP_CLIENT
        .get(&url)
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .map_err(|e| format!("Server-Status konnte nicht abgefragt werden: {e}"))?
        .error_for_status()
        .map_err(|e| format!("Server-Status konnte nicht abgefragt werden: {e}"))?
        .json()
        .await
        .map_err(|e| format!("Ungültige Antwort der Status-API: {e}"))
}

// ── Profile & Client-JARs ───────────────────────────────────────────────────

/// Erlaubt nur Versionsnamen wie `1.21.4` oder `26.1` (werden als Ordnername genutzt).
pub(crate) fn valid_version(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 40
        && !version.contains("..")
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
}

/// Profil per ID laden.
pub(crate) async fn load_profile(profile_id: &str) -> Result<crate::types::profile::Profile, String> {
    let manager = crate::core::profiles::ProfileManager::new().map_err(|e| e.to_string())?;
    let profiles = manager.load_profiles().await.map_err(|e| e.to_string())?;
    profiles
        .get_profile(profile_id)
        .cloned()
        .ok_or_else(|| "Profil nicht gefunden".to_string())
}

/// Client-JAR einer Version (lädt es bei Bedarf herunter); ohne Version das neueste vorhandene.
pub(crate) async fn client_jar(version: Option<&str>) -> Result<PathBuf, String> {
    match version.filter(|v| !v.is_empty()) {
        Some(version) => {
            if !valid_version(version) {
                return Err("Ungültige Minecraft-Version".to_string());
            }
            crate::core::minecraft::MinecraftLauncher::new()
                .map_err(|e| e.to_string())?
                .ensure_client_jar(version)
                .await
                .map_err(|e| format!("Minecraft {version} konnte nicht geladen werden: {e}"))
        }
        None => crate::gui::icon_textures::client_jar().await,
    }
}

pub(crate) fn open_zip(path: &Path) -> Result<zip::ZipArchive<std::fs::File>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", path.display()))
}

pub(crate) fn read_zip_bytes<R: std::io::Read + std::io::Seek>(
    zip: &mut zip::ZipArchive<R>,
    name: &str,
) -> Option<Vec<u8>> {
    let mut entry = zip.by_name(name).ok()?;
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

pub(crate) fn read_zip_json<R: std::io::Read + std::io::Seek>(
    zip: &mut zip::ZipArchive<R>,
    name: &str,
) -> Option<serde_json::Value> {
    serde_json::from_slice(&read_zip_bytes(zip, name)?).ok()
}

// ── Asset-Index (Sounds, Übersetzungen) ─────────────────────────────────────

/// Pfad → Hash des neuesten heruntergeladenen Asset-Index (zwischengespeichert).
static ASSET_INDEX: Mutex<Option<(PathBuf, HashMap<String, String>)>> = Mutex::new(None);

fn newest_asset_index() -> Option<PathBuf> {
    let dir = crate::config::defaults::assets_dir().join("indexes");
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "json"))
        .max_by_key(|p| {
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
            let number: Vec<u32> = stem.split('.').filter_map(|part| part.parse().ok()).collect();
            let modified = std::fs::metadata(p).and_then(|m| m.modified()).ok();
            (number, modified)
        })
}

/// Datei eines Assets (z. B. `minecraft/sounds.json`), falls heruntergeladen.
pub(crate) fn asset_file(name: &str) -> Option<PathBuf> {
    let index_path = newest_asset_index()?;
    let mut guard = ASSET_INDEX.lock().unwrap_or_else(|e| e.into_inner());
    if guard.as_ref().map(|(path, _)| path) != Some(&index_path) {
        let content = std::fs::read(&index_path).ok()?;
        let value: serde_json::Value = serde_json::from_slice(&content).ok()?;
        let objects = value["objects"]
            .as_object()?
            .iter()
            .filter_map(|(key, obj)| Some((key.clone(), obj["hash"].as_str()?.to_string())))
            .collect();
        *guard = Some((index_path, objects));
    }
    let hash = guard.as_ref()?.1.get(name)?;
    if hash.len() < 2 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let path = crate::config::defaults::assets_dir()
        .join("objects")
        .join(&hash[..2])
        .join(hash);
    path.is_file().then_some(path)
}

pub(crate) fn valid_language(language: &str) -> bool {
    (2..=10).contains(&language.len()) && language.chars().all(|c| c.is_ascii_lowercase() || c == '_')
}

pub(crate) fn json_string_map(value: Option<serde_json::Value>) -> HashMap<String, String> {
    value
        .and_then(|v| v.as_object().cloned())
        .map(|obj| {
            obj.into_iter()
                .filter_map(|(k, v)| Some((k, v.as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

/// Übersetzungen einer Sprache aus den Assets (Englisch steckt im Client-JAR).
pub(crate) fn asset_language(language: &str) -> HashMap<String, String> {
    if !valid_language(language) || language == "en_us" {
        return HashMap::new();
    }
    let value = asset_file(&format!("minecraft/lang/{language}.json"))
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    json_string_map(value)
}

pub(crate) fn strip_namespace(value: &str) -> &str {
    value.strip_prefix("minecraft:").unwrap_or(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_user_input() {
        assert!(valid_server_address("mc.lion-craft.net:25565"));
        assert!(!valid_server_address("mc.lion-craft.net/../x"));
        assert!(!valid_server_address(""));
        assert!(valid_version("1.21.4"));
        assert!(valid_version("26.1"));
        assert!(!valid_version("../1.21"));
        assert!(!valid_version("1.21/../../x"));
        assert_eq!(decode_base64("data:image/png;base64,aGk=").unwrap(), b"hi");
    }
}
