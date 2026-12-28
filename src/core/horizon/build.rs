//! Horizon-Builds: GitHub-Releases von `horizon-rust/horizon` finden, prüfen und entpacken.
//!
//! Der neueste Build ist das Release `nightly` (ältere `nightly-<datum>` werden nach sieben Tagen
//! gelöscht – deshalb gibt es keine wählbaren Versionen). Jedes Archiv wird vor dem Entpacken
//! geprüft: `SHA256SUMS` ist mit Horizons Ed25519-Release-Schlüssel signiert (über
//! `horizon release <tag>\n` + `SHA256SUMS`), das Archiv muss die dort gelistete SHA-256 haben.
//!
//! Builds liegen im Layout des offiziellen Horizon-Launchers (`<daten>/versions/<id>` mit
//! `.installed`, Ressourcen in `.local/horizon-client/<mc>`). So kann dessen Kommandozeile
//! (für native Mods, siehe [`super::native`]) dieselben Builds und Ressourcen nutzen, ohne
//! etwas doppelt zu laden oder vorzubereiten.
//!
//! Antwortet GitHub nicht, kommen Build und Werkzeuge vom Ausweich-Server ([`super::mirror`]):
//! dieselben offiziellen Archive mit denselben signierten Prüfsummen, geprüft wie oben.

use crate::utils::process::HideConsoleWindow;
use base64::Engine as _;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

const RELEASE_API: &str = "https://api.github.com/repos/horizon-rust/horizon/releases/tags/nightly";
const RELEASES_API: &str = "https://api.github.com/repos/horizon-rust/horizon/releases?per_page=40";
/// Tag, über den die Signatur eines Nightlys läuft (unabhängig von seinem Datum).
const RELEASE_TAG: &str = "nightly";
/// Öffentliche Release-Schlüssel (crates/horizon-release-sign/release-keys.txt im Horizon-Repo).
const RELEASE_KEYS: &[&str] = &["MU4oiIQcCxkZvbwSjjXs7SySCuM6ywRQ3nGaJYZG0gw="];
/// Markiert einen von Lion Launcher vollständig entpackten Build (Inhalt: Anzeigename).
const COMPLETE_MARKER: &str = ".lion-installed";
/// Marker des Horizon-Launchers für einen installierten Build.
const HORIZON_MARKER: &str = ".installed";

pub fn horizon_dir() -> PathBuf {
    crate::config::defaults::launcher_dir().join("horizon")
}

/// Datenordner für die Kommandozeile des Horizon-Launchers (`HORIZON_LAUNCHER_HOME`).
pub fn launcher_home() -> PathBuf {
    horizon_dir().join("launcher")
}

fn builds_dir() -> PathBuf {
    launcher_home().join("versions")
}

pub fn build_dir(id: &str) -> PathBuf {
    builds_dir().join(id)
}

/// Minecraft-Version, die ein Build nachbaut (aus seiner `research-lock.json`).
fn game_version(id: &str) -> String {
    std::fs::read_to_string(build_dir(id).join("research-lock.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|lock| lock["minecraft"]["version"].as_str().map(String::from))
        .unwrap_or_else(|| super::MINECRAFT_VERSION.to_string())
}

/// Mojangs Version-JSON, auf die ein Build festgelegt ist (`minecraft.manifest_sha1` in seiner
/// `research-lock.json`) – plus weitere Fassungen, die er ausdrücklich akzeptiert.
#[derive(Debug, Clone, PartialEq)]
pub struct PinnedManifest {
    pub version: String,
    pub sha1: String,
    accepted: Vec<String>,
}

impl PinnedManifest {
    fn from_lock(lock: &serde_json::Value) -> Option<Self> {
        let minecraft = &lock["minecraft"];
        let is_sha1 = |s: &str| s.len() == 40 && s.chars().all(|c| c.is_ascii_hexdigit());
        let sha1 = minecraft["manifest_sha1"].as_str().filter(|s| is_sha1(s))?.to_ascii_lowercase();
        let version = minecraft["version"].as_str()?.to_string();
        // Wird als Ordner- und URL-Teil benutzt
        if version.is_empty() || !version.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c)) {
            return None;
        }
        let accepted = minecraft["accepted_manifest_sha1"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
            .map(str::to_ascii_lowercase)
            .collect();
        Some(Self { version, sha1, accepted })
    }

    /// Nimmt `horizon-prepare` eine Version-JSON mit dieser SHA-1?
    pub fn accepts(&self, sha1: &str) -> bool {
        let sha1 = sha1.to_ascii_lowercase();
        self.sha1 == sha1 || self.accepted.contains(&sha1)
    }

    /// Mojang hält jede veröffentlichte Fassung unter ihrer Prüfsumme bereit.
    pub fn url(&self) -> String {
        format!("https://piston-meta.mojang.com/v1/packages/{}/{}.json", self.sha1, self.version)
    }
}

pub fn pinned_manifest(id: &str) -> Option<PinnedManifest> {
    let text = std::fs::read_to_string(build_dir(id).join("research-lock.json")).ok()?;
    PinnedManifest::from_lock(&serde_json::from_str(&text).ok()?)
}

/// Vorbereitete Ressourcen eines Builds – dort, wo auch der Horizon-Launcher sie erwartet.
pub fn resources_dir(id: &str) -> PathBuf {
    // Eine importierte Spielversion spielt mit den Spieldateien ihrer Grundlage
    let id = base_of(id).unwrap_or_else(|| id.to_string());
    let id = id.as_str();
    build_dir(id)
        .join(".local")
        .join("horizon-client")
        .join(game_version(id))
}

fn architecture() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    }
}

/// Marker, an denen der Horizon-Launcher einen installierten Build erkennt.
fn write_horizon_markers(dir: &Path) -> Result<(), String> {
    std::fs::write(dir.join(HORIZON_MARKER), "").map_err(|e| e.to_string())?;
    let arch = architecture();
    std::fs::write(
        dir.join(".horizon-game-architecture.json"),
        format!(r#"{{"requested":"{arch}","binary":"{arch}"}}"#),
    )
    .map_err(|e| e.to_string())
}

/// Übernimmt Builds aus dem alten Layout (`horizon/builds`, `horizon/resources`).
pub fn migrate_legacy_layout() {
    let old_builds = horizon_dir().join("builds");
    let Ok(entries) = std::fs::read_dir(&old_builds) else {
        return;
    };
    for entry in entries.filter_map(|e| e.ok()) {
        let id = entry.file_name().to_string_lossy().to_string();
        if !entry.path().join(COMPLETE_MARKER).is_file() || build_dir(&id).exists() {
            std::fs::remove_dir_all(entry.path()).ok();
            continue;
        }
        if std::fs::create_dir_all(builds_dir()).is_err()
            || std::fs::rename(entry.path(), build_dir(&id)).is_err()
        {
            continue;
        }
        write_horizon_markers(&build_dir(&id)).ok();
        let old_resources = horizon_dir().join("resources").join(&id);
        let resources = resources_dir(&id);
        if old_resources.exists() {
            if let Some(parent) = resources.parent() {
                std::fs::create_dir_all(parent).ok();
            }
            std::fs::rename(&old_resources, &resources).ok();
        }
    }
    std::fs::remove_dir_all(&old_builds).ok();
    std::fs::remove_dir_all(horizon_dir().join("resources")).ok();
}

fn client_file_name() -> &'static str {
    if cfg!(windows) {
        "horizon-client.exe"
    } else {
        "horizon-client"
    }
}

pub fn client_binary(id: &str) -> PathBuf {
    build_dir(id).join(client_file_name())
}

pub fn prepare_binary(id: &str) -> PathBuf {
    build_dir(id).join(if cfg!(windows) {
        "horizon-prepare.exe"
    } else {
        "horizon-prepare"
    })
}

/// Archivname des Builds für dieses System.
pub fn platform_asset() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("horizon-windows-x64.zip"),
        ("windows", "aarch64") => Some("horizon-windows-arm64.zip"),
        ("linux", "x86_64") => Some("horizon-linux-x86_64.tar.gz"),
        ("macos", "aarch64") => Some("horizon-macos-arm64.zip"),
        ("macos", "x86_64") => Some("horizon-macos-x64.zip"),
        _ => None,
    }
}

#[derive(Debug, Clone, Deserialize)]
struct Release {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    target_commitish: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Debug, Clone, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
}

/// Der aktuell veröffentlichte Nightly.
#[derive(Debug, Clone)]
pub struct LatestBuild {
    /// Ordnername, z.B. `nightly-2026-11-13-9f42064`
    pub id: String,
    /// Anzeigename, z.B. `Nightly 2026-11-13 · 9f42064`
    pub name: String,
    source: BuildSource,
}

#[derive(Debug, Clone)]
enum BuildSource {
    GitHub(Release),
    /// Ausweich-Server: SHA-256 des Archivs aus dem signierten `SHA256SUMS`
    Mirror { sha256: String },
}

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("Lion-Launcher/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(30 * 60))
        .build()
        .unwrap_or_default()
}

/// Ordnername aus Datum (im Release-Namen) und Commit: sortiert chronologisch.
fn build_id(name: &str, commit: &str) -> String {
    let date = name
        .split(|c: char| !(c.is_ascii_digit() || c == '-'))
        .find(|part| part.len() == 10 && part.as_bytes()[4] == b'-' && part.as_bytes()[7] == b'-')
        .unwrap_or("unknown");
    let short: String = commit
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .take(7)
        .collect::<String>()
        .to_lowercase();
    format!("nightly-{date}-{short}")
}

/// Neuester Nightly: von GitHub, und nur wenn das nicht antwortet vom Ausweich-Server.
pub async fn latest() -> Result<LatestBuild, String> {
    match latest_from_github().await {
        Ok(latest) => Ok(latest),
        Err(github) => {
            let latest = latest_from_mirror()
                .await
                .map_err(|mirror| format!("{github} – Ausweich-Server: {mirror}"))?;
            tracing::warn!("{github}; using {} from the mirror", latest.id);
            Ok(latest)
        }
    }
}

