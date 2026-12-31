#![allow(dead_code)]

mod forge;
mod installer;
mod flite;
mod java_platform;
pub(crate) mod jvm_args;
pub mod nbt;
mod neoforge;
pub mod worlds;

use crate::config::defaults;
use crate::core::download::DownloadManager;
use crate::types::profile::Profile;
use anyhow::{bail, Result};
use java_platform::JavaArch;
pub use java_platform::path_java_usable;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use crate::utils::process::HideConsoleWindow;

const MOJANG_MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const RESOURCES_URL: &str = "https://resources.download.minecraft.net";

// ── Fortschritts-Kanal ───────────────────────────────────────────────────────
// Ermöglicht dem Backend, den Fortschritt an das Frontend zu melden ohne
// AppHandle durch die gesamte Aufrufkette durchreichen zu müssen.
// `launch_profile` setzt den Sender; MinecraftLauncher schreibt optional hinein.
//
// Format: (status_text: String, percent: u8)
type ProgressMsg = (String, u8);
static LAUNCH_PROGRESS_TX: std::sync::OnceLock<
    std::sync::Mutex<Option<std::sync::mpsc::SyncSender<ProgressMsg>>>,
> = std::sync::OnceLock::new();

fn launch_progress_tx(
) -> &'static std::sync::Mutex<Option<std::sync::mpsc::SyncSender<ProgressMsg>>> {
    LAUNCH_PROGRESS_TX.get_or_init(|| std::sync::Mutex::new(None))
}

/// Setzt den Fortschritts-Sender (wird von `launch_profile` aufgerufen).
pub fn set_launch_progress_sender(tx: std::sync::mpsc::SyncSender<ProgressMsg>) {
    if let Ok(mut guard) = launch_progress_tx().lock() {
        *guard = Some(tx);
    }
}

/// Entfernt den Fortschritts-Sender (nach dem Launch aufräumen).
pub fn clear_launch_progress_sender() {
    if let Ok(mut guard) = launch_progress_tx().lock() {
        *guard = None;
    }
}

/// Sendet eine Fortschrittsmeldung (fire-and-forget, ignoriert Fehler).
pub fn send_launch_progress(status: impl Into<String>, percent: u8) {
    if let Ok(guard) = launch_progress_tx().lock() {
        if let Some(tx) = guard.as_ref() {
            tx.try_send((status.into(), percent)).ok();
        }
    }
}
// ─────────────────────────────────────────────────────────────────────────────

/// Thread-sichere globale Variable für extra Launch-Argumente (Quick Play).
/// thread_local! funktioniert NICHT mit async/Tokio – nach einem .await kann der Task
/// auf einem anderen Thread fortgesetzt werden, wo die thread_local leer ist.
static EXTRA_LAUNCH_ARGS: std::sync::OnceLock<std::sync::Mutex<Vec<String>>> =
    std::sync::OnceLock::new();

fn extra_launch_args() -> &'static std::sync::Mutex<Vec<String>> {
    EXTRA_LAUNCH_ARGS.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

/// Setzt die Extra-Launch-Argumente (z.B. --quickPlaySingleplayer <world>).
fn set_extra_launch_args(args: Vec<String>) {
    if let Ok(mut guard) = extra_launch_args().lock() {
        *guard = args;
    }
}

/// Nimmt die Extra-Launch-Argumente heraus und leert den Puffer.
fn take_extra_launch_args() -> Vec<String> {
    extra_launch_args()
        .lock()
        .map(|mut guard| std::mem::take(&mut *guard))
        .unwrap_or_default()
}

/// Liest die Extra-Launch-Argumente (ohne sie zu leeren).
fn get_extra_launch_args() -> Vec<String> {
    extra_launch_args()
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}

/// Globaler Speicher für Launch-Warnungen (thread-sicher via Mutex)
static LAUNCH_WARNINGS: std::sync::OnceLock<std::sync::Mutex<Vec<String>>> =
    std::sync::OnceLock::new();

/// Eine laufende Minecraft-Instanz.
///
/// Wird zusätzlich in `running_instances.json` gespeichert, damit der Launcher nach einem
/// Neustart noch weiß, dass Minecraft läuft (das Spiel überlebt das Schließen des Launchers).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct RunningInstance {
    pid: u32,
    /// Startzeit des Prozesses (Sekunden seit Epoch, laut OS). Schützt davor, dass eine
    /// inzwischen wiederverwendete PID fälschlich als "Minecraft läuft noch" erkannt wird.
    #[serde(default)]
    start_time: u64,
    /// `true` = Prozess stammt aus einer früheren Launcher-Sitzung. Für solche Prozesse gibt
    /// es keinen Warte-Thread, ihr Ende wird per Prozessabfrage erkannt.
    #[serde(skip)]
    adopted: bool,
}

/// Globale Map: Profile-ID → laufende Minecraft-Instanz
static RUNNING_PROCESSES: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<String, RunningInstance>>,
> = std::sync::OnceLock::new();

fn running_instances_file() -> PathBuf {
    defaults::launcher_dir().join("running_instances.json")
}

fn running_processes(
) -> &'static std::sync::Mutex<std::collections::HashMap<String, RunningInstance>> {
    RUNNING_PROCESSES.get_or_init(|| std::sync::Mutex::new(load_persisted_running_instances()))
}

/// Liest Startzeit und Namen eines Prozesses. `None` = Prozess existiert nicht (mehr).
fn query_process(pid: u32) -> Option<(u64, String)> {
    use sysinfo::{Pid, ProcessRefreshKind, System};
    let mut sys = System::new();
    let pid = Pid::from_u32(pid);
    if !sys.refresh_process_specifics(pid, ProcessRefreshKind::new()) {
        return None;
    }
    sys.process(pid)
        .map(|p| (p.start_time(), p.name().to_string()))
}

/// Unter Windows bleibt ein beendeter Prozess abfragbar, solange irgendein anderes Programm
/// (z.B. Discord, Virenscanner) noch ein Handle darauf hält – sysinfo meldet ihn dann weiter
/// als vorhanden. Daher zusätzlich den Exit-Code prüfen.
#[cfg(windows)]
fn process_has_exited(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: Handle wird nur innerhalb dieses Blocks benutzt und immer geschlossen.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            // Nicht (mehr) vorhanden oder kein Zugriff → Entscheidung über sysinfo
            return false;
        }
        let mut exit_code: u32 = 0;
        let queried = GetExitCodeProcess(handle, &mut exit_code) != 0;
        CloseHandle(handle);
        queried && exit_code != STILL_ACTIVE as u32
    }
}

#[cfg(not(windows))]
fn process_has_exited(_pid: u32) -> bool {
    false
}

/// Prüft, ob die gespeicherte Instanz noch derselbe laufende Prozess ist.
fn instance_is_alive(instance: &RunningInstance) -> bool {
    if process_has_exited(instance.pid) {
        return false;
    }
    match query_process(instance.pid) {
        None => false,
        Some((start_time, name)) => {
            if instance.start_time > 0 && start_time > 0 {
                // Kleine Toleranz für Rundungen der OS-Startzeit
                start_time.abs_diff(instance.start_time) <= 2
            } else {
                name.to_lowercase().contains("java")
            }
        }
    }
}

/// Lädt beim ersten Zugriff die Instanzen der letzten Sitzung und behält nur die,
/// deren Prozess noch läuft.
fn load_persisted_running_instances() -> std::collections::HashMap<String, RunningInstance> {
    let stored: std::collections::HashMap<String, RunningInstance> =
        std::fs::read_to_string(running_instances_file())
            .ok()
            .and_then(|content| serde_json::from_str(&content).ok())
            .unwrap_or_default();

    let alive: std::collections::HashMap<String, RunningInstance> = stored
        .into_iter()
        .filter(|(_, instance)| instance_is_alive(instance))
        .map(|(profile_id, mut instance)| {
            instance.adopted = true;
            tracing::info!(
                "Minecraft for profile {} is still running (PID {}) – adopting instance",
                profile_id,
                instance.pid
            );
            (profile_id, instance)
        })
        .collect();

    persist_running_instances(&alive);
    alive
}

