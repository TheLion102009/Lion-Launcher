//! Sandbox für Minecraft und lokale Server.
//!
//! Mods und Plugins sind fremde Programme. Ohne Schutz darf eine schädliche Mod alles, was der
//! Spieler darf: Browser-Passwörter und Discord-Tokens lesen, die Anmeldung des Launchers
//! kopieren, sich in den Autostart eintragen oder andere Mods infizieren.
//!
//! Das Betriebssystem setzt deshalb für das Spiel durch:
//! - **Schreiben** nur in den eigenen Profil-Ordner (Java, Bibliotheken und andere Profile nicht)
//! - **Lesen** im Benutzerordner nur das, was das Spiel braucht
//! - **kein** Starten fremder Programme außerhalb, kein Autostart, kein Schlüsselbund
//! - Internet, Grafik, Ton und Controller laufen direkt weiter – es gibt keine virtuelle Maschine
//!   und damit keinen messbaren Leistungsverlust
//!
//! macOS: Seatbelt ([`macos`]), Linux: Bubblewrap ([`linux`]). Unter Windows gibt es den Schutz
//! noch nicht; [`status`] sagt das der Oberfläche.
//!
//! Was eine Sandbox nicht kann: Die Minecraft-Sitzung selbst muss das Spiel kennen, also kann
//! auch eine Mod sie lesen.

use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod open_requests;

pub use open_requests::start as start_open_requests;

/// Ordner im Profil, den die Sandbox als Benutzer- und Temp-Ordner bekommt.
const PRIVATE_DIR: &str = ".sandbox";

/// Was der geschützte Prozess darf. Alle Pfade sind aufgelöst (keine Symlinks).
#[derive(Debug, Clone, Default)]
#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
struct Policy {
    /// Benutzerordner: für den Prozess unsichtbar bis auf die Ausnahmen unten.
    user_home: PathBuf,
    /// Launcher-Ordner (Anmeldung, Freunde-Schlüssel, andere Profile): ebenso unsichtbar.
    launcher_dir: PathBuf,
    read_only: Vec<PathBuf>,
    read_write: Vec<PathBuf>,
    /// Ersatz für Benutzer- und Temp-Ordner (liegen im Profil)
    private_home: PathBuf,
    private_tmp: PathBuf,
    /// Ordner mit dem Ersatz für `open`/`xdg-open` (siehe [`open_requests`])
    helpers: PathBuf,
    /// Symlinks des Spielers auf dem Weg zum Launcher-Ordner: (Link, Ziel)
    links: Vec<(PathBuf, PathBuf)>,
}

/// Zustand für die Oberfläche.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Status {
    /// Kann dieses System das Spiel schützen?
    pub available: bool,
    /// Ist der Schutz in den Einstellungen an?
    pub enabled: bool,
    /// Warum es nicht geht (leer, wenn `available`).
    pub reason: String,
}

pub async fn status() -> Status {
    let support = support().await;
    Status {
        available: support.is_ok(),
        enabled: enabled().await,
        reason: support.err().unwrap_or_default(),
    }
}

async fn enabled() -> bool {
    crate::gui::settings::load_config()
        .await
        .map_or(true, |config| config.sandbox)
}

/// `Err` nennt den Grund, warum es auf diesem System keinen Schutz gibt.
async fn support() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    return macos::support();
    #[cfg(target_os = "linux")]
    return tokio::task::spawn_blocking(linux::support)
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    Err("Unter diesem System gibt es den geschützten Start noch nicht.".to_string())
}

/// Packt einen fertigen Startbefehl in die Sandbox. `own_dir` ist der Profil- bzw. Server-Ordner.
///
/// Programm, Argumente, Umgebung und Arbeitsordner werden übernommen. Ein-/Ausgabe
/// (`stdin`/`stdout`/`stderr`) muss der Aufrufer danach setzen – `Command` gibt sie nicht her.
///
/// Geht der Schutz hier nicht, startet das Spiel ungeschützt und der Spieler bekommt einen
/// Hinweis. Ist er in den Einstellungen aus, passiert nichts.
pub async fn protect(command: Command, own_dir: &Path) -> Command {
    if !enabled().await {
        tracing::warn!("Sandbox ist in den Einstellungen ausgeschaltet");
        return command;
    }
    let wrapped = match support().await {
        Ok(()) => wrap(&command, own_dir),
        Err(reason) => Err(reason),
    };
    match wrapped {
        Ok(wrapped) => {
            tracing::info!("Sandbox aktiv für {}", own_dir.display());
            #[cfg(target_os = "macos")]
            open_requests::watch_log(own_dir);
            wrapped
        }
        Err(reason) => {
            tracing::warn!("Start ohne Sandbox: {}", reason);
            crate::core::minecraft::add_launch_warning(format!(
                "Minecraft startet ohne Schutz vor schädlichen Mods: {reason}"
            ));
            command
        }
    }
}

