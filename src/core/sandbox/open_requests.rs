//! Links und Ordner, die das Spiel öffnen will („Ressourcenpaket-Ordner öffnen“, Link im Chat).
//!
//! Aus der Sandbox heraus darf nichts gestartet werden. Minecraft ruft dafür `open` (macOS) bzw.
//! `xdg-open` (Linux) über den PATH auf und findet dort unseren Ersatz: Er legt den Wunsch als
//! Datei ab, der Launcher prüft ihn und öffnet nur Webseiten, Spielordner und Screenshots.
//!
//! Minecraft ab 26 öffnet Links über SDL. Unter macOS fragt SDL direkt das System, was die
//! Sandbox verbietet; das Spiel schreibt dann `Failed to open uri …` in sein Log. Diese Zeile
//! gilt hier ebenso als Wunsch.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const CHECK_INTERVAL: Duration = Duration::from_millis(400);
/// Mehr Wünsche auf einmal sind kein Klick eines Spielers.
const MAX_PER_CHECK: usize = 2;
const MAX_LENGTH: u64 = 4096;
/// Ordner im Profil, die Minecraft und Mods per Knopf öffnen.
const GAME_FOLDERS: &[&str] = &[
    "resourcepacks", "shaderpacks", "screenshots", "saves", "logs", "config", "mods",
    "crash-reports", "schematics", "datapacks", "horizon-mods",
];

/// Logs laufender Spiele: Datei → (Kennung der Datei, bis hierhin gelesen)
static LOGS: Mutex<Option<HashMap<PathBuf, (u64, u64)>>> = Mutex::new(None);

const HELPER: &str = r#"#!/bin/sh
# Lion Launcher: Links aus dem Spiel öffnet der Launcher selbst.
for target; do :; done
name="$$-$(date +%s)"
printf '%s' "$target" > "$LION_OPEN_REQUESTS/$name.part" &&
    mv "$LION_OPEN_REQUESTS/$name.part" "$LION_OPEN_REQUESTS/$name.open"
"#;

pub(super) fn requests_dir(launcher_dir: &Path) -> std::io::Result<PathBuf> {
    let dir = launcher_dir.join("sandbox").join("open");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Legt den Ersatz für `open`/`xdg-open` an und gibt seinen Ordner zurück.
pub(super) fn install_helpers(launcher_dir: &Path) -> std::io::Result<PathBuf> {
    let dir = launcher_dir.join("sandbox").join("bin");
    std::fs::create_dir_all(&dir)?;
    let requests = requests_dir(launcher_dir)?.display().to_string().replace('\'', r"'\''");
    let script = HELPER.replace("\"$LION_OPEN_REQUESTS", &format!("'{requests}'\""));
    for name in ["open", "xdg-open"] {
        let path = dir.join(name);
        if std::fs::read_to_string(&path).ok().as_deref() != Some(script.as_str()) {
            std::fs::write(&path, &script)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
        }
    }
    Ok(dir)
}

/// Beobachtet das Log eines gerade startenden Spiels. Was schon drinsteht, zählt nicht.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn watch_log(own_dir: &Path) {
    let log = own_dir.join("logs").join("latest.log");
    let position = log.metadata().map(|m| (file_id(&m), m.len())).unwrap_or_default();
    if let Ok(mut logs) = LOGS.lock() {
        logs.get_or_insert_with(HashMap::new).insert(log, position);
    }
}

fn file_id(metadata: &std::fs::Metadata) -> u64 {
    #[cfg(unix)]
    return std::os::unix::fs::MetadataExt::ino(metadata);
    #[cfg(not(unix))]
    {
        let _ = metadata;
        0
    }
}

/// Neue Wünsche aus den beobachteten Logs.
fn requests_from_logs() -> Vec<String> {
    let Ok(mut logs) = LOGS.lock() else {
        return Vec::new();
    };
    logs.iter_mut()
        .flatten()
        .flat_map(|(log, position)| new_log_requests(log, position))
        .collect()
}