async fn latest_from_github() -> Result<LatestBuild, String> {
    let release: Release = http()
        .get(RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Horizon-Release nicht erreichbar: {e}"))?
        .json()
        .await
        .map_err(|e| format!("Ungültige Release-Antwort: {e}"))?;
    Ok(LatestBuild {
        id: build_id(&release.name, &release.target_commitish),
        name: release.name.clone(),
        source: BuildSource::GitHub(release),
    })
}

/// Nightly auf dem Ausweich-Server: `SHA256SUMS` muss mit Horizons Schlüssel signiert sein,
/// Commit und Datum stehen in `sdk.json`, das selbst in `SHA256SUMS` gelistet ist.
async fn latest_from_mirror() -> Result<LatestBuild, String> {
    let asset = platform_asset().ok_or("Horizon gibt es für dieses System (noch) nicht")?;
    let client = http();
    let url = |name: &str| format!("{}{name}", super::mirror::NIGHTLY);
    let sums = download_text(&client, &url("SHA256SUMS")).await?;
    let signature = download_text(&client, &url("SHA256SUMS.sig")).await?;
    if !verify_checksums(&sums, &String::from_utf8_lossy(&signature), RELEASE_TAG) {
        return Err("Die Signatur des Nightlys ist ungültig".into());
    }
    let sums = String::from_utf8_lossy(&sums);
    let sdk = download_text(&client, &url("sdk.json")).await?;
    if expected_sha256(&sums, "sdk.json") != Some(hex::encode(Sha256::digest(&sdk))) {
        return Err("Die Build-Beschreibung passt nicht zur Signatur".into());
    }
    let sdk: serde_json::Value =
        serde_json::from_slice(&sdk).map_err(|e| format!("Ungültige Build-Beschreibung: {e}"))?;
    let commit = sdk["build"]["commit"].as_str().unwrap_or_default();
    let date = sdk["build"]["date"].as_str().unwrap_or_default();
    let id = build_id(date, commit);
    let short = id.rsplit('-').next().unwrap_or_default().to_string();
    if short.len() < 7 || id.contains("-unknown-") {
        return Err("Die Build-Beschreibung nennt keinen Commit oder kein Datum".into());
    }
    let sha256 = expected_sha256(&sums, asset)
        .ok_or_else(|| format!("Kein Archiv für dieses System ({asset})"))?;
    Ok(LatestBuild {
        id,
        name: format!("Nightly {date} · {short}"),
        source: BuildSource::Mirror { sha256 },
    })
}

/// Installierte Builds, neuester zuerst. Native Bauten (`native-…`) zählen nicht dazu: der
/// Horizon-Launcher kopiert für sie den ganzen Grund-Build samt unserem Marker.
pub fn installed_builds() -> Vec<String> {
    let mut ids: Vec<String> = std::fs::read_dir(builds_dir())
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .filter(|e| e.path().join(COMPLETE_MARKER).is_file())
                .filter_map(|e| e.file_name().to_str().map(String::from))
                .filter(|id| !id.starts_with("native-"))
                .collect()
        })
        .unwrap_or_default();
    ids.sort_unstable_by(|a, b| b.cmp(a));
    ids
}

pub fn is_installed(id: &str) -> bool {
    build_dir(id).join(COMPLETE_MARKER).is_file()
}

/// Anzeigename eines installierten Builds (beim Installieren gespeichert).
pub fn display_name(id: &str) -> String {
    std::fs::read_to_string(build_dir(id).join(COMPLETE_MARKER))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| id.to_string())
}

/// Prüft die Signatur von `SHA256SUMS` (eine Base64-Signatur pro Zeile).
pub fn verify_checksums(sums: &[u8], signatures: &str, tag: &str) -> bool {
    let mut message = format!("horizon release {tag}\n").into_bytes();
    message.extend_from_slice(sums);
    let engine = base64::engine::general_purpose::STANDARD;
    RELEASE_KEYS.iter().any(|key| {
        let Some(key) = engine
            .decode(key)
            .ok()
            .and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok())
            .and_then(|b| iroh::PublicKey::from_bytes(&b).ok())
        else {
            return false;
        };
        signatures.lines().any(|line| {
            engine
                .decode(line.trim())
                .ok()
                .and_then(|b| <[u8; 64]>::try_from(b.as_slice()).ok())
                .is_some_and(|sig| {
                    key.verify(&message, &iroh::Signature::from_bytes(&sig))
                        .is_ok()
                })
        })
    })
}

/// SHA-256 eines Archivs aus `SHA256SUMS` (`sha256sum`-Format).
fn expected_sha256(sums: &str, asset: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hash, name) = line.split_once(char::is_whitespace)?;
        (name.trim().trim_start_matches('*') == asset).then(|| hash.trim().to_lowercase())
    })
}

async fn download_text(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    client
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?
        .bytes()
        .await
        .map(|b| b.to_vec())
        .map_err(|e| e.to_string())
}

/// Lädt ein Archiv eines Releases, prüft es gegen den signierten `SHA256SUMS` und entpackt es
/// nach `dest` (Inhalt des einzigen Unterordners, falls das Archiv einen hat).
async fn download_signed_asset(
    release: &Release,
    asset_name: &str,
    signed_tag: &str,
    dest: &Path,
    label: &str,
    progress: &(dyn Fn(String, u8) + Sync),
) -> Result<(), String> {
    let find = |name: &str| release.assets.iter().find(|a| a.name == name);
    let asset = find(asset_name).ok_or_else(|| {
        format!("Das Release enthält kein Archiv für dieses System ({asset_name})")
    })?;
    let sums_asset = find("SHA256SUMS").ok_or("Release ohne SHA256SUMS")?;
    let sig_asset = find("SHA256SUMS.sig").ok_or("Release ohne Signatur")?;

    let client = http();
    let sums = download_text(&client, &sums_asset.browser_download_url).await?;
    let signature = download_text(&client, &sig_asset.browser_download_url).await?;
    if !verify_checksums(&sums, &String::from_utf8_lossy(&signature), signed_tag) {
        return Err(format!(
            "Die Signatur von {label} ist ungültig – Download abgebrochen"
        ));
    }
    let expected = expected_sha256(&String::from_utf8_lossy(&sums), asset_name)
        .ok_or("Das Archiv fehlt in SHA256SUMS")?;

    // Herunterladen und dabei hashen
    let downloads = horizon_dir().join("downloads");
    tokio::fs::create_dir_all(&downloads)
        .await
        .map_err(|e| e.to_string())?;
    let archive = downloads.join(asset_name);
    let part = downloads.join(format!("{asset_name}.part"));
    let response = client
        .get(&asset.browser_download_url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Download fehlgeschlagen: {e}"))?;
    let actual = stream_to_file(response, &part, asset.size, label, progress).await?;
    if actual != expected {
        tokio::fs::remove_file(&part).await.ok();
        return Err(format!(
            "Prüfsumme von {label} stimmt nicht – Download abgebrochen"
        ));
    }
    tokio::fs::remove_file(&archive).await.ok();
    tokio::fs::rename(&part, &archive)
        .await
        .map_err(|e| e.to_string())?;

    progress(format!("Entpacke {label}..."), 10);
    let unpacked = unpack(&archive, dest).await;
    tokio::fs::remove_file(&archive).await.ok();
    unpacked
}

/// Lädt eine Antwort in eine Datei, meldet den Fortschritt (Download belegt 0–10 % des
/// Gesamtfortschritts) und liefert die SHA-256 des Inhalts.
async fn stream_to_file(
    response: reqwest::Response,
    path: &Path,
    size_hint: u64,
    label: &str,
    progress: &(dyn Fn(String, u8) + Sync),
) -> Result<String, String> {
    let total = response.content_length().unwrap_or(size_hint).max(1);
    let mut file = tokio::fs::File::create(path)
        .await
        .map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut done: u64 = 0;
    let mut last_percent = u8::MAX;
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("Download abgebrochen: {e}"))?;
        hasher.update(&chunk);
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
        done += chunk.len() as u64;
        let percent = ((done * 100) / total).min(100) as u8;
        if percent != last_percent {
            last_percent = percent;
            progress(
                format!(
                    "Lade {label} ({} / {} MB)...",
                    done / 1_048_576,
                    total / 1_048_576
                ),
                percent / 10,
            );
        }
    }
    file.flush().await.map_err(|e| e.to_string())?;
    Ok(hex::encode(hasher.finalize()))
}

