//! Laufzeit-Registrierung („runtime leases“) des Horizon-Launchers.
//!
//! Sobald es im Datenordner des Horizon-Launchers (`HORIZON_LAUNCHER_HOME`) einen Ordner
//! `run-leases/` gibt – angelegt von dessen Werkzeugen, z.B. beim Bau nativer Mods –, startet
//! `horizon-client` nur noch, wenn jeder genutzte Ordner darin registriert ist; sonst bricht es
//! mit „… isn't registered by the launcher“ (Exit-Code 78) ab. So schützt der Horizon-Launcher
//! laufende Spiele vor seiner Aufräumfunktion.
//!
//! Hier geschieht dasselbe wie in Horizons `runtime_leases::lease_units` (Crate
//! `horizon-mod-package`): Für jeden Ordner, den das Spiel prüft (`holder::lease_paths`: Build,
//! Ressourcen und ihre Elternordner im Datenordner), wird `run-leases/<sha256("dev:ino")>`
//! angelegt. Die eigentlichen Sperren hält das Spiel danach selbst, solange es läuft.

use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};

pub(super) const REGISTRY: &str = "run-leases";
const GATE: &str = "gate";

/// Registriert die Ordner, die `program` mit diesen Ressourcen und diesem Spielordner prüft.
/// Ohne `run-leases/` prüft das Spiel nichts – dann bleibt auch hier alles unverändert.
pub fn register(data: &Path, program: &Path, resources: &Path, game_dir: &Path) -> io::Result<()> {
    let registry = data.join(REGISTRY);
    if !registry.is_dir() {
        return Ok(());
    }
    create_key(&registry, GATE)?;
    for unit in lease_paths(data, program, &[resources, game_dir])? {
        create_key(&registry, &key(&identity(&unit)?))?;
    }
    Ok(())
}

/// Ordner, die das Spiel als registriert erwartet (wie `holder::lease_paths`): sein
/// Programmordner, alle übergebenen Ordner im Datenordner und deren Elternordner bis dorthin.
fn lease_paths(data: &Path, program: &Path, candidates: &[&Path]) -> io::Result<Vec<PathBuf>> {
    let data = std::fs::canonicalize(data)?;
    let program_dir = std::fs::canonicalize(program.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    // Auf macOS liegt das Programm in der App des Builds
    let install = if program_dir.ends_with("Horizon.app/Contents/MacOS") {
        program_dir.ancestors().nth(3).unwrap_or(&program_dir).to_path_buf()
    } else {
        program_dir.clone()
    };
    let mut paths = vec![install.clone()];
    if program_dir != install {
        paths.push(program_dir);
    }
    for candidate in candidates {
        let Ok(path) = std::fs::canonicalize(candidate) else {
            continue;
        };
        if path.starts_with(&data) && !paths.contains(&path) {
            paths.push(path);
        }
    }
    for leaf in paths.clone() {
        for parent in leaf.ancestors().skip(1).take_while(|p| *p != data) {
            if !parent.starts_with(&data) {
                break;
            }
            if !paths.iter().any(|p| p == parent) {
                paths.push(parent.to_path_buf());
            }
        }
    }
    Ok(paths)
}

/// Name der Registrierung: SHA-256 von `"<Gerät>:<Inode>"` des Ordners.
fn key(identity: &(u64, u64)) -> String {
    hex::encode(Sha256::digest(format!("{}:{}", identity.0, identity.1)))
}

/// Legt eine leere Registrierung an (eine schon vorhandene bleibt, wie sie ist).
fn create_key(registry: &Path, name: &str) -> io::Result<()> {
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(registry.join(name))
    {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

/// Gerät und Inode eines Ordners – unter Windows Seriennummer des Laufwerks und Datei-Index,
/// genau wie `cap_fs_ext::MetadataExt` sie liefert.
#[cfg(windows)]
fn identity(dir: &Path) -> io::Result<(u64, u64)> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT,
    };
    let handle = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(dir)?;
    // SAFETY: ein gültiger, offener Handle und ein beschreibbarer Puffer der richtigen Größe
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(handle.as_raw_handle() as _, &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    Ok((u64::from(info.dwVolumeSerialNumber), index))
}

#[cfg(unix)]
fn identity(dir: &Path) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(dir)?;
    Ok((meta.dev(), meta.ino()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_match_the_horizon_launcher() {
        // Von Horizons Werkzeug für diese Identität angelegter Schlüssel
        assert_eq!(
            key(&(2968150514, 2251799814478299)),
            "1fe23e015079633308f7fffc8c7b910db42b115fd821c275f3b8b93f8676f2b1"
        );
    }

    /// Registriert die installierten Builds wie ein Start aus Lion (auch native Bauten, die die
    /// Ressourcen ihres Grund-Builds nutzen).
    #[test]
    #[ignore = "ändert den echten Horizon-Datenordner"]
    fn register_installed_builds() {
        use super::super::build;
        let data = build::launcher_home();
        let game_dir = std::env::temp_dir();
        let Some(base) = build::installed_builds()
            .into_iter()
            .find(|id| id.starts_with("nightly-"))
        else {
            return;
        };
        let resources = build::resources_dir(&base);
        for entry in std::fs::read_dir(data.join("versions")).unwrap().flatten() {
            let program = build::client_binary(&entry.file_name().to_string_lossy());
            if program.is_file() {
                register(&data, &program, &resources, &game_dir).unwrap();
                println!("registriert: {}", program.display());
            }
        }
    }

    #[test]
    fn registers_build_resources_and_their_parents() {
        let data = std::env::temp_dir().join("lion-horizon-leases-test");
        std::fs::remove_dir_all(&data).ok();
        let build = data.join("versions").join("nightly-test");
        let resources = build.join(".local").join("horizon-client").join("26.3");
        std::fs::create_dir_all(&resources).unwrap();
        let game_dir = std::env::temp_dir().join("lion-horizon-leases-game");
        std::fs::create_dir_all(&game_dir).unwrap();
        let program = build.join("horizon-client.exe");

        // Ohne Registry passiert nichts
        register(&data, &program, &resources, &game_dir).unwrap();
        assert!(!data.join(REGISTRY).exists());

        std::fs::create_dir_all(data.join(REGISTRY)).unwrap();
        register(&data, &program, &resources, &game_dir).unwrap();
        let mut expected: Vec<String> = [
            build.clone(),
            resources.clone(),
            resources.parent().unwrap().to_path_buf(),
            build.join(".local"),
            data.join("versions"),
        ]
        .iter()
        .map(|dir| key(&identity(dir).unwrap()))
        .collect();
        expected.push(GATE.into());
        expected.sort();
        let mut found: Vec<String> = std::fs::read_dir(data.join(REGISTRY))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        found.sort();
        // Der Spielordner liegt außerhalb des Datenordners und wird nicht registriert
        assert_eq!(found, expected);
        // Ein zweiter Start ändert nichts
        register(&data, &program, &resources, &game_dir).unwrap();
        assert_eq!(std::fs::read_dir(data.join(REGISTRY)).unwrap().count(), expected.len());
        std::fs::remove_dir_all(&data).ok();
        std::fs::remove_dir_all(&game_dir).ok();
    }
}
