//! Backend der "MC Utilities"-Seite: Server-Infos, Skins/Capes anderer Spieler, Server-JARs,
//! Item-Katalog und Sound-Explorer.
//!
//! Items und Sounds kommen – wie die Texturen des Icon-Editors – aus den Dateien, die der
//! Launcher für den Spieler ohnehin geladen hat (Client-JAR und Asset-Index). Der Launcher
//! liefert keine Mojang-Inhalte mit.

use base64::{engine::general_purpose, Engine as _};
use serde::Serialize;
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
        (Some(data), _) => {
            let payload = data.split_once(',').map(|(_, d)| d).unwrap_or(&data);
            general_purpose::STANDARD
                .decode(payload.trim())
                .map_err(|e| format!("Ungültige Daten: {e}"))?
        }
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

async fn save_dialog(file_name: String) -> Result<Option<PathBuf>, String> {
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

// ── Server-Infos ────────────────────────────────────────────────────────────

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

// ── Skins & Capes anderer Spieler ───────────────────────────────────────────

#[derive(Serialize)]
pub struct PlayerProfile {
    pub uuid: String,
    pub name: String,
    pub slim: bool,
    pub skin_url: Option<String>,
    /// Skin als Data-URL (kein Canvas-"Tainting", direkt speicherbar)
    pub skin: Option<String>,
    pub cape_url: Option<String>,
    pub cape: Option<String>,
    pub optifine_cape: Option<String>,
}

fn valid_player_name(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn compact_uuid(value: &str) -> Option<String> {
    let compact: String = value.chars().filter(|c| *c != '-').collect();
    (compact.len() == 32 && compact.chars().all(|c| c.is_ascii_hexdigit())).then(|| compact.to_lowercase())
}

fn dashed_uuid(compact: &str) -> String {
    if compact.len() != 32 {
        return compact.to_string();
    }
    format!(
        "{}-{}-{}-{}-{}",
        &compact[0..8],
        &compact[8..12],
        &compact[12..16],
        &compact[16..20],
        &compact[20..32]
    )
}

async fn lookup_uuid(name: &str) -> Result<String, String> {
    let urls = [
        format!("https://api.mojang.com/users/profiles/minecraft/{name}"),
        format!("https://api.minecraftservices.com/minecraft/profile/lookup/name/{name}"),
    ];
    let mut last_error = String::new();
    for url in urls {
        match crate::core::http::HTTP_CLIENT.get(&url).timeout(REQUEST_TIMEOUT).send().await {
            Ok(resp) if resp.status() == reqwest::StatusCode::NOT_FOUND || resp.status() == reqwest::StatusCode::NO_CONTENT => {
                return Err(format!("Spieler \"{name}\" wurde nicht gefunden"));
            }
            Ok(resp) if resp.status().is_success() => {
                let value: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
                if let Some(id) = value["id"].as_str().and_then(compact_uuid) {
                    return Ok(id);
                }
                last_error = "Ungültige Antwort von Mojang".to_string();
            }
            Ok(resp) => last_error = format!("Mojang antwortet mit {}", resp.status()),
            Err(e) => last_error = e.to_string(),
        }
    }
    Err(format!("Spieler konnte nicht gesucht werden: {last_error}"))
}

/// Lädt ein PNG und gibt es als Data-URL zurück (`None`, wenn es keins gibt).
async fn fetch_png(url: &str) -> Option<String> {
    let resp = crate::core::http::HTTP_CLIENT
        .get(url)
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let bytes = resp.bytes().await.ok()?;
    if !bytes.starts_with(b"\x89PNG") || bytes.len() > 2 * 1024 * 1024 {
        return None;
    }
    Some(format!("data:image/png;base64,{}", general_purpose::STANDARD.encode(&bytes)))
}

/// Skin, Cape und OptiFine-Cape eines Spielers (Name oder UUID).
#[tauri::command]
pub async fn mcutils_player_profile(query: String) -> Result<PlayerProfile, String> {
    let query = query.trim();
    let uuid = match compact_uuid(query) {
        Some(uuid) => uuid,
        None if valid_player_name(query) => lookup_uuid(query).await?,
        None => return Err("Bitte einen gültigen Spielernamen oder eine UUID eingeben".to_string()),
    };

    let profile: serde_json::Value = crate::core::http::HTTP_CLIENT
        .get(format!("https://sessionserver.mojang.com/session/minecraft/profile/{uuid}"))
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .map_err(|e| format!("Profil konnte nicht geladen werden: {e}"))?
        .error_for_status()
        .map_err(|e| format!("Profil konnte nicht geladen werden: {e}"))?
        .json()
        .await
        .map_err(|_| "Spieler wurde nicht gefunden".to_string())?;

    let name = profile["name"].as_str().unwrap_or(query).to_string();
    let textures = profile["properties"]
        .as_array()
        .and_then(|props| props.iter().find(|p| p["name"] == "textures"))
        .and_then(|p| p["value"].as_str())
        .and_then(|value| general_purpose::STANDARD.decode(value).ok())
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .unwrap_or_default();

    let https = |url: &str| url.replacen("http://", "https://", 1);
    let skin_url = textures["textures"]["SKIN"]["url"].as_str().map(https);
    let slim = textures["textures"]["SKIN"]["metadata"]["model"] == "slim";
    let cape_url = textures["textures"]["CAPE"]["url"].as_str().map(https);

    let skin_future = async {
        match &skin_url {
            Some(url) => fetch_png(url).await,
            None => None,
        }
    };
    let cape_future = async {
        match &cape_url {
            Some(url) => fetch_png(url).await,
            None => None,
        }
    };
    let optifine_url = format!("http://s.optifine.net/capes/{name}.png");
    let (skin, cape, optifine_cape) = tokio::join!(skin_future, cape_future, fetch_png(&optifine_url));

    Ok(PlayerProfile {
        uuid: dashed_uuid(&uuid),
        name,
        slim,
        skin_url,
        skin,
        cape_url,
        cape,
        optifine_cape,
    })
}

// ── Server-JARs ─────────────────────────────────────────────────────────────

/// Lädt die Server-JAR einer Software/Version herunter, Ziel über einen Speichern-Dialog.
#[tauri::command]
pub async fn mcutils_download_server_jar(software: String, version: String) -> Result<Option<String>, String> {
    let software = software.trim().to_lowercase();
    let version = version.trim().to_string();
    if !matches!(software.as_str(), "vanilla" | "paper" | "folia" | "purpur" | "fabric") {
        return Err(format!("Für '{software}' gibt es keinen direkten JAR-Download"));
    }
    if version.is_empty() || !version.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c)) {
        return Err("Ungültige Version".to_string());
    }

    let Some(path) = save_dialog(format!("{software}-{version}.jar")).await? else {
        return Ok(None);
    };
    crate::gui::server_manager::download_standalone_server_jar(&software, &version, &path).await?;
    Ok(Some(path.to_string_lossy().to_string()))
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
fn asset_file(name: &str) -> Option<PathBuf> {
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

fn valid_language(language: &str) -> bool {
    (2..=10).contains(&language.len()) && language.chars().all(|c| c.is_ascii_lowercase() || c == '_')
}

fn read_zip_json(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<serde_json::Value> {
    let mut entry = zip.by_name(name).ok()?;
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn json_string_map(value: Option<serde_json::Value>) -> HashMap<String, String> {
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
fn asset_language(language: &str) -> HashMap<String, String> {
    if !valid_language(language) || language == "en_us" {
        return HashMap::new();
    }
    let value = asset_file(&format!("minecraft/lang/{language}.json"))
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    json_string_map(value)
}

// ── Item-Katalog ────────────────────────────────────────────────────────────

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ItemIcon {
    /// Flaches Item-Bild (Textur-Pfad wie `item/diamond_sword`), optional mit zweiter Ebene
    /// (Trank-Flasche über der gefärbten Flüssigkeit, Lederrüstung)
    Flat {
        texture: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        overlay: Option<String>,
    },
    /// Isometrischer Block aus drei Seiten
    Cube { top: String, left: String, right: String, height: f32 },
    None,
}

#[derive(Serialize, Clone)]
pub struct CatalogItem {
    pub id: String,
    pub name: String,
    pub english: String,
    pub icon: ItemIcon,
}

static CATALOG: Mutex<Option<HashMap<String, Vec<CatalogItem>>>> = Mutex::new(None);

/// Erstes referenziertes Modell in einer Item-Definition (`items/<id>.json`).
/// Spezial-Modelle (Banner, Köpfe, Truhen, Schilde) werden im Spiel per Code gezeichnet –
/// ihre Basis-Modelle haben kein brauchbares Bild und werden übersprungen.
fn first_model_ref(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Object(obj) => {
            if obj.get("type").and_then(|t| t.as_str()) == Some("minecraft:special") {
                return None;
            }
            if let Some(model) = obj.get("model").and_then(|m| m.as_str()) {
                return Some(model.to_string());
            }
            obj.values().find_map(first_model_ref)
        }
        serde_json::Value::Array(items) => items.iter().find_map(first_model_ref),
        _ => None,
    }
}

fn strip_namespace(value: &str) -> &str {
    value.strip_prefix("minecraft:").unwrap_or(value)
}

/// Bestimmt das Icon eines Modells: Eltern-Kette ablaufen, Texturvariablen auflösen.
fn resolve_icon(
    model_ref: &str,
    load_model: &mut dyn FnMut(&str) -> Option<serde_json::Value>,
) -> ItemIcon {
    let mut textures: HashMap<String, String> = HashMap::new();
    let mut chain: Vec<String> = Vec::new();
    let mut current = Some(strip_namespace(model_ref).to_string());
    while let Some(path) = current.take() {
        if chain.len() >= 10 || chain.contains(&path) {
            break;
        }
        chain.push(path.clone());
        let Some(model) = load_model(&path) else {
            break;
        };
        if let Some(obj) = model["textures"].as_object() {
            for (key, value) in obj {
                // Neuere Versionen: {"sprite": "...", "force_translucent": true}
                if let Some(value) = value.as_str().or_else(|| value["sprite"].as_str()) {
                    // Das Kind-Modell gewinnt gegen seine Eltern
                    textures.entry(key.clone()).or_insert_with(|| value.to_string());
                }
            }
        }
        current = model["parent"].as_str().map(|p| strip_namespace(p).to_string());
    }

    let resolve = |key: &str| -> Option<String> {
        let mut value = textures.get(key)?;
        for _ in 0..8 {
            match value.strip_prefix('#') {
                Some(reference) => value = textures.get(reference)?,
                None => break,
            }
        }
        let path = strip_namespace(value);
        (!path.starts_with('#') && path.contains('/')).then(|| path.to_string())
    };
    let first = |keys: &[&str]| keys.iter().find_map(|key| resolve(key));

    // Vor 1.21.4: per Code gezeichnete Items (Banner, Köpfe, Truhen, Schilde)
    if chain.iter().any(|p| p == "builtin/entity") {
        return ItemIcon::None;
    }

    let flat = chain
        .iter()
        .any(|p| p == "item/generated" || p.starts_with("item/handheld") || p == "builtin/generated");
    if flat || textures.contains_key("layer0") {
        if let Some(texture) = resolve("layer0") {
            return ItemIcon::Flat {
                texture,
                overlay: resolve("layer1"),
            };
        }
    }

    let side = first(&["side", "all", "texture", "wall", "pattern", "particle"]);
    let (Some(top), Some(left), Some(right)) = (
        first(&["up", "top", "end", "all", "texture", "side", "particle"]),
        first(&["north", "front", "side", "all", "texture", "particle"]).or_else(|| side.clone()),
        first(&["east", "side", "all", "texture", "particle"]).or(side),
    ) else {
        return ItemIcon::None;
    };
    let slab = chain.iter().any(|p| p.contains("slab") && !p.contains("double"));
    ItemIcon::Cube {
        top,
        left,
        right,
        height: if slab { 0.5 } else { 1.0 },
    }
}

fn title_case(id: &str) -> String {
    id.split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn build_catalog(jar: &Path, translations: &HashMap<String, String>) -> Result<Vec<CatalogItem>, String> {
    let file = std::fs::File::open(jar).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let english = json_string_map(read_zip_json(&mut zip, "assets/minecraft/lang/en_us.json"));

    // Ab 1.21.4 gibt es pro Item eine Definition unter items/, davor nur Item-Modelle
    let names: Vec<String> = zip.file_names().map(str::to_string).collect();
    let mut ids: Vec<(String, bool)> = names
        .iter()
        .filter_map(|n| n.strip_prefix("assets/minecraft/items/")?.strip_suffix(".json"))
        .map(|id| (id.to_string(), true))
        .collect();
    if ids.is_empty() {
        ids = names
            .iter()
            .filter_map(|n| n.strip_prefix("assets/minecraft/models/item/")?.strip_suffix(".json"))
            .filter(|id| {
                english.contains_key(&format!("item.minecraft.{id}"))
                    || english.contains_key(&format!("block.minecraft.{id}"))
            })
            .map(|id| (id.to_string(), false))
            .collect();
    }

    let mut models: HashMap<String, Option<serde_json::Value>> = HashMap::new();
    let mut items = Vec::with_capacity(ids.len());
    for (id, has_definition) in ids {
        if id == "air" || !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
            continue;
        }
        let model_ref = if has_definition {
            read_zip_json(&mut zip, &format!("assets/minecraft/items/{id}.json"))
                .and_then(|definition| first_model_ref(&definition["model"]))
        } else {
            Some(format!("item/{id}"))
        };
        let icon = match model_ref {
            Some(model_ref) => resolve_icon(&model_ref, &mut |path: &str| {
                models
                    .entry(path.to_string())
                    .or_insert_with(|| read_zip_json(&mut zip, &format!("assets/minecraft/models/{path}.json")))
                    .clone()
            }),
            None => ItemIcon::None,
        };
        let keys = [format!("item.minecraft.{id}"), format!("block.minecraft.{id}")];
        let english_name = keys
            .iter()
            .find_map(|k| english.get(k))
            .cloned()
            .unwrap_or_else(|| title_case(&id));
        let name = keys
            .iter()
            .find_map(|k| translations.get(k))
            .cloned()
            .unwrap_or_else(|| english_name.clone());
        items.push(CatalogItem {
            id,
            name,
            english: english_name,
            icon,
        });
    }
    items.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(items)
}

/// Alle Items der neuesten vorhandenen Version mit Namen (in `language`, z. B. `de_de`) und Icon.
#[tauri::command]
pub async fn mcutils_item_catalog(language: String) -> Result<Vec<CatalogItem>, String> {
    let language = if valid_language(&language) { language } else { "en_us".to_string() };
    if let Some(items) = CATALOG
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|cache| cache.get(&language))
    {
        return Ok(items.clone());
    }

    let jar = crate::gui::icon_textures::client_jar().await?;
    let lang = language.clone();
    let items = tokio::task::spawn_blocking(move || build_catalog(&jar, &asset_language(&lang)))
        .await
        .map_err(|e| e.to_string())??;

    CATALOG
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(language, items.clone());
    Ok(items)
}

// ── Sound-Explorer ──────────────────────────────────────────────────────────

#[derive(Serialize, Clone)]
pub struct SoundEvent {
    pub event: String,
    pub subtitle: Option<String>,
    pub sounds: Vec<String>,
}

const MISSING_ASSETS: &str =
    "Die Minecraft-Sounds sind noch nicht heruntergeladen – starte einmal ein Profil, danach sind sie hier verfügbar.";

fn sound_names(entry: &serde_json::Value, all: &serde_json::Map<String, serde_json::Value>, depth: usize) -> Vec<String> {
    let mut names = Vec::new();
    for sound in entry["sounds"].as_array().into_iter().flatten() {
        match sound {
            serde_json::Value::String(name) => names.push(strip_namespace(name).to_string()),
            serde_json::Value::Object(obj) => {
                let Some(name) = obj.get("name").and_then(|n| n.as_str()) else {
                    continue;
                };
                if obj.get("type").and_then(|t| t.as_str()) == Some("event") {
                    // Verweis auf ein anderes Event: dessen Dateien übernehmen
                    if depth < 3 {
                        if let Some(target) = all.get(strip_namespace(name)) {
                            names.extend(sound_names(target, all, depth + 1));
                        }
                    }
                } else {
                    names.push(strip_namespace(name).to_string());
                }
            }
            _ => {}
        }
    }
    names.dedup();
    names
}

/// Alle Sound-Events mit Untertitel (übersetzt) und den zugehörigen Dateien.
#[tauri::command]
pub async fn mcutils_sound_events(language: String) -> Result<Vec<SoundEvent>, String> {
    let sounds_path = tokio::task::spawn_blocking(|| asset_file("minecraft/sounds.json"))
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| MISSING_ASSETS.to_string())?;
    // Englische Untertitel stecken im Client-JAR (Fallback, falls die Sprache fehlt)
    let jar = crate::gui::icon_textures::client_jar().await.ok();

    tokio::task::spawn_blocking(move || {
        let bytes = std::fs::read(sounds_path).map_err(|e| e.to_string())?;
        let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        let all = value.as_object().ok_or("sounds.json hat ein unbekanntes Format")?;

        let mut translations = asset_language(&language);
        if translations.is_empty() {
            let zip = jar
                .and_then(|jar| std::fs::File::open(jar).ok())
                .and_then(|file| zip::ZipArchive::new(file).ok());
            if let Some(mut zip) = zip {
                translations = json_string_map(read_zip_json(&mut zip, "assets/minecraft/lang/en_us.json"));
            }
        }

        let mut events: Vec<SoundEvent> = all
            .iter()
            .map(|(event, entry)| SoundEvent {
                event: event.clone(),
                subtitle: entry["subtitle"]
                    .as_str()
                    .map(|key| translations.get(key).cloned().unwrap_or_else(|| key.to_string())),
                sounds: sound_names(entry, all, 0),
            })
            .filter(|event| !event.sounds.is_empty())
            .collect();
        events.sort_by(|a, b| a.event.cmp(&b.event));
        Ok(events)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Eine Sound-Datei (z. B. `mob/zombie/say1`) als Data-URL zum Abspielen.
#[tauri::command]
pub async fn mcutils_sound_file(name: String) -> Result<String, String> {
    let valid = !name.is_empty()
        && name.len() <= 120
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_/.-".contains(c));
    if !valid {
        return Err("Ungültiger Sound-Name".to_string());
    }
    let path = tokio::task::spawn_blocking(move || asset_file(&format!("minecraft/sounds/{name}.ogg")))
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| MISSING_ASSETS.to_string())?;
    let bytes = tokio::fs::read(path).await.map_err(|e| e.to_string())?;
    Ok(format!("data:audio/ogg;base64,{}", general_purpose::STANDARD.encode(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn models() -> HashMap<String, serde_json::Value> {
        HashMap::from([
            ("item/diamond_sword".into(), json!({"parent": "minecraft:item/handheld", "textures": {"layer0": "minecraft:item/diamond_sword"}})),
            ("item/handheld".into(), json!({"parent": "item/generated"})),
            ("block/oak_log".into(), json!({"parent": "minecraft:block/cube_column", "textures": {"end": "minecraft:block/oak_log_top", "side": "minecraft:block/oak_log"}})),
            ("block/cube_column".into(), json!({"parent": "block/cube", "textures": {"particle": "#side", "up": "#end", "north": "#side", "east": "#side"}})),
            ("block/glass".into(), json!({"parent": "minecraft:block/cube_all", "textures": {"all": {"force_translucent": true, "sprite": "minecraft:block/glass"}}})),
            ("block/cube_all".into(), json!({"parent": "block/cube", "textures": {"particle": "#all", "up": "#all", "north": "#all", "east": "#all"}})),
            ("block/stone_slab".into(), json!({"parent": "minecraft:block/slab", "textures": {"top": "minecraft:block/stone", "side": "minecraft:block/stone", "bottom": "minecraft:block/stone"}})),
        ])
    }

    fn icon(model: &str) -> ItemIcon {
        let models = models();
        resolve_icon(model, &mut |path: &str| models.get(path).cloned())
    }

    #[test]
    fn resolves_flat_and_cube_icons() {
        assert_eq!(
            icon("minecraft:item/diamond_sword"),
            ItemIcon::Flat { texture: "item/diamond_sword".into(), overlay: None }
        );
        assert_eq!(
            icon("minecraft:block/oak_log"),
            ItemIcon::Cube {
                top: "block/oak_log_top".into(),
                left: "block/oak_log".into(),
                right: "block/oak_log".into(),
                height: 1.0
            }
        );
        assert!(matches!(icon("minecraft:block/glass"), ItemIcon::Cube { top, .. } if top == "block/glass"));
        assert!(matches!(icon("minecraft:block/stone_slab"), ItemIcon::Cube { height, .. } if height == 0.5));
        assert_eq!(icon("minecraft:block/unknown"), ItemIcon::None);
    }

    #[test]
    fn finds_model_in_nested_item_definitions() {
        let definition = json!({"type": "minecraft:condition", "on_false": {"type": "minecraft:model", "model": "minecraft:item/compass_16"}});
        assert_eq!(first_model_ref(&definition).as_deref(), Some("minecraft:item/compass_16"));
        let special = json!({"type": "minecraft:special", "base": "minecraft:item/template_banner", "model": {"type": "minecraft:banner"}});
        assert_eq!(first_model_ref(&special), None);
    }

    #[test]
    fn validates_user_input() {
        assert!(valid_player_name("TheLion_102"));
        assert!(!valid_player_name("a b"));
        assert!(!valid_player_name("waytoolongname_12345"));
        assert_eq!(compact_uuid("069A79F4-44E9-4726-A5BE-FCA90E38AAF5").as_deref(), Some("069a79f444e94726a5befca90e38aaf5"));
        assert_eq!(dashed_uuid("069a79f444e94726a5befca90e38aaf5"), "069a79f4-44e9-4726-a5be-fca90e38aaf5");
        assert!(valid_server_address("mc.lion-craft.net:25565"));
        assert!(!valid_server_address("mc.lion-craft.net/../x"));
        assert!(!valid_server_address(""));
        assert_eq!(title_case("music_disc_cat"), "Music Disc Cat");
    }
}