/// SHA-256 einer Datei.
async fn file_sha256(path: &Path) -> Result<String, String> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let mut file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
        let mut hasher = Sha256::new();
        std::io::copy(&mut file, &mut hasher).map_err(|e| e.to_string())?;
        Ok(hex::encode(hasher.finalize()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Entpackt ein geprüftes Archiv nach `dest` (Inhalt des einzigen Unterordners, falls das
/// Archiv einen hat).
async fn unpack(archive: &Path, dest: &Path) -> Result<(), String> {
    let staging = dest.with_extension("tmp");
    let archive_for_task = archive.to_path_buf();
    let staging_for_task = staging.clone();
    tokio::task::spawn_blocking(move || extract(&archive_for_task, &staging_for_task))
        .await
        .map_err(|e| e.to_string())??;
    let root = single_subdir(&staging).unwrap_or_else(|| staging.clone());
    if dest.exists() {
        std::fs::remove_dir_all(dest).map_err(|e| e.to_string())?;
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&root, dest).map_err(|e| e.to_string())?;
    std::fs::remove_dir_all(&staging).ok();
    Ok(())
}

// ── Ausweich-Server ──────────────────────────────────────────────────────────

/// Entpacktes Archiv in einem Arbeitsordner (Offline-Paket des Ausweich-Servers oder ein
/// importierter Build); wird gelöscht, wenn es nicht mehr gebraucht wird. Das Offline-Paket
/// enthält die offiziellen Archive mit ihren signierten Prüfsummen unter `assets/`.
struct Unpacked {
    dir: PathBuf,
}

impl Drop for Unpacked {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

impl Unpacked {
    async fn extract(archive: &Path, dir: PathBuf) -> Result<Self, String> {
        let (archive, dir_for_task) = (archive.to_path_buf(), dir.clone());
        let extracted = tokio::task::spawn_blocking(move || extract(&archive, &dir_for_task)).await;
        let unpacked = Self { dir };
        extracted.map_err(|e| e.to_string())??;
        Ok(unpacked)
    }

    fn file(&self, name: &str) -> Option<PathBuf> {
        walkdir::WalkDir::new(&self.dir)
            .max_depth(4)
            .into_iter()
            .filter_map(|e| e.ok())
            .find(|e| e.file_type().is_file() && e.file_name() == name)
            .map(|e| e.into_path())
    }

    /// Tag der enthaltenen Horizon-Werkzeuge (z.B. `launcher@0.2.108`) aus der Beschreibung des
    /// Pakets – über diesen Tag läuft ihre Signatur, ein falscher Tag fällt also auf.
    fn launcher_tag(&self) -> Option<String> {
        let readme = std::fs::read_to_string(self.file("README.txt")?).ok()?;
        launcher_tag_in(&readme)
    }
}

fn launcher_tag_in(text: &str) -> Option<String> {
    let start = text.find("Launcher ")? + "Launcher ".len();
    let version: String = text[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let version = version.trim_end_matches('.');
    (!version.is_empty()).then(|| format!("launcher@{version}"))
}

async fn download_mirror_bundle(
    label: &str,
    progress: &(dyn Fn(String, u8) + Sync),
) -> Result<Unpacked, String> {
    let name = super::mirror::bundle_name()
        .ok_or("Der Ausweich-Server hat kein Paket für dieses System")?;
    let downloads = horizon_dir().join("downloads");
    tokio::fs::create_dir_all(&downloads)
        .await
        .map_err(|e| e.to_string())?;
    let archive = downloads.join(name);
    let response = http()
        .get(format!("{}/{name}", super::mirror::BASE))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Ausweich-Server nicht erreichbar: {e}"))?;
    let downloaded = stream_to_file(response, &archive, 0, label, progress).await;
    if let Err(e) = downloaded {
        tokio::fs::remove_file(&archive).await.ok();
        return Err(e);
    }
    progress(format!("Entpacke {label}..."), 10);
    let bundle = Unpacked::extract(&archive, downloads.join("mirror-bundle")).await;
    tokio::fs::remove_file(&archive).await.ok();
    bundle
}

async fn install_from_mirror(
    asset_name: &str,
    sha256: &str,
    target: &Path,
    progress: &(dyn Fn(String, u8) + Sync),
) -> Result<(), String> {
    let bundle = download_mirror_bundle("Horizon (Ausweich-Server)", progress).await?;
    let archive = bundle
        .file(asset_name)
        .ok_or_else(|| format!("{asset_name} fehlt im Paket des Ausweich-Servers"))?;
    if file_sha256(&archive).await? != sha256 {
        return Err(
            "Das Horizon-Archiv vom Ausweich-Server passt nicht zur signierten Prüfsumme – Installation abgebrochen"
                .into(),
        );
    }
    progress("Entpacke Horizon...".into(), 10);
    unpack(&archive, target).await?;
    // Die Werkzeuge für native Mods liegen im selben Paket – gleich mitnehmen
    if installed_cli().is_none() {
        if let Err(e) = install_cli_from_bundle(&bundle).await {
            tracing::warn!("Horizon tools from the mirror bundle: {}", e);
        }
    }
    Ok(())
}

pub async fn install(
    latest: &LatestBuild,
    progress: &(dyn Fn(String, u8) + Sync),
) -> Result<String, String> {
    if is_installed(&latest.id) {
        return Ok(latest.id.clone());
    }
    let asset_name = platform_asset().ok_or("Horizon gibt es für dieses System (noch) nicht")?;
    let target = build_dir(&latest.id);
    match &latest.source {
        BuildSource::GitHub(release) => {
            download_signed_asset(release, asset_name, RELEASE_TAG, &target, "Horizon", progress)
                .await?
        }
        BuildSource::Mirror { sha256 } => {
            install_from_mirror(asset_name, sha256, &target, progress).await?
        }
    }
    write_horizon_markers(&target)?;
    std::fs::write(target.join(COMPLETE_MARKER), &latest.name).map_err(|e| e.to_string())?;
    remove_old_builds(&latest.id);
    Ok(latest.id.clone())
}

// ── Kommandozeile des Horizon-Launchers (für native Mods) ─────────────────────

fn cli_asset() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("horizon-launcher-windows-x64.zip"),
        ("windows", "aarch64") => Some("horizon-launcher-windows-arm64.zip"),
        ("linux", "x86_64") => Some("horizon-launcher-linux-x86_64.tar.gz"),
        ("macos", "aarch64") => Some("horizon-launcher-macos-arm64.zip"),
        ("macos", "x86_64") => Some("horizon-launcher-macos-x64.zip"),
        _ => None,
    }
}

fn tools_dir() -> PathBuf {
    horizon_dir().join("tools")
}

/// Programm `horizon-launcher` in einem entpackten Release (auf macOS in der App).
fn find_cli(dir: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "horizon-launcher.exe"
    } else {
        "horizon-launcher"
    };
    walkdir::WalkDir::new(dir)
        .max_depth(5)
        .into_iter()
        .filter_map(|e| e.ok())
        .find(|e| e.file_type().is_file() && e.file_name() == name)
        .map(|e| e.into_path())
}

/// Zuletzt installierte Kommandozeile (neueste zuerst).
fn installed_cli() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(tools_dir())
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.join(COMPLETE_MARKER).is_file())
        .collect();
    dirs.sort();
    dirs.iter().rev().find_map(|d| find_cli(d))
}

static CLI_CHECK: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
const CLI_CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// Stellt die Kommandozeile des Horizon-Launchers bereit (signiert wie die Spiel-Builds,
/// höchstens einmal am Tag auf eine neue Version geprüft).
pub async fn ensure_cli(progress: &(dyn Fn(String, u8) + Sync)) -> Result<PathBuf, String> {
    let existing = installed_cli();
    let due = CLI_CHECK
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_none_or(|t| t.elapsed() > CLI_CHECK_INTERVAL);
    if let (Some(cli), false) = (&existing, due) {
        return Ok(cli.clone());
    }
    let asset = cli_asset().ok_or("Native Horizon-Mods gibt es für dieses System nicht")?;
    let releases: Result<Vec<Release>, String> = async {
        http()
            .get(RELEASES_API)
            .header("Accept", "application/vnd.github+json")
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())
    }
    .await;
    let release = match releases {
        Ok(list) => list.into_iter().find(|r| {
            r.tag_name.starts_with("launcher@") && r.assets.iter().any(|a| a.name == asset)
        }),
        Err(e) => {
            if let Some(cli) = existing {
                return Ok(cli);
            }
            // GitHub antwortet nicht: dieselben signierten Werkzeuge vom Ausweich-Server
            tracing::warn!("Horizon tools unreachable on GitHub ({e}), using the mirror");
            let from_mirror = match download_mirror_bundle("Horizon-Werkzeuge", progress).await {
                Ok(bundle) => install_cli_from_bundle(&bundle).await,
                Err(mirror) => Err(mirror),
            };
            return from_mirror.map_err(|mirror| {
                format!(
                    "Native Mods können gerade nicht gebaut werden: Die Werkzeuge dafür sind weder auf \
                     Horizons GitHub-Projekt ({e}) noch auf dem Ausweich-Server ({mirror}) erreichbar. \
                     Schalte die nativen Mods aus, um ohne sie zu spielen, oder versuche es später erneut."
                )
            });
        }
    };
    *CLI_CHECK.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
    let Some(release) = release else {
        return existing.ok_or_else(|| "Kein Horizon-Launcher-Release gefunden".to_string());
    };
    let dest = cli_dir(&release.tag_name);
    if dest.join(COMPLETE_MARKER).is_file() {
        if let Some(cli) = find_cli(&dest) {
            return Ok(cli);
        }
    }
    download_signed_asset(
        &release,
        asset,
        &release.tag_name,
        &dest,
        "Horizon-Werkzeuge",
        progress,
    )
    .await?;
    finish_cli_install(&dest, &release.tag_name)
}

/// Ordner einer Version der Kommandozeile (`launcher@0.2.108` → `launcher-0.2.108`).
fn cli_dir(tag: &str) -> PathBuf {
    let folder: String = tag
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' {
                c
            } else {
                '-'
            }
        })
        .collect();
    tools_dir().join(folder)
}

/// Markiert die entpackte Kommandozeile als fertig und räumt ältere Versionen auf.
fn finish_cli_install(dest: &Path, tag: &str) -> Result<PathBuf, String> {
    std::fs::write(dest.join(COMPLETE_MARKER), tag).map_err(|e| e.to_string())?;
    if let Ok(entries) = std::fs::read_dir(tools_dir()) {
        for entry in entries.filter_map(|e| e.ok()) {
            if entry.path() != dest {
                std::fs::remove_dir_all(entry.path()).ok();
            }
        }
    }
    find_cli(dest).ok_or_else(|| "horizon-launcher fehlt im Release".to_string())
}

/// Kommandozeile aus dem Offline-Paket des Ausweich-Servers – geprüft gegen ihren signierten
/// `SHA256SUMS` wie ein GitHub-Release.
async fn install_cli_from_bundle(bundle: &Unpacked) -> Result<PathBuf, String> {
    let asset = cli_asset().ok_or("Native Horizon-Mods gibt es für dieses System nicht")?;
    let tag = bundle
        .launcher_tag()
        .ok_or("Version der Horizon-Werkzeuge im Paket unbekannt")?;
    let read = |name: &str| {
        bundle
            .file(name)
            .and_then(|path| std::fs::read(path).ok())
            .ok_or_else(|| format!("{name} fehlt im Paket des Ausweich-Servers"))
    };
    let sums = read("launcher-SHA256SUMS")?;
    let signature = read("launcher-SHA256SUMS.sig")?;
    if !verify_checksums(&sums, &String::from_utf8_lossy(&signature), &tag) {
        return Err("Die Signatur der Horizon-Werkzeuge ist ungültig".into());
    }
    let expected = expected_sha256(&String::from_utf8_lossy(&sums), asset)
        .ok_or("Die Werkzeuge fehlen in SHA256SUMS")?;
    let archive = bundle
        .file(asset)
        .ok_or_else(|| format!("{asset} fehlt im Paket des Ausweich-Servers"))?;
    if file_sha256(&archive).await? != expected {
        return Err("Prüfsumme der Horizon-Werkzeuge stimmt nicht".into());
    }
    let dest = cli_dir(&tag);
    unpack(&archive, &dest).await?;
    finish_cli_install(&dest, &tag)
}

fn single_subdir(dir: &Path) -> Option<PathBuf> {
    let entries: Vec<_> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .collect();
    match entries.as_slice() {
        [only] if only.path().is_dir() => Some(only.path()),
        _ => None,
    }
}

