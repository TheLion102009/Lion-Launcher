use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::fs;

use super::nbt;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldInfo {
    pub name: String,
    pub folder_name: String,
    pub icon_base64: Option<String>,
    pub last_played: i64,
    pub game_mode: String,
    pub difficulty: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerInfo {
    pub name: String,
    pub ip: String,
    pub icon_base64: Option<String>,
    pub motd: Option<String>,
    /// MOTD als HTML mit Minecraft-Farben und Formatierung (bold, italic etc.)
    pub motd_html: Option<Vec<String>>,
    pub online_players: Option<u32>,
    pub max_players: Option<u32>,
    pub online: Option<bool>,
}

const SERVER_STATUS_CACHE_TTL: Duration = Duration::from_secs(30);
const SERVER_STATUS_STALE_TTL: Duration = Duration::from_secs(300);

#[derive(Clone)]
struct CachedServerStatus {
    status: ServerStatusResponse,
    fetched_at: Instant,
}

static SERVER_STATUS_CACHE: OnceLock<Mutex<HashMap<String, CachedServerStatus>>> = OnceLock::new();

fn server_status_cache() -> &'static Mutex<HashMap<String, CachedServerStatus>> {
    SERVER_STATUS_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Liest alle Welten aus dem saves-Ordner eines Profils
pub async fn get_worlds(game_dir: &Path) -> Result<Vec<WorldInfo>> {
    let saves_dir = game_dir.join("saves");

    if !saves_dir.exists() {
        return Ok(Vec::new());
    }

    let mut worlds = Vec::new();
    let mut entries = fs::read_dir(&saves_dir)
        .await
        .context("Failed to read saves directory")?;

    while let Some(entry) = entries.next_entry().await? {
        let path = entry.path();

        if !path.is_dir() {
            continue;
        }

        let level_dat = path.join("level.dat");
        if !level_dat.exists() {
            continue;
        }

        let folder_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Unknown")
            .to_string();

        // Versuche level.dat zu lesen (NBT Format)
        let world_info = read_world_info(&path, &folder_name)
            .await
            .unwrap_or_else(|_| WorldInfo {
                name: folder_name.clone(),
                folder_name: folder_name.clone(),
                icon_base64: None,
                last_played: 0,
                game_mode: "Unknown".to_string(),
                difficulty: "Unknown".to_string(),
                size_bytes: 0,
            });

        worlds.push(world_info);
    }

    // Sortiere nach letzter Spielzeit (neueste zuerst)
    worlds.sort_by_key(|w| std::cmp::Reverse(w.last_played));
    Ok(worlds)
}

/// Liest World-Info aus level.dat
async fn read_world_info(world_path: &Path, folder_name: &str) -> Result<WorldInfo> {
    use flate2::read::GzDecoder;
    use std::io::Read;

    let level_dat_path = world_path.join("level.dat");
    let data = fs::read(&level_dat_path).await?;

    // level.dat ist gzip-komprimiert
    let mut decoder = GzDecoder::new(&data[..]);
    let mut decompressed = Vec::new();
    decoder.read_to_end(&mut decompressed)?;

    // Parse NBT (vereinfacht - wir suchen nach bekannten Strings)
    let name =
        extract_nbt_string(&decompressed, "LevelName").unwrap_or_else(|| folder_name.to_string());

    let last_played = extract_nbt_long(&decompressed, "LastPlayed").unwrap_or(0);

    let game_mode = match extract_nbt_int(&decompressed, "GameType") {
        Some(0) => "Survival",
        Some(1) => "Creative",
        Some(2) => "Adventure",
        Some(3) => "Spectator",
        _ => "Unknown",
    }
    .to_string();

    let difficulty = match extract_nbt_int(&decompressed, "Difficulty") {
        Some(0) => "Peaceful",
        Some(1) => "Easy",
        Some(2) => "Normal",
        Some(3) => "Hard",
        _ => "Normal",
    }
    .to_string();

    // Versuche Icon zu laden
    let icon_path = world_path.join("icon.png");
    let icon_base64 = if icon_path.exists() {
        fs::read(&icon_path).await.ok().map(|data| {
            use base64::{engine::general_purpose, Engine as _};
            format!(
                "data:image/png;base64,{}",
                general_purpose::STANDARD.encode(&data)
            )
        })
    } else {
        None
    };

    // Berechne Ordnergröße (vereinfacht)
    let size_bytes = calculate_dir_size(world_path).await.unwrap_or(0);

    Ok(WorldInfo {
        name,
        folder_name: folder_name.to_string(),
        icon_base64,
        last_played,
        game_mode,
        difficulty,
        size_bytes,
    })
}

/// Extrahiert einen String aus NBT-Daten (vereinfachte Methode)
fn extract_nbt_string(data: &[u8], key: &str) -> Option<String> {
    let key_bytes = key.as_bytes();

    // Suche nach dem Key im NBT
    for i in 0..data.len().saturating_sub(key_bytes.len() + 4) {
        if &data[i..i + key_bytes.len()] == key_bytes {
            // Nach dem Key kommt die String-Länge (2 bytes, big-endian) und dann der String
            let offset = i + key_bytes.len();
            if offset + 2 < data.len() {
                let len = ((data[offset] as usize) << 8) | (data[offset + 1] as usize);
                if offset + 2 + len <= data.len() {
                    return String::from_utf8(data[offset + 2..offset + 2 + len].to_vec()).ok();
                }
            }
        }
    }
    None
}

/// Extrahiert einen Long aus NBT-Daten (vereinfachte Methode)
fn extract_nbt_long(data: &[u8], key: &str) -> Option<i64> {
    let key_bytes = key.as_bytes();

    for i in 0..data.len().saturating_sub(key_bytes.len() + 8) {
        if &data[i..i + key_bytes.len()] == key_bytes {
            let offset = i + key_bytes.len();
            if offset + 8 <= data.len() {
                let bytes: [u8; 8] = data[offset..offset + 8].try_into().ok()?;
                return Some(i64::from_be_bytes(bytes));
            }
        }
    }
    None
}

/// Extrahiert einen Int aus NBT-Daten (vereinfachte Methode)
fn extract_nbt_int(data: &[u8], key: &str) -> Option<i32> {
    let key_bytes = key.as_bytes();

    for i in 0..data.len().saturating_sub(key_bytes.len() + 4) {
        if &data[i..i + key_bytes.len()] == key_bytes {
            let offset = i + key_bytes.len();
            if offset + 4 <= data.len() {
                let bytes: [u8; 4] = data[offset..offset + 4].try_into().ok()?;
                return Some(i32::from_be_bytes(bytes));
            }
        }
    }
    None
}

/// Berechnet die Größe eines Verzeichnisses
async fn calculate_dir_size(path: &Path) -> Result<u64> {
    let mut size = 0u64;
    let mut stack = vec![path.to_path_buf()];

    while let Some(current) = stack.pop() {
        if let Ok(mut entries) = fs::read_dir(&current).await {
            while let Ok(Some(entry)) = entries.next_entry().await {
                let path = entry.path();
                if let Ok(metadata) = fs::metadata(&path).await {
                    if metadata.is_file() {
                        size += metadata.len();
                    } else if metadata.is_dir() {
                        stack.push(path);
                    }
                }
            }
        }
    }

    Ok(size)
}

/// Liest Server aus servers.dat
pub async fn get_servers(game_dir: &Path) -> Result<Vec<ServerInfo>> {
    let servers_dat = game_dir.join("servers.dat");

    if !servers_dat.exists() {
        return Ok(Vec::new());
    }

    let data = fs::read(&servers_dat).await?;

    // servers.dat ist unkomprimiertes NBT
    let mut servers = parse_servers_dat(&data)?;

    tracing::info!("Parsed {} servers from servers.dat", servers.len());

    // Versuche live Status (Icon + MOTD) für alle Server PARALLEL zu holen
    // So dauert es max 5s statt 5s × Anzahl Server
    let status_futures: Vec<_> = servers
        .iter()
        .map(|s| query_server_status_with_cache(&s.ip))
        .collect();

    let results = futures_util::future::join_all(status_futures).await;

    for (server, result) in servers.iter_mut().zip(results) {
        match result {
            Ok(status) => {
                if let Some(icon) = status.icon_base64 {
                    server.icon_base64 = Some(icon);
                }
                if let Some(motd) = status.motd {
                    server.motd = Some(motd);
                }
                if let Some(motd_html) = status.motd_html {
                    server.motd_html = Some(motd_html);
                }
                if let Some(online_players) = status.online_players {
                    server.online_players = Some(online_players);
                }
                if let Some(max_players) = status.max_players {
                    server.max_players = Some(max_players);
                }
                server.online = Some(true);
            }
            Err(_) => {
                server.online = Some(false);
            }
        }
    }

    Ok(servers)
}

async fn query_server_status_with_cache(address: &str) -> Result<ServerStatusResponse> {
    let normalized = address.trim().to_lowercase();

    if let Some(status) = load_cached_server_status(&normalized, false) {
        return Ok(status);
    }

    let status = match query_server_status(address).await {
        Ok(status) => status,
        Err(first_error) => {
            tokio::time::sleep(Duration::from_millis(250)).await;
            match query_server_status(address).await {
                Ok(status) => status,
                Err(second_error) => {
                    if let Some(cached) = load_cached_server_status(&normalized, true) {
                        tracing::warn!(
                            "Using stale cached server status for '{}' after API errors: {} / {}",
                            address,
                            first_error,
                            second_error
                        );
                        return Ok(cached);
                    }
                    return Err(second_error
                        .context(format!("server status retry failed for '{}'", address)));
                }
            }
        }
    };

    store_cached_server_status(&normalized, &status);
    Ok(status)
}

/// Fragt den Server-Status über die mcsrvstat.us API ab
async fn query_server_status(address: &str) -> Result<ServerStatusResponse> {
    // Adresse bereinigen: Leerzeichen entfernen
    let address = address.trim();

    // API v2 ist stabiler und braucht weniger Parsing
    let url = format!("https://api.mcsrvstat.us/2/{}", address);
    tracing::info!("Querying server status: {}", url);

    let client = crate::core::http::HTTP_CLIENT.clone();

    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .map_err(|e| {
            tracing::warn!("Server status request failed for '{}': {}", address, e);
            e
        })?;

    let status_code = resp.status();
    if !status_code.is_success() {
        tracing::warn!(
            "Server status API returned {} for '{}'",
            status_code,
            address
        );
        anyhow::bail!("API returned {}", status_code);
    }

    let body = resp.text().await?;
    tracing::debug!(
        "Server status response for '{}': {}...chars",
        address,
        body.len()
    );

    let json: serde_json::Value = serde_json::from_str(&body).map_err(|e| {
        tracing::warn!(
            "Failed to parse server status JSON for '{}': {}",
            address,
            e
        );
        e
    })?;

    let online = json
        .get("online")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !online {
        tracing::info!("Server '{}' reports as offline", address);
        anyhow::bail!("Server offline");
    }

    // Icon: API v2 gibt base64-String OHNE data:-Prefix zurück
    let icon_base64 = json
        .get("icon")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s.starts_with("data:") {
                s.to_string()
            } else {
                format!("data:image/png;base64,{}", s)
            }
        });

    // MOTD: clean-Array (ohne Farb-Codes) als Fallback
    let motd = json
        .get("motd")
        .and_then(|v| v.get("clean"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|s| !s.trim().is_empty());

    // MOTD als HTML-Array: Jede Zeile ist ein HTML-String mit Minecraft-Farben und Bold/Italic
    let motd_html = json
        .get("motd")
        .and_then(|v| v.get("html"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect::<Vec<String>>()
        })
        .filter(|v| !v.is_empty());

    let online_players = json
        .get("players")
        .and_then(|v| v.get("online"))
        .and_then(|v| v.as_u64())
        .map(|v| v as u32);

    let max_players = json
        .get("players")
        .and_then(|v| v.get("max"))
        .and_then(|v| v.as_u64())
        .map(|v| v as u32);

    tracing::info!(
        "Server '{}': online, icon={}, motd={}, motd_html={}, players={:?}/{:?}",
        address,
        icon_base64.is_some(),
        motd.is_some(),
        motd_html.is_some(),
        online_players,
        max_players
    );

    Ok(ServerStatusResponse {
        icon_base64,
        motd,
        motd_html,
        online_players,
        max_players,
    })
}