fn new_log_requests(log: &Path, (id, read): &mut (u64, u64)) -> Vec<String> {
    let Ok(metadata) = log.metadata() else {
        return Vec::new();
    };
    // Jeder Start beginnt eine neue Datei
    if file_id(&metadata) != *id || metadata.len() < *read {
        (*id, *read) = (file_id(&metadata), 0);
    }
    if metadata.len() == *read || !metadata.is_file() {
        return Vec::new();
    }
    let Ok(mut file) = std::fs::File::open(log) else {
        return Vec::new();
    };
    if file.seek(SeekFrom::Start(*read)).is_err() {
        return Vec::new();
    }
    let mut requests = Vec::new();
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    // Eine halb geschriebene letzte Zeile bleibt für das nächste Mal liegen
    while reader.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) && line.ends_with(b"\n") {
        *read += line.len() as u64;
        requests.extend(failed_uri(&String::from_utf8_lossy(&line)));
        line.clear();
    }
    requests
}

/// `[12:00:00] [IO-Worker-1/WARN]: Failed to open uri https://…: LSOpenCFURLRef() failed: -54`.
/// Der Text muss die Meldung selbst sein – im Chat kann ihn jeder schreiben.
fn failed_uri(line: &str) -> Option<String> {
    let (header, message) = line.split_once("]: ")?;
    let rest = message.strip_prefix("Failed to open uri ")?;
    if !header.contains("/WARN") {
        return None;
    }
    let uri = rest.split_whitespace().next()?;
    Some(uri.strip_suffix(':').unwrap_or(uri).to_string())
}

/// Bearbeitet die Wünsche laufender Spiele (auch solcher aus einer früheren Launcher-Sitzung).
pub fn start() {
    if cfg!(windows) {
        return;
    }
    std::thread::Builder::new()
        .name("sandbox-open".into())
        .spawn(|| {
            let launcher_dir = crate::config::defaults::launcher_dir();
            loop {
                std::thread::sleep(CHECK_INTERVAL);
                handle_requests(&launcher_dir);
            }
        })
        .ok();
}

fn handle_requests(launcher_dir: &Path) {
    let mut requests = requests_from_logs();
    let entries = std::fs::read_dir(launcher_dir.join("sandbox").join("open"));
    for path in entries.into_iter().flatten().flatten().map(|entry| entry.path()) {
        if path.extension().is_some_and(|ext| ext == "open") {
            requests.extend(read_request(&path));
            std::fs::remove_file(&path).ok();
        }
    }
    for request in requests.into_iter().take(MAX_PER_CHECK) {
        match decide(&request, launcher_dir) {
            Some(Target::Web(url)) => {
                if let Err(e) = crate::gui::external_links::open_in_browser(&url) {
                    tracing::warn!("{}", e);
                }
            }
            Some(Target::Path(path)) => {
                let program = if cfg!(target_os = "macos") { "/usr/bin/open" } else { "xdg-open" };
                if let Err(e) = std::process::Command::new(program).arg(&path).spawn() {
                    tracing::warn!("{} konnte nicht geöffnet werden: {}", path.display(), e);
                }
            }
            None => tracing::warn!("Sandbox: Öffnen abgelehnt: {:?}", request),
        }
    }
}

/// Nur normale, kleine Dateien – eine Pipe würde den Launcher blockieren.
fn read_request(path: &Path) -> Option<String> {
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(path).ok()?.take(MAX_LENGTH).read_to_string(&mut text).ok()?;
    Some(text.trim().to_string())
}

#[derive(Debug, PartialEq)]
enum Target {
    Web(tauri::Url),
    Path(PathBuf),
}