fn extract(archive: &Path, dest: &Path) -> Result<(), String> {
    if dest.exists() {
        std::fs::remove_dir_all(dest).map_err(|e| e.to_string())?;
    }
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let name = archive.to_string_lossy();
    if name.ends_with(".tar.gz") {
        let status = std::process::Command::new("tar")
            .arg("-xzf")
            .arg(archive)
            .arg("-C")
            .arg(dest)
            .status()
            .map_err(|e| format!("tar nicht gefunden: {e}"))?;
        return if status.success() {
            Ok(())
        } else {
            Err("Das Horizon-Archiv konnte nicht entpackt werden".into())
        };
    }

    let file = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        // Nur Pfade innerhalb des Zielordners (kein `..`, keine absoluten Pfade)
        let Some(relative) = entry.enclosed_name().map(Path::to_path_buf) else {
            continue;
        };
        let out = dest.join(relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut target = std::fs::File::create(&out).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut target).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode)).ok();
        }
    }
    Ok(())
}

/// Behält den neuen und den davor genutzten Build (zum Zurückgehen), räumt die übrigen von Lion
/// installierten auf. Native Builds verwaltet der Horizon-Launcher selbst.
fn remove_old_builds(current: &str) {
    let keep: Vec<String> = installed_builds()
        .into_iter()
        .filter(|id| id != current)
        .take(1)
        .chain(std::iter::once(current.to_string()))
        .chain(pinned_builds())
        // Importierte Spielversionen verwaltet der Spieler selbst
        .chain(installed_builds().into_iter().filter(|id| id.starts_with("import-")))
        .collect();
    // … und mit ihnen die Builds, deren Spieldateien sie nutzen
    let keep: Vec<String> = keep
        .iter()
        .filter_map(|id| base_of(id))
        .chain(keep.iter().cloned())
        .collect();
    let removed: Vec<String> = installed_builds()
        .into_iter()
        .filter(|id| !keep.contains(id))
        .collect();
    for id in &removed {
        std::fs::remove_dir_all(build_dir(id)).ok();
    }
    // Native Builds auf einem entfernten Build starten ohne ihn ohnehin nicht mehr
    let Ok(entries) = std::fs::read_dir(builds_dir()) else {
        return;
    };
    for entry in entries.filter_map(|e| e.ok()) {
        let base = std::fs::read_to_string(entry.path().join("native-mods.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|m| m["base"].as_str().map(String::from));
        if base.is_some_and(|b| removed.contains(&b)) {
            std::fs::remove_dir_all(entry.path()).ok();
        }
    }
}

// ── Builds wählen und importieren ────────────────────────────────────────────

/// Markiert einen importierten Build, dessen Herkunft keine Signatur bestätigt.
const UNVERIFIED_MARKER: &str = ".lion-unverified";
/// Fehlerkennung: der Build ist nicht signiert prüfbar und braucht die Zustimmung des Spielers.
pub const UNSIGNED_BUILD: &str = "UNSIGNED_BUILD";

static IMPORT_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Ein installierter Build zur Auswahl im Profil.
#[derive(Debug, Clone, Serialize)]
pub struct InstalledBuild {
    pub id: String,
    pub name: String,
    /// Mit Horizons Schlüssel geprüft (alles außer bestätigten, unsignierten Importen)
    pub verified: bool,
}

pub fn builds() -> Vec<InstalledBuild> {
    installed_builds()
        .into_iter()
        .map(|id| InstalledBuild {
            name: display_name(&id),
            verified: !build_dir(&id).join(UNVERIFIED_MARKER).exists(),
            id,
        })
        .collect()
}

/// Fest gewählter Build eines Profils (`loader.version`); `None` = immer der neueste.
pub fn pinned(version: &str) -> Option<&str> {
    let version = version.trim();
    (!version.is_empty() && version != "latest").then_some(version)
}

/// Builds, die ein Profil fest gewählt hat – sie bleiben beim Aufräumen erhalten.
fn pinned_builds() -> Vec<String> {
    let Some(profiles) = std::fs::read_to_string(
        crate::config::defaults::launcher_dir().join("profiles.json"),
    )
    .ok()
    .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()) else {
        return Vec::new();
    };
    profiles["profiles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["loader"]["loader"].as_str() == Some("horizon"))
        .filter_map(|p| p["loader"]["version"].as_str())
        .filter_map(pinned)
        .map(String::from)
        .collect()
}

/// Prüft eine Datei gegen signierte Prüfsummen (`game-SHA256SUMS` aus dem Offline-Paket oder
/// `SHA256SUMS` eines Releases, jeweils mit `.sig`): `Ok(true)` geprüft, `Ok(false)` keine
/// Prüfsummen gefunden, `Err` bei ungültiger Signatur oder einer Datei, die nicht dazu passt.
fn check_signed(find: impl Fn(&str) -> Option<PathBuf>, sha256: &str) -> Result<bool, String> {
    for sums_name in ["game-SHA256SUMS", "SHA256SUMS"] {
        let (Some(sums), Some(signature)) = (find(sums_name), find(&format!("{sums_name}.sig")))
        else {
            continue;
        };
        let sums = std::fs::read(sums).map_err(|e| e.to_string())?;
        let signature = std::fs::read_to_string(signature).map_err(|e| e.to_string())?;
        if !verify_checksums(&sums, &signature, RELEASE_TAG) {
            return Err("Die Signatur der Prüfsummen ist ungültig – Import abgebrochen".into());
        }
        let listed = String::from_utf8_lossy(&sums).lines().any(|line| {
            line.split_whitespace()
                .next()
                .is_some_and(|hash| hash.eq_ignore_ascii_case(sha256))
        });
        return if listed {
            Ok(true)
        } else {
            Err("Das Archiv passt nicht zu den signierten Prüfsummen – Import abgebrochen".into())
        };
    }
    Ok(false)
}

/// Ordnername eines importierten Builds: Nightlys wie geladene (`nightly-<datum>-<commit>`),
/// alles andere nach der Prüfsumme des Archivs.
fn imported_id(name: &str, sha256: &str) -> String {
    let commit = name.split_whitespace().last().unwrap_or_default();
    let id = build_id(name, commit);
    let nightly = name.starts_with("Nightly ")
        && commit.len() >= 7
        && commit.chars().all(|c| c.is_ascii_hexdigit())
        && !id.contains("-unknown-");
    if nightly {
        id
    } else {
        format!("import-{}", &sha256[..12.min(sha256.len())])
    }
}

/// Importiert eine Spielversion: ein gebautes Spiel (`.exe`, siehe [`import_executable`]) oder
/// ein Archiv (Offline-Paket des Ausweich-Servers, `horizon-<system>.zip`). Ohne signierte
/// Prüfsummen braucht es `allow_unsigned` (sonst Fehler `UNSIGNED_BUILD`).
pub async fn import(path: &Path, allow_unsigned: bool) -> Result<InstalledBuild, String> {
    let _guard = IMPORT_LOCK.lock().await;
    let lower = path.to_string_lossy().to_lowercase();
    if lower.ends_with(".zip") || lower.ends_with(".tar.gz") {
        import_archive(path, allow_unsigned).await
    } else {
        import_executable(path, allow_unsigned).await
    }
}

async fn import_archive(path: &Path, allow_unsigned: bool) -> Result<InstalledBuild, String> {
    let asset = platform_asset().ok_or("Horizon gibt es für dieses System (noch) nicht")?;
    let client_name = client_file_name();
    let downloads = horizon_dir().join("downloads");
    tokio::fs::create_dir_all(&downloads)
        .await
        .map_err(|e| e.to_string())?;

    let outer = Unpacked::extract(path, downloads.join("import")).await?;
    let mut inner: Option<Unpacked> = None;
    let (sha256, verified, root) = if let Some(archive) = outer.file(asset) {
        // Paket mit dem offiziellen Archiv und seinen Prüfsummen (Offline-Paket)
        let sha256 = file_sha256(&archive).await?;
        let verified = check_signed(|name| outer.file(name), &sha256)?;
        let unpacked = Unpacked::extract(&archive, downloads.join("import-build")).await?;
        let root = unpacked.file(client_name).and_then(|c| c.parent().map(Path::to_path_buf));
        inner = Some(unpacked);
        (sha256, verified, root)
    } else {
        // Das Archiv ist selbst der Build: Prüfsummen im selben Ordner suchen
        let sha256 = file_sha256(path).await?;
        let beside = |name: &str| {
            path.parent()
                .map(|dir| dir.join(name))
                .filter(|p| p.is_file())
        };
        let verified = check_signed(beside, &sha256)?;
        let program = outer
            .file(client_name)
            .or_else(|| outer.file(&program_name("horizon-official")));
        if let Some(program) = program.filter(|p| p.parent().is_none_or(|dir| !is_full_build(dir))) {
            return import_executable(&program, allow_unsigned).await;
        }
        let root = outer.file(client_name).and_then(|c| c.parent().map(Path::to_path_buf));
        (sha256, verified, root)
    };
    let root = root.ok_or_else(|| format!("Im Archiv ist kein Horizon-Spiel für dieses System ({asset})"))?;
    if !verified && !allow_unsigned {
        return Err(format!(
            "{UNSIGNED_BUILD}: Zu diesem Archiv gibt es keine signierten Prüfsummen – ob es wirklich von Horizon stammt, lässt sich nicht prüfen."
        ));
    }

    ensure_executable(&root);
    let api: ClientApi = query_api(
        &root.join(client_name),
        &root.join(".lion-client-api.json"),
    )
    .await?;
    let name = if api.horizon.trim().is_empty() {
        path.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Importierter Build".into())
    } else {
        api.horizon.trim().to_string()
    };
    let id = imported_id(&name, &sha256);
    if !is_installed(&id) {
        let target = build_dir(&id);
        if target.exists() {
            std::fs::remove_dir_all(&target).map_err(|e| e.to_string())?;
        }
        std::fs::create_dir_all(builds_dir()).map_err(|e| e.to_string())?;
        std::fs::rename(&root, &target).map_err(|e| e.to_string())?;
        write_horizon_markers(&target)?;
        if !verified {
            std::fs::write(target.join(UNVERIFIED_MARKER), "").map_err(|e| e.to_string())?;
        }
        std::fs::write(target.join(COMPLETE_MARKER), &name).map_err(|e| e.to_string())?;
    }
    drop(inner);
    drop(outer);
    Ok(InstalledBuild {
        name: display_name(&id),
        verified: !build_dir(&id).join(UNVERIFIED_MARKER).exists(),
        id,
    })
}

/// Daten, die `horizon-prepare` im Wurzelordner des Builds erwartet (dem Ordner mit
/// `research-lock.json`), wie sie ein Release neben die Programme legt.
const ROOT_DATA: &[&str] = &[
    "research-lock.json",
    "exporters",
    "mods",
    "tools",
    "crates/horizon-prepare",
    "LICENSE",
    "LICENSES",
    "PLAY.txt",
    "DXC-LICENSE-LLVM.txt",
    "DXC-LICENSE-MS.txt",
    "DXC-NOTICE.txt",
];
/// Weitere Programme eines Builds neben dem Spiel.
const COMPANIONS: &[&str] = &["horizon-prepare", "horizon-ctl", "horizon-server"];

fn program_name(base: &str) -> String {
    format!("{base}{}", std::env::consts::EXE_SUFFIX)
}

/// Programme eines Builds: das Spiel und seine Begleitprogramme.
fn program_files() -> impl Iterator<Item = String> {
    [client_file_name().to_string(), program_name("horizon-official")]
        .into_iter()
        .chain(COMPANIONS.iter().map(|companion| program_name(companion)))
}

/// Setzt unter Linux/macOS das Ausführen-Recht der Programme eines Build-Ordners.
/// Browser-Downloads und GitHub-Actions-Artefakte (ZIPs ohne Unix-Rechte) verlieren es –
/// dann scheitert jeder Start mit „Keine Berechtigung (os error 13)“.
pub(crate) fn ensure_executable(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for name in program_files() {
            let path = dir.join(name);
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let mode = meta.permissions().mode();
            // Ausführen überall dort erlauben, wo Lesen erlaubt ist (mindestens für den Besitzer)
            let wanted = mode | ((mode & 0o444) >> 2) | 0o100;
            if wanted != mode {
                if let Err(e) = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(wanted)) {
                    tracing::warn!("{} ist nicht ausführbar und lässt sich nicht ändern: {e}", path.display());
                }
            }
        }
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Für welches System ein Programm gebaut ist (an den ersten Bytes, ohne es zu starten).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProgramSystem {
    Windows,
    Linux,
    MacOs,
    Unknown,
}

impl ProgramSystem {
    fn of(path: &Path) -> std::io::Result<Self> {
        use std::io::Read;
        let mut magic = [0u8; 4];
        let read = std::fs::File::open(path)?.read(&mut magic)?;
        Ok(match &magic[..read] {
            [b'M', b'Z', ..] => Self::Windows,
            [0x7f, b'E', b'L', b'F'] => Self::Linux,
            [0xfe, 0xed, 0xfa, 0xce | 0xcf] | [0xce | 0xcf, 0xfa, 0xed, 0xfe] | [0xca, 0xfe, 0xba, 0xbe] => Self::MacOs,
            _ => Self::Unknown,
        })
    }

    fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::Linux => "Linux",
            Self::MacOs => "macOS",
            Self::Unknown => "?",
        }
    }
}