#[derive(Clone)]
struct ServerStatusResponse {
    icon_base64: Option<String>,
    motd: Option<String>,
    motd_html: Option<Vec<String>>,
    online_players: Option<u32>,
    max_players: Option<u32>,
}

fn load_cached_server_status(address: &str, allow_stale: bool) -> Option<ServerStatusResponse> {
    let cache = server_status_cache().lock().ok()?;
    let cached = cache.get(address)?;
    let age = cached.fetched_at.elapsed();

    if age <= SERVER_STATUS_CACHE_TTL || (allow_stale && age <= SERVER_STATUS_STALE_TTL) {
        return Some(cached.status.clone());
    }
    None
}

fn store_cached_server_status(address: &str, status: &ServerStatusResponse) {
    if let Ok(mut cache) = server_status_cache().lock() {
        cache.insert(
            address.to_string(),
            CachedServerStatus {
                status: status.clone(),
                fetched_at: Instant::now(),
            },
        );
    }
}

/// Vergleicht Serveradressen so, wie Minecraft sie auflöst
/// (Groß-/Kleinschreibung egal, Standard-Port 25565 optional).
pub fn same_server_address(a: &str, b: &str) -> bool {
    fn normalize(address: &str) -> String {
        let address = address.trim().to_ascii_lowercase();
        let address = address.strip_suffix(":25565").unwrap_or(&address);
        address.trim_end_matches('.').to_string()
    }
    normalize(a) == normalize(b)
}

