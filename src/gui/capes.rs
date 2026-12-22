//! Capes des eigenen Microsoft-Accounts: anzeigen und wechseln (Skins-Seite).
//! Nutzt die offizielle Minecraft-Services-API; dort gibt es nur Capes, die der Account besitzt.

use base64::{engine::general_purpose, Engine as _};
use serde::Serialize;
use std::time::Duration;

const PROFILE_URL: &str = "https://api.minecraftservices.com/minecraft/profile";
const ACTIVE_CAPE_URL: &str = "https://api.minecraftservices.com/minecraft/profile/capes/active";
const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Serialize, Clone)]
pub struct OwnedCape {
    pub id: String,
    pub alias: String,
    pub active: bool,
    /// Cape-Textur als Data-URL (für Vorschau und 3D-Ansicht)
    pub texture: Option<String>,
}

async fn access_token() -> Result<String, String> {
    if !crate::gui::auth::active_account_is_microsoft().await {
        return Err("Capes gibt es nur für Microsoft-Accounts".to_string());
    }
    crate::gui::auth::get_active_access_token_refreshed()
        .await
        .map(|(_, _, token)| token)
        .ok_or_else(|| "Kein aktiver Microsoft-Account gefunden".to_string())
}

async fn fetch_png(url: &str) -> Option<String> {
    let url = url.replacen("http://", "https://", 1);
    let bytes = crate::core::http::HTTP_CLIENT
        .get(&url)
        .timeout(TIMEOUT)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .bytes()
        .await
        .ok()?;
    (bytes.starts_with(b"\x89PNG") && bytes.len() < 1024 * 1024)
        .then(|| format!("data:image/png;base64,{}", general_purpose::STANDARD.encode(&bytes)))
}

/// Capes aus einer Profil-Antwort der API lesen (Texturen werden parallel geladen).
async fn capes_from_profile(profile: &serde_json::Value) -> Vec<OwnedCape> {
    let entries: Vec<(String, String, bool, Option<String>)> = profile["capes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|cape| {
            Some((
                cape["id"].as_str()?.to_string(),
                cape["alias"].as_str().unwrap_or("Cape").to_string(),
                cape["state"].as_str() == Some("ACTIVE"),
                cape["url"].as_str().map(str::to_string),
            ))
        })
        .collect();
    let textures = futures_util::future::join_all(entries.iter().map(|(_, _, _, url)| async move {
        match url {
            Some(url) => fetch_png(url).await,
            None => None,
        }
    }))
    .await;
    entries
        .into_iter()
        .zip(textures)
        .map(|((id, alias, active, _), texture)| OwnedCape { id, alias, active, texture })
        .collect()
}

async fn read_profile(response: reqwest::Response) -> Result<serde_json::Value, String> {
    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        return Err(format!("Minecraft-Services antwortet mit {status}: {body}"));
    }
    response.json().await.map_err(|e| format!("Ungültige Antwort: {e}"))
}

/// Alle Capes des aktiven Accounts.
#[tauri::command]
pub async fn get_owned_capes() -> Result<Vec<OwnedCape>, String> {
    let token = access_token().await?;
    let response = crate::core::http::HTTP_CLIENT
        .get(PROFILE_URL)
        .bearer_auth(token)
        .timeout(TIMEOUT)
        .send()
        .await
        .map_err(|e| format!("Capes konnten nicht geladen werden: {e}"))?;
    let profile = read_profile(response).await?;
    Ok(capes_from_profile(&profile).await)
}

/// Cape anlegen (`Some(id)`) oder ablegen (`None`). Gibt die aktualisierte Liste zurück.
#[tauri::command]
pub async fn set_active_cape(cape_id: Option<String>) -> Result<Vec<OwnedCape>, String> {
    let token = access_token().await?;
    let client = &crate::core::http::HTTP_CLIENT;
    let request = match cape_id.as_deref() {
        Some(id) => {
            if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                return Err("Ungültige Cape-ID".to_string());
            }
            client.put(ACTIVE_CAPE_URL).json(&serde_json::json!({ "capeId": id }))
        }
        None => client.delete(ACTIVE_CAPE_URL),
    };
    let response = request
        .bearer_auth(token)
        .timeout(TIMEOUT)
        .send()
        .await
        .map_err(|e| format!("Cape konnte nicht geändert werden: {e}"))?;
    let profile = read_profile(response).await?;
    Ok(capes_from_profile(&profile).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reads_capes_without_textures() {
        let profile = serde_json::json!({"capes": [
            {"id": "abc-1", "state": "ACTIVE", "alias": "Migrator"},
            {"id": "abc-2", "state": "INACTIVE"},
            {"state": "ACTIVE"}
        ]});
        let capes = capes_from_profile(&profile).await;
        assert_eq!(capes.len(), 2);
        assert!(capes[0].active && capes[0].alias == "Migrator");
        assert!(!capes[1].active && capes[1].alias == "Cape");
        assert!(capes.iter().all(|c| c.texture.is_none()));
    }
}