/// Wurzelordner eines gebauten Spiels: in einem Build-Ordner liegt `research-lock.json` neben
/// dem Programm, in einem Horizon-Quellcode ein paar Ebenen darüber (`target/release`).
fn build_root_of(program_dir: &Path) -> Option<PathBuf> {
    program_dir
        .ancestors()
        .take(4)
        .find(|dir| dir.join("research-lock.json").is_file())
        .map(Path::to_path_buf)
}

/// `--launch-api` eines fremden Programms – mit Zeitlimit, falls es gar kein Horizon ist.
async fn launch_api_of(program: &Path) -> Result<ClientApi, String> {
    let mut command = tokio::process::Command::new(program);
    command
        .arg("--launch-api")
        .current_dir(program.parent().unwrap_or(Path::new(".")))
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .hide_console_window();
    let output = tokio::time::timeout(Duration::from_secs(30), command.output())
        .await
        .map_err(|_| "Das Programm antwortet nicht wie ein Horizon-Spiel".to_string())?
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::PermissionDenied => format!(
                "Das Programm darf nicht ausgeführt werden ({e}). Liegt der Launcher-Ordner auf einem Laufwerk mit „noexec“?"
            ),
            _ => format!("Das Programm konnte nicht gestartet werden: {e}"),
        })?;
    let api: Option<ClientApi> = output
        .status
        .success()
        .then(|| serde_json::from_slice(&output.stdout).ok())
        .flatten();
    api.filter(|api| !api.launch_api.is_empty() && api.supports("--resources"))
        .ok_or_else(|| {
            "Das ist kein Horizon-Spiel (gesucht: horizon-client oder horizon-official)".to_string()
        })
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    for entry in walkdir::WalkDir::new(from).follow_links(false) {
        let entry = entry.map_err(std::io::Error::other)?;
        let Ok(relative) = entry.path().strip_prefix(from) else {
            continue;
        };
        let target = to.join(relative);
        if entry.file_type().is_dir() {
            std::fs::create_dir_all(&target)?;
        } else if entry.file_type().is_file() {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Stellt aus einem gebauten Spiel einen Build-Ordner wie in einem Release zusammen.
fn assemble_build(program: &Path, program_dir: &Path, root: &Path, dest: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dest)?;
    for item in ROOT_DATA {
        let source = root.join(item);
        let target = dest.join(item);
        if source.is_dir() {
            copy_dir(&source, &target)?;
        } else if source.is_file() {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(&source, &target)?;
        }
    }
    for companion in COMPANIONS {
        let source = program_dir.join(program_name(companion));
        if source.is_file() && source != program {
            std::fs::copy(&source, dest.join(program_name(companion)))?;
        }
    }
    // Bibliotheken neben dem Spiel (unter Windows z.B. dxcompiler.dll)
    for entry in std::fs::read_dir(program_dir)?.flatten() {
        let path = entry.path();
        let library = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "dll" | "so" | "dylib"));
        if library && path.is_file() {
            std::fs::copy(&path, dest.join(entry.file_name()))?;
        }
    }
    // Standardbibliothek der WebAssembly-Mods: im Release neben dem Spiel, im Quellcode unter wasm-std/
    let wasm = "horizon-wasm-std.wasm";
    if let Some(source) = [program_dir.join(wasm), root.join("wasm-std").join(wasm)]
        .into_iter()
        .find(|p| p.is_file())
    {
        std::fs::copy(source, dest.join(wasm))?;
    }
    // Das gewählte Spiel zuletzt, unter dem Namen, den Launcher erwarten
    std::fs::copy(program, dest.join(client_file_name()))?;
    Ok(())
}

/// Kennung, die jedes Horizon-Spielprogramm trägt – daran erkennt auch der Horizon-Launcher
/// (`import-build`) ein Spiel. Sie ist keine Echtheitsprüfung.
const GAME_MARKER: &[u8] = b"horizon-game-executable;";
/// Build, dessen Spieldateien (`horizon-prepare`, Daten, vorbereitete Ressourcen) eine
/// importierte einzelne Spielversion nutzt.
const BASE_MARKER: &str = ".lion-base";

/// Grundlage einer importierten Spielversion (solange sie installiert ist).
pub fn base_of(id: &str) -> Option<String> {
    std::fs::read_to_string(build_dir(id).join(BASE_MARKER))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|base| !base.is_empty() && base != id && is_installed(base))
}

/// Grundlage für eine einzelne Spielversion: der neueste geladene (signierte) Nightly.
fn newest_base() -> Option<String> {
    installed_builds().into_iter().find(|id| {
        id.starts_with("nightly-")
            && base_of(id).is_none()
            && !build_dir(id).join(UNVERIFIED_MARKER).exists()
    })
}

/// Vollständiger Build-Ordner: Daten und `horizon-prepare` liegen neben dem Spiel.
fn is_full_build(dir: &Path) -> bool {
    dir.join("research-lock.json").is_file() && dir.join(program_name("horizon-prepare")).is_file()
}

/// Trägt die Datei die Kennung eines Horizon-Spiels? (liest sie, ohne sie zu starten)
fn is_game_program(path: &Path) -> std::io::Result<bool> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut buffer = vec![0u8; 1 << 20];
    let mut carry: Vec<u8> = Vec::new();
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(false);
        }
        carry.extend_from_slice(&buffer[..read]);
        if carry.windows(GAME_MARKER.len()).any(|w| w == GAME_MARKER) {
            return Ok(true);
        }
        // Das Ende behalten, falls die Kennung über zwei Blöcke reicht
        let keep = carry.len().min(GAME_MARKER.len() - 1);
        carry.drain(..carry.len() - keep);
    }
}