/// Inhalt einer servers.dat: Name und Wurzel-Compound
type ServerList = (Vec<u8>, nbt::Tag);

/// Liest servers.dat verlustfrei (alle unbekannten Felder bleiben erhalten).
/// Fehlt die Datei, gibt es eine leere Liste. Mit `repair` wird eine unlesbare Datei
/// aus dem, was sich noch erkennen lässt, neu aufgebaut; ohne `repair` gibt es einen Fehler.
async fn load_server_list(servers_dat: &Path, repair: bool) -> Result<ServerList> {
    let empty = || (Vec::new(), nbt::Tag::Compound(Vec::new()));
    if !servers_dat.exists() {
        return Ok(empty());
    }
    let data = fs::read(servers_dat).await?;
    if data.is_empty() {
        return Ok(empty());
    }
    match nbt::read(&data) {
        Ok(list) => Ok(list),
        Err(e) if repair => {
            tracing::warn!("servers.dat ist beschädigt ({}), wird neu aufgebaut", e);
            let (name, mut root) = empty();
            let entries = server_entries(&mut root).context("servers.dat konnte nicht neu aufgebaut werden")?;
            for server in parse_servers_dat(&data)? {
                let icon = server.icon_base64.as_deref().map(strip_data_url_prefix);
                entries.push(server_entry(&server.name, &server.ip, icon));
            }
            Ok((name, root))
        }
        Err(e) => Err(e.context("servers.dat konnte nicht gelesen werden")),
    }
}

