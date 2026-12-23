//! Sprachausgabe (Erzähler) unter Linux.
//!
//! Minecraft lädt beim Start über JNA `libflite` und die Stimme `libflite_cmu_us_kal16`.
//! Fehlen sie, schreibt jedes Spiel „Error while loading the narrator“ samt langem Stacktrace
//! ins Log und der Erzähler bleibt stumm. Hat das System kein flite, stellt der Launcher die
//! Bibliotheken selbst bereit: aus dem offiziellen Debian-Paket (per SHA-256 geprüft), einmalig
//! in den Launcher-Ordner entpackt. Spieler müssen nichts installieren.

use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Debian-Paket `libflite1` aus Bookworm (braucht glibc ≥ 2.33 und libasound).
const PACKAGE_VERSION: &str = "2.2-5";

/// (Datei im Paket, Name unter dem sie geladen wird)
const LIBRARIES: [(&str, &str); 4] = [
    ("libflite.so.2.2", "libflite.so.1"),
    ("libflite_usenglish.so.2.2", "libflite_usenglish.so.1"),
    ("libflite_cmulex.so.2.2", "libflite_cmulex.so.1"),
    ("libflite_cmu_us_kal16.so.2.2", "libflite_cmu_us_kal16.so.1"),
];

/// Namen, unter denen Minecraft (JNA) die Bibliotheken sucht
const JNA_NAMES: [(&str, &str); 2] = [
    ("libflite.so", "libflite.so.1"),
    ("libflite_cmu_us_kal16.so", "libflite_cmu_us_kal16.so.1"),
];

struct Package {
    arch: &'static str,
    sha256: &'static str,
}

fn package() -> Option<Package> {
    match std::env::consts::ARCH {
        "x86_64" => Some(Package {
            arch: "amd64",
            sha256: "bfa8c591f1b47730b30b372ec38e02918a1c9795eada67684e1746390ad2f061",
        }),
        "aarch64" => Some(Package {
            arch: "arm64",
            sha256: "a32d8cfe4eda5e98dc4332ffb2520d3fb65565265bb869eb101f6b8b21f0115d",
        }),
        _ => None,
    }
}

fn package_urls(package: &Package) -> [String; 2] {
    let file = format!("libflite1_{PACKAGE_VERSION}_{}.deb", package.arch);
    [
        format!("https://deb.debian.org/debian/pool/main/f/flite/{file}"),
        // Dauerhafte Kopie, falls das Paket aus dem Hauptarchiv verschwindet
        format!("https://snapshot.debian.org/archive/debian/20230701T000000Z/pool/main/f/flite/{file}"),
    ]
}

/// Ordner mit den vom Launcher bereitgestellten Bibliotheken.
fn install_dir() -> PathBuf {
    crate::config::defaults::launcher_dir()
        .join("runtime")
        .join(format!("flite-{PACKAGE_VERSION}"))
}

/// Hat das System die Stimme schon (z. B. Paket `flite` bzw. `libflite1`)?
fn system_has_flite() -> bool {
    let mut dirs: Vec<PathBuf> = [
        "/usr/lib",
        "/usr/lib64",
        "/usr/local/lib",
        "/lib",
        "/lib64",
        "/usr/lib/x86_64-linux-gnu",
        "/usr/lib/aarch64-linux-gnu",
        "/lib/x86_64-linux-gnu",
        "/lib/aarch64-linux-gnu",
        // Flatpak
        "/app/lib",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    if let Some(paths) = std::env::var_os("LD_LIBRARY_PATH") {
        dirs.extend(std::env::split_paths(&paths));
    }
    dirs.iter().any(|dir| {
        std::fs::read_dir(dir).is_ok_and(|entries| {
            entries
                .flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with("libflite_cmu_us_kal16.so"))
        })
    })
}

fn is_complete(dir: &Path) -> bool {
    LIBRARIES.iter().all(|(_, name)| dir.join(name).is_file())
        && JNA_NAMES.iter().all(|(link, _)| dir.join(link).exists())
}