/// Stellt eine einzelne Spielversion auf die Spieldateien einer Grundlage: alle Dateien des
/// Grund-Builds (fest verlinkt, sonst kopiert – sie werden nie verändert), nur das Spiel ist
/// das gewählte. Vorbereitete Ressourcen und Lions Marker bleiben bei der Grundlage.
fn assemble_on_base(program: &Path, base: &Path, dest: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dest)?;
    let entries = walkdir::WalkDir::new(base)
        .min_depth(1)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            !(e.depth() == 1
                && (name == ".local"
                    || name.starts_with(".lion-")
                    || name == HORIZON_MARKER
                    || name == ".horizon-game-architecture.json"
                    || name == client_file_name()))
        });
    for entry in entries {
        let entry = entry.map_err(std::io::Error::other)?;
        let Ok(relative) = entry.path().strip_prefix(base) else {
            continue;
        };
        let target = dest.join(relative);
        if entry.file_type().is_dir() {
            std::fs::create_dir_all(&target)?;
        } else if entry.file_type().is_file() && std::fs::hard_link(entry.path(), &target).is_err() {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    std::fs::copy(program, dest.join(client_file_name()))?;
    Ok(())
}

/// Importiert ein gebautes Spiel – wie `import-build` des Horizon-Launchers:
/// - nur das Spielprogramm (`horizon-client`, `horizon-official`, z.B. aus GitHub Actions): es
///   spielt mit den Spieldateien des neuesten installierten Nightlys;
/// - ein vollständiger Build-Ordner oder `target/release` eines Horizon-Quellcodes (mit
///   `horizon-prepare` daneben): er wird mit seinen eigenen Daten übernommen.
///
/// Ein Programm ist nie signiert – ohne `allow_unsigned` wird deshalb abgebrochen, bevor es
/// gestartet wird (`UNSIGNED_BUILD`).
async fn import_executable(program: &Path, allow_unsigned: bool) -> Result<InstalledBuild, String> {
    if !program.is_file() {
        return Err("Die gewählte Datei gibt es nicht".into());
    }
    let checked = program.to_path_buf();
    let is_game = tokio::task::spawn_blocking(move || is_game_program(&checked))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    if !is_game {
        return Err(
            "Das ist kein Horizon-Spielprogramm – gesucht ist horizon-client.exe (bzw. horizon-official.exe)"
                .into(),
        );
    }
    // Eine Windows-.exe läuft unter Linux nicht (und umgekehrt) – klar sagen statt „Keine Berechtigung“
    let system = ProgramSystem::of(program).map_err(|e| e.to_string())?;
    if system != ProgramSystem::Unknown && system != ProgramSystem::current() {
        return Err(format!(
            "Das ist die {}-Version des Spiels – auf diesem Rechner läuft nur die {}-Version ({}).",
            system.label(),
            ProgramSystem::current().label(),
            client_file_name()
        ));
    }
    let program_dir = program
        .parent()
        .ok_or("Ungültiger Pfad")?
        .to_path_buf();
    // Eigene Daten (Build-Ordner oder Quellcode), sonst die einer Grundlage
    let root = build_root_of(&program_dir)
        .filter(|_| program_dir.join(program_name("horizon-prepare")).is_file());
    let base = match root {
        Some(_) => None,
        None => Some(newest_base().ok_or(
            "Eine einzelne Spielversion spielt mit den Spieldateien eines installierten Horizon-Builds. \
             Starte vorher einmal ein Horizon-Profil mit „Neuester Nightly“, damit Lion ihn lädt.",
        )?),
    };
    if !allow_unsigned {
        return Err(format!(
            "{UNSIGNED_BUILD}: Eine gebaute Spielversion ist nicht signiert – ob sie von Horizon stammt, lässt sich nicht prüfen."
        ));
    }
    let sha256 = file_sha256(program).await?;
    // Nie mit einem geladenen Build verwechseln, auch wenn sie sich gleich nennt
    let id = format!("import-{}", &sha256[..12]);
    if !is_installed(&id) {
        let staging = Unpacked {
            dir: horizon_dir().join("downloads").join("import-program"),
        };
        if staging.dir.exists() {
            std::fs::remove_dir_all(&staging.dir).map_err(|e| e.to_string())?;
        }
        let (from, dir, dest) = (program.to_path_buf(), program_dir.clone(), staging.dir.clone());
        let (root_dir, base_dir) = (root.clone(), base.as_deref().map(build_dir));
        tokio::task::spawn_blocking(move || match (root_dir, base_dir) {
            (Some(root), _) => assemble_build(&from, &dir, &root, &dest),
            (None, Some(base)) => assemble_on_base(&from, &base, &dest),
            (None, None) => Err(std::io::ErrorKind::NotFound.into()),
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Die Spielversion konnte nicht kopiert werden: {e}"))?;
        // Erst jetzt starten: im fertigen Ordner liegen die Bibliotheken, die das Spiel braucht
        ensure_executable(&staging.dir);
        let api = launch_api_of(&staging.dir.join(client_file_name())).await?;
        let name = if api.horizon.trim().is_empty() {
            "Eigene Spielversion".to_string()
        } else {
            api.horizon.trim().to_string()
        };
        if let Ok(json) = serde_json::to_string(&api) {
            std::fs::write(staging.dir.join(".lion-client-api.json"), json).ok();
        }
        if let Some(base) = &base {
            std::fs::write(staging.dir.join(BASE_MARKER), base).map_err(|e| e.to_string())?;
        }
        std::fs::write(staging.dir.join(COMPLETE_MARKER), &name).map_err(|e| e.to_string())?;
        let target = build_dir(&id);
        if target.exists() {
            std::fs::remove_dir_all(&target).map_err(|e| e.to_string())?;
        }
        std::fs::create_dir_all(builds_dir()).map_err(|e| e.to_string())?;
        // Unvollständig, bis alle Marker stehen (der fertige Marker kommt zuletzt)
        let complete = std::fs::read(staging.dir.join(COMPLETE_MARKER)).map_err(|e| e.to_string())?;
        std::fs::remove_file(staging.dir.join(COMPLETE_MARKER)).ok();
        std::fs::rename(&staging.dir, &target).map_err(|e| e.to_string())?;
        write_horizon_markers(&target)?;
        std::fs::write(target.join(UNVERIFIED_MARKER), "").map_err(|e| e.to_string())?;
        std::fs::write(target.join(COMPLETE_MARKER), complete).map_err(|e| e.to_string())?;
    }
    Ok(InstalledBuild {
        name: display_name(&id),
        verified: false,
        id,
    })
}

// ── Launch-API ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ApiOption {
    pub name: String,
    #[serde(default)]
    pub value: Option<String>,
}

/// Antwort von `horizon-client --launch-api`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ClientApi {
    #[serde(default)]
    pub launch_api: String,
    #[serde(default)]
    pub horizon: String,
    #[serde(default)]
    pub minecraft: String,
    #[serde(default)]
    pub options: Vec<ApiOption>,
    /// Was der Build lädt (Mod-API, Shader-API, Pack-Formate)
    #[serde(default)]
    pub content: serde_json::Value,
}

/// Antwort von `horizon-prepare --launch-api`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PrepareApi {
    #[serde(default)]
    pub minecraft: String,
    #[serde(default)]
    pub java_major: u32,
    #[serde(default)]
    pub options: Vec<ApiOption>,
}

pub trait LaunchOptions {
    fn options(&self) -> &[ApiOption];

    /// Nur Optionen übergeben, die der Build kennt – alles andere lehnt er mit Exit-Code 2 ab.
    fn supports(&self, option: &str) -> bool {
        self.options().iter().any(|o| o.name == option)
    }
}

impl LaunchOptions for ClientApi {
    fn options(&self) -> &[ApiOption] {
        &self.options
    }
}

impl LaunchOptions for PrepareApi {
    fn options(&self) -> &[ApiOption] {
        &self.options
    }
}

impl ClientApi {
    /// Unterstützte API-Linien einer Inhaltsart, z.B. `("mod", "api")` → `["0.2", "0.3"]`.
    pub fn content_list(&self, kind: &str, key: &str) -> Vec<String> {
        self.content[kind][key]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    }
}

async fn query_api<T: serde::de::DeserializeOwned + Serialize>(
    binary: &Path,
    cache: &Path,
) -> Result<T, String> {
    if let Some(cached) = std::fs::read_to_string(cache)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
    {
        return Ok(cached);
    }
    let mut command = std::process::Command::new(binary);
    command
        .arg("--launch-api")
        .current_dir(binary.parent().unwrap_or(Path::new(".")))
        .hide_console_window();
    let output = tokio::task::spawn_blocking(move || command.output())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Horizon konnte nicht gestartet werden: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "Horizon antwortet nicht auf --launch-api: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let value: T = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("Ungültige Launch-API-Antwort: {e}"))?;
    if let Ok(json) = serde_json::to_string(&value) {
        std::fs::write(cache, json).ok();
    }
    Ok(value)
}

pub async fn client_api(id: &str) -> Result<ClientApi, String> {
    query_api(
        &client_binary(id),
        &build_dir(id).join(".lion-client-api.json"),
    )
    .await
}