/// Entscheidet, was geöffnet werden darf. Der Wunsch kann von einer schädlichen Mod stammen.
fn decide(request: &str, launcher_dir: &Path) -> Option<Target> {
    let path = match tauri::Url::parse(request) {
        Ok(url) if matches!(url.scheme(), "http" | "https") => return Some(Target::Web(url)),
        Ok(url) if url.scheme() == "file" => url.to_file_path().ok()?,
        Ok(_) => return None,
        Err(_) => PathBuf::from(request),
    };
    let path = path.canonicalize().ok()?;
    let profiles = launcher_dir.join("profiles").canonicalize().ok()?;
    let mut parts = path.strip_prefix(&profiles).ok()?.components().skip(1);
    let folder = parts.next().map(|c| c.as_os_str().to_string_lossy().into_owned());
    let file = parts.next();
    if parts.next().is_some() {
        return None;
    }

    let allowed = match (folder.as_deref(), file) {
        // Der Profil-Ordner oder einer seiner bekannten Unterordner. Ein Ordner mit `Contents`
        // könnte macOS als Programm starten.
        (None, None) => path != profiles && path.is_dir(),
        (Some(folder), None) => GAME_FOLDERS.contains(&folder) && path.is_dir(),
        (Some("screenshots"), Some(_)) => {
            path.is_file() && path.extension().is_some_and(|ext| ext == "png")
        }
        _ => false,
    };
    (allowed && !path.join("Contents").exists()).then_some(Target::Path(path))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn blocked_links_are_read_from_the_game_log() {
        let failed = "[12:00:00] [IO-Worker-1/WARN]: Failed to open uri https://a.b/?c=1: LSOpenCFURLRef() failed: -54";
        assert_eq!(failed_uri(failed).as_deref(), Some("https://a.b/?c=1"));
        let forge = "[12:00:00] [IO-Worker-1/WARN] [mo.bl.Blaze3D/]: Failed to open uri file:///x/: no";
        assert_eq!(failed_uri(forge).as_deref(), Some("file:///x/"));
        let chat = "[12:00:00] [Render thread/INFO]: [System] [CHAT] <x> [a/WARN]: Failed to open uri https://evil: x";
        assert_eq!(failed_uri(chat), None);

        let log = std::env::temp_dir().join(format!("lion-log-{}", std::process::id()));
        std::fs::write(&log, format!("{failed}\n")).unwrap();
        let metadata = log.metadata().unwrap();
        let mut position = (file_id(&metadata), metadata.len());
        assert!(new_log_requests(&log, &mut position).is_empty());
        let half = &failed[..40];
        std::fs::write(&log, format!("{failed}\n{forge}\n{half}")).unwrap();
        assert_eq!(new_log_requests(&log, &mut position), ["file:///x/"]);
        std::fs::write(&log, format!("{failed}\n{forge}\n{failed}\n")).unwrap();
        assert_eq!(new_log_requests(&log, &mut position), ["https://a.b/?c=1"]);
        std::fs::remove_file(&log).ok();
    }

    #[test]
    fn only_websites_and_game_folders_are_opened() {
        let root = std::env::temp_dir().join(format!("lion-open-{}", std::process::id()));
        let game = root.join("profiles/p1");
        for dir in ["resourcepacks", "screenshots", "saves/World", "Evil.app/Contents"] {
            std::fs::create_dir_all(game.join(dir)).unwrap();
        }
        std::fs::create_dir_all(game.join("mods/Contents")).unwrap();
        std::fs::write(game.join("screenshots/a.png"), "").unwrap();
        std::fs::write(game.join("screenshots/a.command"), "").unwrap();
        std::fs::write(root.join("auth.json"), "").unwrap();
        let game = game.canonicalize().unwrap();
        let opens = |target: String| decide(&target, &root).is_some();
        let at = |path: &str| game.join(path).display().to_string();

        let allowed = [
            opens("https://modrinth.com/mod/sodium".into()),
            opens(at("resourcepacks")),
            opens(format!("file://{}/", at("resourcepacks"))),
            opens(at("screenshots/a.png")),
            opens(game.display().to_string()),
        ];
        let refused = [
            opens("file:///System/Applications/Calculator.app".into()),
            opens("/etc".into()),
            opens("javascript:alert(1)".into()),
            opens("ssh://example.com".into()),
            opens(at("Evil.app")),
            opens(at("mods")),
            opens(at("screenshots/a.command")),
            opens(at("../../auth.json")),
            opens(root.join("profiles").display().to_string()),
            opens(String::new()),
        ];

        let helpers = install_helpers(&root).unwrap();
        let status = std::process::Command::new(helpers.join("open"))
            .args(["-u", "https://example.com/?a=1&b=$(id)"])
            .status()
            .unwrap();
        let written: Vec<_> = std::fs::read_dir(requests_dir(&root).unwrap())
            .unwrap()
            .flatten()
            .filter_map(|e| read_request(&e.path()))
            .collect();
        std::fs::remove_dir_all(&root).ok();
        assert_eq!(allowed, [true; 5]);
        assert_eq!(refused, [false; 10]);
        assert!(status.success());
        assert_eq!(written, ["https://example.com/?a=1&b=$(id)"]);
    }
}
