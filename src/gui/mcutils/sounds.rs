//! Minecraft-Sounds: Liste aller Sound-Events und Wiedergabe direkt aus Rust.
//!
//! Abgespielt wird bewusst nicht im Webview: WebKitGTK bricht (SIGABRT) ab, sobald Web Audio
//! benutzt wird und GStreamer-Plugins fehlen – was auf vielen Linux-Systemen der Fall ist.
//! rodio dekodiert OGG selbst und spielt über ALSA/PipeWire, WASAPI bzw. CoreAudio.

use super::{asset_file, asset_language, json_string_map, open_zip, read_zip_json, strip_namespace};
use rodio::Source;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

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
            if let Some(mut zip) = jar.and_then(|jar| open_zip(&jar).ok()) {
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

// ── Wiedergabe ──────────────────────────────────────────────────────────────

fn valid_sound_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 120
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_/.-".contains(c))
}

/// Gelesene Sound-Dateien (z. B. `note/harp2`), damit Songs nicht jedes Mal die Platte lesen.
static SOUND_BYTES: Mutex<Option<HashMap<String, Arc<[u8]>>>> = Mutex::new(None);

fn sound_bytes(name: &str) -> Result<Arc<[u8]>, String> {
    if !valid_sound_name(name) {
        return Err("Ungültiger Sound-Name".to_string());
    }
    let mut cache = SOUND_BYTES.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_with(HashMap::new);
    if let Some(bytes) = cache.get(name) {
        return Ok(bytes.clone());
    }
    let path = asset_file(&format!("minecraft/sounds/{name}.ogg")).ok_or_else(|| MISSING_ASSETS.to_string())?;
    let bytes: Arc<[u8]> = std::fs::read(path).map_err(|e| e.to_string())?.into();
    if cache.len() >= 256 {
        cache.clear();
    }
    cache.insert(name.to_string(), bytes.clone());
    Ok(bytes)
}

struct Note {
    data: Arc<[u8]>,
    volume: rodio::Float,
    pitch: f32,
    delay: Duration,
}

enum Command {
    Play(Vec<Note>),
    Stop,
}

/// Verbindung zum Audio-Thread (der hält das Ausgabegerät, das nicht zwischen Threads wandern darf).
static AUDIO: Mutex<Option<mpsc::Sender<Command>>> = Mutex::new(None);

fn start_audio_thread() -> Result<mpsc::Sender<Command>, String> {
    let (tx, rx) = mpsc::channel::<Command>();
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
    std::thread::Builder::new()
        .name("lion-audio".into())
        .spawn(move || {
            let mut device = match rodio::DeviceSinkBuilder::open_default_sink() {
                Ok(device) => device,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("Keine Audio-Ausgabe gefunden: {e}")));
                    return;
                }
            };
            device.log_on_drop(false);
            let _ = ready_tx.send(Ok(()));

            let mut players: Vec<rodio::Player> = Vec::new();
            while let Ok(command) = rx.recv() {
                players.retain(|player| !player.empty());
                match command {
                    Command::Stop => players.drain(..).for_each(|player| player.stop()),
                    Command::Play(notes) => {
                        for note in notes {
                            match rodio::Decoder::try_from(Cursor::new(note.data)) {
                                Ok(source) => {
                                    let player = rodio::Player::connect_new(device.mixer());
                                    player.set_volume(note.volume);
                                    // Tonhöhe wie im Spiel: schneller abspielen = höher
                                    player.append(source.speed(note.pitch).delay(note.delay));
                                    players.push(player);
                                }
                                Err(e) => tracing::warn!("Sound konnte nicht dekodiert werden: {e}"),
                            }
                        }
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;
    ready_rx
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| "Die Audio-Ausgabe antwortet nicht".to_string())??;
    Ok(tx)
}

fn send(command: Command) -> Result<(), String> {
    let mut guard = AUDIO.lock().unwrap_or_else(|e| e.into_inner());
    let command = match guard.as_ref() {
        Some(tx) => match tx.send(command) {
            Ok(()) => return Ok(()),
            // Audio-Thread beendet (z. B. Gerät weg) → neu starten
            Err(mpsc::SendError(command)) => command,
        },
        None => command,
    };
    let tx = start_audio_thread()?;
    tx.send(command).map_err(|_| "Audio-Ausgabe nicht verfügbar".to_string())?;
    *guard = Some(tx);
    Ok(())
}

fn full_volume() -> rodio::Float {
    1.0
}

fn normal_pitch() -> f32 {
    1.0
}

#[derive(Deserialize)]
pub struct SoundRequest {
    /// Datei wie `note/harp2` oder `mob/zombie/say1`
    name: String,
    #[serde(default = "full_volume")]
    volume: rodio::Float,
    #[serde(default = "normal_pitch")]
    pitch: f32,
    /// Start in Millisekunden ab jetzt (für Notenblock-Songs)
    #[serde(default)]
    at_ms: u64,
}

/// Spielt einen oder mehrere Sounds (gleichzeitig bzw. zeitversetzt über `at_ms`).
/// Mit `replace` werden laufende Sounds vorher gestoppt.
#[tauri::command]
pub async fn mcutils_play_sounds(sounds: Vec<SoundRequest>, replace: bool) -> Result<(), String> {
    if sounds.len() > 4000 {
        return Err("Zu viele Sounds auf einmal".to_string());
    }
    tokio::task::spawn_blocking(move || {
        let notes = sounds
            .into_iter()
            .map(|sound| {
                Ok(Note {
                    data: sound_bytes(&sound.name)?,
                    volume: sound.volume.clamp(0.0, 2.0),
                    pitch: sound.pitch.clamp(0.1, 4.0),
                    delay: Duration::from_millis(sound.at_ms.min(30 * 60 * 1000)),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        if replace {
            send(Command::Stop)?;
        }
        send(Command::Play(notes))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Stoppt alle laufenden Sounds.
#[tauri::command]
pub async fn mcutils_stop_sounds() -> Result<(), String> {
    // Nur stoppen, wenn schon eine Ausgabe offen ist – sonst gibt es nichts zu tun
    let guard = AUDIO.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(tx) = guard.as_ref() {
        let _ = tx.send(Command::Stop);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_names_are_restricted() {
        assert!(valid_sound_name("note/harp2"));
        assert!(valid_sound_name("mob/zombie/say1"));
        assert!(!valid_sound_name("../../etc/passwd"));
        assert!(!valid_sound_name("Note/Harp"));
        assert!(!valid_sound_name(""));
    }

    #[test]
    fn resolves_event_references() {
        let all: serde_json::Map<String, serde_json::Value> = serde_json::from_value(serde_json::json!({
            "a": {"sounds": ["x/one", {"name": "minecraft:x/two", "volume": 0.5}, {"name": "b", "type": "event"}]},
            "b": {"sounds": ["y/three"]}
        }))
        .unwrap();
        assert_eq!(sound_names(&all["a"], &all, 0), vec!["x/one", "x/two", "y/three"]);
    }
}