pub async fn prepare_api(id: &str) -> Result<PrepareApi, String> {
    query_api(
        &prepare_binary(id),
        &build_dir(id).join(".lion-prepare-api.json"),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Echte Daten des Nightlys vom 2026-11-13.
    const SUMS: &str = "83d36c5a2f8b6690d4d77411dfc3f85753319184fffe738ee5f0a4c552a0eabe  horizon-linux-x86_64.tar.gz
f47f9f988b7c30b727dfb35aed2b74f01428925b2eccc9bafff2352f4847f7d6  horizon-windows-x64.zip
9cc4b7a72afba2df2a2c729f76a983d1e6cb82de44d1474fca04bc4d2a40d553  horizon-macos-arm64.zip
f7d2d17d488ab2111fa0e7ce36a033fe6eb6db3ee6b74bc86aaa26dbab7e0144  horizon-macos-x64.zip
f621e334c254d56bfeed16ed989500a36ef82a6a2e84ee6b861adcb774ced9b5  horizon-server-linux-x86_64.tar.gz
aa9bf9383ae4e926d5f9c2ca8be997e843a6cf590fc3c8c04162a26718adeabd  horizon-source.tar.gz
";
    const SIG: &str = "aKtoYPO/dznYhh78vFORQvWnW/vzUvi6mM7w2PSNZcVwmMkuFpJzRbu+YvqMOJ0krL8Qkec/wNPYLZ6wzPmoCg==\n";

    #[test]
    fn verifies_real_release_signature() {
        assert!(verify_checksums(SUMS.as_bytes(), SIG, "nightly"));
        // Unter einem anderen Tag oder mit veränderter Liste ungültig
        assert!(!verify_checksums(SUMS.as_bytes(), SIG, "v0.2.0"));
        let tampered = SUMS.replace("f47f9f98", "00000000");
        assert!(!verify_checksums(tampered.as_bytes(), SIG, "nightly"));
    }

    #[test]
    fn finds_archive_checksum() {
        assert_eq!(
            expected_sha256(SUMS, "horizon-windows-x64.zip").as_deref(),
            Some("f47f9f988b7c30b727dfb35aed2b74f01428925b2eccc9bafff2352f4847f7d6")
        );
        assert_eq!(expected_sha256(SUMS, "missing.zip"), None);
    }

    #[test]
    fn build_ids_sort_by_date() {
        let id = build_id(
            "Nightly 2026-11-13 · 9f42064",
            "9f42064c11efe7ef3e5ed2baad7ddc2a3b36eea0",
        );
        assert_eq!(id, "nightly-2026-11-13-9f42064");
        assert!(build_id("Nightly 2026-11-14 · a", "abcdef0") > id);
    }

    #[test]
    fn imported_nightlies_keep_their_usual_folder_name() {
        assert_eq!(
            imported_id("Nightly 2026-11-22 · f1bb66f", "abcdef0123456789"),
            "nightly-2026-11-22-f1bb66f"
        );
        assert_eq!(imported_id("Horizon Dev", "abcdef0123456789"), "import-abcdef012345");
        assert_eq!(pinned("latest"), None);
        assert_eq!(pinned(""), None);
        assert_eq!(pinned("nightly-2026-11-22-f1bb66f"), Some("nightly-2026-11-22-f1bb66f"));
    }

    #[test]
    fn assembles_a_release_layout_from_a_source_build() {
        let dir = std::env::temp_dir().join("lion-horizon-import-exe");
        std::fs::remove_dir_all(&dir).ok();
        let checkout = dir.join("horizon");
        let release = checkout.join("target").join("release");
        std::fs::create_dir_all(&release).unwrap();
        std::fs::create_dir_all(checkout.join("exporters").join("client")).unwrap();
        std::fs::create_dir_all(checkout.join("crates").join("horizon-prepare").join("src")).unwrap();
        std::fs::create_dir_all(checkout.join("crates").join("horizon-client")).unwrap();
        std::fs::create_dir_all(checkout.join("wasm-std")).unwrap();
        std::fs::write(checkout.join("research-lock.json"), "{}").unwrap();
        std::fs::write(checkout.join("exporters").join("client").join("a.jar"), "jar").unwrap();
        std::fs::write(checkout.join("crates").join("horizon-prepare").join("src").join("main.rs"), "").unwrap();
        std::fs::write(checkout.join("crates").join("horizon-client").join("big.rs"), "").unwrap();
        std::fs::write(checkout.join("wasm-std").join("horizon-wasm-std.wasm"), "wasm").unwrap();
        let game = release.join(program_name("horizon-official"));
        std::fs::write(&game, "official").unwrap();
        std::fs::write(release.join(program_name("horizon-client")), "plain client").unwrap();
        std::fs::write(release.join(program_name("horizon-prepare")), "prepare").unwrap();
        std::fs::write(release.join("dxcompiler.dll"), "dll").unwrap();
        std::fs::write(release.join("horizon_official.pdb"), "debug").unwrap();

        let root = build_root_of(&release).unwrap();
        assert_eq!(root, checkout);
        let dest = dir.join("build");
        assemble_build(&game, &release, &root, &dest).unwrap();
        let read = |name: &str| std::fs::read_to_string(dest.join(name)).unwrap();
        // Das gewählte Spiel ersetzt den einfachen Client
        assert_eq!(read(client_file_name()), "official");
        assert_eq!(read(&program_name("horizon-prepare")), "prepare");
        assert_eq!(read("dxcompiler.dll"), "dll");
        assert_eq!(read("horizon-wasm-std.wasm"), "wasm");
        assert_eq!(read("research-lock.json"), "{}");
        assert!(dest.join("exporters").join("client").join("a.jar").is_file());
        assert!(dest.join("crates").join("horizon-prepare").join("src").join("main.rs").is_file());
        // Nur was ein Release mitbringt – kein übriger Quellcode, keine Debug-Dateien
        assert!(!dest.join("crates").join("horizon-client").exists());
        assert!(!dest.join("horizon_official.pdb").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn reads_the_pinned_version_json_of_a_build() {
        // Werte aus research-lock.json des Nightlys vom 2026-12-28
        let lock = serde_json::json!({"minecraft": {
            "version": "26.4.1",
            "manifest_sha1": "2e78ccd27d8b41f8450ba452a9d47689ee544578",
            "accepted_manifest_sha1": ["1111111111111111111111111111111111111111"],
            "client_sha1": "c51ee711a01fe08367403248f57ab6be85b372ac"
        }});
        let pin = PinnedManifest::from_lock(&lock).unwrap();
        assert_eq!(pin.version, "26.4.1");
        assert_eq!(
            pin.url(),
            "https://piston-meta.mojang.com/v1/packages/2e78ccd27d8b41f8450ba452a9d47689ee544578/26.4.1.json"
        );
        assert!(pin.accepts("2E78CCD27D8B41F8450BA452A9D47689EE544578"));
        assert!(pin.accepts("1111111111111111111111111111111111111111"));
        // Die von Mojang neu veröffentlichte Fassung kennt der Build nicht
        assert!(!pin.accepts("9e644161ef390571bf01f72f722d6a428aedbbfd"));
        // Ohne (gültige) Festlegung keine Sonderbehandlung
        assert_eq!(PinnedManifest::from_lock(&serde_json::json!({})), None);
        assert_eq!(PinnedManifest::from_lock(&serde_json::json!({"minecraft": {"version": "../x", "manifest_sha1": "2e78ccd27d8b41f8450ba452a9d47689ee544578"}})), None);
        assert_eq!(PinnedManifest::from_lock(&serde_json::json!({"minecraft": {"version": "26.4.1", "manifest_sha1": "zz"}})), None);
    }

    #[test]
    fn recognizes_the_system_of_a_program() {
        let dir = std::env::temp_dir().join(format!("lion-horizon-system-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, bytes: &[u8]| {
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        assert_eq!(ProgramSystem::of(&write("win.exe", b"MZ\x90\x00rest")).unwrap(), ProgramSystem::Windows);
        assert_eq!(ProgramSystem::of(&write("linux", b"\x7fELF\x02\x01")).unwrap(), ProgramSystem::Linux);
        assert_eq!(ProgramSystem::of(&write("mac", &[0xcf, 0xfa, 0xed, 0xfe, 7])).unwrap(), ProgramSystem::MacOs);
        assert_eq!(ProgramSystem::of(&write("text", b"#!")).unwrap(), ProgramSystem::Unknown);
        assert_eq!(ProgramSystem::of(&write("empty", b"")).unwrap(), ProgramSystem::Unknown);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn imported_programs_become_executable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("lion-horizon-exec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Wie aus einem GitHub-Actions-Artefakt: nur lesbar
        for name in [client_file_name().to_string(), program_name("horizon-prepare"), "notes.txt".to_string()] {
            std::fs::write(dir.join(&name), b"x").unwrap();
            std::fs::set_permissions(dir.join(&name), std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        ensure_executable(&dir);
        let mode = |name: &str| std::fs::metadata(dir.join(name)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(client_file_name()), 0o755);
        assert_eq!(mode(&program_name("horizon-prepare")), 0o755);
        // Andere Dateien bleiben unberührt
        assert_eq!(mode("notes.txt"), 0o644);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[cfg(not(windows))]
    #[tokio::test]
    async fn windows_programs_are_rejected_with_a_clear_message() {
        let dir = std::env::temp_dir().join(format!("lion-horizon-wrong-system-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("horizon-client.exe");
        let mut bytes = b"MZ\x90\x00".to_vec();
        bytes.extend_from_slice(GAME_MARKER);
        std::fs::write(&program, bytes).unwrap();
        let error = import_executable(&program, true).await.unwrap_err();
        assert!(error.contains("Windows-Version"), "{error}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn single_programs_play_on_their_base() {
        let dir = std::env::temp_dir().join("lion-horizon-import-base");
        std::fs::remove_dir_all(&dir).ok();
        let base = dir.join("base");
        std::fs::create_dir_all(base.join(".local").join("horizon-client")).unwrap();
        std::fs::create_dir_all(base.join("exporters")).unwrap();
        std::fs::write(base.join(client_file_name()), "official horizon-game-executable; client").unwrap();
        std::fs::write(base.join(program_name("horizon-prepare")), "prepare").unwrap();
        std::fs::write(base.join("research-lock.json"), "{}").unwrap();
        std::fs::write(base.join("exporters").join("manifest.json"), "{}").unwrap();
        std::fs::write(base.join(".local").join("horizon-client").join("big"), "resources").unwrap();
        std::fs::write(base.join(COMPLETE_MARKER), "Nightly").unwrap();
        std::fs::write(base.join(".lion-client-api.json"), "{}").unwrap();
        std::fs::write(base.join(HORIZON_MARKER), "").unwrap();
        let program = dir.join("downloads").join(client_file_name());
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        // Die Kennung genau über einer Blockgrenze
        let mut bytes = vec![b'x'; (1 << 20) - 10];
        bytes.extend_from_slice(GAME_MARKER);
        std::fs::write(&program, &bytes).unwrap();
        assert!(is_game_program(&program).unwrap());
        assert!(!is_game_program(&base.join(program_name("horizon-prepare"))).unwrap());
        assert!(build_root_of(program.parent().unwrap()).is_none());

        let dest = dir.join("import");
        assemble_on_base(&program, &base, &dest).unwrap();
        assert_eq!(std::fs::read(dest.join(client_file_name())).unwrap(), bytes);
        assert!(dest.join(program_name("horizon-prepare")).is_file());
        assert!(dest.join("exporters").join("manifest.json").is_file());
        assert!(is_full_build(&dest));
        // Ressourcen und Lions Marker bleiben bei der Grundlage
        assert!(!dest.join(".local").exists());
        assert!(!dest.join(COMPLETE_MARKER).exists());
        assert!(!dest.join(".lion-client-api.json").exists());
        assert!(!dest.join(HORIZON_MARKER).exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn signed_checksums_decide_the_import() {
        let dir = std::env::temp_dir().join("lion-horizon-import-check");
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let find = |name: &str| Some(dir.join(name)).filter(|p| p.is_file());
        let listed = "f47f9f988b7c30b727dfb35aed2b74f01428925b2eccc9bafff2352f4847f7d6";
        // Ohne Prüfsummen: nicht geprüft, aber kein Fehler
        assert_eq!(check_signed(find, listed), Ok(false));
        std::fs::write(dir.join("SHA256SUMS"), SUMS).unwrap();
        std::fs::write(dir.join("SHA256SUMS.sig"), SIG).unwrap();
        assert_eq!(check_signed(find, listed), Ok(true));
        assert!(check_signed(find, &"0".repeat(64)).is_err());
        std::fs::write(dir.join("SHA256SUMS"), SUMS.replace("f47f9f98", "00000000")).unwrap();
        assert!(check_signed(find, listed).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn reads_the_tools_version_of_a_mirror_bundle() {
        let readme = "Horizon Temporary Offline Bundle (Launcher 0.2.108 + nightly-2026-11-22-f1bb66f)";
        assert_eq!(launcher_tag_in(readme).as_deref(), Some("launcher@0.2.108"));
        assert_eq!(launcher_tag_in("Launcher version unknown"), None);
    }

    /// Prüft den Nightly des Ausweich-Servers gegen Horizons Schlüssel.
    #[tokio::test]
    #[ignore = "braucht Internet"]
    async fn mirror_nightly_is_signed() {
        let latest = latest_from_mirror().await.unwrap();
        assert!(latest.id.starts_with("nightly-20"), "{}", latest.id);
        assert!(matches!(latest.source, BuildSource::Mirror { ref sha256 } if sha256.len() == 64));
    }

    /// Lädt das Offline-Paket und installiert daraus die Werkzeuge (in einen eigenen Ordner).
    #[tokio::test]
    #[ignore = "braucht Internet, lädt ~100 MB"]
    async fn mirror_bundle_tools_are_signed() {
        let bundle = download_mirror_bundle("Test", &|_, _| {}).await.unwrap();
        let tag = bundle.launcher_tag().unwrap();
        let sums = std::fs::read(bundle.file("launcher-SHA256SUMS").unwrap()).unwrap();
        let signature = std::fs::read_to_string(bundle.file("launcher-SHA256SUMS.sig").unwrap()).unwrap();
        assert!(verify_checksums(&sums, &signature, &tag));
        let game_sums = std::fs::read(bundle.file("game-SHA256SUMS").unwrap()).unwrap();
        let game_signature = std::fs::read_to_string(bundle.file("game-SHA256SUMS.sig").unwrap()).unwrap();
        assert!(verify_checksums(&game_sums, &game_signature, RELEASE_TAG));
        let latest = latest_from_mirror().await.unwrap();
        let BuildSource::Mirror { sha256 } = latest.source else {
            unreachable!()
        };
        let archive = bundle.file(platform_asset().unwrap()).unwrap();
        assert_eq!(file_sha256(&archive).await.unwrap(), sha256);
    }

    /// Import des Offline-Pakets (signiert), des nackten Archivs (nicht prüfbar) und des
    /// Archivs mit Prüfsummen daneben (`cargo test … live_import -- --ignored --nocapture`).
    #[tokio::test]
    #[ignore = "braucht Internet, lädt ~100 MB"]
    async fn live_import() {
        let dir = std::env::temp_dir().join("lion-horizon-import-live");
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(dir.join("plain")).unwrap();
        let name = super::super::mirror::bundle_name().unwrap();
        let bytes = reqwest::get(format!("{}/{name}", super::super::mirror::BASE))
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        let bundle_path = dir.join(name);
        std::fs::write(&bundle_path, &bytes).unwrap();

        let imported = import(&bundle_path, false).await.unwrap();
        println!("Offline-Paket: {} ({}), geprüft: {}", imported.name, imported.id, imported.verified);
        assert!(imported.verified);

        // Das nackte Archiv aus dem Paket: ohne Prüfsummen nur mit Zustimmung
        let unpacked = Unpacked::extract(&bundle_path, dir.join("unpacked")).await.unwrap();
        let plain = dir.join("plain").join(platform_asset().unwrap());
        std::fs::copy(unpacked.file(platform_asset().unwrap()).unwrap(), &plain).unwrap();
        let refused = import(&plain, false).await.unwrap_err();
        println!("Ohne Prüfsummen: {refused}");
        assert!(refused.starts_with(UNSIGNED_BUILD));

        // Mit den signierten Prüfsummen daneben ist es wieder geprüft
        std::fs::copy(unpacked.file("game-SHA256SUMS").unwrap(), dir.join("plain").join("SHA256SUMS")).unwrap();
        std::fs::copy(unpacked.file("game-SHA256SUMS.sig").unwrap(), dir.join("plain").join("SHA256SUMS.sig")).unwrap();
        let beside = import(&plain, false).await.unwrap();
        assert!(beside.verified);
        drop(unpacked);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Import eines selbst gebauten Spiels: baut aus dem installierten Nightly einen Quellcode-
    /// Ordner nach (`target/release/horizon-official.exe`, Daten im Wurzelordner), importiert
    /// ihn und prüft, dass Spiel und `horizon-prepare` im neuen Build-Ordner antworten.
    /// `cargo test --bin Lion-Launcher live_import_program -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "braucht einen installierten Horizon-Build, kopiert einige hundert MB"]
    async fn live_import_program() {
        let base = installed_builds()
            .into_iter()
            .find(|id| id.starts_with("nightly-"))
            .expect("kein Nightly installiert");
        let from = build_dir(&base);
        let dir = std::env::temp_dir().join("lion-horizon-import-program");
        std::fs::remove_dir_all(&dir).ok();
        let checkout = dir.join("horizon");
        let release = checkout.join("target").join("release");
        std::fs::create_dir_all(&release).unwrap();
        std::fs::create_dir_all(checkout.join("wasm-std")).unwrap();
        for item in ["research-lock.json", "exporters", "mods", "tools", "crates/horizon-prepare"] {
            let source = from.join(item);
            if source.is_dir() {
                copy_dir(&source, &checkout.join(item)).unwrap();
            } else {
                std::fs::copy(&source, checkout.join(item)).unwrap();
            }
        }
        let game = release.join(program_name("horizon-official"));
        std::fs::copy(from.join(client_file_name()), &game).unwrap();
        std::fs::copy(from.join(program_name("horizon-prepare")), release.join(program_name("horizon-prepare"))).unwrap();
        std::fs::copy(from.join("horizon-wasm-std.wasm"), checkout.join("wasm-std").join("horizon-wasm-std.wasm")).unwrap();
        for entry in std::fs::read_dir(&from).unwrap().flatten() {
            if entry.path().extension().is_some_and(|e| e == "dll") {
                std::fs::copy(entry.path(), release.join(entry.file_name())).unwrap();
            }
        }

        let refused = import(&game, false).await.unwrap_err();
        assert!(refused.starts_with(UNSIGNED_BUILD), "{refused}");
        let imported = import(&game, true).await.unwrap();
        println!("importiert: {} ({}), geprüft: {}", imported.name, imported.id, imported.verified);
        assert!(imported.id.starts_with("import-") && !imported.verified);
        assert!(builds().iter().any(|b| b.id == imported.id && !b.verified));

        // Spiel und horizon-prepare antworten im neuen Ordner (prepare findet seine Daten daneben)
        let api = client_api(&imported.id).await.unwrap();
        assert!(api.supports("--resources"));
        let prepare = prepare_api(&imported.id).await.unwrap();
        println!("prepare: Minecraft {}, Java {}", prepare.minecraft, prepare.java_major);
        assert!(!prepare.minecraft.is_empty());
        let target = build_dir(&imported.id);
        for file in ["research-lock.json", "horizon-wasm-std.wasm", "exporters/manifest.json"] {
            assert!(target.join(file).is_file(), "{file} fehlt");
        }
        let check = std::process::Command::new(prepare_binary(&imported.id))
            .arg("--check")
            .arg("--output")
            .arg(resources_dir(&imported.id))
            .current_dir(&target)
            .output()
            .unwrap();
        println!("prepare --check ohne vorbereitete Dateien: {:?}", check.status.code());

        // Volle Vorbereitung wie beim ersten Start eines Profils mit diesem Build
        if std::env::var_os("LION_FULL_PREPARE").is_some() {
            let ready = super::super::prepare_build(false, Some(&imported.id))
                .await
                .expect("Vorbereitung");
            assert_eq!(ready.build_id, imported.id);
            println!("vorbereitet: {}", ready.resources.display());
        }

        std::fs::remove_dir_all(&target).unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Nur die .exe, sonst nichts daneben (wie bei \`import-build\` des Horizon-Launchers): sie
    /// spielt mit den Spieldateien des installierten Nightlys, ohne neue Vorbereitung.
    /// `cargo test --bin Lion-Launcher live_import_single_program -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "braucht einen installierten und vorbereiteten Horizon-Build"]
    async fn live_import_single_program() {
        let base = newest_base().expect("kein Nightly installiert");
        let dir = std::env::temp_dir().join("lion-horizon-import-single");
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join(client_file_name());
        std::fs::copy(client_binary(&base), &program).unwrap();
        // Etwas anderes als ein Spiel wird abgelehnt, ohne es zu starten
        let other = dir.join(program_name("horizon-prepare"));
        std::fs::copy(prepare_binary(&base), &other).unwrap();
        let refused = import(&other, true).await.unwrap_err();
        println!("horizon-prepare: {refused}");
        assert!(!refused.starts_with(UNSIGNED_BUILD));

        let imported = import(&program, true).await.unwrap();
        println!("importiert: {} ({}) auf {}", imported.name, imported.id, base);
        assert_eq!(base_of(&imported.id).as_deref(), Some(base.as_str()));
        assert_eq!(resources_dir(&imported.id), resources_dir(&base));
        assert!(client_api(&imported.id).await.unwrap().supports("--resources"));
        // Schon vorbereitet: der Start braucht keine neue Vorbereitung
        let ready = super::super::prepare_build(false, Some(&imported.id))
            .await
            .expect("Vorbereitung");
        assert_eq!(ready.resources, resources_dir(&base));
        println!("startbereit mit Ressourcen {}", ready.resources.display());

        // Wirklich starten wie Lion (Registrierung + Sitzung über stdin), dann wieder schließen
        if std::env::var_os("LION_START_GAME").is_some() {
            use std::io::Write as _;
            let game_dir = dir.join("game");
            std::fs::create_dir_all(game_dir.join("logs")).unwrap();
            super::super::leases::register(
                &launcher_home(),
                &client_binary(&imported.id),
                &ready.resources,
                &game_dir,
            )
            .unwrap();
            let mut child = std::process::Command::new(client_binary(&imported.id))
                .arg("--resources")
                .arg(&ready.resources)
                .arg("--game-dir")
                .arg(&game_dir)
                .arg("--home")
                .arg(&game_dir)
                .arg("--session-stdin")
                .current_dir(&game_dir)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(br#"{"name":"Test","uuid":"00000000000000000000000000000000","access_token":"x","user_type":"msa"}"#)
                .unwrap();
            tokio::time::sleep(Duration::from_secs(12)).await;
            let exited = child.try_wait().unwrap();
            child.kill().ok();
            let output = child.wait_with_output().unwrap();
            let log = std::fs::read_to_string(game_dir.join("logs").join("latest.log")).unwrap_or_default();
            println!("Spiel nach 12 s: {}", if exited.is_none() { "läuft" } else { "beendet" });
            println!("{}", log.lines().take(2).collect::<Vec<_>>().join("\n"));
            assert!(exited.is_none(), "{}", String::from_utf8_lossy(&output.stderr));
        }

        std::fs::remove_dir_all(build_dir(&imported.id)).unwrap();
        // Die Grundlage ist unverändert
        assert!(is_installed(&base) && client_binary(&base).is_file());
        std::fs::remove_dir_all(&dir).ok();
    }
}