/// Liest eine Datei aus einem `ar`-Archiv (Format der `.deb`-Pakete).
fn ar_member(archive: &[u8], wanted: &str) -> Option<Vec<u8>> {
    let mut rest = archive.strip_prefix(b"!<arch>\n")?;
    while rest.len() >= 60 {
        let header = &rest[..60];
        let name = String::from_utf8_lossy(&header[..16]);
        let name = name.trim_end().trim_end_matches('/');
        let size: usize = String::from_utf8_lossy(&header[48..58]).trim().parse().ok()?;
        let data = rest.get(60..60 + size)?;
        if name == wanted {
            return Some(data.to_vec());
        }
        // Einträge sind auf gerade Längen aufgefüllt
        let next = 60 + size + (size % 2);
        rest = rest.get(next..)?;
    }
    None
}

/// Entpackt die benötigten Bibliotheken aus dem Paket in `dest`.
fn extract_package(deb: &[u8], dest: &Path) -> Result<(), String> {
    let compressed = ar_member(deb, "data.tar.xz").ok_or("Das Paket enthält kein data.tar.xz")?;
    let mut tar_bytes = Vec::new();
    lzma_rs::xz_decompress(&mut std::io::Cursor::new(compressed), &mut tar_bytes)
        .map_err(|e| format!("Paket konnte nicht entpackt werden: {e:?}"))?;

    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let mut archive = tar::Archive::new(std::io::Cursor::new(tar_bytes));
    let mut found = 0;
    for entry in archive.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path().map_err(|e| e.to_string())?.to_path_buf();
        let file_name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let target = if let Some((_, name)) = LIBRARIES.iter().find(|(file, _)| *file == file_name) {
            found += 1;
            dest.join(name)
        } else if file_name == "copyright" {
            // Lizenzhinweis von flite mit ablegen
            dest.join("COPYRIGHT")
        } else {
            continue;
        };
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        std::fs::write(&target, bytes).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).map_err(|e| e.to_string())?;
        }
    }
    if found != LIBRARIES.len() {
        return Err(format!("Im Paket fehlen Bibliotheken ({found} von {})", LIBRARIES.len()));
    }
    #[cfg(unix)]
    for (link, target) in JNA_NAMES {
        std::os::unix::fs::symlink(target, dest.join(link)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

async fn download(package: &Package) -> Result<Vec<u8>, String> {
    let mut last_error = String::new();
    for url in package_urls(package) {
        let response = crate::core::http::HTTP_CLIENT
            .get(&url)
            .timeout(Duration::from_secs(300))
            .send()
            .await
            .and_then(|r| r.error_for_status());
        let bytes = match response {
            Ok(response) => response.bytes().await,
            Err(e) => {
                last_error = e.to_string();
                continue;
            }
        };
        match bytes {
            Ok(bytes) => {
                let hash = hex::encode(Sha256::digest(&bytes));
                if hash == package.sha256 {
                    return Ok(bytes.to_vec());
                }
                last_error = format!("Prüfsumme stimmt nicht ({url})");
            }
            Err(e) => last_error = e.to_string(),
        }
    }
    Err(last_error)
}

async fn install(dir: &Path) -> Result<(), String> {
    let package = package().ok_or("Für diese Prozessor-Architektur gibt es kein Paket")?;
    let deb = download(&package).await?;
    let staging = dir.with_extension("tmp");
    let target = dir.to_path_buf();
    tokio::task::spawn_blocking(move || {
        if staging.exists() {
            std::fs::remove_dir_all(&staging).map_err(|e| e.to_string())?;
        }
        extract_package(&deb, &staging)?;
        if target.exists() {
            std::fs::remove_dir_all(&target).map_err(|e| e.to_string())?;
        }
        std::fs::rename(&staging, &target).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

static INSTALL_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Nach einem Fehlschlag (z. B. offline) nicht bei jedem Spielstart erneut versuchen
static INSTALL_FAILED: AtomicBool = AtomicBool::new(false);

/// Ordner mit flite-Bibliotheken, die der Spielprozess zusätzlich braucht – `None`, wenn das
/// System sie schon hat, es kein Linux ist oder sie (noch) nicht bereitgestellt werden konnten.
/// Ein Fehlschlag verhindert nie den Spielstart, dann fehlt nur der Erzähler.
pub async fn ensure() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") || system_has_flite() {
        return None;
    }
    let dir = install_dir();
    if is_complete(&dir) {
        return Some(dir);
    }
    if INSTALL_FAILED.load(Ordering::Relaxed) {
        return None;
    }
    let _guard = INSTALL_LOCK.lock().await;
    if is_complete(&dir) {
        return Some(dir);
    }
    tracing::info!("Stelle die Sprachausgabe (flite {PACKAGE_VERSION}) für Minecraft bereit…");
    match install(&dir).await {
        Ok(()) => {
            tracing::info!("Sprachausgabe bereit: {}", dir.display());
            Some(dir)
        }
        Err(e) => {
            tracing::warn!("Sprachausgabe (flite) konnte nicht bereitgestellt werden: {e}");
            INSTALL_FAILED.store(true, Ordering::Relaxed);
            None
        }
    }
}

/// Beim Launcher-Start schon im Hintergrund vorbereiten, damit der erste Spielstart nicht wartet.
pub fn prefetch() {
    if cfg!(target_os = "linux") {
        tauri::async_runtime::spawn(async {
            ensure().await;
        });
    }
}

/// `LD_LIBRARY_PATH` für den Spielprozess: der flite-Ordner vor den bisherigen Pfaden.
/// So findet JNA `libflite.so` und der Linker die abhängigen Bibliotheken.
pub fn library_path_env(dir: &Path) -> std::ffi::OsString {
    let mut paths = vec![dir.to_path_buf()];
    if let Some(existing) = std::env::var_os("LD_LIBRARY_PATH") {
        paths.extend(std::env::split_paths(&existing));
    }
    std::env::join_paths(paths).unwrap_or_else(|_| dir.as_os_str().to_os_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ar_archive(members: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = b"!<arch>\n".to_vec();
        for (name, data) in members {
            let header = format!("{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n", format!("{name}/"), 0, 0, 0, 100644, data.len());
            assert_eq!(header.len(), 60);
            out.extend_from_slice(header.as_bytes());
            out.extend_from_slice(data);
            if data.len() % 2 == 1 {
                out.push(b'\n');
            }
        }
        out
    }

    #[test]
    fn reads_members_of_ar_archives() {
        let archive = ar_archive(&[("debian-binary", b"2.0\n"), ("odd", b"abc"), ("data.tar.xz", b"payload")]);
        assert_eq!(ar_member(&archive, "debian-binary").as_deref(), Some(&b"2.0\n"[..]));
        assert_eq!(ar_member(&archive, "data.tar.xz").as_deref(), Some(&b"payload"[..]));
        assert_eq!(ar_member(&archive, "missing"), None);
        assert_eq!(ar_member(b"not an archive", "x"), None);
    }

    #[test]
    fn library_path_puts_flite_first() {
        let dir = Path::new("/tmp/flite-test");
        let value = library_path_env(dir);
        assert!(value.to_string_lossy().starts_with("/tmp/flite-test"));
    }

    #[test]
    fn known_architectures_have_pinned_packages() {
        if let Some(package) = package() {
            assert_eq!(package.sha256.len(), 64);
            assert!(package_urls(&package)[0].starts_with("https://deb.debian.org/"));
        }
    }

    /// Lädt das echte Paket und prüft, ob die Bibliotheken bereitgestellt werden
    /// (nur mit LION_FLITE_ONLINE=1, braucht Internet).
    #[tokio::test]
    async fn installs_real_package() {
        if std::env::var("LION_FLITE_ONLINE").is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("lion-flite-{}", std::process::id()));
        install(&dir).await.unwrap();
        assert!(is_complete(&dir));
        assert!(dir.join("COPYRIGHT").is_file());
        if std::env::var("LION_FLITE_KEEP").is_ok() {
            println!("[CHECK] {}", dir.display());
        } else {
            std::fs::remove_dir_all(&dir).ok();
        }
    }
}