/// Schreibt servers.dat atomar (erst Temp-Datei, dann umbenennen).
async fn save_server_list(game_dir: &Path, (name, root): &ServerList) -> Result<()> {
    fs::create_dir_all(game_dir).await?;
    let servers_dat = game_dir.join("servers.dat");
    let tmp = game_dir.join("servers.dat.lion-tmp");
    fs::write(&tmp, nbt::write(name, root)).await?;
    fs::rename(&tmp, &servers_dat).await?;
    Ok(())
}

/// Die Einträge der Liste "servers" (wird angelegt, falls sie fehlt).
fn server_entries(root: &mut nbt::Tag) -> Option<&mut Vec<nbt::Tag>> {
    if root.get("servers").is_none() {
        root.insert("servers", nbt::Tag::List(10, Vec::new()));
    }
    match root.get_mut("servers") {
        Some(nbt::Tag::List(element_type, items)) if *element_type == 10 || items.is_empty() => {
            *element_type = 10;
            Some(items)
        }
        _ => None,
    }
}

fn server_entry(name: &str, ip: &str, icon: Option<&str>) -> nbt::Tag {
    let mut entry = nbt::Tag::Compound(vec![
        (b"name".to_vec(), nbt::Tag::string(name)),
        (b"ip".to_vec(), nbt::Tag::string(ip)),
    ]);
    if let Some(icon) = icon.filter(|icon| !icon.trim().is_empty()) {
        entry.insert("icon", nbt::Tag::string(icon));
    }
    entry
}

fn entry_ip(entry: &nbt::Tag) -> Option<String> {
    entry.get("ip").and_then(nbt::Tag::as_string)
}

fn strip_data_url_prefix(icon: &str) -> &str {
    icon.split_once("base64,").map(|(_, data)| data).unwrap_or(icon)
}