fn wrap(command: &Command, own_dir: &Path) -> Result<Command, String> {
    let policy = build_policy(command, own_dir).map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    let mut wrapped = macos::wrap(command, &policy);
    #[cfg(target_os = "linux")]
    let mut wrapped = linux::wrap(command, &policy).map_err(|e| e.to_string())?;
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let mut wrapped = {
        let _ = &policy;
        Command::new(command.get_program())
    };

    if let Some(dir) = command.get_current_dir() {
        wrapped.current_dir(dir);
    }
    // Zugangsdaten aus der Umgebung des Launchers gehen das Spiel nichts an
    for (key, _) in std::env::vars_os() {
        if is_secret_variable(&key.to_string_lossy()) {
            wrapped.env_remove(key);
        }
    }
    for (key, value) in command.get_envs() {
        match value {
            Some(value) => wrapped.env(key, value),
            None => wrapped.env_remove(key),
        };
    }
    // Links aus dem Spiel öffnet der Launcher (siehe `open_requests`)
    let path = std::env::var_os("PATH").unwrap_or_default();
    let paths = std::iter::once(policy.helpers.clone()).chain(std::env::split_paths(&path));
    if let Ok(joined) = std::env::join_paths(paths) {
        wrapped.env("PATH", joined);
    }
    Ok(wrapped)
}

fn build_policy(command: &Command, own_dir: &Path) -> std::io::Result<Policy> {
    let launcher_path = crate::config::defaults::launcher_dir();
    let launcher_dir = launcher_path.canonicalize()?;
    let own_dir = own_dir.canonicalize()?;
    let user_home = directories::BaseDirs::new()
        .map(|dirs| dirs.home_dir().to_path_buf())
        .ok_or_else(|| std::io::Error::other("Benutzerordner nicht gefunden"))?;
    let user_home = user_home.canonicalize()?;

    let private = own_dir.join(PRIVATE_DIR);
    let private_home = private.join("home");
    let private_tmp = private.join("tmp");
    // Reste des letzten Starts (entpackte Bibliotheken von Mods)
    std::fs::remove_dir_all(&private_tmp).ok();
    std::fs::create_dir_all(&private_tmp)?;
    std::fs::create_dir_all(&private_home)?;
    let helpers = open_requests::install_helpers(&launcher_dir)?;

    let mut read_only: Vec<PathBuf> =
        ["java", "libraries", "versions", "assets", "runtime", "horizon"]
            .iter()
            .map(|name| launcher_dir.join(name))
            .collect();
    read_only.push(helpers.clone());
    read_only.extend(program_root(Path::new(command.get_program())));
    read_only.extend(command.get_args().filter_map(|arg| agent_path(&arg.to_string_lossy())));

    // Minecraft legt geladene Skins neben die Assets
    let skins = launcher_dir.join("assets").join("skins");
    std::fs::create_dir_all(&skins)?;
    let mut read_write = vec![
        own_dir.clone(),
        skins,
        open_requests::requests_dir(&launcher_dir)?,
    ];
    // Horizon hält hier Sperren, solange es läuft (siehe `horizon::leases`)
    read_write.push(crate::core::horizon::run_leases_dir());
    read_write.extend(linked_folders(&own_dir, &user_home, &launcher_dir));

    let resolve = |paths: Vec<PathBuf>| -> Vec<PathBuf> {
        paths.iter().filter_map(|p| p.canonicalize().ok()).collect()
    };
    Ok(Policy {
        links: links_on_the_way(&launcher_path, &user_home),
        user_home,
        launcher_dir,
        read_only: resolve(read_only),
        read_write: resolve(read_write),
        private_home,
        private_tmp,
        helpers,
    })
}

/// Wer z.B. `~/.local/share` auf eine andere Platte gelegt hat, erreicht den Launcher-Ordner nur
/// über einen Symlink im (sonst unsichtbaren) Benutzerordner.
fn links_on_the_way(path: &Path, user_home: &Path) -> Vec<(PathBuf, PathBuf)> {
    path.ancestors()
        .filter(|part| part.is_symlink())
        .filter_map(|link| {
            let real_link = link.parent()?.canonicalize().ok()?.join(link.file_name()?);
            Some((real_link, link.canonicalize().ok()?))
        })
        .filter(|(link, _)| link.starts_with(user_home))
        .collect()
}

