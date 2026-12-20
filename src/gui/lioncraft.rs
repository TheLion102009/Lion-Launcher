//! Trägt den LionCraft-Server automatisch in die Serverliste aller Profile ein.
//! Steuerbar über die Einstellung "LionCraft-Server hinzufügen" (standardmäßig an).

use crate::core::minecraft::worlds;
use crate::core::profiles::ProfileManager;
use crate::types::version::ModLoader;
use std::path::{Path, PathBuf};

pub const SERVER_NAME: &str = "LionCraft";
pub const SERVER_ADDRESS: &str = "mc.lion-craft.net";

async fn enabled() -> bool {
    crate::gui::settings::load_config()
        .await
        .map(|config| config.lioncraft_server)
        .unwrap_or(true)
}

/// Trägt den Server in ein Profil ein, sofern die Einstellung aktiv ist.
/// Fehler werden nur geloggt, damit ein Spielstart daran nie scheitert.
pub async fn ensure_in_game_dir(game_dir: &Path) {
    if !enabled().await {
        return;
    }
    match worlds::ensure_server(game_dir, SERVER_NAME, SERVER_ADDRESS).await {
        Ok(true) => tracing::info!("{} in {} eingetragen", SERVER_ADDRESS, game_dir.display()),
        Ok(false) => {}
        Err(e) => tracing::warn!("{} konnte nicht eingetragen werden ({}): {}", SERVER_ADDRESS, game_dir.display(), e),
    }
}

/// Spielordner aller Java-Profile (Horizon hat keine servers.dat).
async fn java_game_dirs() -> Vec<PathBuf> {
    let Ok(manager) = ProfileManager::new() else {
        return Vec::new();
    };
    let Ok(profiles) = manager.load_profiles().await else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = profiles
        .profiles
        .iter()
        .filter(|profile| profile.loader.loader != ModLoader::Horizon)
        .map(|profile| profile.game_dir.clone())
        .collect();
    dirs.sort();
    dirs.dedup();
    dirs
}

/// Fügt den Server in allen Profilen hinzu bzw. entfernt ihn. Gibt die Anzahl geänderter Profile zurück.
async fn apply_to_all_profiles(enabled: bool) -> usize {
    let mut changed = 0;
    for game_dir in java_game_dirs().await {
        let result = if enabled {
            worlds::ensure_server(&game_dir, SERVER_NAME, SERVER_ADDRESS)
                .await
                .map(usize::from)
        } else {
            worlds::remove_named_server(&game_dir, SERVER_NAME, SERVER_ADDRESS).await
        };
        match result {
            Ok(count) => changed += usize::from(count > 0),
            Err(e) => tracing::warn!("Serverliste in {} nicht geändert: {}", game_dir.display(), e),
        }
    }
    changed
}

/// Beim Start einmal alle Profile prüfen (z. B. neu importierte oder geteilte Profile).
pub fn start() {
    tauri::async_runtime::spawn(async {
        if enabled().await {
            let changed = apply_to_all_profiles(true).await;
            if changed > 0 {
                tracing::info!("{} in {} Profil(en) eingetragen", SERVER_ADDRESS, changed);
            }
        }
    });
}

/// Einstellung umschalten und sofort auf alle Profile anwenden.
#[tauri::command]
pub async fn set_lioncraft_server(enabled: bool) -> Result<usize, String> {
    let mut config = crate::gui::settings::load_config().await?;
    config.lioncraft_server = enabled;
    crate::gui::settings::save_config(config).await?;
    Ok(apply_to_all_profiles(enabled).await)
}