/// Fügt einen Server zur servers.dat eines Profils hinzu
pub async fn add_server(game_dir: &Path, name: &str, ip: &str) -> Result<()> {
    let mut list = load_server_list(&game_dir.join("servers.dat"), true).await?;
    let entries = server_entries(&mut list.1).context("servers.dat hat ein unbekanntes Format")?;

    if entries
        .iter()
        .any(|entry| entry_ip(entry).is_some_and(|existing| same_server_address(&existing, ip)))
    {
        anyhow::bail!("Server mit dieser IP existiert bereits");
    }

    entries.push(server_entry(name, ip, None));
    save_server_list(game_dir, &list).await?;

    tracing::info!("Server '{}' ({}) zur servers.dat hinzugefügt", name, ip);
    Ok(())
}

/// Entfernt einen Server aus servers.dat
pub async fn remove_server(game_dir: &Path, ip: &str) -> Result<()> {
    let servers_dat = game_dir.join("servers.dat");
    if !servers_dat.exists() {
        anyhow::bail!("servers.dat nicht gefunden");
    }

    let mut list = load_server_list(&servers_dat, true).await?;
    let entries = server_entries(&mut list.1).context("servers.dat hat ein unbekanntes Format")?;

    let before = entries.len();
    entries.retain(|entry| entry_ip(entry).as_deref() != Some(ip));
    if entries.len() == before {
        anyhow::bail!("Server nicht gefunden");
    }

    save_server_list(game_dir, &list).await?;

    tracing::info!("Server '{}' aus servers.dat entfernt", ip);
    Ok(())
}

/// Sorgt dafür, dass ein Server sichtbar in der Liste steht. Fehlt er, wird er ganz oben
/// eingefügt; ein nur versteckter Eintrag (Quick Play) wird sichtbar gemacht.
/// Unlesbare Dateien werden nicht angefasst. Gibt zurück, ob etwas geändert wurde.
pub async fn ensure_server(game_dir: &Path, name: &str, ip: &str) -> Result<bool> {
    let mut list = load_server_list(&game_dir.join("servers.dat"), false).await?;
    let entries = server_entries(&mut list.1).context("servers.dat hat ein unbekanntes Format")?;

    let existing = entries
        .iter_mut()
        .find(|entry| entry_ip(entry).is_some_and(|existing| same_server_address(&existing, ip)));
    match existing {
        Some(entry) => {
            if !matches!(entry.get("hidden"), Some(nbt::Tag::Byte(v)) if *v != 0) {
                return Ok(false);
            }
            entry.insert("hidden", nbt::Tag::Byte(0));
        }
        None => entries.insert(0, server_entry(name, ip, None)),
    }

    save_server_list(game_dir, &list).await?;
    Ok(true)
}

/// Entfernt alle Einträge mit dieser Adresse, die (noch) den angegebenen Namen tragen.
/// Selbst umbenannte Einträge bleiben stehen. Gibt die Anzahl entfernter Einträge zurück.
pub async fn remove_named_server(game_dir: &Path, name: &str, ip: &str) -> Result<usize> {
    let servers_dat = game_dir.join("servers.dat");
    if !servers_dat.exists() {
        return Ok(0);
    }

    let mut list = load_server_list(&servers_dat, false).await?;
    let entries = server_entries(&mut list.1).context("servers.dat hat ein unbekanntes Format")?;

    let before = entries.len();
    entries.retain(|entry| {
        let matches_ip = entry_ip(entry).is_some_and(|existing| same_server_address(&existing, ip));
        let matches_name = entry.get("name").and_then(nbt::Tag::as_string).as_deref() == Some(name);
        !(matches_ip && matches_name)
    });
    let removed = before - entries.len();

    if removed > 0 {
        save_server_list(game_dir, &list).await?;
    }
    Ok(removed)
}