/// Ordner des Programms: `…/bin/java` → die ganze Java-Installation, sonst sein eigener Ordner.
fn program_root(program: &Path) -> Option<PathBuf> {
    let program = program.canonicalize().ok()?;
    let dir = program.parent()?;
    if dir.file_name().is_some_and(|name| name == "bin") {
        dir.parent().map(Path::to_path_buf)
    } else {
        Some(dir.to_path_buf())
    }
}

/// Datei eines Java-Agenten, den der Spieler in den Java-Argumenten eingetragen hat.
fn agent_path(arg: &str) -> Option<PathBuf> {
    let rest = arg
        .strip_prefix("-javaagent:")
        .or_else(|| arg.strip_prefix("-agentpath:"))?;
    let path = PathBuf::from(rest.split('=').next()?);
    path.is_absolute().then_some(path)
}

/// Ziele von Symlinks im Profil (z.B. `saves` auf einer anderen Platte). In der Sandbox lassen
/// sich keine Symlinks anlegen, also stammen sie vom Spieler. Ein Link auf den ganzen
/// Benutzer- oder Launcher-Ordner würde den Schutz aufheben und zählt deshalb nicht.
fn linked_folders(own_dir: &Path, user_home: &Path, launcher_dir: &Path) -> Vec<PathBuf> {
    walkdir::WalkDir::new(own_dir)
        .min_depth(1)
        .max_depth(2)
        .into_iter()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path_is_symlink())
        .filter_map(|entry| entry.path().canonicalize().ok())
        .filter(|target| !user_home.starts_with(target) && !launcher_dir.starts_with(target))
        .collect()
}

fn is_secret_variable(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    ["TOKEN", "SECRET", "PASSWORD", "PASSWD", "API_KEY", "CREDENTIAL"]
        .iter()
        .any(|part| name.contains(part))
        || ["SSH_", "AWS_", "GPG_", "DBUS_SESSION_BUS"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

/// PID des Spiels selbst. Bubblewrap läuft als Elternprozess davor; beendet und gemessen werden
/// muss aber das Spiel. Auf macOS ersetzt sich `sandbox-exec` durch das Spiel, die PID stimmt.
pub async fn game_pid(pid: u32) -> u32 {
    #[cfg(target_os = "linux")]
    return tokio::task::spawn_blocking(move || linux::game_pid(pid))
        .await
        .unwrap_or(pid);
    #[cfg(not(target_os = "linux"))]
    pid
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_removed_from_the_environment() {
        for name in ["GITHUB_TOKEN", "AWS_ACCESS_KEY_ID", "SSH_AUTH_SOCK", "my_api_key"] {
            assert!(is_secret_variable(name), "{name}");
        }
        for name in ["PATH", "HOME", "LANG", "DISPLAY", "WAYLAND_DISPLAY", "LD_LIBRARY_PATH"] {
            assert!(!is_secret_variable(name), "{name}");
        }
    }

    #[test]
    fn java_agents_stay_readable() {
        assert_eq!(
            agent_path("-javaagent:/opt/agent.jar=port=1"),
            cfg!(unix).then(|| PathBuf::from("/opt/agent.jar"))
        );
        assert_eq!(agent_path("-javaagent:agent.jar"), None);
        assert_eq!(agent_path("-Xmx2G"), None);
    }

    #[cfg(unix)]
    #[test]
    fn links_to_the_whole_home_are_ignored() {
        let root = std::env::temp_dir().join(format!("lion-sandbox-links-{}", std::process::id()));
        let home = root.join("home");
        let launcher = home.join("launcher");
        let profile = launcher.join("profile");
        let worlds = root.join("worlds");
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::create_dir_all(&worlds).unwrap();
        let root = root.canonicalize().unwrap();
        std::os::unix::fs::symlink(&worlds, profile.join("saves")).unwrap();
        std::os::unix::fs::symlink(&home, profile.join("mods")).unwrap();
        let found = linked_folders(
            &profile,
            &home.canonicalize().unwrap(),
            &launcher.canonicalize().unwrap(),
        );
        std::fs::remove_dir_all(&root).ok();
        assert_eq!(found, vec![root.join("worlds")]);
    }
}