fn persist_running_instances(map: &std::collections::HashMap<String, RunningInstance>) {
    let path = running_instances_file();
    if map.is_empty() {
        std::fs::remove_file(&path).ok();
        return;
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    match serde_json::to_string_pretty(map) {
        Ok(content) => {
            if let Err(e) = std::fs::write(&path, content) {
                tracing::warn!("Failed to persist running instances: {}", e);
            }
        }
        Err(e) => tracing::warn!("Failed to serialize running instances: {}", e),
    }
}

/// Registriert eine laufende Minecraft-Instanz.
pub fn register_running_process(profile_id: &str, pid: u32) {
    let start_time = query_process(pid).map(|(t, _)| t).unwrap_or(0);
    if let Ok(mut map) = running_processes().lock() {
        map.insert(
            profile_id.to_string(),
            RunningInstance {
                pid,
                start_time,
                adopted: false,
            },
        );
        persist_running_instances(&map);
    }
}

/// Entfernt eine beendete Minecraft-Instanz aus der globalen Map.
pub fn unregister_running_process(profile_id: &str) {
    if let Ok(mut map) = running_processes().lock() {
        if map.remove(profile_id).is_some() {
            persist_running_instances(&map);
        }
    }
}

/// Gibt alle aktuell laufenden Profil-IDs zurück.
///
/// Übernommene Instanzen (aus einer früheren Launcher-Sitzung) haben keinen Warte-Thread,
/// daher wird hier geprüft, ob ihr Prozess noch läuft.
pub fn get_running_profile_ids() -> Vec<String> {
    let Ok(mut map) = running_processes().lock() else {
        return Vec::new();
    };

    let before = map.len();
    map.retain(|_, instance| !instance.adopted || instance_is_alive(instance));
    if map.len() != before {
        persist_running_instances(&map);
    }

    map.keys().cloned().collect()
}

/// Laufende Instanzen mit der Startzeit ihres Prozesses (Sekunden seit Epoch, 0 = unbekannt).
pub fn running_instances() -> Vec<(String, u64)> {
    // Bereinigt beendete übernommene Instanzen
    let ids = get_running_profile_ids();
    let Ok(map) = running_processes().lock() else {
        return Vec::new();
    };
    ids.into_iter()
        .map(|id| {
            let start = map.get(&id).map_or(0, |instance| instance.start_time);
            (id, start)
        })
        .collect()
}

/// Beendet die laufende Minecraft-Instanz eines Profils.
pub fn kill_running_process(profile_id: &str) -> bool {
    let pid = {
        running_processes()
            .lock()
            .ok()
            .and_then(|m| m.get(profile_id).map(|instance| instance.pid))
    };
    if let Some(pid) = pid {
        tracing::info!(
            "Killing Minecraft process PID {} for profile {}",
            pid,
            profile_id
        );
        #[cfg(unix)]
        {
            unsafe {
                libc::kill(pid as libc::pid_t, libc::SIGTERM);
            }
        }
        #[cfg(windows)]
        {
            std::process::Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/F"])
                .hide_console_window()
                .spawn()
                .ok();
        }
        unregister_running_process(profile_id);
        true
    } else {
        false
    }
}

fn launch_warnings() -> &'static std::sync::Mutex<Vec<String>> {
    LAUNCH_WARNINGS.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

/// Fügt eine Launch-Warnung hinzu, die nach dem Start dem User angezeigt wird.
pub fn add_launch_warning(msg: impl Into<String>) {
    if let Ok(mut w) = launch_warnings().lock() {
        w.push(msg.into());
    }
}

/// Nimmt alle akkumulierten Warnungen heraus und leert den Puffer.
pub fn take_launch_warnings() -> Vec<String> {
    launch_warnings()
        .lock()
        .map(|mut w| std::mem::take(&mut *w))
        .unwrap_or_default()
}

/// Ensures a Java runtime with at least `required_major` is available.
/// Reuses the same resolver/downloader as the game launcher pipeline.
pub async fn ensure_java_runtime(required_major: u32, max_major: Option<u32>) -> Result<String, String> {
    let launcher = MinecraftLauncher::new().map_err(|e| e.to_string())?;
    launcher
        .ensure_java_installed(required_major, max_major, JavaArch::Native)
        .await
        .map_err(|e| e.to_string())
}

/// Returns the major version of the provided Java binary, or 0 on failure.
pub async fn detect_java_runtime_major(java_bin: &str) -> u32 {
    MinecraftLauncher::java_major_version(java_bin).await
}

pub struct MinecraftLauncher {
    download_manager: DownloadManager,
}

#[derive(Debug, serde::Deserialize)]
struct VersionManifest {
    #[serde(default)]
    latest: Option<LatestVersions>,
    versions: Vec<VersionEntry>,
}

#[derive(Debug, serde::Deserialize)]
struct LatestVersions {
    release: String,
}

#[derive(Debug, serde::Deserialize)]
struct VersionEntry {
    id: String,
    url: String,
    #[serde(default)]
    sha1: Option<String>,
}

/// Die Original-Dateien einer Minecraft-Version im Layout des offiziellen Launchers.
pub struct VanillaFiles {
    pub version_json: PathBuf,
    pub client_jar: PathBuf,
    pub libraries_dir: PathBuf,
    pub assets_dir: PathBuf,
    /// Download des Server-JARs aus der Version-JSON: (URL, SHA-1)
    pub server_jar: Option<(String, String)>,
}

#[derive(Debug, serde::Deserialize)]
#[allow(non_snake_case)]
struct VersionInfo {
    id: String,
    mainClass: String,
    libraries: Vec<Library>,
    downloads: GameDownloads,
    assetIndex: AssetIndexInfo,
    javaVersion: Option<JavaVersionInfo>,
}

impl VersionInfo {
    fn library_names(&self) -> impl Iterator<Item = &str> {
        self.libraries.iter().map(|lib| lib.name.as_str())
    }

    /// Java-Architektur, zu der die nativen Bibliotheken dieser Version passen.
    fn java_arch(&self) -> JavaArch {
        java_platform::java_arch_for(self.library_names())
    }

    /// Zusätzliche JVM-Argumente, die diese Version auf diesem System braucht.
    fn platform_jvm_args(&self) -> Vec<String> {
        java_platform::jvm_args_for(std::env::consts::OS, self.library_names())
    }
}

#[derive(Debug, serde::Deserialize)]
#[allow(non_snake_case)]
struct JavaVersionInfo {
    majorVersion: u32,
}

#[derive(Debug, serde::Deserialize)]
struct Library {
    name: String,
    downloads: Option<LibraryDownloads>,
    rules: Option<Vec<Rule>>,
    natives: Option<std::collections::HashMap<String, String>>,
}

#[derive(Debug, serde::Deserialize)]
struct LibraryDownloads {
    artifact: Option<Artifact>,
    classifiers: Option<std::collections::HashMap<String, Artifact>>,
}

#[derive(Debug, serde::Deserialize)]
struct Artifact {
    path: String,
    sha1: String,
    url: String,
}

#[derive(Debug, serde::Deserialize)]
struct Rule {
    action: String,
    os: Option<OsRule>,
}

#[derive(Debug, serde::Deserialize)]
struct OsRule {
    name: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
struct GameDownloads {
    client: DownloadInfo,
}

#[derive(Debug, serde::Deserialize)]
struct DownloadInfo {
    sha1: String,
    url: String,
}

#[derive(Debug, serde::Deserialize)]
struct AssetIndexInfo {
    id: String,
    sha1: String,
    url: String,
}

#[derive(Debug, serde::Deserialize)]
struct AssetIndex {
    objects: std::collections::HashMap<String, AssetObject>,
}

#[derive(Debug, serde::Deserialize)]
struct AssetObject {
    hash: String,
}

/// Ergebnis einer NeoForge/Forge-Installation
struct ForgeInstallResult {
    /// Main-Class zum Starten
    main_class: String,
    /// Classpath-Einträge (normale JARs)
    classpath: Vec<String>,
    /// Modulpfad-Einträge (für Java Module System)
    module_path: Vec<String>,
    /// JVM-Argumente (--add-opens, etc.)
    jvm_args: Vec<String>,
    /// Game-Argumente (--fml.*, etc.)
    game_args: Vec<String>,
    /// SRG-JAR Pfad (für NeoForge --gameJar)
    srg_jar_path: Option<String>,
}

/// Konvertiert Maven-Koordinaten zu Dateipfad
fn maven_to_path(maven: &str) -> String {
    // Format: group:artifact:version -> group/artifact/version/artifact-version.jar
    let parts: Vec<&str> = maven.split(':').collect();
    if parts.len() >= 3 {
        let group = parts[0].replace('.', "/");
        let artifact = parts[1];
        let version = parts[2];
        format!(
            "{}/{}/{}/{}-{}.jar",
            group, artifact, version, artifact, version
        )
    } else {
        maven.to_string()
    }
}

fn classpath_separator() -> &'static str {
    if cfg!(windows) {
        ";"
    } else {
        ":"
    }
}

/// JVM-Flags für einen Client-Start: Standard-Flags, GC-Wahl und `Profile::java_args`.
///
/// Fragt Java-Version, Kerne und RAM ab, plant die Startversuche
/// ([`jvm_args::plan_jvm_flags`]) und prüft jeden Versuch per Trockenlauf
/// `java <flags> -version`. Scheitern alle, bleiben die bisherigen Standard-Flags.
/// Die Regeln selbst stehen in [`jvm_args`].
///
/// `java_bin` muss `java` sein (nicht `javaw`), damit stderr lesbar ist.
pub(super) async fn client_jvm_flags(
    profile: &Profile,
    java_bin: &str,
    required_java: u32,
    memory_mb: u32,
) -> Vec<String> {
    let env = client_launch_env(java_bin, required_java, memory_mb).await;
    let plan = jvm_args::plan_jvm_flags(&env, profile.java_args.as_deref());

    let mut outcomes = Vec::new();
    let resolved = loop {
        match jvm_args::next_step(&plan, &outcomes) {
            jvm_args::Step::DryRun(args) => {
                tracing::info!("Java-Trockenlauf: {} {}", java_bin, args.join(" "));
                let outcome = dry_run_java(java_bin, args, &profile.game_dir).await;
                tracing::info!("Java-Trockenlauf-Ergebnis: {:?}", outcome);
                outcomes.push(outcome);
            }
            jvm_args::Step::Done(resolved) => break resolved,
        }
    };

    for warning in &resolved.warnings {
        tracing::warn!("{}", warning);
        add_launch_warning(warning.clone());
    }
    tracing::info!("GC: {}", resolved.gc_label);
    tracing::info!("JVM-Flags: {}", resolved.flags.join(" "));
    resolved.flags
}

/// Fakten für die GC-Wahl: echte Java-Version, physische Kerne, System-RAM.
/// Was sich nicht ermitteln lässt, bleibt `None` (→ kein Auto-ZGC).
async fn client_launch_env(java_bin: &str, required_java: u32, memory_mb: u32) -> jvm_args::LaunchEnv {
    let actual_java = MinecraftLauncher::java_major_version(java_bin).await;
    let (physical_cores, total_ram_mb) = tokio::task::spawn_blocking(|| {
        let mut sys = sysinfo::System::new();
        sys.refresh_memory();
        let total_mb = sys.total_memory() / 1024 / 1024;
        // Nur physische Kerne; kein Rückfall auf logische Threads.
        (sys.physical_core_count(), (total_mb > 0).then_some(total_mb))
    })
    .await
    .unwrap_or((None, None));

    jvm_args::LaunchEnv {
        os: std::env::consts::OS, // "linux", "windows", "macos"
        required_java,
        actual_java: (actual_java > 0).then_some(actual_java),
        memory_mb,
        physical_cores,
        total_ram_mb,
    }
}

/// Startet `java <args>` mit Zeitlimit und liefert nur das Ergebnis.
/// Die Entscheidung, was daraus folgt, trifft [`jvm_args::resolve_jvm_flags`].
async fn dry_run_java(java_bin: &str, args: &[String], cwd: &Path) -> jvm_args::DryRunOutcome {
    use jvm_args::DryRunOutcome;

    let mut cmd = tokio::process::Command::new(java_bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .hide_console_window();
    // Gleiches Arbeitsverzeichnis wie beim echten Start (relative Pfade in -javaagent usw.)
    if cwd.is_dir() {
        cmd.current_dir(cwd);
    }

    let child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            return DryRunOutcome::Failed {
                exit_code: None,
                stderr: format!("Java konnte nicht gestartet werden: {e}"),
            }
        }
    };

    // Bei Timeout wird `child` mit dem Future verworfen und dank kill_on_drop beendet.
    match tokio::time::timeout(jvm_args::DRY_RUN_TIMEOUT, child.wait_with_output()).await {
        Err(_) => DryRunOutcome::TimedOut,
        Ok(Err(e)) => DryRunOutcome::Failed {
            exit_code: None,
            stderr: e.to_string(),
        },
        Ok(Ok(output)) if output.status.success() => DryRunOutcome::Passed,
        Ok(Ok(output)) => DryRunOutcome::Failed {
            exit_code: output.status.code(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        },
    }
}

fn split_classpath_entries(classpath: &str) -> Vec<String> {
    std::env::split_paths(std::ffi::OsStr::new(classpath))
        .map(|p| p.to_string_lossy().to_string())
        .collect()
}

fn join_classpath_entries<T: AsRef<str>>(entries: impl IntoIterator<Item = T>) -> String {
    entries
        .into_iter()
        .map(|entry| entry.as_ref().to_string())
        .collect::<Vec<_>>()
        .join(classpath_separator())
}

/// Sprachausgabe (flite) unter Linux schon beim Launcher-Start im Hintergrund vorbereiten.
pub fn prefetch_narrator() {
    flite::prefetch();
}

impl MinecraftLauncher {
    pub fn new() -> Result<Self> {
        Ok(Self {
            download_manager: DownloadManager::new()?,
        })
    }

    /// Startet Minecraft mit zusätzlichen Argumenten (z.B. für Quick Play)
    pub async fn launch_with_extra_args(
        &self,
        profile: &Profile,
        username: &str,
        uuid: &str,
        access_token: Option<&str>,
        extra_args: Vec<String>,
    ) -> Result<()> {
        tracing::info!("Launching with extra args: {:?}", extra_args);

        // Setze extra args in thread-sicherer statischer Variable (Mutex)
        set_extra_launch_args(extra_args);

        let result = self.launch(profile, username, uuid, access_token).await;

        // Clear extra args nach dem Launch
        take_extra_launch_args();

        result.map(|_| ())
    }

    /// Startet Minecraft und gibt Warnungen zurück (z.B. Quilt-Fallback-Info).
    pub async fn launch(
        &self,
        profile: &Profile,
        username: &str,
        uuid: &str,
        access_token: Option<&str>,
    ) -> Result<Vec<String>> {
        // Warnungs-Puffer leeren (Überrest aus vorherigem Start)
        take_launch_warnings();

        // Horizon ist kein Java-Minecraft: eigener Start über die Launch-API
        if profile.loader.loader == crate::types::version::ModLoader::Horizon {
            crate::core::horizon::launch(profile, username, uuid, access_token, get_extra_launch_args())
                .await
                .map_err(|e| anyhow::anyhow!(e))?;
            return Ok(take_launch_warnings());
        }

        let version = &profile.minecraft_version;
        let game_dir = Path::new(&profile.game_dir);
        let loader = &profile.loader.loader;

        // LionCraft-Server in die Serverliste (falls in den Einstellungen aktiv)
        crate::gui::lioncraft::ensure_in_game_dir(game_dir).await;

        tracing::info!(
            "Preparing Minecraft {} with {:?} for {} (UUID: {})",
            version,
            loader,
            username,
            uuid
        );
        send_launch_progress("Lade Version-Info...", 5);

        // Version-Info laden
        let version_info = self.get_version_info(version).await?;

        // Verzeichnisse
        let versions_dir = defaults::versions_dir();
        let libraries_dir = defaults::libraries_dir();
        let assets_dir = defaults::assets_dir();
        let natives_dir = game_dir.join("natives");

        tokio::fs::create_dir_all(&versions_dir).await?;
        tokio::fs::create_dir_all(&libraries_dir).await?;
        tokio::fs::create_dir_all(&assets_dir).await?;
        // IMMER leeren: verhindert LWJGL-Versionskonflikte wenn MC-Version gewechselt wird.
        if natives_dir.exists() {
            tokio::fs::remove_dir_all(&natives_dir).await.ok();
        }
        tokio::fs::create_dir_all(&natives_dir).await?;
        tokio::fs::create_dir_all(game_dir).await?;

        // Client-JAR
        let client_jar = versions_dir.join(format!("{}/{}.jar", version, version));
        if !client_jar.exists() {
            tracing::info!("Downloading client...");
            send_launch_progress("Lade Minecraft Client-JAR...", 15);
            tokio::fs::create_dir_all(client_jar.parent().unwrap()).await?;
            self.download_manager
                .download_with_hash(
                    &version_info.downloads.client.url,
                    &client_jar,
                    Some(&version_info.downloads.client.sha1),
                )
                .await?;
        }

        // Libraries (Vanilla)
        tracing::info!("Checking libraries...");
        send_launch_progress("Lade Libraries...", 30);
        let classpath = self
            .download_libraries(&version_info, &libraries_dir, &natives_dir)
            .await?;

        // Assets
        tracing::info!("Checking assets...");
        send_launch_progress(
            "Lade Assets (Sounds, Texturen)... Das kann beim ersten Mal 1-2 Min. dauern.",
            50,
        );
        self.download_assets(&version_info.assetIndex, &assets_dir)
            .await?;

        // NeoForge/Forge verwendet einen speziellen Launch-Mechanismus
        if matches!(loader, crate::types::version::ModLoader::NeoForge) {
            send_launch_progress("Installiere NeoForge...", 70);
            self.launch_neoforge_new(
                profile,
                &version_info,
                &classpath,
                &libraries_dir,
                &versions_dir,
                &assets_dir,
                &natives_dir,
                game_dir,
                username,
                uuid,
                access_token,
            )
            .await?;
            send_launch_progress("Minecraft gestartet!", 100);
            return Ok(take_launch_warnings());
        }

        if matches!(loader, crate::types::version::ModLoader::Forge) {
            send_launch_progress("Installiere Forge...", 70);
            self.launch_neoforge_or_forge(
                profile,
                &version_info,
                &client_jar,
                &classpath,
                &libraries_dir,
                &assets_dir,
                &natives_dir,
                game_dir,
                username,
                uuid,
                access_token,
            )
            .await?;
            send_launch_progress("Minecraft gestartet!", 100);
            return Ok(take_launch_warnings());
        }

        // Mod-Loader-spezifische Konfiguration für Fabric/Quilt/Vanilla
        let (main_class, final_classpath) =
            match loader {
                crate::types::version::ModLoader::Fabric => {
                    tracing::info!("Installing Fabric loader...");
                    send_launch_progress("Installiere Fabric Loader...", 70);
                    let (fabric_classpath, fabric_main_class) =
                        self.install_fabric(version, &libraries_dir).await?;

                    let mut cp_entries = split_classpath_entries(&fabric_classpath);
                    cp_entries.extend(split_classpath_entries(&classpath).into_iter().filter(
                        |path| {
                            !path.contains("/org/ow2/asm/") && !path.contains("\\org\\ow2\\asm\\")
                        },
                    ));
                    cp_entries.push(client_jar.display().to_string());
                    let cp = join_classpath_entries(cp_entries);
                    (fabric_main_class, cp)
                }
                crate::types::version::ModLoader::Quilt => {
                    tracing::info!("Installing Quilt loader...");
                    let (quilt_classpath, quilt_main_class) =
                        self.install_quilt(version, &libraries_dir).await?;

                    let mut cp_entries = split_classpath_entries(&quilt_classpath);
                    cp_entries.extend(split_classpath_entries(&classpath).into_iter().filter(
                        |path| {
                            !path.contains("/org/ow2/asm/") && !path.contains("\\org\\ow2\\asm\\")
                        },
                    ));
                    cp_entries.push(client_jar.display().to_string());
                    let cp = join_classpath_entries(cp_entries);
                    (quilt_main_class, cp)
                }
                crate::types::version::ModLoader::Vanilla => {
                    let mut cp_entries = split_classpath_entries(&classpath);
                    cp_entries.push(client_jar.display().to_string());
                    let cp = join_classpath_entries(cp_entries);
                    (version_info.mainClass.clone(), cp)
                }
                _ => unreachable!(),
            };

        // Standard-Launch für Fabric/Quilt/Vanilla
        send_launch_progress("Starte Minecraft...", 90);
        self.launch_standard(
            profile,
            &main_class,
            &final_classpath,
            &client_jar,
            &assets_dir,
            &natives_dir,
            game_dir,
            &version_info,
            username,
            uuid,
            access_token,
        )
        .await?;
        send_launch_progress("Minecraft gestartet!", 100);

        Ok(take_launch_warnings())
    }

    /// Lädt alle benötigten Dateien für ein Profil herunter, startet Minecraft aber NICHT.
    pub async fn prepare_profile(&self, profile: &Profile) -> Result<Vec<String>> {
        take_launch_warnings();

        if profile.loader.loader == crate::types::version::ModLoader::Horizon {
            crate::core::horizon::prepare(profile)
                .await
                .map_err(|e| anyhow::anyhow!(e))?;
            send_launch_progress("Download abgeschlossen - bereit zum Start.", 100);
            return Ok(take_launch_warnings());
        }

        let version = &profile.minecraft_version;
        let game_dir = Path::new(&profile.game_dir);
        let loader = &profile.loader.loader;

        tracing::info!(
            "Preparing download-only profile {} with {:?}",
            version,
            loader
        );
        send_launch_progress("Lade Version-Info...", 5);

        let version_info = self.get_version_info(version).await?;

        let versions_dir = defaults::versions_dir();
        let libraries_dir = defaults::libraries_dir();
        let assets_dir = defaults::assets_dir();
        let natives_dir = game_dir.join("natives");

        tokio::fs::create_dir_all(&versions_dir).await?;
        tokio::fs::create_dir_all(&libraries_dir).await?;
        tokio::fs::create_dir_all(&assets_dir).await?;
        tokio::fs::create_dir_all(&natives_dir).await?;
        tokio::fs::create_dir_all(game_dir).await?;

        // Profil-Ordner früh anlegen, damit der Nutzer direkt eine vollständige Struktur hat.
        tokio::fs::create_dir_all(game_dir.join("mods")).await.ok();
        tokio::fs::create_dir_all(game_dir.join("config")).await.ok();
        tokio::fs::create_dir_all(game_dir.join("logs")).await.ok();
        tokio::fs::create_dir_all(game_dir.join("saves")).await.ok();
        tokio::fs::create_dir_all(game_dir.join("resourcepacks"))
            .await
            .ok();
        tokio::fs::create_dir_all(game_dir.join("shaderpacks"))
            .await
            .ok();

        let client_jar = versions_dir.join(format!("{}/{}.jar", version, version));
        if !client_jar.exists() {
            send_launch_progress("Lade Minecraft Client-JAR...", 15);
            tokio::fs::create_dir_all(client_jar.parent().unwrap()).await?;
            self.download_manager
                .download_with_hash(
                    &version_info.downloads.client.url,
                    &client_jar,
                    Some(&version_info.downloads.client.sha1),
                )
                .await?;
        }

        send_launch_progress("Lade Libraries...", 35);
        let vanilla_classpath = self
            .download_libraries(&version_info, &libraries_dir, &natives_dir)
            .await?;

        send_launch_progress(
            "Lade Assets (Sounds, Texturen)... Das kann beim ersten Mal 1-2 Min. dauern.",
            55,
        );
        self.download_assets(&version_info.assetIndex, &assets_dir)
            .await?;

        match loader {
            crate::types::version::ModLoader::Fabric => {
                send_launch_progress("Installiere Fabric Loader...", 75);
                let _ = self.install_fabric(version, &libraries_dir).await?;
            }
            crate::types::version::ModLoader::Quilt => {
                send_launch_progress("Installiere Quilt Loader...", 75);
                let _ = self.install_quilt(version, &libraries_dir).await?;
            }
            crate::types::version::ModLoader::Forge => {
                send_launch_progress("Installiere Forge...", 75);
                let loader_version =
                    if profile.loader.version == "latest" || profile.loader.version.is_empty() {
                        self.resolve_latest_forge_version(version).await?
                    } else {
                        profile.loader.version.clone()
                    };
                let required_java = version_info
                    .javaVersion
                    .as_ref()
                    .map(|j| j.majorVersion)
                    .unwrap_or(8);
                let max_java: Option<u32> = if required_java <= 8 { Some(8) } else { None };
                let java_path = self
                    .ensure_java_installed(required_java, max_java, version_info.java_arch())
                    .await?;

                let forge_installer = forge::ForgeInstaller::new(self.download_manager.clone());
                let _ = forge_installer
                    .install_forge_complete(
                        version,
                        &loader_version,
                        &libraries_dir,
                        &client_jar,
                        Some(&java_path),
                    )
                    .await?;
            }
            crate::types::version::ModLoader::NeoForge => {
                send_launch_progress("Installiere NeoForge...", 75);
                let required_java = version_info
                    .javaVersion
                    .as_ref()
                    .map(|j| j.majorVersion)
                    .unwrap_or(21)
                    .max(21);
                let java_path = self
                    .ensure_java_installed(required_java, None, version_info.java_arch())
                    .await?;
                let loader_version = if profile.loader.version.is_empty() {
                    "latest"
                } else {
                    &profile.loader.version
                };
                let _ = neoforge::install_neoforge(
                    version,
                    loader_version,
                    &libraries_dir,
                    &versions_dir,
                    &java_path,
                    &vanilla_classpath,
                )
                .await?;
            }
            crate::types::version::ModLoader::Vanilla
            | crate::types::version::ModLoader::Horizon => {
                // Keine zusätzlichen Loader-Dateien notwendig.
            }
        }

        send_launch_progress("Download abgeschlossen - bereit zum Start.", 100);
        Ok(take_launch_warnings())
    }

    /// Launch für NeoForge mit der neuen neoforge.rs Implementation
    #[allow(clippy::too_many_arguments)]
    async fn launch_neoforge_new(
        &self,
        profile: &Profile,
        version_info: &VersionInfo,
        vanilla_classpath: &str,
        libraries_dir: &Path,
        versions_dir: &Path,
        assets_dir: &Path,
        natives_dir: &Path,
        game_dir: &Path,
        username: &str,
        uuid: &str,
        access_token: Option<&str>,
    ) -> Result<()> {
        let version = &profile.minecraft_version;
        let loader_version = if profile.loader.version.is_empty() {
            "latest"
        } else {
            &profile.loader.version
        };

        tracing::info!(
            "🚀 Launching NeoForge {} for Minecraft {}",
            loader_version,
            version
        );

        // Wichtige Verzeichnisse sicherstellen
        tokio::fs::create_dir_all(game_dir.join("mods")).await.ok();
        tokio::fs::create_dir_all(game_dir.join("config"))
            .await
            .ok();
        tokio::fs::create_dir_all(game_dir.join("logs")).await.ok();
        tokio::fs::create_dir_all(game_dir.join("saves")).await.ok();
        tokio::fs::create_dir_all(game_dir.join("resourcepacks"))
            .await
            .ok();
        tracing::info!(
            "mods/ dir: {:?} ({} files)",
            game_dir.join("mods"),
            std::fs::read_dir(game_dir.join("mods"))
                .map(|d| d.count())
                .unwrap_or(0)
        );

        // Finde Java – verwende die von Mojang angegebene Mindestversion (mindestens 21 für NeoForge)
        let required_java = version_info
            .javaVersion
            .as_ref()
            .map(|j| j.majorVersion)
            .unwrap_or(21)
            .max(21);
        tracing::info!("Required Java version: {}", required_java);
        let java_path = self
            .ensure_java_installed(required_java, None, version_info.java_arch())
            .await?;

        // Installiere NeoForge (mit Vanilla-Libraries)
        let installation = neoforge::install_neoforge(
            version,
            loader_version,
            libraries_dir,
            versions_dir,
            &java_path,
            vanilla_classpath,
        )
        .await?;

        // Baue das Launch-Command
        let memory_mb = profile.memory_mb.unwrap_or(4096);
        let token = access_token.unwrap_or("0");

        let mut jvm_flags = client_jvm_flags(profile, &java_path, required_java, memory_mb).await;
        jvm_flags.extend(version_info.platform_jvm_args());
        let mut cmd = neoforge::build_launch_command(
            &installation,
            &java_path,
            &jvm_flags,
            game_dir,
            assets_dir,
            natives_dir,
            libraries_dir,
            username,
            uuid,
            token,
            version,
            &version_info.assetIndex.id,
        );

        // Display-Umgebungsvariablen weitergeben (verhindert GBM/EGL-Fallback → SIGABRT)
        #[cfg(target_os = "linux")]
        {
            if let Ok(display) = std::env::var("DISPLAY") {
                cmd.env("DISPLAY", display);
            }
            if let Ok(wd) = std::env::var("WAYLAND_DISPLAY") {
                cmd.env("WAYLAND_DISPLAY", wd);
            }
            if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR") {
                cmd.env("XDG_RUNTIME_DIR", xdg);
            }
            cmd.env("_JAVA_AWT_WM_NONREPARENTING", "1");

            // Sprachausgabe (Erzähler): flite vom System oder vom Launcher bereitgestellt
            if let Some(dir) = flite::ensure().await {
                cmd.env("LD_LIBRARY_PATH", flite::library_path_env(&dir));
            }
        }

        // Extra-Args (Quick Play) — fehlte hier komplett!
        let extra_args = get_extra_launch_args();
        if !extra_args.is_empty() {
            tracing::info!("Appending Quick Play args to NeoForge: {:?}", extra_args);
            for arg in &extra_args {
                cmd.arg(arg);
            }
        }

        // options.txt: fullscreen=false setzen
        Self::patch_game_options(game_dir).await;

        tracing::info!("✅ Starting NeoForge...");
        let mut cmd = crate::core::sandbox::protect(cmd, game_dir).await;

        // Starte das Spiel
        let mut child = cmd.spawn()?;
        let pid = crate::core::sandbox::game_pid(child.id()).await;
        tracing::info!("🎮 Minecraft started with PID: {}", pid);

        // PID in globalem Zustand registrieren
        let profile_id_owned = profile.id.clone();
        register_running_process(&profile.id, pid);

        // Warte auf das Spiel im Hintergrund
        tokio::spawn(async move {
            match child.wait() {
                Ok(status) => {
                    if status.success() {
                        tracing::info!("✅ Minecraft (PID {}) exited successfully", pid);
                    } else {
                        tracing::warn!(
                            "⚠️  Minecraft (PID {}) exited with status: {}",
                            pid,
                            status
                        );
                    }
                }
                Err(e) => tracing::error!("❌ Error waiting for Minecraft: {}", e),
            }
            unregister_running_process(&profile_id_owned);
        });

        Ok(())
    }

    /// Launch für Forge mit korrektem Modulpfad.
    /// Verwendet die version.json aus dem Forge-Installer als einzige Quelle der Wahrheit.
    /// Alle JVM/Game-Args werden 1:1 übernommen und Platzhalter korrekt ersetzt.
    /// Launch für Forge (modern + legacy).
    ///
    /// Für Forge 1.13+ mit ForgeBootstrap:
    /// ┌──────────────────────────────────────────────────────────────────────┐
    /// │  java                                                                │
    /// │    -Xmx... -Xms... -Djava.library.path=...                          │
    /// │    [JVM-args aus version.json]                                       │
    /// │    -cp bootstrap.jar:bootstrap-api.jar                               │
    /// │    net.minecraftforge.bootstrap.ForgeBootstrap                       │
    /// │    --module-path [alle anderen Forge-JARs]                           │
    /// │    --add-modules ALL-MODULE-PATH                                     │
    /// │    [game-args]                                                       │
    /// └──────────────────────────────────────────────────────────────────────┘
    ///
    /// ForgeBootstrap.main() baut dann INTERN den richtigen Java-Modul-Kontext auf.
    /// NICHT via `-m net.minecraftforge.bootstrap/...` starten!
    #[allow(clippy::too_many_arguments)]
    async fn launch_neoforge_or_forge(
        &self,
        profile: &Profile,
        version_info: &VersionInfo,
        client_jar: &Path,
        vanilla_classpath: &str,
        libraries_dir: &Path,
        assets_dir: &Path,
        natives_dir: &Path,
        game_dir: &Path,
        username: &str,
        uuid: &str,
        access_token: Option<&str>,
    ) -> Result<()> {
        let version = &profile.minecraft_version;

        tracing::info!("=== Forge Launch ===");

        // Loader-Version auflösen
        let loader_version =
            if profile.loader.version == "latest" || profile.loader.version.is_empty() {
                self.resolve_latest_forge_version(version).await?
            } else {
                profile.loader.version.clone()
            };

        tracing::info!("Using Forge version: {}", loader_version);

        // KRITISCH: mods/-Verzeichnis sicherstellen.
        // Forge sucht Mods ausschließlich in ${gameDir}/mods/.
        // Ohne dieses Verzeichnis lädt Forge KEINE Mods – auch wenn die JARs im Cache sind.
        let mods_dir = game_dir.join("mods");
        tokio::fs::create_dir_all(&mods_dir).await?;
        tracing::info!(
            "Mods directory: {:?} ({} files)",
            mods_dir,
            std::fs::read_dir(&mods_dir).map(|d| d.count()).unwrap_or(0)
        );

        // Weitere wichtige Forge-Verzeichnisse sicherstellen
        tokio::fs::create_dir_all(game_dir.join("config"))
            .await
            .ok();
        tokio::fs::create_dir_all(game_dir.join("logs")).await.ok();
        tokio::fs::create_dir_all(game_dir.join("saves")).await.ok();
        tokio::fs::create_dir_all(game_dir.join("resourcepacks"))
            .await
            .ok();
        tokio::fs::create_dir_all(game_dir.join("shaderpacks"))
            .await
            .ok();

        tracing::info!("Final Forge version: {}", loader_version);

        // Java-Version bestimmen: ZUERST, bevor fml.toml und Installer laufen
        // WICHTIG: .max(17) NICHT verwenden! Alte MC-Versionen (≤1.16.x) brauchen Java 8,
        // MC 1.17 braucht Java 16, MC 1.18+ braucht Java 17+.
        let required_java = version_info
            .javaVersion
            .as_ref()
            .map(|j| j.majorVersion)
            .unwrap_or(8);

        // Alte Forge-Versionen (MC ≤ 1.16.5) nutzen Nashorn (jdk.nashorn), das in Java 15 entfernt wurde.
        // → Java maximal 8 (sicherster Wert, alle alten Forge-Versionen getestet damit).
        // Für MC 1.17 ist Java 16 vorgeschrieben, ab 1.18 Java 17+, ab 1.20.5 Java 21+.
        let max_java: Option<u32> = if required_java <= 8 { Some(8) } else { None };

        tracing::info!(
            "Required Java version for Forge: {} (max: {:?})",
            required_java,
            max_java
        );
        let java_path = self
            .ensure_java_installed(required_java, max_java, version_info.java_arch())
            .await?;

        // fml.toml schreiben: EarlyDisplay deaktivieren.
        // earlyWindowControl=true + NVIDIA/GLX → "BadValue" bei allen GL-Profilen (3.2–4.6).
        // earlyWindowProvider="none" deaktiviert das GLFW-Fenster komplett.
        // NUR für moderne Forge-Versionen (1.17+) die fml.toml verwenden.
        if required_java >= 17 {
            let config_dir = game_dir.join("config");
            tokio::fs::create_dir_all(&config_dir).await.ok();
            let fml_toml = config_dir.join("fml.toml");
            let content = "\
#FML config - managed by Lion-Launcher
earlyWindowControl = false
earlyWindowProvider = \"none\"
earlyWindowHeight = 480
earlyWindowWidth = 854
earlyWindowMaximized = false
earlyWindowFBScale = 1
earlyWindowSkipGLVersions = []
earlyWindowLogHelpMessage = false
earlyWindowSquir = false
earlyWindowShowCPU = false
versionCheck = true
defaultConfigPath = \"defaultconfigs\"
disableOptimizedDFU = true
maxThreads = -1
";
            tokio::fs::write(&fml_toml, content).await.ok();
            tracing::info!(
                "Wrote fml.toml (earlyWindowControl=false) to {:?}",
                fml_toml
            );
        }

        // Forge installieren

        let forge_installer = forge::ForgeInstaller::new(self.download_manager.clone());
        let install_result = forge_installer
            .install_forge_complete(
                version,
                &loader_version,
                libraries_dir,
                client_jar,
                Some(&java_path),
            )
            .await?;

        // Natives-Verzeichnis leeren und neu befüllen
        if natives_dir.exists() {
            tokio::fs::remove_dir_all(natives_dir).await.ok();
        }
        tokio::fs::create_dir_all(natives_dir).await?;
        let os = Self::get_os();

        // Nur natives-JARs extrahieren die explizit von Forge oder Vanilla referenziert werden.
        // KEINE blinde Suche im libraries-Verzeichnis — das würde alle LWJGL-Versionen mischen!
        //
        // Quellen:
        // 1. install_result.native_jars: natives-JARs aus der Forge version.json
        // 2. vanilla_classpath: natives-JARs die download_libraries heruntergeladen hat
        //    (da download_libraries natives aus CP filtert, sind sie NICHT im vanilla_classpath —
        //     aber die JARs liegen auf Disk und können über den bekannten Pfad gefunden werden)

        // ── Natives extrahieren ──────────────────────────────────────────────────
        // Quelle 1: Forge-natives aus version.json (install_result.native_jars)
        for jar_path in &install_result.native_jars {
            let path = std::path::Path::new(jar_path);
            let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            // Architektur-bewusste Filterung: natives-windows-arm64 auf Windows x64 NICHT extrahieren
            let fname_lower = fname.to_lowercase();
            let is_my_os = if os == "linux" {
                (fname_lower.contains("natives-linux") || fname_lower.contains("linux"))
                    && Self::should_extract_native_for_platform(&fname_lower, &os)
            } else if os == "windows" {
                fname_lower.contains("natives-windows")
                    && Self::should_extract_native_for_platform(&fname_lower, &os)
            } else if os == "osx" {
                (fname_lower.contains("natives-osx") || fname_lower.contains("natives-macos"))
                    && Self::should_extract_native_for_platform(&fname_lower, &os)
            } else {
                false
            };
            if is_my_os && path.exists() {
                tracing::info!("Extracting Forge native: {}", fname);
                self.extract_native(path, natives_dir)?;
            }
        }

        // Quelle 2: Natives direkt aus version_info.libraries ableiten.
        // Das deckt LWJGL, jtracy (MC 1.21.11+) und alle anderen Vanilla-Natives ab.
        // download_libraries hat diese JARs bereits heruntergeladen, aber aus dem CP gefiltert.
        let native_os_suffix = match os.as_str() {
            "linux" => "natives-linux",
            "windows" => "natives-windows",
            "osx" => "natives-macos",
            _ => "natives-linux",
        };
        for lib in &version_info.libraries {
            if let Some(rules) = &lib.rules {
                if !self.check_rules(rules) {
                    continue;
                }
            }
            if let Some(dl) = &lib.downloads {
                if let Some(art) = &dl.artifact {
                    if art.path.contains(native_os_suffix) {
                        // Architektur-Filter: natives-windows-arm64 auf x64 NICHT extrahieren
                        if !Self::should_extract_native_for_platform(&art.path, &os) {
                            tracing::debug!(
                                "Skipping wrong-arch native (Forge Quelle 2): {}",
                                art.path
                            );
                            continue;
                        }
                        let native_path = libraries_dir.join(&art.path);
                        if native_path.exists() {
                            let fname = native_path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("");
                            tracing::info!("Extracting Vanilla native: {}", fname);
                            self.extract_native(&native_path, natives_dir)?;
                        }
                    }
                }
                // Altes Format (classifiers)
                if let Some(classifiers) = &dl.classifiers {
                    // Der Schlüssel steht in `natives` (macOS: "natives-osx" oder "natives-macos")
                    let key = lib
                        .natives
                        .as_ref()
                        .and_then(|natives| natives.get(&os).cloned())
                        .unwrap_or_else(|| format!("natives-{}", os));
                    if let Some(nat) = classifiers.get(&key) {
                        let native_path = libraries_dir.join(&nat.path);
                        if native_path.exists() {
                            let fname = native_path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("");
                            tracing::info!("Extracting Vanilla native (legacy): {}", fname);
                            self.extract_native(&native_path, natives_dir)?;
                        }
                    }
                }
            }
        }

        // Quelle 3: Direkte Suche im libraries-Verzeichnis nach natives-linux JARs.
        // Fallback wenn Quellen 1+2 nichts fanden (z.B. frischer Download).
        let extracted = std::fs::read_dir(natives_dir)
            .map(|d| d.count())
            .unwrap_or(0);
        if extracted == 0 {
            tracing::warn!("No natives extracted from classpath — scanning libraries dir");
            if let Ok(entries) = walkdir_lwjgl_natives(libraries_dir, &os) {
                for native_path in entries {
                    let fname = native_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("");
                    tracing::info!("Fallback: Extracting native {}", fname);
                    self.extract_native(&native_path, natives_dir)?;
                }
            }
        }

        tracing::info!(
            "Natives directory populated: {} files",
            std::fs::read_dir(natives_dir)
                .map(|d| d.count())
                .unwrap_or(0)
        );

        // options.txt: fullscreen=false setzen
        Self::patch_game_options(game_dir).await;

        let memory_mb = profile.memory_mb.unwrap_or(4096);
        let mut jvm_flags = client_jvm_flags(profile, &java_path, required_java, memory_mb).await;
        jvm_flags.extend(version_info.platform_jvm_args());
        let token = access_token.unwrap_or("0");
        let user_type = if access_token.is_some() && token != "0" {
            "msa"
        } else {
            "legacy"
        };

        // Platzhalter in JVM-Args ersetzen
        let resolved_jvm_args: Vec<String> = install_result
            .jvm_args
            .iter()
            .map(|arg| {
                forge::resolve_arg_placeholders(
                    arg,
                    libraries_dir,
                    natives_dir,
                    game_dir,
                    assets_dir,
                    &version_info.assetIndex.id,
                    version,
                    uuid,
                    token,
                    user_type,
                    username,
                )
            })
            .collect();

        // Platzhalter in Game-Args ersetzen
        // --gameJar aus game_args filtern: Wir setzen ihn immer explizit auf die gepatchte JAR.
        // Der Platzhalter-Wert aus version.json zeigt auf die falsche (ungepatchte) JAR.
        // NUR für Bootstrap-Forge (1.18+) filtern, da wir --gameJar nur dort re-adden.
        let is_bootstrap_era = install_result.main_class.contains("ForgeBootstrap")
            || install_result.main_class.contains("BootstrapLauncher");
        let mut game_args_filtered: Vec<String> = Vec::new();
        let mut skip_next = false;
        for arg in &install_result.game_args {
            if skip_next {
                skip_next = false;
                continue;
            }
            if is_bootstrap_era && arg == "--gameJar" {
                skip_next = true;
                continue;
            }
            game_args_filtered.push(arg.clone());
        }

        let resolved_game_args: Vec<String> = game_args_filtered
            .iter()
            .map(|arg| {
                forge::resolve_arg_placeholders(
                    arg,
                    libraries_dir,
                    natives_dir,
                    game_dir,
                    assets_dir,
                    &version_info.assetIndex.id,
                    version,
                    uuid,
                    token,
                    user_type,
                    username,
                )
            })
            .collect();

        tracing::info!("JVM args resolved: {}", resolved_jvm_args.len());
        tracing::info!("Game args resolved: {}", resolved_game_args.len());

        // Forge/NeoForge läuft mit java.exe: ohne das Flag bliebe die ganze Spielzeit ein Terminal offen
        let mut cmd = Command::new(&java_path);
        cmd.hide_console_window();

        // ── Linux/NVIDIA Umgebungs-Fixes ─────────────────────────────────────────
        // Kontext: NVIDIA Kernel-Modul und Userspace-Treiber können unterschiedliche
        // Versionen haben (z.B. nach Kernel-Update ohne Reboot). Das bricht GLX mit
        // "BadValue X_GLXCreateNewContext". LWJGL/GLFW kann aber über EGL-X11 rendern.
        #[cfg(target_os = "linux")]
        {
            // DISPLAY muss explizit gesetzt sein – Tauri-Kindprozesse erben env nicht immer.
            cmd.env(
                "DISPLAY",
                std::env::var("DISPLAY").unwrap_or_else(|_| ":0".to_string()),
            );
            if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR") {
                cmd.env("XDG_RUNTIME_DIR", xdg);
            }
            // Wayland-Display weitergeben (Minecraft 1.21+ kann nativ Wayland nutzen)
            if let Ok(wd) = std::env::var("WAYLAND_DISPLAY") {
                cmd.env("WAYLAND_DISPLAY", wd);
            }
            // NVIDIA-Treiber für GLX explizit wählen (nicht Mesa-Fallback)
            cmd.env("__GLX_VENDOR_LIBRARY_NAME", "nvidia");
            // NVIDIA EGL-Treiber explizit (für LWJGL EGL-Pfad)
            cmd.env(
                "__EGL_VENDOR_LIBRARY_FILENAMES",
                "/usr/lib/x86_64-linux-gnu/libEGL_nvidia.so.0",
            );
            // Threaded Optimizations AUS – verursacht BadValue bei Context-Create
            cmd.env("__GL_THREADED_OPTIMIZATIONS", "0");
            // Kein indirektes Rendering (würde Software-Fallback erzwingen)
            cmd.env("LIBGL_ALWAYS_INDIRECT", "0");
            // Reparenting-WM Fix: verhindert GLXBadDrawable beim Fensterwechsel
            cmd.env("_JAVA_AWT_WM_NONREPARENTING", "1");
            // Mesa-Overrides entfernen – interferieren mit NVIDIA-Treiber
            cmd.env_remove("MESA_GL_VERSION_OVERRIDE");
            cmd.env_remove("MESA_GLSL_VERSION_OVERRIDE");
            cmd.env_remove("LIBGL_DRIVERS_PATH");
            // LWJGL: EGL-X11 Plattform statt Standard-GLX wählen
            // Das umgeht den GLX BadValue Bug bei NVIDIA Version-Mismatch
            cmd.env("LIBGL_KOPPER_DISABLE", "1");

            // ── Sprachausgabe (Minecraft-Erzähler / text2speech) ────────────────
            // flite vom System oder vom Launcher bereitgestellt (siehe flite.rs)
            if let Some(dir) = flite::ensure().await {
                cmd.env("LD_LIBRARY_PATH", flite::library_path_env(&dir));
            }
            // ─────────────────────────────────────────────────────────────────────
        }
        // ────────────────────────────────────────────────────────────────────────

        // === BASIS JVM-ARGUMENTE (plattform-optimiert + geprüfte Profil-Argumente) ===
        cmd.args(&jvm_flags);
        // Beide Properties setzen: LWJGL im Forge SECURE-BOOTSTRAP ModuleLayer
        // ignoriert java.library.path und liest stattdessen org.lwjgl.librarypath
        cmd.arg(format!("-Djava.library.path={}", natives_dir.display()));
        cmd.arg(format!("-Dorg.lwjgl.librarypath={}", natives_dir.display()));
        // JNA-Bibliothekspfad (Native-Bibliotheken von Mods); flite kommt über LD_LIBRARY_PATH
        #[cfg(target_os = "linux")]
        cmd.arg(format!("-Djna.library.path={}", natives_dir.display()));
        // Forge EarlyDisplay auf Linux deaktivieren: vermeidet GLFW BadValue-Fehler
        // durch das frühe OpenGL-Fenster das Forge vor dem eigentlichen MC öffnet.
        // GLFW versucht dort alle GL-Profile 4.6..3.2 und scheitert auf NVIDIA/GLX.
        // Auf Windows funktioniert das EarlyDisplay problemlos.
        #[cfg(target_os = "linux")]
        {
            cmd.arg("-Dfml.earlyprogresswindow=false");
            cmd.arg("-Dforge.earlyprogresswindow=false");
        }

        // Forge Patch-Toleranz: Ignoriere Diskrepanzen beim Patching und ungültige Zertifikate.
        // Notwendig für Forge 56.x/57.x (MC 1.21.6/1.21.7) wo die field_to_method.js-Coremods
        // fehlschlagen weil Mojang das "fluid"-Feld in FlowingFluidBlock nicht mehr private gemacht hat.
        // Ohne diese Flags lädt FML die Mods möglicherweise im "reduced mode".
        cmd.arg("-Dfml.ignoreInvalidMinecraftCertificates=true");
        cmd.arg("-Dfml.ignorePatchDiscrepancies=true");
        // Weitere Toleranz-Flags für Forge 56.x/57.x Coremod-Fehler:
        // Verhindert dass FML bei Transformationsfehlern in einen eingeschränkten Modus wechselt
        cmd.arg("-Dfml.noGPGCheck=true");
        cmd.arg("-Dforge.logging.console.level=error");
        // Verhindert dass Transformationsfehler die Mod-Loading-Pipeline unterbrechen
        cmd.arg("-Dfml.earlywindow.headless=true");

        // === MODUL-ARGS: NUR für Java 9+ und nur was zur Forge-Ära passt ===
        // Erkennung: ForgeBootstrap (1.20.2+), BootstrapLauncher (1.18-1.20.1),
        //            ModLauncher (1.13-1.17), LaunchWrapper (≤1.12.2)
        let is_bootstrap_era = install_result.main_class.contains("ForgeBootstrap")
            || install_result.main_class.contains("BootstrapLauncher");
        let is_launchwrapper = install_result.main_class.contains("launchwrapper");

        if required_java >= 9 && !is_launchwrapper {
            // DNS-Fix: Forge's SecureBootstrap ModuleLayer exportiert jdk.naming.dns nicht.
            // Das führt zu "NoInitialContextException: Cannot instantiate DnsContextFactory"
            // beim Server-Pingen auf dem Multiplayer-Screen. Mit --add-modules wird das
            // Modul explizit in den Boot-Layer hinzugefügt, bevor Forge seinen ModuleLayer baut.
            cmd.arg("--add-modules=jdk.naming.dns");
            // --add-opens damit javax.naming.spi auf com.sun.jndi.dns zugreifen darf
            cmd.arg("--add-opens=jdk.naming.dns/com.sun.jndi.dns=java.naming");
        }

        if is_bootstrap_era {
            // --add-opens für Forge-Coremods (SecureJarHandler, ASMAPI etc.)
            // Notwendig für Forge 56.x/57.x wo die Bytecode-Transformation
            // auf interne Java-Module zugreifen muss.
            // NUR für Bootstrap-basierte Forge-Versionen (1.18+) die SecureJarHandler nutzen.
            cmd.arg("--add-opens=java.base/java.util.jar=cpw.mods.securejarhandler");
            cmd.arg("--add-opens=java.base/sun.security.util=ALL-UNNAMED");
            cmd.arg("--add-opens=java.base/sun.security.pkcs=ALL-UNNAMED");
        }

        // JVM-Args aus version.json. ForgeBootstrap (1.20.2+) baut den Modulpfad selbst, dort fällt
        // -p samt Wert weg. BootstrapLauncher (1.17-1.20.1) braucht ihn: Ohne das Modul
        // cpw.mods.securejarhandler bricht er sofort mit InaccessibleObjectException ab.
        // NUR für moderne Forge-Versionen die Module-Args haben.
        if !is_launchwrapper {
            let mut skip_next_jvm = false;
            for arg in &resolved_jvm_args {
                if skip_next_jvm {
                    skip_next_jvm = false;
                    continue;
                }
                if install_result.is_bootstrap && (arg == "-p" || arg == "--module-path") {
                    skip_next_jvm = true;
                    continue;
                }
                if install_result.is_bootstrap && arg.starts_with("--module-path=") {
                    continue;
                }
                cmd.arg(arg);
            }
        }

        // KRITISCH: -DlibraryDirectory MUSS ein absoluter Pfad sein!
        // Forge version.json enthält oft "-DlibraryDirectory=libraries" (relativer Pfad),
        // aber das Arbeitsverzeichnis ist game_dir (Profil-Verzeichnis), nicht der Launcher-Root.
        // FMLLoader's LibraryFinder.findLibsPath() liest diese Property und sucht dort Forge-JARs.
        // Da Java bei mehrfacher -D die LETZTE nimmt, überschreibt dies den falschen Wert.
        cmd.arg(format!("-DlibraryDirectory={}", libraries_dir.display()));

        if install_result.is_bootstrap {
            // === FORGE BOOTSTRAP START (Forge 1.20.2+) ===
            //
            // ForgeBootstrap.main() → Bootstrap.selectBootModules() liest ALLE JARs
            // aus dem AppClassLoader (Classpath) und baut intern selbst den ModuleLayer.
            // Deshalb müssen ALLE Forge-JARs im -cp sein — nicht in --module-path.
            //
            // Vanilla-Classpath: JARs entfernen die Forge bereits mitbringt (Versions-Konflikte)
            fn artifact_base(fname: &str) -> &str {
                let name = fname.strip_suffix(".jar").unwrap_or(fname);
                let bytes = name.as_bytes();
                let mut pos = 0;
                for i in 0..name.len() {
                    if bytes[i] == b'-' && i + 1 < name.len() && bytes[i + 1].is_ascii_digit() {
                        pos = i;
                        break;
                    }
                }
                if pos > 0 {
                    &name[..pos]
                } else {
                    name
                }
            }

            // Basis-Namen aller Forge-JARs sammeln
            let forge_bases: std::collections::HashSet<&str> = install_result
                .bootstrap_classpath
                .iter()
                .chain(install_result.classpath.iter())
                .map(|p| {
                    artifact_base(
                        std::path::Path::new(p)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or(""),
                    )
                })
                .collect();

            // Vanilla-CP filtern: Konflikte mit Forge-JARs und Natives entfernen
            let filtered_vanilla: Vec<String> = split_classpath_entries(vanilla_classpath)
                .into_iter()
                .filter(|e| {
                    if e.is_empty() {
                        return false;
                    }
                    let fname = std::path::Path::new(e)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("");
                    if fname.contains("-natives-") {
                        return false;
                    }
                    let base = artifact_base(fname);
                    if forge_bases.contains(base) {
                        tracing::debug!("Filtering vanilla JAR (conflicts with forge): {}", fname);
                        return false;
                    }
                    true
                })
                .collect();

            // Classpath aufbauen:
            // bootstrap_classpath (alle Forge-JARs) + classpath (mcp_config etc.)
            // + client.jar + gefilterter Vanilla-CP
            let mut cp_parts: Vec<String> = Vec::new();
            cp_parts.extend(install_result.bootstrap_classpath.iter().cloned());
            cp_parts.extend(install_result.classpath.iter().cloned());
            cp_parts.push(client_jar.display().to_string());
            cp_parts.extend(filtered_vanilla.iter().cloned());

            // Deduplizieren
            let mut seen_cp = std::collections::HashSet::new();
            cp_parts.retain(|p| seen_cp.insert(p.clone()));

            let bootstrap_cp = join_classpath_entries(cp_parts.iter());
            tracing::info!(
                "Bootstrap classpath: {} JARs ({} forge + {} vanilla)",
                cp_parts.len(),
                install_result.bootstrap_classpath.len() + install_result.classpath.len(),
                filtered_vanilla.len()
            );

            cmd.arg("-cp").arg(&bootstrap_cp);

            // Main-Class: ForgeBootstrap direkt via Classpath (NICHT -m !)
            tracing::info!("Starting: {}", install_result.main_class);
            cmd.arg(&install_result.main_class);
        } else {
            // === ALLE ANDEREN FORGE-VERSIONEN (ModLauncher 1.13-1.20.1, LaunchWrapper ≤1.12.2) ===
            //
            // Für ModLauncher (1.13+): cpw.mods.modlauncher.Launcher liest ALLE JARs
            // vom Classpath und baut daraus den TransformingClassLoader.
            //
            // Für BootstrapLauncher (1.18-1.20.1): Ähnlich wie ForgeBootstrap.
            //
            // Für LaunchWrapper (≤1.12.2): net.minecraft.launchwrapper.Launch
            // liest vom Classpath und nutzt TweakClasses für Forge-Injection.
            //
            // ALLE Forge-JARs müssen auf dem Classpath sein!
            let mut full_cp_entries: Vec<String> = Vec::new();
            full_cp_entries.extend(install_result.bootstrap_classpath.iter().cloned());
            full_cp_entries.extend(install_result.classpath.iter().cloned());
            full_cp_entries.push(client_jar.display().to_string());
            full_cp_entries.extend(split_classpath_entries(vanilla_classpath));

            // Deduplizieren
            let mut seen_cp = std::collections::HashSet::new();
            full_cp_entries.retain(|p| !p.is_empty() && seen_cp.insert(p.clone()));

            let full_cp = join_classpath_entries(full_cp_entries.iter());
            tracing::info!(
                "Forge classpath: {} JARs ({} forge + vanilla)",
                full_cp_entries.len(),
                install_result.bootstrap_classpath.len() + install_result.classpath.len()
            );
            cmd.arg("-cp").arg(&full_cp);
            cmd.arg(&install_result.main_class);
        }

        // === GAME-ARGUMENTE (abhängig von Forge-Ära) ===
        if let Some(ref mc_args_str) = install_result.minecraft_arguments {
            // ── LEGACY FORGE (≤1.12.2): minecraftArguments ──────────────────────
            // Einzelner String mit ${Platzhaltern}, durch Leerzeichen getrennt.
            // Enthält bereits --tweakClass und alle nötigen Minecraft-Args.
            tracing::info!("Legacy Forge: Verwende minecraftArguments");
            let legacy_args: Vec<String> = mc_args_str
                .split_whitespace()
                .map(|arg| {
                    forge::resolve_arg_placeholders(
                        arg,
                        libraries_dir,
                        natives_dir,
                        game_dir,
                        assets_dir,
                        &version_info.assetIndex.id,
                        version,
                        uuid,
                        token,
                        user_type,
                        username,
                    )
                })
                .collect();
            for arg in &legacy_args {
                cmd.arg(arg);
            }
        } else {
            // ── MODERNE FORGE (1.13+): Strukturierte arguments ──────────────────
            for arg in &resolved_game_args {
                cmd.arg(arg);
            }

            let has_arg = |name: &str| resolved_game_args.iter().any(|a| a == name);

            // --gameJar: NUR für ForgeBootstrap (1.20.2+) und BootstrapLauncher (1.18+).
            // Ältere ModLauncher-Versionen (1.13-1.17) kennen --gameJar NICHT —
            // der FMLClientLaunchProvider sucht den Client über den Classpath/ModuleLayer.
            if is_bootstrap_era {
                cmd.arg("--gameJar").arg(&install_result.patched_client_jar);
                tracing::info!(
                    "--gameJar: {:?}",
                    install_result.patched_client_jar.display()
                );
            }

            if !has_arg("--fml.forgeVersion") {
                cmd.arg("--fml.forgeVersion")
                    .arg(&install_result.forge_version);
            }
            if !has_arg("--fml.mcVersion") {
                cmd.arg("--fml.mcVersion").arg(version);
            }
            if !has_arg("--fml.forgeGroup") {
                cmd.arg("--fml.forgeGroup").arg("net.minecraftforge");
            }
            if !has_arg("--fml.mcpVersion") {
                cmd.arg("--fml.mcpVersion").arg(&install_result.mcp_version);
            }
            if !has_arg("--username") {
                cmd.arg("--username").arg(username);
            }
            if !has_arg("--version") {
                cmd.arg("--version").arg(version);
            }
            if !has_arg("--gameDir") {
                cmd.arg("--gameDir").arg(game_dir);
            }
            if !has_arg("--assetsDir") {
                cmd.arg("--assetsDir").arg(assets_dir);
            }
            if !has_arg("--assetIndex") {
                cmd.arg("--assetIndex").arg(&version_info.assetIndex.id);
            }
            if !has_arg("--uuid") {
                cmd.arg("--uuid").arg(uuid);
            }
            if !has_arg("--accessToken") {
                cmd.arg("--accessToken").arg(token);
            }
            if !has_arg("--userType") {
                cmd.arg("--userType").arg(user_type);
            }
        }

        // Extra-Args (Quick Play)
        let extra_args = get_extra_launch_args();
        for arg in &extra_args {
            cmd.arg(arg);
        }

        // Debug-Kommando speichern
        let debug_cmd_path = game_dir.join("java_command_debug.txt");
        let full_cmd_str = format!(
            "{} {}",
            cmd.get_program().to_string_lossy(),
            cmd.get_args()
                .map(|a| {
                    let s = a.to_string_lossy().to_string();
                    if s.contains(' ') {
                        format!("\"{}\"", s)
                    } else {
                        s
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        );
        std::fs::write(&debug_cmd_path, &full_cmd_str).ok();
        tracing::info!("Java command saved to: {:?}", debug_cmd_path);

        // Starte den Prozess
        cmd.current_dir(game_dir);
        let mut cmd = crate::core::sandbox::protect(cmd, game_dir).await;
        // Auf Windows: Stdio::null() statt inherit(), da Tauri kein Konsolenfenster hat.
        // Forge schreibt Logs ohnehin in latest.log / debug.log im GameDir.
        #[cfg(windows)]
        {
            cmd.stdout(Stdio::null());
            cmd.stderr(Stdio::null());
        }
        #[cfg(not(windows))]
        {
            cmd.stdout(Stdio::inherit());
            cmd.stderr(Stdio::inherit());
        }

        tracing::info!("Launching Forge {} for MC {}...", loader_version, version);

        let mut child = cmd.spawn()?;
        let pid = crate::core::sandbox::game_pid(child.id()).await;
        tracing::info!("Forge started with PID: {}", pid);

        let profile_id_owned = profile.id.clone();
        register_running_process(&profile.id, pid);

        tokio::spawn(async move {
            match child.wait() {
                Ok(status) => {
                    if status.success() {
                        tracing::info!("Forge (PID {}) exited successfully", pid);
                    } else {
                        tracing::warn!("Forge (PID {}) exited with status: {}", pid, status);
                    }
                }
                Err(e) => tracing::error!("Error waiting for Forge: {}", e),
            }
            unregister_running_process(&profile_id_owned);
        });

        Ok(())
    }

    /// Standard-Launch für Fabric/Quilt/Vanilla
    #[allow(clippy::too_many_arguments)]
    async fn launch_standard(
        &self,
        profile: &Profile,
        main_class: &str,
        classpath: &str,
        client_jar: &Path,
        assets_dir: &Path,
        natives_dir: &Path,
        game_dir: &Path,
        version_info: &VersionInfo,
        username: &str,
        uuid: &str,
        access_token: Option<&str>,
    ) -> Result<()> {
        // Verwende die von Mojang angegebene Java-Version (aus version.json javaVersion.majorVersion).
        // Fallback 8 (nicht 21): Alte Minecraft-Versionen (< 1.17) haben keine javaVersion im manifest,
        // aber benötigen Java 8. Mit 21 als Fallback würde Forge ≤1.16.5 (Nashorn) crashen.
        let required_java = version_info
            .javaVersion
            .as_ref()
            .map(|j| j.majorVersion)
            .unwrap_or(8);
        tracing::info!("Required Java version: {}", required_java);
        let java_path = self
            .ensure_java_installed(required_java, None, version_info.java_arch())
            .await?;

        // Auf Windows javaw.exe nutzen (kein Konsolenfenster).
        // Robuste Variante: nur den Dateinamen ersetzen, nicht per String-Replace
        // (verhindert Fehler wenn der Pfad kein "java.exe" enthält, z.B. Adoptium-JDK).
        let java_bin = if cfg!(windows) {
            let p = std::path::Path::new(&java_path);
            if p.file_name().and_then(|n| n.to_str()) == Some("java.exe") {
                p.with_file_name("javaw.exe").display().to_string()
            } else {
                java_path.clone()
            }
        } else {
            java_path.clone()
        };

        let memory_mb = profile.memory_mb.unwrap_or(4096);
        // Trockenlauf mit java (nicht javaw), damit stderr lesbar ist
        let mut jvm_flags = client_jvm_flags(profile, &java_path, required_java, memory_mb).await;
        jvm_flags.extend(version_info.platform_jvm_args());
        let loader = &profile.loader.loader;

        // logs/ Verzeichnis sicherstellen für eigenen Log-Datei
        tokio::fs::create_dir_all(game_dir.join("logs")).await.ok();

        let mut cmd = Command::new(&java_bin);
        cmd.hide_console_window();

        // ── Linux/NVIDIA Display-Umgebungsvariablen ──────────────────────────────
        // Ohne DISPLAY startet kein Fenster auf X11. Muss explizit gesetzt werden,
        // da Tauri-Kindprozesse DISPLAY nicht immer erben (z.B. AppImage-Launch).
        #[cfg(target_os = "linux")]
        {
            cmd.env(
                "DISPLAY",
                std::env::var("DISPLAY").unwrap_or_else(|_| ":0".to_string()),
            );
            if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR") {
                cmd.env("XDG_RUNTIME_DIR", xdg);
            }
            if let Ok(wd) = std::env::var("WAYLAND_DISPLAY") {
                cmd.env("WAYLAND_DISPLAY", wd);
            }
            cmd.env("_JAVA_AWT_WM_NONREPARENTING", "1");

            // ── Sprachausgabe (Minecraft-Erzähler) ──────────────────────────────
            // flite vom System oder vom Launcher bereitgestellt (siehe flite.rs)
            if let Some(dir) = flite::ensure().await {
                cmd.env("LD_LIBRARY_PATH", flite::library_path_env(&dir));
            }
            // ────────────────────────────────────────────────────────────────────
        }
        // ────────────────────────────────────────────────────────────────────────

        // JVM-Flags: Xmx/Xms + G1GC-Tuning oder Profil-GC + OS-spezifische Flags + geprüfte Profil-Argumente
        cmd.args(&jvm_flags);
        // java.library.path: Standard-JVM-Pfad für native Bibliotheken (alle Versionen)
        cmd.arg(format!("-Djava.library.path={}", natives_dir.display()));
        // org.lwjgl.librarypath: LWJGL 3.3.2+ bevorzugt diese Property gegenüber java.library.path.
        // Ohne diese Property findet LWJGL auf Windows keine lwjgl.dll (auch wenn java.library.path gesetzt ist).
        // Forge setzt beide Properties – Fabric/Quilt/Vanilla muss das ebenfalls tun.
        cmd.arg(format!("-Dorg.lwjgl.librarypath={}", natives_dir.display()));
        // JNA-Bibliothekspfad (Native-Bibliotheken von Mods); flite kommt über LD_LIBRARY_PATH
        #[cfg(target_os = "linux")]
        cmd.arg(format!("-Djna.library.path={}", natives_dir.display()));
        cmd.arg("-Dminecraft.launcher.brand=lion-launcher");
        cmd.arg("-Dminecraft.launcher.version=1.0");

        // Notwendige --add-opens für Java 17+ (Minecraft 1.17+)
        if required_java >= 17 {
            cmd.arg("--add-opens=java.base/java.net=ALL-UNNAMED");
            cmd.arg("--add-opens=java.base/java.lang=ALL-UNNAMED");
            cmd.arg("--add-opens=java.base/java.io=ALL-UNNAMED");
            cmd.arg("--add-opens=java.base/java.util=ALL-UNNAMED");
            cmd.arg("--add-opens=java.base/java.util.concurrent=ALL-UNNAMED");
        }

        // Loader-spezifische JVM-Args
        match loader {
            crate::types::version::ModLoader::Fabric => {
                cmd.arg(format!("-Dfabric.gameJarPath={}", client_jar.display()));
            }
            crate::types::version::ModLoader::Quilt => {
                // Korrekte Quilt-Loader-Properties (nicht -Dquilt.*, sondern -Dloader.*)
                // Ohne loader.gameJarPath kann Quilt ClassTweakers nicht von official→intermediary remappen
                cmd.arg(format!("-Dloader.gameJarPath={}", client_jar.display()));
                // Fabric-API-Kompatibilität: emuliert Fabric-Launcher-Verhalten für Fabric-Mods unter Quilt
                cmd.arg("-DFabricMcEmu=net.minecraft.client.main.Main");
                // Ziel-Namespace explizit setzen – verhindert ClassTweakerFormatException
                // "Namespace (official) does not match current runtime namespace (intermediary)"
                cmd.arg("-Dloader.targetNamespace=intermediary");
            }
            _ => {}
        }

        cmd.arg("-cp").arg(classpath);
        cmd.arg(main_class);

        let token = access_token.unwrap_or("0");
        let user_type = if access_token.is_some() && token != "0" {
            "msa"
        } else {
            "legacy"
        };

        cmd.arg("--username").arg(username);
        cmd.arg("--version").arg(&profile.minecraft_version);
        cmd.arg("--gameDir").arg(game_dir);
        cmd.arg("--assetsDir").arg(assets_dir);
        cmd.arg("--assetIndex").arg(&version_info.assetIndex.id);
        cmd.arg("--uuid").arg(uuid);
        cmd.arg("--accessToken").arg(token);
        cmd.arg("--userType").arg(user_type);

        // Extra args (z.B. für Quick Play)
        let extra_args = get_extra_launch_args();
        for arg in &extra_args {
            cmd.arg(arg);
        }

        // options.txt: fullscreen=false setzen
        Self::patch_game_options(game_dir).await;

        cmd.current_dir(game_dir);
        let mut cmd = crate::core::sandbox::protect(cmd, game_dir).await;
        // stdout/stderr pipen und via tracing loggen (funktioniert auch ohne Terminal)
        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());

        tracing::info!("Launching Minecraft ({})...", loader.as_str());
        tracing::info!("Java: {}", java_bin);
        let mut child = cmd
            .spawn()
            .map_err(|e| anyhow::anyhow!("Konnte Minecraft nicht starten ({}): {}", java_bin, e))?;
        let pid = crate::core::sandbox::game_pid(child.id()).await;
        tracing::info!("🎮 Minecraft gestartet mit PID: {}", pid);

        let profile_id_owned = profile.id.clone();
        register_running_process(&profile.id, pid);

        // stdout/stderr im Hintergrund lesen und loggen
        if let Some(stdout) = child.stdout.take() {
            use std::io::{BufRead, BufReader};
            tokio::task::spawn_blocking(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {                    tracing::info!("[MC stdout] {}", line);
                }
            });
        }
        if let Some(stderr) = child.stderr.take() {
            use std::io::{BufRead, BufReader};
            tokio::task::spawn_blocking(move || {
                let reader = BufReader::new(stderr);
                for line in reader.lines().map_while(Result::ok) {                    tracing::warn!("[MC stderr] {}", line);
                }
            });
        }

        tokio::spawn(async move {
            match child.wait() {
                Ok(status) => {
                    if status.success() {
                        tracing::info!("✅ Minecraft (PID {}) erfolgreich beendet", pid);
                    } else {
                        tracing::warn!("⚠️ Minecraft (PID {}) beendet mit Status: {}", pid, status);
                    }
                }
                Err(e) => tracing::error!("❌ Fehler beim Warten auf Minecraft: {}", e),
            }
            unregister_running_process(&profile_id_owned);
        });

        Ok(())
    }

    /// Setzt wichtige Minecraft-Optionen in options.txt auf sichere Werte.
    ///
    /// Wird VOR dem Spielstart aufgerufen:
    /// - `fullscreen:false`  → verhindert Absturz-Loop (GLFW ohne GL-Context)
    ///
    /// Den Erzähler stellt der Spieler selbst ein – unter Linux sorgt flite.rs für die Stimme.
    ///
    /// Existiert die Datei noch nicht, wird sie mit den sicheren Defaults angelegt.
    async fn patch_game_options(game_dir: &Path) {
        let options_file = game_dir.join("options.txt");

        // Vorhandene Datei lesen; bei fehlendem File leeren String verwenden
        let content = tokio::fs::read_to_string(&options_file)
            .await
            .unwrap_or_default();
        let mut lines: Vec<String> = content.lines().map(|l| l.to_string()).collect();

        // (Schlüssel, gewünschter Wert) – Format in options.txt: "key:value"
        let patches: &[(&str, &str)] = &[("fullscreen", "false")];

        for (key, value) in patches {
            let prefix = format!("{}:", key);
            let new_line = format!("{}:{}", key, value);

            if let Some(pos) = lines.iter().position(|l| l.starts_with(&prefix)) {
                if lines[pos] != new_line {
                    tracing::info!("options.txt patch: {} → {}", lines[pos], new_line);
                    lines[pos] = new_line;
                }
            } else {
                tracing::info!("options.txt: füge hinzu: {}", new_line);
                lines.push(new_line);
            }
        }

        let patched = lines.join("\n") + "\n";
        if let Err(e) = tokio::fs::write(&options_file, patched).await {
            tracing::warn!("Konnte options.txt nicht patchen: {}", e);
        } else {
            tracing::info!("options.txt gepatcht (fullscreen=false)");
        }
    }

    /// Entfernt doppelte Einträge aus dem Classpath
    fn deduplicate_classpath(classpath: &str) -> String {
        use std::collections::{HashMap, HashSet};

        let mut seen_paths = HashSet::new();
        let mut seen_libraries: HashMap<String, String> = HashMap::new(); // library_name -> full_path
        let mut unique_entries = Vec::new();

        // Extrahiere den Library-Namen aus einem JAR-Pfad
        // z.B. "guava-33.3.1-jre.jar" -> "guava"
        // z.B. "asm-9.6.jar" -> "asm"
        let extract_library_name = |path: &str| -> Option<String> {
            let filename = path.split('/').next_back()?;
            // Entferne .jar Endung
            let name = filename.strip_suffix(".jar")?;
            // Entferne Version und Klassifier (z.B. -33.3.1-jre, -9.6, -natives-linux)
            // Regex-ähnliches Pattern: alles vor der ersten Ziffer nach einem Bindestrich
            let parts: Vec<&str> = name.split('-').collect();
            if parts.is_empty() {
                return Some(name.to_string());
            }

            // Finde den ersten Teil der eine Versionsnummer ist (beginnt mit Ziffer)
            let mut lib_name_parts = Vec::new();
            for part in parts {
                if part
                    .chars()
                    .next()
                    .map(|c| c.is_ascii_digit())
                    .unwrap_or(false)
                {
                    break;
                }
                lib_name_parts.push(part);
            }

            if lib_name_parts.is_empty() {
                Some(name.to_string())
            } else {
                Some(lib_name_parts.join("-"))
            }
        };

        for entry in split_classpath_entries(classpath) {
            let entry = entry.trim();
            if entry.is_empty() {
                continue;
            }

            // 1. Prüfe ob exakt gleicher Pfad bereits vorhanden
            if !seen_paths.insert(entry.to_string()) {
                tracing::debug!("Removing duplicate classpath entry: {}", entry);
                continue;
            }

            // 2. Prüfe ob eine andere Version der gleichen Library bereits vorhanden
            if let Some(lib_name) = extract_library_name(entry) {
                // Bestimmte Libraries die bekannt für Konflikte sind
                let conflict_libraries = [
                    "guava",
                    "failureaccess",
                    "asm",
                    "asm-commons",
                    "asm-tree",
                    "asm-util",
                    "asm-analysis",
                    "jtracy",
                    "gson",
                    "netty",
                    "commons-io",
                    "commons-lang3",
                    "log4j",
                ];

                let is_conflict_library = conflict_libraries.iter().any(|&lib| {
                    lib_name.eq_ignore_ascii_case(lib) || lib_name.starts_with(&format!("{}-", lib))
                });

                if is_conflict_library {
                    if let Some(existing) = seen_libraries.get(&lib_name.to_lowercase()) {
                        tracing::debug!(
                            "Skipping duplicate library {} (already have {})",
                            entry,
                            existing
                        );
                        continue;
                    }
                    seen_libraries.insert(lib_name.to_lowercase(), entry.to_string());
                }
            }

            unique_entries.push(entry.to_string());
        }

        let result = join_classpath_entries(unique_entries.iter());
        tracing::info!(
            "Classpath deduplicated: {} -> {} entries",
            split_classpath_entries(classpath).len(),
            unique_entries.len()
        );

        result
    }

    /// Löst die neueste NeoForge-Version für eine Minecraft-Version auf
    async fn resolve_latest_neoforge_version(&self, mc_version: &str) -> Result<String> {
        use crate::api::neoforge::NeoForgeClient;

        let client = NeoForgeClient::new()?;
        let versions = client.get_loader_versions(mc_version).await?;

        // Nehme die erste (neueste) Version
        let version = versions
            .first()
            .ok_or_else(|| anyhow::anyhow!("No NeoForge version found for MC {}", mc_version))?;

        Ok(version.version.clone())
    }

    /// Löst die neueste Forge-Version für eine Minecraft-Version auf
    async fn resolve_latest_forge_version(&self, mc_version: &str) -> Result<String> {
        use crate::api::forge::ForgeClient;

        // Bekannte crashende Forge-Versionen – werden bei automatischer Auflösung übersprungen
        // Format: (mc_version, forge_version)
        let known_broken: &[(&str, &str)] = &[
            // 1.21.11-61.0.0: FieldToMethodTransformer crash beim Bootstrap
            ("1.21.11", "61.0.0"),
            // 1.21.7-57.0.3: field_to_method.js Coremod-Fehler → Mods werden nicht geladen
            ("1.21.7", "57.0.3"),
            // 1.21.6-56.0.9: field_to_method.js Coremod-Fehler + MC_OFF-Classpath-Problem
            ("1.21.6", "56.0.9"),
        ];

        let client = ForgeClient::new()?;
        let versions = client.get_loader_versions(mc_version).await?;

        // Filtere bekannte kaputte Versionen heraus
        let usable_versions: Vec<_> = versions
            .iter()
            .filter(|v| {
                !known_broken
                    .iter()
                    .any(|(mc, fv)| *mc == mc_version && *fv == v.forge_version)
            })
            .collect();

        let search_in = if usable_versions.is_empty() {
            tracing::warn!(
                "All Forge versions for {} are on the broken list, falling back to latest",
                mc_version
            );
            versions.iter().collect::<Vec<_>>()
        } else {
            usable_versions
        };

        // Bevorzuge empfohlene Version, sonst die neueste stabile (versions sind bereits neueste-zuerst sortiert)
        let version = search_in
            .iter()
            .find(|v| v.recommended)
            .or_else(|| search_in.first())
            .ok_or_else(|| anyhow::anyhow!("No Forge version found for MC {}", mc_version))?;

        tracing::info!(
            "Resolved Forge version for {}: {} (recommended: {})",
            mc_version,
            version.forge_version,
            version.recommended
        );
        Ok(version.forge_version.clone())
    }

    /// Fabric Loader installieren und (Classpath, MainClass) zurückgeben
    async fn install_fabric(
        &self,
        mc_version: &str,
        libraries_dir: &Path,
    ) -> Result<(String, String)> {
        use crate::api::fabric::FabricClient;

        let fabric = FabricClient::new()?;
        let loader_versions = fabric.get_loader_versions(mc_version).await?;

        let loader = loader_versions
            .first()
            .ok_or_else(|| anyhow::anyhow!("No Fabric loader found for MC {}", mc_version))?;

        tracing::info!("Using Fabric loader version: {}", loader.loader.version);

        // Main-Class aus der API holen
        let main_class = loader.launcher_meta.main_class.get_client_class();
        tracing::info!("Fabric main class: {}", main_class);

        let mut classpath_entries = Vec::new();

        // Fabric Loader JAR
        let loader_maven = &loader.loader.maven;
        let loader_path = maven_to_path(loader_maven);
        let loader_url = format!("https://maven.fabricmc.net/{}", loader_path);
        let loader_dest = libraries_dir.join(&loader_path);

        if !loader_dest.exists() {
            tracing::info!("Downloading Fabric loader: {}", loader.loader.version);
            tokio::fs::create_dir_all(loader_dest.parent().unwrap()).await?;
            self.download_manager
                .download_with_hash(&loader_url, &loader_dest, None)
                .await?;
        }
        classpath_entries.push(loader_dest.display().to_string());

        // Intermediary (mappings)
        let intermediary_maven = &loader.intermediary.maven;
        let intermediary_path = maven_to_path(intermediary_maven);
        let intermediary_url = format!("https://maven.fabricmc.net/{}", intermediary_path);
        let intermediary_dest = libraries_dir.join(&intermediary_path);

        if !intermediary_dest.exists() {
            tracing::info!("Downloading Fabric intermediary...");
            tokio::fs::create_dir_all(intermediary_dest.parent().unwrap()).await?;
            self.download_manager
                .download_with_hash(&intermediary_url, &intermediary_dest, None)
                .await?;
        }
        classpath_entries.push(intermediary_dest.display().to_string());

        // Fabric Libraries (client + common)
        let all_libs: Vec<_> = loader
            .launcher_meta
            .libraries
            .client
            .iter()
            .chain(loader.launcher_meta.libraries.common.iter())
            .collect();

        for lib in all_libs {
            let lib_path = maven_to_path(&lib.name);

            // URL bestimmen - Fallback auf maven.fabricmc.net wenn leer
            let base_url = if lib.url.is_empty() {
                "https://maven.fabricmc.net/"
            } else {
                &lib.url
            };
            let lib_url = format!("{}{}", base_url, lib_path);
            let lib_dest = libraries_dir.join(&lib_path);

            if !lib_dest.exists() {
                tracing::info!("Downloading Fabric library: {}", lib.name);
                tokio::fs::create_dir_all(lib_dest.parent().unwrap()).await?;
                // Ignoriere Fehler bei einzelnen Libraries - manche sind optional
                if let Err(e) = self
                    .download_manager
                    .download_with_hash(&lib_url, &lib_dest, None)
                    .await
                {
                    tracing::warn!(
                        "Failed to download {}: {}, trying alternate sources...",
                        lib.name,
                        e
                    );
                    // Versuche Maven Central als Fallback
                    let maven_central_url = format!("https://repo1.maven.org/maven2/{}", lib_path);
                    if let Err(e2) = self
                        .download_manager
                        .download_with_hash(&maven_central_url, &lib_dest, None)
                        .await
                    {
                        tracing::warn!("Also failed from Maven Central: {}", e2);
                        continue; // Überspringe diese Library
                    }
                }
            }
            classpath_entries.push(lib_dest.display().to_string());
        }

        tracing::info!(
            "Fabric installed with {} libraries",
            classpath_entries.len()
        );
        Ok((join_classpath_entries(classpath_entries), main_class))
    }

    /// Quilt Loader installieren und (Classpath, MainClass) zurückgeben.
    ///
    /// Verwendet den `/profile/json`-Endpunkt der Quilt-Meta-API, der für ALLE
    /// Loader-Versionen funktioniert – auch für neuere Versionen (0.21+), die im
    /// veralteten `/versions/loader/{mc_version}`-Listen-Endpunkt nicht erscheinen.
    ///
    /// Hintergrund: Der Listen-Endpunkt gibt maximal `0.20.0-beta.9` zurück, welcher
    /// nur `fabricloader 0.14.21` bereitstellt. Fabric-API >= 0.140.x benötigt aber
    /// `fabricloader >= 0.17.3`, weshalb neuere Loader-Versionen zwingend notwendig sind.
    async fn install_quilt(
        &self,
        mc_version: &str,
        libraries_dir: &Path,
    ) -> Result<(String, String)> {
        use crate::api::quilt::QuiltClient;

        let quilt = QuiltClient::new()?;

        let loader_version = quilt.get_latest_loader_version().await
            .unwrap_or_else(|e| {
                tracing::warn!("Konnte neueste Quilt Loader Version nicht ermitteln: {} – nutze Fallback 0.30.0-beta.7", e);
                "0.30.0-beta.7".to_string()
            });

        tracing::info!("Verwende Quilt Loader Version: {}", loader_version);

        let profile = quilt
            .get_loader_profile(mc_version, &loader_version)
            .await
            .map_err(|e| {
                anyhow::anyhow!(
                    "Konnte Quilt-Profil für MC {} / Loader {} nicht laden: {}",
                    mc_version,
                    loader_version,
                    e
                )
            })?;

        tracing::info!("Quilt main class: {}", profile.main_class);
        tracing::info!("Quilt Profil hat {} Libraries", profile.libraries.len());

        let mut classpath_entries = Vec::new();

        // Alle Libraries aus dem Profil herunterladen und zum Classpath hinzufügen.
        // Das Profil liefert bereits die korrekte Reihenfolge (Mappings vor dem Loader).
        for lib in &profile.libraries {
            let lib_path = maven_to_path(&lib.name);
            // Die URL im Profil ist der Maven-Repository-Basis-URL (mit trailing slash)
            let lib_url = format!("{}{}", lib.url, lib_path);
            let lib_dest = libraries_dir.join(&lib_path);

            if !lib_dest.exists() {
                tracing::info!("Lade Quilt Library: {}", lib.name);
                tokio::fs::create_dir_all(lib_dest.parent().unwrap()).await?;
                if let Err(e) = self
                    .download_manager
                    .download_with_hash(&lib_url, &lib_dest, None)
                    .await
                {
                    tracing::warn!(
                        "Fehler beim Laden von {}: {} – versuche Maven Central...",
                        lib.name,
                        e
                    );
                    let fallback_url = format!("https://repo1.maven.org/maven2/{}", lib_path);
                    if let Err(e2) = self
                        .download_manager
                        .download_with_hash(&fallback_url, &lib_dest, None)
                        .await
                    {
                        tracing::warn!(
                            "Auch Maven Central fehlgeschlagen: {} – überspringe Library",
                            e2
                        );
                        continue;
                    }
                }
            }
            if lib_dest.exists() {
                classpath_entries.push(lib_dest.display().to_string());
            }
        }

        tracing::info!(
            "Quilt installiert mit {} Libraries (Loader {})",
            classpath_entries.len(),
            loader_version
        );
        Ok((
            join_classpath_entries(classpath_entries),
            profile.main_class,
        ))
    }

    /// Prüft ob eine Datei ein gültiges ZIP/JAR-Archiv ist.
    ///
    /// Schneller Magic-Bytes-Check (PK\x03\x04 oder PK\x05\x06 für leere ZIPs):
    /// Liest nur die ersten 4 Bytes – kein vollständiges Lesen des Archivs.
    /// Das ist ausreichend um abgebrochene Downloads zu erkennen.
    /// Kaputte Deflate-Streams innerhalb eines scheinbar gültigen ZIPs werden
    /// erst beim tatsächlichen Entpacken erkannt – aber das ist akzeptabel, da
    /// ein Download entweder vollständig oder gar nicht ankam.
    fn is_valid_zip(path: &Path) -> bool {
        use std::io::Read;
        match std::fs::File::open(path) {
            Ok(mut f) => {
                let mut magic = [0u8; 4];
                if f.read_exact(&mut magic).is_err() {
                    tracing::warn!("ZIP magic read failed: {:?}", path);
                    return false;
                }
                // ZIP Local File Header: PK\x03\x04
                // ZIP End-of-Central-Directory (leere ZIPs): PK\x05\x06
                let ok = magic == [0x50, 0x4B, 0x03, 0x04] || magic == [0x50, 0x4B, 0x05, 0x06];
                if !ok {
                    tracing::warn!("Not a ZIP (bad magic {:02X?}): {:?}", magic, path);
                }
                ok
            }
            Err(e) => {
                tracing::warn!("Cannot open file {:?}: {}", path, e);
                false
            }
        }
    }

    /// Extrahiert NeoForge Libraries aus dem Installer
    async fn extract_neoforge_libraries(
        &self,
        installer_jar: &Path,
        libraries_dir: &Path,
    ) -> Result<(Vec<String>, String)> {
        use std::io::Read;

        // Alle ZIP-Operationen synchron ausführen und Daten sammeln
        let (version_json, jars_data) = {
            let file = std::fs::File::open(installer_jar)?;
            let mut archive = zip::ZipArchive::new(file)?;

            // Lese version.json aus dem Installer
            let version_json = {
                let mut entry = archive
                    .by_name("version.json")
                    .map_err(|_| anyhow::anyhow!("version.json not found in installer"))?;
                let mut data = String::new();
                entry.read_to_string(&mut data)?;
                data
            };

            // Sammle alle JAR-Daten aus dem maven/ Verzeichnis
            let mut jars_data: Vec<(std::path::PathBuf, Vec<u8>)> = Vec::new();

            // Erst alle Namen sammeln
            let mut jar_names: Vec<(String, std::path::PathBuf)> = Vec::new();
            for i in 0..archive.len() {
                if let Ok(entry) = archive.by_index(i) {
                    let name = entry.name().to_string();
                    if name.starts_with("maven/") && name.ends_with(".jar") {
                        let rel_path = name.strip_prefix("maven/").unwrap();
                        let dest = libraries_dir.join(rel_path);
                        if !dest.exists() {
                            jar_names.push((name, dest));
                        }
                    }
                }
            }

            // Dann die Daten extrahieren
            for (name, dest) in jar_names {
                if let Ok(mut entry) = archive.by_name(&name) {
                    let mut data = Vec::new();
                    entry.read_to_end(&mut data)?;
                    jars_data.push((dest, data));
                }
            }

            (version_json, jars_data)
        };

        #[derive(serde::Deserialize)]
        #[allow(non_snake_case)]
        struct NeoForgeVersion {
            mainClass: String,
            libraries: Vec<NeoForgeLib>,
        }

        #[derive(serde::Deserialize)]
        struct NeoForgeLib {
            name: String,
            downloads: Option<NeoForgeDownloads>,
        }

        #[derive(serde::Deserialize)]
        struct NeoForgeDownloads {
            artifact: Option<NeoForgeArtifact>,
        }

        #[derive(serde::Deserialize)]
        struct NeoForgeArtifact {
            url: String,
            path: String,
            sha1: Option<String>,
        }

        let version: NeoForgeVersion = serde_json::from_str(&version_json)?;
        let original_main_class = version.mainClass.clone();
        tracing::info!("NeoForge original main class: {}", original_main_class);
        tracing::info!("NeoForge has {} libraries", version.libraries.len());

        // Verwende die Original-Main-Class (BootstrapLauncher)
        // Die System-Properties, die wir setzen, sollten ausreichen
        let main_class = original_main_class;

        tracing::info!("Using main class: {}", main_class);

        let mut classpath_entries = Vec::new();

        // Schreibe die extrahierten JARs (jetzt asynchron sicher)
        for (dest, data) in jars_data {
            tracing::info!("Extracting: {:?}", dest);
            tokio::fs::create_dir_all(dest.parent().unwrap()).await?;
            tokio::fs::write(&dest, data).await?;
            classpath_entries.push(dest.display().to_string());
        }

        // Downloade fehlende Libraries
        for lib in &version.libraries {
            if let Some(downloads) = &lib.downloads {
                if let Some(artifact) = &downloads.artifact {
                    let dest = libraries_dir.join(&artifact.path);

                    if !dest.exists() && !artifact.url.is_empty() {
                        tracing::info!("Downloading NeoForge library: {}", lib.name);
                        tokio::fs::create_dir_all(dest.parent().unwrap()).await?;

                        if let Err(e) = self
                            .download_manager
                            .download_with_hash(&artifact.url, &dest, artifact.sha1.as_deref())
                            .await
                        {
                            tracing::warn!("Failed to download {}: {}", lib.name, e);
                            continue;
                        }
                    }

                    if dest.exists() {
                        classpath_entries.push(dest.display().to_string());
                    }
                }
            } else {
                // Versuche Standard-Maven-Pfad
                let lib_path = Self::maven_to_path(&lib.name);
                let dest = libraries_dir.join(&lib_path);

                if !dest.exists() {
                    let maven_urls = vec![
                        format!("https://maven.neoforged.net/releases/{}", lib_path),
                        format!("https://maven.minecraftforge.net/{}", lib_path),
                        format!("https://repo1.maven.org/maven2/{}", lib_path),
                        format!("https://libraries.minecraft.net/{}", lib_path),
                    ];

                    for url in maven_urls {
                        if self
                            .download_manager
                            .download_with_hash(&url, &dest, None)
                            .await
                            .is_ok()
                        {
                            tracing::info!("Downloaded {} from {}", lib.name, url);
                            break;
                        }
                    }
                }

                if dest.exists() {
                    classpath_entries.push(dest.display().to_string());
                }
            }
        }

        Ok((classpath_entries, main_class))
    }

    /// Hilfsfunktion: Maven-Koordinaten zu Dateipfad
    fn maven_to_path(maven: &str) -> String {
        let parts: Vec<&str> = maven.split(':').collect();
        if parts.len() >= 3 {
            let group = parts[0].replace('.', "/");
            let artifact = parts[1];
            let version = parts[2];
            let classifier = if parts.len() > 3 {
                format!("-{}", parts[3])
            } else {
                String::new()
            };
            format!(
                "{}/{}/{}/{}-{}{}.jar",
                group, artifact, version, artifact, version, classifier
            )
        } else {
            maven.to_string()
        }
    }

    /// Lädt Version-JSON (unverändert, wie von Mojang), Client-JAR, Libraries und Assets einer
    /// Version – z.B. als Ausgangsmaterial für Horizon, das daraus seine Ressourcen baut.
    pub async fn ensure_vanilla_files(&self, version: &str) -> Result<VanillaFiles> {
        let manifest: VersionManifest = reqwest::get(MOJANG_MANIFEST_URL).await?.json().await?;
        let entry = manifest
            .versions
            .iter()
            .find(|v| v.id == version)
            .ok_or_else(|| anyhow::anyhow!("Version not found: {}", version))?;

        let version_dir = defaults::versions_dir().join(version);
        tokio::fs::create_dir_all(&version_dir).await?;
        // Exakt Mojangs Bytes speichern: Horizon prüft die Datei gegen feste Prüfsummen
        let version_json = version_dir.join(format!("{}.json", version));
        self.download_manager
            .download_with_hash(&entry.url, &version_json, entry.sha1.as_deref())
            .await?;
        let raw = tokio::fs::read_to_string(&version_json).await?;
        let info: VersionInfo = serde_json::from_str(&raw)?;
        let value: serde_json::Value = serde_json::from_str(&raw)?;

        let client_jar = version_dir.join(format!("{}.jar", version));
        if !client_jar.exists() {
            send_launch_progress("Lade Minecraft Client-JAR...", 12);
            self.download_manager
                .download_with_hash(
                    &info.downloads.client.url,
                    &client_jar,
                    Some(&info.downloads.client.sha1),
                )
                .await?;
        }

        send_launch_progress("Lade Libraries...", 18);
        let libraries_dir = defaults::libraries_dir();
        tokio::fs::create_dir_all(&libraries_dir).await?;
        // Natives werden hier nicht gebraucht, nur die JARs
        let scratch = defaults::launcher_dir().join("tmp").join("natives-scratch");
        tokio::fs::create_dir_all(&scratch).await?;
        self.download_libraries(&info, &libraries_dir, &scratch).await?;
        tokio::fs::remove_dir_all(&scratch).await.ok();

        send_launch_progress(
            "Lade Assets (Sounds, Texturen)... Das kann beim ersten Mal 1-2 Min. dauern.",
            24,
        );
        let assets_dir = defaults::assets_dir();
        self.download_assets(&info.assetIndex, &assets_dir).await?;

        let server = &value["downloads"]["server"];
        let server_jar = match (server["url"].as_str(), server["sha1"].as_str()) {
            (Some(url), Some(sha1)) => Some((url.to_string(), sha1.to_string())),
            _ => None,
        };

        Ok(VanillaFiles {
            version_json,
            client_jar,
            libraries_dir,
            assets_dir,
            server_jar,
        })
    }

    /// Lädt nur das Client-JAR der neuesten Release-Version (z.B. für Texturen des Icon-Editors).
    pub async fn ensure_latest_release_client(&self) -> Result<PathBuf> {
        let manifest: VersionManifest = reqwest::get(MOJANG_MANIFEST_URL).await?.json().await?;
        let release = manifest
            .latest
            .map(|l| l.release)
            .ok_or_else(|| anyhow::anyhow!("Keine aktuelle Version im Manifest"))?;
        self.ensure_client_jar(&release).await
    }

    /// Client-JAR einer Vanilla-Version (wird geladen, falls es noch fehlt).
    pub async fn ensure_client_jar(&self, version: &str) -> Result<PathBuf> {
        let jar = defaults::versions_dir()
            .join(version)
            .join(format!("{version}.jar"));
        if jar.is_file() {
            return Ok(jar);
        }
        let info = self.get_version_info(version).await?;
        self.download_verified(&info.downloads.client.url, &jar, &info.downloads.client.sha1)
            .await?;
        Ok(jar)
    }

    /// Lädt eine Datei mit SHA-1-Prüfung (z.B. das Server-JAR für Horizon).
    pub async fn download_verified(&self, url: &str, dest: &Path, sha1: &str) -> Result<()> {
        if let Some(parent) = dest.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        self.download_manager
            .download_with_hash(url, dest, Some(sha1))
            .await
    }

    async fn get_version_info(&self, version: &str) -> Result<VersionInfo> {
        let manifest: VersionManifest = reqwest::get(MOJANG_MANIFEST_URL).await?.json().await?;
        let entry = manifest
            .versions
            .iter()
            .find(|v| v.id == version)
            .ok_or_else(|| anyhow::anyhow!("Version not found: {}", version))?;
        Ok(reqwest::get(&entry.url).await?.json().await?)
    }

    /// Lädt die Bibliotheken einer bestimmten Version-JSON nach (z. B. der Fassung, auf die ein
    /// Horizon-Build festgelegt ist). Gibt den Bibliotheken-Ordner zurück.
    pub async fn ensure_libraries_of(&self, version_json: &Path) -> Result<PathBuf> {
        let raw = tokio::fs::read_to_string(version_json).await?;
        let info: VersionInfo = serde_json::from_str(&raw)?;
        let libraries_dir = defaults::libraries_dir();
        tokio::fs::create_dir_all(&libraries_dir).await?;
        // Natives werden hier nicht gebraucht, nur die JARs
        let scratch = defaults::launcher_dir().join("tmp").join("natives-scratch-pinned");
        tokio::fs::create_dir_all(&scratch).await?;
        let result = self.download_libraries(&info, &libraries_dir, &scratch).await;
        tokio::fs::remove_dir_all(&scratch).await.ok();
        result.map(|_| libraries_dir)
    }

    async fn download_libraries(
        &self,
        info: &VersionInfo,
        lib_dir: &Path,
        natives_dir: &Path,
    ) -> Result<String> {
        let mut cp = Vec::new();
        let os = Self::get_os();

        tracing::info!(
            "Processing {} libraries for OS: {}",
            info.libraries.len(),
            os
        );

        for lib in &info.libraries {
            if let Some(rules) = &lib.rules {
                if !self.check_rules(rules) {
                    tracing::debug!("Skipping {} due to rules", lib.name);
                    continue;
                }
            }

            if let Some(dl) = &lib.downloads {
                if let Some(art) = &dl.artifact {
                    let dest = lib_dir.join(&art.path);
                    let is_archive = art.path.ends_with(".jar") || art.path.ends_with(".zip");

                    if dest.exists() && is_archive && !Self::is_valid_zip(&dest) {
                        tracing::warn!(
                            "Corrupt cached archive detected, re-downloading: {:?}",
                            dest
                        );
                        tokio::fs::remove_file(&dest).await.ok();
                    }

                    if !dest.exists() {
                        tracing::info!("Downloading: {}", lib.name);
                        tokio::fs::create_dir_all(dest.parent().unwrap()).await?;
                        self.download_manager
                            .download_with_hash(&art.url, &dest, Some(&art.sha1))
                            .await?;
                    }

                    // Modernes Format (1.19+): natives-JARs haben "natives-<os>" im Pfad
                    // z.B. lwjgl-3.3.3-natives-linux.jar → extrahieren, NICHT in Classpath
                    // Wichtig: Architektur-spezifische Varianten korrekt filtern:
                    //   natives-windows.jar (x64), natives-windows-arm64.jar, natives-windows-x86.jar
                    //   natives-linux.jar (x64), natives-linux-arm64.jar, natives-linux-aarch64.jar
                    //   natives-osx.jar (x64), natives-macos-arm64.jar
                    let is_native_jar = art.path.contains("natives-linux")
                        || art.path.contains("natives-windows")
                        || art.path.contains("natives-osx")
                        || art.path.contains("natives-macos");

                    if is_native_jar {
                        // Architektur- und OS-bewusste Extraktion:
                        if Self::should_extract_native_for_platform(&art.path, &os) {
                            if !Self::is_valid_zip(&dest) {
                                tracing::warn!(
                                    "Corrupt native archive detected, re-downloading: {:?}",
                                    dest
                                );
                                tokio::fs::remove_file(&dest).await.ok();
                                self.download_manager
                                    .download_with_hash(&art.url, &dest, Some(&art.sha1))
                                    .await?;
                                if !Self::is_valid_zip(&dest) {
                                    bail!(
                                        "Native archive remains corrupt after redownload: {}",
                                        dest.display()
                                    );
                                }
                            }
                            tracing::debug!("Extracting native: {}", lib.name);
                            self.extract_native(&dest, natives_dir)?;
                        }
                        // Natives kommen NICHT in den Classpath
                    } else {
                        cp.push(dest.display().to_string());
                    }
                } else {
                    tracing::debug!("Library {} has no artifact", lib.name);
                }

                // Altes Format (pre-1.19): classifiers mit "natives-linux" key
                if let Some(natives_map) = &lib.natives {
                    if let Some(key) = natives_map.get(&os) {
                        if let Some(cls) = &dl.classifiers {
                            if let Some(nat) = cls.get(key) {
                                let dest = lib_dir.join(&nat.path);
                                if dest.exists() && !Self::is_valid_zip(&dest) {
                                    tracing::warn!("Corrupt legacy native archive detected, re-downloading: {:?}", dest);
                                    tokio::fs::remove_file(&dest).await.ok();
                                }
                                if !dest.exists() {
                                    tracing::info!("Downloading native (legacy): {}", lib.name);
                                    tokio::fs::create_dir_all(dest.parent().unwrap()).await?;
                                    self.download_manager
                                        .download_with_hash(&nat.url, &dest, Some(&nat.sha1))
                                        .await?;
                                }
                                if !Self::is_valid_zip(&dest) {
                                    bail!("Legacy native archive is corrupt: {}", dest.display());
                                }
                                self.extract_native(&dest, natives_dir)?;
                            }
                        }
                    }
                }
            } else {
                tracing::debug!("Library {} has no downloads", lib.name);
            }
        }

        tracing::info!("Vanilla libraries: {} entries in classpath", cp.len());
        Ok(join_classpath_entries(cp))
    }

    async fn download_assets(&self, info: &AssetIndexInfo, assets_dir: &Path) -> Result<()> {
        let idx_dir = assets_dir.join("indexes");
        let obj_dir = assets_dir.join("objects");
        tokio::fs::create_dir_all(&idx_dir).await?;
        tokio::fs::create_dir_all(&obj_dir).await?;

        let idx_path = idx_dir.join(format!("{}.json", info.id));
        if !idx_path.exists() {
            self.download_manager
                .download_with_hash(&info.url, &idx_path, Some(&info.sha1))
                .await?;
        }

        let idx: AssetIndex = serde_json::from_str(&tokio::fs::read_to_string(&idx_path).await?)?;
        let total = idx.objects.len();
        let mut done = 0;

        for asset in idx.objects.values() {
            let pre = &asset.hash[..2];
            let dest = obj_dir.join(pre).join(&asset.hash);
            if !dest.exists() {
                tokio::fs::create_dir_all(dest.parent().unwrap()).await?;
                let url = format!("{}/{}/{}", RESOURCES_URL, pre, asset.hash);
                self.download_manager
                    .download_with_hash(&url, &dest, Some(&asset.hash))
                    .await?;
                done += 1;
                if done % 200 == 0 {
                    tracing::info!("Assets: {}/{}", done, total);
                }
            }
        }
        Ok(())
    }

    fn extract_native(&self, jar: &Path, dir: &Path) -> Result<()> {
        let file = std::fs::File::open(jar)
            .map_err(|e| anyhow::anyhow!("Cannot open native JAR {:?}: {}", jar, e))?;
        let mut archive = zip::ZipArchive::new(file)
            .map_err(|e| anyhow::anyhow!("Cannot read native JAR {:?}: {}", jar, e))?;

        for i in 0..archive.len() {
            let mut f = archive.by_index(i)?;
            let name = f.name().to_string();

            // Überspringe Verzeichnisse und META-INF
            if name.ends_with('/') || name.starts_with("META-INF") {
                continue;
            }

            // Extrahiere nur .so / .dll / .dylib / .jnilib (alte macOS-Natives, z.B. jinput)
            let native_ext = [".so", ".dll", ".dylib", ".jnilib"]
                .iter()
                .any(|ext| name.ends_with(ext));
            if !native_ext {
                continue;
            }

            // LWJGL 3.3.2+ packt Natives nach Architektur:
            // linux/x64/org/lwjgl/liblwjgl.so
            // linux/arm64/org/lwjgl/liblwjgl.so  ← auf x86_64 NICHT extrahieren!
            // Prüfe ob der Pfad eine falsche Architektur enthält und überspringe sie.
            let arch = std::env::consts::ARCH; // "x86_64", "aarch64", "arm", ...
            let path_lower = name.to_lowercase();

            let wrong_arch = match arch {
                "x86_64" => {
                    path_lower.contains("/arm64/")
                        || path_lower.contains("/arm32/")
                        || path_lower.contains("/arm/")
                }
                "aarch64" => {
                    path_lower.contains("/x64/")
                        || path_lower.contains("/x86/")
                        || path_lower.contains("/arm32/")
                }
                "arm" => {
                    path_lower.contains("/x64/")
                        || path_lower.contains("/x86/")
                        || path_lower.contains("/arm64/")
                }
                _ => false,
            };
            if wrong_arch {
                tracing::debug!("Skipping wrong-arch native: {}", name);
                continue;
            }

            // Nur den Dateinamen (letztes Pfad-Segment) verwenden
            let file_name = std::path::Path::new(&name)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&name);

            let dest = dir.join(file_name);
            // Immer überschreiben – stellt sicher dass die Natives zur aktuellen LWJGL-Version passen
            tracing::debug!("Extracting native: {} -> {:?}", name, dest);
            if let Ok(mut out) = std::fs::File::create(&dest) {
                std::io::copy(&mut f, &mut out)?;
            }
        }
        Ok(())
    }

    fn find_java(&self) -> Result<String> {
        // 1. JAVA_HOME
        if let Ok(home) = std::env::var("JAVA_HOME") {
            let p = PathBuf::from(&home).join("bin").join(if cfg!(windows) {
                "java.exe"
            } else {
                "java"
            });
            if p.exists() {
                return Ok(p.display().to_string());
            }
        }

        // 2. Launcher's own managed Java
        let java_bin =
            defaults::java_dir()
                .join("bin")
                .join(if cfg!(windows) { "java.exe" } else { "java" });
        if java_bin.exists() {
            return Ok(java_bin.display().to_string());
        }

        let paths = if cfg!(target_os = "linux") {
            vec![
                "/usr/lib/jvm/java-21-openjdk-amd64/bin/java",
                "/usr/lib/jvm/java-17-openjdk-amd64/bin/java",
                "/usr/lib/jvm/java-21-openjdk/bin/java",
                "/usr/lib/jvm/java-17-openjdk/bin/java",
                "/usr/bin/java",
            ]
        } else {
            vec!["java"]
        };

        for p in paths {
            if Path::new(p).exists() {
                return Ok(p.to_string());
            }
        }

        if Command::new("java").arg("-version").hide_console_window().output().is_ok() {
            return Ok("java".to_string());
        }

        bail!("Java not found! Install Java 17+")
    }

    /// Findet oder installiert Java mit der passenden Version.
    /// `max_major`: Wenn gesetzt, wird NUR Java im Bereich [required_major, max_major] akzeptiert.
    ///              Wichtig für alte Forge-Versionen die Nashorn brauchen (Java ≤ 14).
    /// `arch`: Architektur, die die nativen Bibliotheken verlangen (nur auf Apple Silicon relevant).
    ///
    /// Auf macOS zählt nur genau `required_major`: Ein zufällig installiertes neueres JDK bricht
    /// alte Versionen (LWJGL 2, Mod-Loader); das passende Java lädt der Launcher selbst.
    async fn ensure_java_installed(
        &self,
        required_major: u32,
        max_major: Option<u32>,
        arch: JavaArch,
    ) -> Result<String> {
        let arch = java_platform::available_arch(required_major, arch);
        java_platform::check_rosetta(arch).await?;
        let java_bin_name = if cfg!(windows) { "java.exe" } else { "java" };

        let version_ok = |v: u32| -> bool {
            v >= required_major
                && max_major.is_none_or(|max| v <= max)
                && (!cfg!(target_os = "macos") || v == required_major)
        };

        let javaw_ok = |java_path: &str| -> bool {
            if !java_platform::arch_matches(Path::new(java_path), arch) {
                return false;
            }
            #[cfg(windows)]
            {
                let p = std::path::Path::new(java_path);
                if p.file_name().and_then(|n| n.to_str()) == Some("java.exe") {
                    let javaw = p.with_file_name("javaw.exe");
                    if !javaw.exists() {
                        tracing::warn!(
                            "javaw.exe fehlt neben java.exe: {:?} – überspringe diese Installation",
                            javaw
                        );
                        return false;
                    }
                }
            }
            let _ = java_path;
            true
        };

        let label = if let Some(max) = max_major {
            format!("Java {}-{}", required_major, max)
        } else {
            format!("Java {}+", required_major)
        };

        tracing::info!("Looking for {}", label);

        // 1. JAVA_HOME (nur wenn Version passt)
        if let Ok(home) = std::env::var("JAVA_HOME") {
            let p = PathBuf::from(&home).join("bin").join(java_bin_name);
            if p.exists() {
                let v = Self::java_major_version(&p.display().to_string()).await;
                if version_ok(v) && javaw_ok(&p.display().to_string()) {
                    tracing::info!("Using JAVA_HOME Java {}: {}", v, p.display());
                    return Ok(p.display().to_string());
                }
            }
        }

        // 2. Launcher-managed Java (per-version Verzeichnisse: java/java-8/, java/java-21/ etc.)
        let java_base_dir = defaults::java_dir();
        // Bestimme die Zielversion für Download/Managed: bei max_major nutze required_major,
        // sonst required_major (wie bisher)
        let target_version = required_major;

        let java_dir = java_base_dir.join(java_platform::managed_dir_name(target_version, arch));
        let java_bin = defaults::java_bin_in(&java_dir);
        if java_bin.exists() {
            let installed = Self::java_major_version(&java_bin.display().to_string()).await;
            if version_ok(installed) && javaw_ok(&java_bin.display().to_string()) {
                tracing::info!("Using managed Java {}: {}", installed, java_bin.display());
                return Ok(java_bin.display().to_string());
            }
        }
        // Auch andere managed-Versionen prüfen
        if java_base_dir.exists() {
            if let Ok(entries) = std::fs::read_dir(&java_base_dir) {
                for entry in entries.flatten() {
                    if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                        let candidate = defaults::java_bin_in(&entry.path());
                        if candidate.exists() {
                            let v =
                                Self::java_major_version(&candidate.display().to_string()).await;
                            if version_ok(v) && javaw_ok(&candidate.display().to_string()) {
                                tracing::info!("Using managed Java {}: {}", v, candidate.display());
                                return Ok(candidate.display().to_string());
                            }
                        }
                    }
                }
            }
        }
        // Legacy: altes einzelnes java/ Verzeichnis (Migration)
        let legacy_java_bin = java_base_dir.join("bin").join(java_bin_name);
        if legacy_java_bin.exists() {
            let v = Self::java_major_version(&legacy_java_bin.display().to_string()).await;
            if version_ok(v) && javaw_ok(&legacy_java_bin.display().to_string()) {
                tracing::info!(
                    "Using legacy managed Java {}: {}",
                    v,
                    legacy_java_bin.display()
                );
                return Ok(legacy_java_bin.display().to_string());
            }
        }

        // 3. System paths — Reihenfolge: bei max_major von niedrig nach hoch suchen
        let system_paths_low_first: &[&str] = if cfg!(target_os = "linux") {
            &[
                "/usr/lib/jvm/java-8-openjdk-amd64/bin/java",
                "/usr/lib/jvm/java-8-openjdk/bin/java",
                "/usr/lib/jvm/java-1.8.0-openjdk/bin/java",
                "/usr/lib/jvm/java-1.8.0-openjdk-amd64/bin/java",
                "/usr/lib/jvm/java-11-openjdk-amd64/bin/java",
                "/usr/lib/jvm/java-11-openjdk/bin/java",
                "/usr/lib/jvm/java-16-openjdk-amd64/bin/java",
                "/usr/lib/jvm/java-16-openjdk/bin/java",
                "/usr/lib/jvm/java-17-openjdk-amd64/bin/java",
                "/usr/lib/jvm/java-17-openjdk/bin/java",
                "/usr/lib/jvm/java-21-openjdk-amd64/bin/java",
                "/usr/lib/jvm/java-21-openjdk/bin/java",
                "/usr/bin/java",
            ]
        } else if cfg!(target_os = "windows") {
            &[
                "C:\\Program Files\\Eclipse Adoptium\\jre-8-hotspot\\bin\\java.exe",
                "C:\\Program Files\\Java\\jre1.8.0_411\\bin\\java.exe",
                "C:\\Program Files\\Java\\jdk1.8.0_411\\bin\\java.exe",
                "C:\\Program Files\\Eclipse Adoptium\\jdk-8-hotspot\\bin\\java.exe",
                "C:\\Program Files\\Eclipse Adoptium\\jre-11-hotspot\\bin\\java.exe",
                "C:\\Program Files\\Java\\jdk-11\\bin\\java.exe",
                "C:\\Program Files\\Eclipse Adoptium\\jdk-11-hotspot\\bin\\java.exe",
                "C:\\Program Files\\Eclipse Adoptium\\jre-17-hotspot\\bin\\java.exe",
                "C:\\Program Files\\Java\\jdk-17\\bin\\java.exe",
                "C:\\Program Files\\Eclipse Adoptium\\jdk-17-hotspot\\bin\\java.exe",
                "C:\\Program Files\\Eclipse Adoptium\\jre-21-hotspot\\bin\\java.exe",
                "C:\\Program Files\\Java\\jdk-21\\bin\\java.exe",
                "C:\\Program Files\\Eclipse Adoptium\\jdk-21-hotspot\\bin\\java.exe",
            ]
        } else {
            &["java"]
        };
        let system_paths_high_first: &[&str] = if cfg!(target_os = "linux") {
            &[
                "/usr/lib/jvm/java-21-openjdk-amd64/bin/java",
                "/usr/lib/jvm/java-17-openjdk-amd64/bin/java",
                "/usr/lib/jvm/java-21-openjdk/bin/java",
                "/usr/lib/jvm/java-17-openjdk/bin/java",
                "/usr/lib/jvm/java-16-openjdk-amd64/bin/java",
                "/usr/lib/jvm/java-16-openjdk/bin/java",
                "/usr/lib/jvm/java-11-openjdk-amd64/bin/java",
                "/usr/lib/jvm/java-11-openjdk/bin/java",
                "/usr/lib/jvm/java-8-openjdk-amd64/bin/java",
                "/usr/lib/jvm/java-8-openjdk/bin/java",
                "/usr/lib/jvm/java-1.8.0-openjdk/bin/java",
                "/usr/bin/java",
            ]
        } else if cfg!(target_os = "windows") {
            &[
                "C:\\Program Files\\Eclipse Adoptium\\jre-21-hotspot\\bin\\java.exe",
                "C:\\Program Files\\Java\\jdk-21\\bin\\java.exe",
                "C:\\Program Files\\Eclipse Adoptium\\jdk-21-hotspot\\bin\\java.exe",
                "C:\\Program Files\\Eclipse Adoptium\\jre-17-hotspot\\bin\\java.exe",
                "C:\\Program Files\\Java\\jdk-17\\bin\\java.exe",
                "C:\\Program Files\\Eclipse Adoptium\\jdk-17-hotspot\\bin\\java.exe",
                "C:\\Program Files\\Eclipse Adoptium\\jre-11-hotspot\\bin\\java.exe",
                "C:\\Program Files\\Java\\jdk-11\\bin\\java.exe",
                "C:\\Program Files\\Eclipse Adoptium\\jdk-11-hotspot\\bin\\java.exe",
                "C:\\Program Files\\Eclipse Adoptium\\jre-8-hotspot\\bin\\java.exe",
                "C:\\Program Files\\Java\\jre1.8.0_411\\bin\\java.exe",
                "C:\\Program Files\\Java\\jdk1.8.0_411\\bin\\java.exe",
                "C:\\Program Files\\Eclipse Adoptium\\jdk-8-hotspot\\bin\\java.exe",
            ]
        } else {
            &["java"]
        };

        // Bei max_major: niedrige Versionen zuerst (finde Java 8 vor Java 21)
        // Sonst: hohe Versionen zuerst (wie bisher)
        let system_paths: &[&str] = if max_major.is_some() {
            system_paths_low_first
        } else {
            system_paths_high_first
        };

        for p in system_paths {
            if Path::new(p).exists() {
                let v = Self::java_major_version(p).await;
                if version_ok(v) && javaw_ok(p) {
                    tracing::info!("Using system Java {}: {}", v, p);
                    return Ok(p.to_string());
                }
            }
        }

        // Windows: Dynamisch nach Java in Program Files suchen
        #[cfg(target_os = "windows")]
        {
            let search_dirs = [
                "C:\\Program Files\\Eclipse Adoptium",
                "C:\\Program Files\\Java",
                "C:\\Program Files\\Microsoft",
                "C:\\Program Files\\Zulu",
                "C:\\Program Files\\BellSoft",
                "C:\\Program Files (x86)\\Java",
            ];
            for dir in &search_dirs {
                let dir_path = Path::new(dir);
                if dir_path.exists() {
                    if let Ok(entries) = std::fs::read_dir(dir_path) {
                        for entry in entries.flatten() {
                            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                                let candidate = entry.path().join("bin").join("java.exe");
                                if candidate.exists() {
                                    let v =
                                        Self::java_major_version(&candidate.display().to_string())
                                            .await;
                                    if version_ok(v) && javaw_ok(&candidate.display().to_string()) {
                                        tracing::info!(
                                            "Using Windows system Java {}: {}",
                                            v,
                                            candidate.display()
                                        );
                                        return Ok(candidate.display().to_string());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // macOS: installierte JDKs mit vollem Pfad (Horizon braucht den Java-Ordner)
        for candidate in java_platform::macos_system_javas() {
            let path = candidate.display().to_string();
            if version_ok(Self::java_major_version(&path).await) && javaw_ok(&path) {
                tracing::info!("Using macOS system Java {}: {}", required_major, path);
                return Ok(path);
            }
        }

        // java / java.exe auf PATH testen (auf macOS oben schon mit vollem Pfad geprüft)
        let path_bin = if cfg!(windows) { "java.exe" } else { "java" };
        if !cfg!(target_os = "macos")
            && tokio::process::Command::new(path_bin)
                .arg("-version")
                .hide_console_window()
                .output()
                .await
                .is_ok()
        {
            let v = Self::java_major_version(path_bin).await;
            if version_ok(v) && javaw_ok(path_bin) {
                return Ok(path_bin.to_string());
            }
        }

        // 4. Auto-download from Adoptium
        tracing::info!("Downloading Java {} from Adoptium...", target_version);
        tokio::fs::create_dir_all(&java_dir).await?;
        self.download_java(&java_dir, target_version, arch).await?;
        let java_bin = defaults::java_bin_in(&java_dir);
        if java_bin.exists() {
            let v = Self::java_major_version(&java_bin.display().to_string()).await;
            if version_ok(v) {
                tracing::info!("Java {} installed: {}", v, java_bin.display());
                return Ok(java_bin.display().to_string());
            }
        }
        bail!(
            "{} installation failed. Please install {} manually.",
            label,
            label
        )
    }
    /// Returns the major version number of the given java binary (e.g. 21, 25).
    /// Returns 0 if the version cannot be determined.
    async fn java_major_version(java_bin: &str) -> u32 {
        // java -version writes to stderr, e.g.: openjdk version "21.0.2" 2024-01-16
        let Ok(out) = tokio::process::Command::new(java_bin)
            .arg("-version")
            .hide_console_window()
            .output()
            .await
        else {
            return 0;
        };
        let text = String::from_utf8_lossy(&out.stderr);
        for line in text.lines() {
            if line.contains("version \"") {
                if let Some(start) = line.find('"') {
                    let rest = &line[start + 1..];
                    if let Some(end) = rest.find('"') {
                        let ver = &rest[..end];
                        // "21.0.2" -> 21,  "1.8.0_392" -> 8
                        let raw = ver.split('.').next().unwrap_or("0");
                        let major: u32 = if raw == "1" {
                            ver.split('.')
                                .nth(1)
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(0)
                        } else {
                            raw.parse().unwrap_or(0)
                        };
                        if major > 0 {
                            return major;
                        }
                    }
                }
            }
        }
        0
    }
    async fn download_java(&self, java_dir: &Path, major: u32, arch: JavaArch) -> Result<()> {
        let os = if cfg!(target_os = "windows") {
            "windows"
        } else if cfg!(target_os = "macos") {
            "mac"
        } else {
            "linux"
        };
        let arch = arch.adoptium_name();
        // Java 16 (Minecraft 1.17) gibt es bei Adoptium nur als JDK
        let image = if major == 16 { "jdk" } else { "jre" };
        let url = format!(
            "https://api.adoptium.net/v3/binary/latest/{}/ga/{}/{}/{}/hotspot/normal/eclipse",
            major, os, arch, image
        );
        tracing::info!("Downloading Java {} {} ({}) from Adoptium...", major, image, arch);
        let archive_name = if cfg!(windows) {
            "java_download.zip"
        } else {
            "java_download.tar.gz"
        };
        let archive_path = java_dir.parent().unwrap_or(java_dir).join(archive_name);
        self.download_manager
            .download_file(&url, &archive_path, None::<fn(u64, u64)>)
            .await
            .map_err(|e| anyhow::anyhow!("Failed to download Java {}: {}", major, e))?;
        tracing::info!("Extracting Java {}...", major);
        if cfg!(windows) {
            let status = tokio::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", &format!(
                    "Expand-Archive -Path '{p}' -DestinationPath '{d}_tmp' -Force;                      $s=Get-ChildItem '{d}_tmp'|?{{$_.PSIsContainer}}|select -First 1;                      if($s){{Copy-Item \"$($s.FullName)\\*\" '{d}' -Recurse -Force}};                      Remove-Item '{d}_tmp' -Recurse -Force",
                    p = archive_path.display(), d = java_dir.display()
                )])
                .hide_console_window()
                .status().await?;
            if !status.success() {
                bail!("Failed to extract Java on Windows");
            }
        } else {
            let status = tokio::process::Command::new("tar")
                .args([
                    "-xzf",
                    &archive_path.display().to_string(),
                    "--strip-components=1",
                    "-C",
                    &java_dir.display().to_string(),
                ])
                .status()
                .await?;
            if !status.success() {
                bail!("Failed to extract Java archive with tar");
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let bin = defaults::java_bin_in(java_dir);
            if bin.exists() {
                let mut perms = std::fs::metadata(&bin)?.permissions();
                perms.set_mode(0o755);
                std::fs::set_permissions(&bin, perms)?;
            }
        }
        tokio::fs::remove_file(&archive_path).await.ok();
        tracing::info!("Java {} installation complete.", major);
        Ok(())
    }

    fn get_os() -> String {
        if cfg!(target_os = "windows") {
            "windows"
        } else if cfg!(target_os = "macos") {
            "osx"
        } else {
            "linux"
        }
        .to_string()
    }

    /// Prüft ob ein natives-JAR für das aktuelle Betriebssystem UND die aktuelle CPU-Architektur
    /// extrahiert werden soll.
    ///
    /// Hintergrund: Minecraft 1.21.5+ (LWJGL 3.4.1-snapshot) liefert separate Natives-JARs pro
    /// Betriebssystem-Architektur:
    ///   - natives-windows.jar          → Windows x86_64
    ///   - natives-windows-arm64.jar    → Windows ARM64
    ///   - natives-windows-x86.jar      → Windows 32-bit (veraltet)
    ///   - natives-linux.jar            → Linux x86_64
    ///   - natives-linux-arm64.jar      → Linux ARM64
    ///   - natives-linux-aarch64.jar    → Linux ARM64 (alternatives Namensschema)
    ///   - natives-macos.jar / natives-osx.jar  → macOS x86_64
    ///   - natives-macos-arm64.jar      → macOS Apple Silicon
    ///
    /// Nur das passende JAR extrahieren – sonst überschreiben arm64-DLLs die x64-DLLs!
    fn should_extract_native_for_platform(path: &str, os: &str) -> bool {
        let arch = std::env::consts::ARCH; // "x86_64", "aarch64", ...

        match os {
            "windows" => {
                if !path.contains("natives-windows") {
                    return false;
                }
                match arch {
                    "x86_64" => {
                        // Nur natives-windows (x64) – NICHT arm64 oder x86
                        !path.contains("natives-windows-arm64")
                            && !path.contains("natives-windows-x86")
                    }
                    "aarch64" => {
                        // Nur natives-windows-arm64
                        path.contains("natives-windows-arm64")
                    }
                    _ => {
                        // Fallback: nur wenn kein Architektur-Suffix vorhanden
                        !path.contains("natives-windows-arm64")
                            && !path.contains("natives-windows-x86")
                    }
                }
            }
            "linux" => {
                if !path.contains("natives-linux") {
                    return false;
                }
                match arch {
                    "x86_64" => {
                        // Nur natives-linux (x64) – NICHT arm64 / aarch64
                        !path.contains("natives-linux-arm64")
                            && !path.contains("natives-linux-aarch64")
                    }
                    "aarch64" => {
                        // Nur arm64/aarch64 Varianten
                        path.contains("natives-linux-arm64")
                            || path.contains("natives-linux-aarch64")
                    }
                    _ => {
                        !path.contains("natives-linux-arm64")
                            && !path.contains("natives-linux-aarch64")
                    }
                }
            }
            "osx" => {
                if !path.contains("natives-osx") && !path.contains("natives-macos") {
                    return false;
                }
                match arch {
                    "x86_64" => {
                        // Nur x64-Natives (ohne arm64-Suffix)
                        !path.contains("arm64")
                    }
                    "aarch64" => {
                        // Apple Silicon: natives-macos-arm64 bevorzugen, Fallback auf universale
                        path.contains("arm64")
                            || (!path.contains("natives-macos-arm64")
                                && !path.contains("natives-osx-arm64"))
                    }
                    _ => !path.contains("arm64"),
                }
            }
            _ => false,
        }
    }

    fn check_rules(&self, rules: &[Rule]) -> bool {
        let os = Self::get_os();
        for r in rules {
            if let Some(o) = &r.os {
                if let Some(n) = &o.name {
                    if r.action == "allow" && n != &os {
                        return false;
                    }
                    if r.action == "disallow" && n == &os {
                        return false;
                    }
                }
            }
        }
        true
    }
}

/// Sucht alle natives-JARs für das gegebene OS im libraries-Verzeichnis.
/// Inkludiert LWJGL, jtracy (Mojang 1.21.11+) und andere Minecraft-natives.
/// Filtert Architektur-spezifische Varianten (arm64, x86) für die aktuelle Plattform.
fn walkdir_lwjgl_natives(dir: &Path, os: &str) -> std::io::Result<Vec<PathBuf>> {
    let suffix = match os {
        "linux" => "-natives-linux",
        "windows" => "-natives-windows",
        "osx" => "-natives-macos",
        _ => "-natives-linux",
    };
    let arch = std::env::consts::ARCH;
    // Alle natives-JARs für das OS suchen
    let all = walkdir_find_natives_suffix(dir, &format!("{}.jar", suffix))?;
    // Architektur-spezifische Varianten inkludieren
    let arm_suffix = format!("{}-arm64.jar", suffix);
    let aarch64_suffix = format!("{}-aarch64.jar", suffix);
    let _x86_suffix = format!("{}-x86.jar", suffix);
    let mut arm_variants = walkdir_find_natives_suffix(dir, &arm_suffix)?;
    let mut aarch64_variants = walkdir_find_natives_suffix(dir, &aarch64_suffix)?;
    arm_variants.append(&mut aarch64_variants);

    // Welche JARs sollen für die aktuelle Architektur genutzt werden?
    let combined: Vec<PathBuf> = match arch {
        "x86_64" => all, // x64: nur natives ohne architektur-Suffix (arm64/x86 filtern)
        "aarch64" => {
            // ARM64: arm64-Varianten bevorzugen, sonst universelle
            if arm_variants.is_empty() {
                all
            } else {
                arm_variants
            }
        }
        _ => all,
    };

    // Nach relevanten LWJGL-Komponenten filtern
    Ok(combined
        .into_iter()
        .filter(|p| {
            let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let fname_lower = fname.to_lowercase();
            // Architektur-Suffix nochmals prüfen: keine arm64 auf x86_64 usw.
            let wrong_arch = match arch {
                "x86_64" => {
                    fname_lower.contains("-arm64")
                        || (fname_lower.contains("-x86.") && !fname_lower.contains("x86_64"))
                }
                "aarch64" => false, // arm64 nimmt alles
                _ => false,
            };
            if wrong_arch {
                return false;
            }
            fname_lower.starts_with("lwjgl")
                || fname_lower.contains("glfw")
                || fname_lower.contains("openal")
                || fname_lower.contains("jemalloc")
                || fname_lower.contains("stb")
                || fname_lower.contains("freetype")
                || fname_lower.contains("jtracy")
                || fname_lower.contains("tinyfd")
        })
        .collect())
}

/// Durchsucht `dir` rekursiv nach JARs die `suffix` im Dateinamen haben.
fn walkdir_find_natives_suffix(dir: &Path, suffix: &str) -> std::io::Result<Vec<PathBuf>> {
    let mut results = Vec::new();
    if !dir.is_dir() {
        return Ok(results);
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            if let Ok(mut sub) = walkdir_find_natives_suffix(&path, suffix) {
                results.append(&mut sub);
            }
        } else if path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.ends_with(suffix))
            .unwrap_or(false)
        {
            results.push(path);
        }
    }
    Ok(results)
}

#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::types::version::ModLoader;

    /// Startet ein echtes Minecraft (offline) über den normalen Startweg und wartet, bis das
    /// Spiel seinen Ton geladen hat – dann stehen Java, Natives und Fenster. Danach wird es beendet.
    /// Mit eigenem `HOME` bleibt der echte Launcher-Ordner unberührt:
    /// `HOME=/tmp/lion LION_LIVE=fabric:1.20.1 cargo test live_launch -- --ignored --nocapture`
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "benötigt Internet, lädt mehrere hundert MB und öffnet Minecraft"]
    async fn live_launch() {
        crate::utils::logging::init_logging();
        let target = std::env::var("LION_LIVE").unwrap_or_else(|_| "vanilla:1.21.1".to_string());
        let (loader, version) = target.split_once(':').expect("loader:version");
        let loader = match loader {
            "fabric" => ModLoader::Fabric,
            "quilt" => ModLoader::Quilt,
            "forge" => ModLoader::Forge,
            "neoforge" => ModLoader::NeoForge,
            _ => ModLoader::Vanilla,
        };
        let mut profile =
            Profile::new(target.clone(), version.to_string(), loader, "latest".to_string());
        profile.memory_mb = Some(2048);

        MinecraftLauncher::new()
            .unwrap()
            .launch(&profile, "LionTest", "00000000000000000000000000000000", None)
            .await
            .expect("launch");

        let log = profile.game_dir.join("logs").join("latest.log");
        let mut loaded = false;
        for _ in 0..180 {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            let text = std::fs::read(&log).unwrap_or_default();
            let text = String::from_utf8_lossy(&text);
            loaded = text.contains("Sound engine started") || text.contains("OpenAL initialized");
            if loaded || !get_running_profile_ids().contains(&profile.id) {
                break;
            }
        }
        kill_running_process(&profile.id);
        assert!(loaded, "{target}: Spiel nicht geladen, siehe {}", log.display());
    }
}