/// Parst servers.dat (NBT Format)
///
/// find_sequence() gibt die Position NACH dem Suchstring zurück.
/// Wir suchen Tag-Namen inkl. NBT-Längenpräfix (z.B. b"\x00\x04name"), damit
/// keine zufälligen Treffer in Servernamen/IPs entstehen.
fn parse_servers_dat(data: &[u8]) -> Result<Vec<ServerInfo>> {
    let mut servers = Vec::new();

    let mut i = 0;
    while i < data.len() {
        // Suche nach TAG_String-Name "name" (00 04 'name'), pos zeigt dann direkt
        // auf die String-Länge (2 Bytes) des "name"-Werts.
        if let Some(pos) = find_sequence(data, i, b"\x00\x04name") {
            // pos zeigt direkt auf die Wert-Länge (2 Bytes) nach "name"
            if pos + 2 > data.len() {
                i = pos;
                continue;
            }
            let name_len = ((data[pos] as usize) << 8) | (data[pos + 1] as usize);
            if pos + 2 + name_len > data.len() {
                i = pos;
                continue;
            }
            let name = String::from_utf8_lossy(&data[pos + 2..pos + 2 + name_len]).to_string();

            let search_start = pos + 2 + name_len;
            let search_end = (search_start + 512).min(data.len());

            if let Some(ip_pos) =
                find_sequence_in_range(data, search_start, search_end, b"\x00\x02ip")
            {
                // ip_pos zeigt direkt auf die Wert-Länge (2 Bytes) nach "ip"
                if ip_pos + 2 > data.len() {
                    i = ip_pos;
                    continue;
                }
                let ip_len = ((data[ip_pos] as usize) << 8) | (data[ip_pos + 1] as usize);
                if ip_pos + 2 + ip_len > data.len() {
                    i = ip_pos;
                    continue;
                }
                let ip =
                    String::from_utf8_lossy(&data[ip_pos + 2..ip_pos + 2 + ip_len]).to_string();

                let icon_search_start = ip_pos + 2 + ip_len;
                let icon_search_end = (icon_search_start + 4096).min(data.len());
                let icon_base64 = find_sequence_in_range(
                    data,
                    icon_search_start,
                    icon_search_end,
                    b"\x00\x04icon",
                )
                .and_then(|icon_pos| {
                    if icon_pos + 2 > data.len() {
                        return None;
                    }
                    let icon_len = ((data[icon_pos] as usize) << 8) | (data[icon_pos + 1] as usize);
                    if icon_pos + 2 + icon_len > data.len() {
                        return None;
                    }
                    let icon_raw =
                        String::from_utf8_lossy(&data[icon_pos + 2..icon_pos + 2 + icon_len])
                            .trim()
                            .to_string();
                    if icon_raw.is_empty() {
                        None
                    } else if icon_raw.starts_with("data:") {
                        Some(icon_raw)
                    } else {
                        Some(format!("data:image/png;base64,{}", icon_raw))
                    }
                });

                // Vermeide Duplikate
                if !servers.iter().any(|s: &ServerInfo| s.ip == ip) {
                    servers.push(ServerInfo {
                        name,
                        ip,
                        icon_base64,
                        motd: None,
                        motd_html: None,
                        online_players: None,
                        max_players: None,
                        online: None,
                    });
                }
                i = ip_pos + 2 + ip_len;
                continue;
            }
            i = search_start;
        } else {
            break; // Kein "name" mehr gefunden → fertig
        }
    }

    Ok(servers)
}

fn find_sequence(data: &[u8], start: usize, seq: &[u8]) -> Option<usize> {
    find_sequence_in_range(data, start, data.len(), seq)
}

fn find_sequence_in_range(data: &[u8], start: usize, end: usize, seq: &[u8]) -> Option<usize> {
    if seq.is_empty() || start >= end || start >= data.len() {
        return None;
    }
    let bounded_end = end.min(data.len());
    if bounded_end < seq.len() || start > bounded_end.saturating_sub(seq.len()) {
        return None;
    }

    for i in start..=bounded_end - seq.len() {
        if &data[i..i + seq.len()] == seq {
            return Some(i + seq.len());
        }
    }
    None
}

/// Formatiert Bytes in lesbare Größe
pub fn format_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;

    if bytes >= GB {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes as f64 / KB as f64)
    } else {
        format!("{} B", bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("lion-servers-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn address_comparison_ignores_case_and_default_port() {
        assert!(same_server_address("mc.lion-craft.net", "MC.Lion-Craft.net:25565"));
        assert!(same_server_address(" mc.lion-craft.net. ", "mc.lion-craft.net"));
        assert!(!same_server_address("mc.lion-craft.net:25566", "mc.lion-craft.net"));
        assert!(!same_server_address("lion-craft.net", "mc.lion-craft.net"));
    }

    #[tokio::test]
    async fn ensure_server_keeps_unknown_fields_and_inserts_on_top() {
        let dir = test_dir("ensure");
        // Vorhandene Liste mit Feldern, die der Launcher nicht kennt
        let existing = nbt::Tag::Compound(vec![(
            b"servers".to_vec(),
            nbt::Tag::List(
                10,
                vec![nbt::Tag::Compound(vec![
                    (b"name".to_vec(), nbt::Tag::string("Freunde")),
                    (b"ip".to_vec(), nbt::Tag::string("friends.example.net")),
                    (b"icon".to_vec(), nbt::Tag::string("iVBORw0KGgo=")),
                    (b"acceptTextures".to_vec(), nbt::Tag::Byte(1)),
                ])],
            ),
        )]);
        std::fs::write(dir.join("servers.dat"), nbt::write(b"", &existing)).unwrap();

        assert!(ensure_server(&dir, "LionCraft", "mc.lion-craft.net").await.unwrap());
        // Zweiter Aufruf ändert nichts mehr
        assert!(!ensure_server(&dir, "LionCraft", "mc.lion-craft.net").await.unwrap());

        let (_, root) = nbt::read(&std::fs::read(dir.join("servers.dat")).unwrap()).unwrap();
        let Some(nbt::Tag::List(_, entries)) = root.get("servers") else {
            panic!("servers-Liste fehlt");
        };
        assert_eq!(entries.len(), 2);
        assert_eq!(entry_ip(&entries[0]).as_deref(), Some("mc.lion-craft.net"));
        assert_eq!(entries[1].get("acceptTextures"), Some(&nbt::Tag::Byte(1)));
        assert_eq!(entries[1].get("icon").and_then(nbt::Tag::as_string).as_deref(), Some("iVBORw0KGgo="));

        // Die bisherige Anzeige-Logik findet beide Server
        let parsed = parse_servers_dat(&std::fs::read(dir.join("servers.dat")).unwrap()).unwrap();
        assert_eq!(parsed.len(), 2);

        // Entfernen trifft nur den Eintrag mit unserem Namen
        assert_eq!(remove_named_server(&dir, "LionCraft", "mc.lion-craft.net").await.unwrap(), 1);
        assert_eq!(remove_named_server(&dir, "LionCraft", "mc.lion-craft.net").await.unwrap(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn ensure_server_creates_missing_file_and_unhides_quick_play_entries() {
        let dir = test_dir("create");
        assert!(ensure_server(&dir, "LionCraft", "mc.lion-craft.net").await.unwrap());
        assert!(dir.join("servers.dat").exists());

        // Quick Play legt versteckte Einträge an -> sichtbar machen statt doppelt eintragen
        let hidden = nbt::Tag::Compound(vec![(
            b"servers".to_vec(),
            nbt::Tag::List(
                10,
                vec![nbt::Tag::Compound(vec![
                    (b"name".to_vec(), nbt::Tag::string("Minecraft Server")),
                    (b"ip".to_vec(), nbt::Tag::string("MC.lion-craft.net:25565")),
                    (b"hidden".to_vec(), nbt::Tag::Byte(1)),
                ])],
            ),
        )]);
        std::fs::write(dir.join("servers.dat"), nbt::write(b"", &hidden)).unwrap();
        assert!(ensure_server(&dir, "LionCraft", "mc.lion-craft.net").await.unwrap());
        let (_, root) = nbt::read(&std::fs::read(dir.join("servers.dat")).unwrap()).unwrap();
        let Some(nbt::Tag::List(_, entries)) = root.get("servers") else {
            panic!("servers-Liste fehlt");
        };
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].get("hidden"), Some(&nbt::Tag::Byte(0)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn ensure_server_leaves_unreadable_files_alone() {
        let dir = test_dir("broken");
        std::fs::write(dir.join("servers.dat"), b"kaputt").unwrap();
        assert!(ensure_server(&dir, "LionCraft", "mc.lion-craft.net").await.is_err());
        assert_eq!(std::fs::read(dir.join("servers.dat")).unwrap(), b"kaputt");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn add_and_remove_server_roundtrip() {
        let dir = test_dir("add");
        add_server(&dir, "Test", "play.example.net").await.unwrap();
        assert!(add_server(&dir, "Test 2", "PLAY.example.net:25565").await.is_err());
        remove_server(&dir, "play.example.net").await.unwrap();
        assert!(remove_server(&dir, "play.example.net").await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
