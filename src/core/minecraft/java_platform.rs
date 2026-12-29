//! Plattform-Besonderheiten beim Java für Minecraft – fast alles davon betrifft macOS:
//!
//! - LWJGL 3 (ab Minecraft 1.13) öffnet dort nur mit `-XstartOnFirstThread` ein Fenster.
//! - Auf Apple Silicon haben Versionen bis 1.18 nur x64-Natives und brauchen ein x64-Java
//!   (Rosetta 2). Für Java 8 und 16 gibt es dort ohnehin kein arm64-Java.
//! - `/usr/bin/java` existiert immer, ist ohne JDK aber nur ein Platzhalter.

use anyhow::{bail, Result};
use std::path::{Path, PathBuf};

/// `true`, wenn der Launcher nativ auf Apple Silicon läuft.
const APPLE_SILICON: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));

/// Architektur der Java-Laufzeit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum JavaArch {
    /// Wie der Launcher selbst.
    Native,
    /// x64 unter Rosetta 2 (nur Apple Silicon).
    Rosetta,
}

impl JavaArch {
    /// Name in der Adoptium-API.
    pub fn adoptium_name(self) -> &'static str {
        if self == JavaArch::Native && cfg!(target_arch = "aarch64") {
            "aarch64"
        } else {
            "x64"
        }
    }
}

/// Architektur für eine Minecraft-Version anhand ihrer Bibliotheken.
pub(super) fn java_arch_for<'a>(libraries: impl Iterator<Item = &'a str>) -> JavaArch {
    if APPLE_SILICON && !has_arm64_mac_natives(libraries) {
        JavaArch::Rosetta
    } else {
        JavaArch::Native
    }
}

/// Ab Minecraft 1.19 listet Mojang eigene arm64-Natives für macOS.
fn has_arm64_mac_natives<'a>(mut libraries: impl Iterator<Item = &'a str>) -> bool {
    libraries.any(|name| name.ends_with(":natives-macos-arm64"))
}

/// Weicht auf x64 aus, wenn es `major` nicht als arm64-Java für macOS gibt.
pub(super) fn available_arch(major: u32, wanted: JavaArch) -> JavaArch {
    if APPLE_SILICON && !has_arm64_mac_java(major) {
        JavaArch::Rosetta
    } else {
        wanted
    }
}

fn has_arm64_mac_java(major: u32) -> bool {
    major >= 11 && major != 16
}

/// Ordnername unter `java/`. Nur wo beide Architekturen möglich sind, bekommt x64 einen eigenen.
pub(super) fn managed_dir_name(major: u32, arch: JavaArch) -> String {
    if arch == JavaArch::Rosetta && has_arm64_mac_java(major) {
        format!("java-{major}-x64")
    } else {
        format!("java-{major}")
    }
}

/// JVM-Argumente, die Minecraft mit diesen Bibliotheken auf `os` braucht.
/// LWJGL 2 (bis 1.12.2, `org.lwjgl.lwjgl:…`) hängt mit `-XstartOnFirstThread`, LWJGL 3 stürzt
/// ohne das Flag ab.
pub(super) fn jvm_args_for<'a>(
    os: &str,
    mut libraries: impl Iterator<Item = &'a str>,
) -> Vec<String> {
    if os == "macos" && libraries.any(|name| name.starts_with("org.lwjgl:lwjgl:")) {
        vec!["-XstartOnFirstThread".to_string()]
    } else {
        Vec::new()
    }
}

/// Passt die Architektur dieser Java-Installation? Steht in ihrer `release`-Datei.
/// Nur auf Apple Silicon relevant, wo x64- und arm64-Java nebeneinander laufen.
pub(super) fn arch_matches(java_bin: &Path, arch: JavaArch) -> bool {
    if !APPLE_SILICON {
        return true;
    }
    let release = java_bin
        .parent()
        .and_then(Path::parent)
        .and_then(|home| std::fs::read_to_string(home.join("release")).ok())
        .unwrap_or_default();
    release_is_arm64(&release) == Some(arch == JavaArch::Native)
}

/// `OS_ARCH` aus der `release`-Datei; `None`, wenn sie fehlt oder keine Angabe enthält.
fn release_is_arm64(release: &str) -> Option<bool> {
    release
        .lines()
        .find_map(|line| line.trim().strip_prefix("OS_ARCH="))
        .map(|arch| matches!(arch.trim_matches('"'), "aarch64" | "arm64"))
}

/// Klare Meldung statt „Bad CPU type in executable“, wenn Rosetta 2 fehlt.
pub(super) async fn check_rosetta(arch: JavaArch) -> Result<()> {
    if arch != JavaArch::Rosetta {
        return Ok(());
    }
    let installed = tokio::process::Command::new("/usr/bin/arch")
        .args(["-x86_64", "/usr/bin/true"])
        .output()
        .await
        .is_ok_and(|out| out.status.success());
    if !installed {
        bail!(
            "Diese Minecraft-Version braucht auf Macs mit Apple-Chip Rosetta 2 von Apple. \
             Öffne das Programm „Terminal“, führe „softwareupdate --install-rosetta“ aus und \
             starte Minecraft danach noch einmal."
        );
    }
    Ok(())
}

/// Auf macOS installierte JDKs (`java` mit vollem Pfad), sonst leer.
pub(super) fn macos_system_javas() -> Vec<PathBuf> {
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    let mut roots = vec![PathBuf::from("/Library/Java/JavaVirtualMachines")];
    if let Some(dirs) = directories::BaseDirs::new() {
        roots.push(dirs.home_dir().join("Library/Java/JavaVirtualMachines"));
    }
    roots
        .iter()
        .filter_map(|root| std::fs::read_dir(root).ok())
        .flat_map(|entries| entries.flatten())
        .map(|entry| crate::config::defaults::java_bin_in(&entry.path()))
        .filter(|java| java.exists())
        .collect()
}

/// Darf `java` aus dem PATH aufgerufen werden? Ohne JDK ist es auf macOS nur ein Platzhalter,
/// der den Spieler auffordert, selbst Java zu installieren.
pub fn path_java_usable() -> bool {
    !cfg!(target_os = "macos") || !macos_system_javas().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MC_1_12: &[&str] = &["org.lwjgl.lwjgl:lwjgl:2.9.2-nightly-20140822"];
    const MC_1_16: &[&str] = &["org.lwjgl:lwjgl:3.2.1", "org.lwjgl:lwjgl-glfw:3.2.1"];
    const MC_1_21: &[&str] = &[
        "org.lwjgl:lwjgl:3.3.3",
        "org.lwjgl:lwjgl:3.3.3:natives-macos",
        "org.lwjgl:lwjgl:3.3.3:natives-macos-arm64",
    ];

    #[test]
    fn first_thread_flag_only_for_lwjgl3_on_macos() {
        let flag = vec!["-XstartOnFirstThread".to_string()];
        assert_eq!(jvm_args_for("macos", MC_1_16.iter().copied()), flag);
        assert_eq!(jvm_args_for("macos", MC_1_21.iter().copied()), flag);
        assert!(jvm_args_for("macos", MC_1_12.iter().copied()).is_empty());
        assert!(jvm_args_for("linux", MC_1_21.iter().copied()).is_empty());
        assert!(jvm_args_for("windows", MC_1_21.iter().copied()).is_empty());
    }

    #[test]
    fn arm64_natives_are_detected() {
        assert!(has_arm64_mac_natives(MC_1_21.iter().copied()));
        assert!(!has_arm64_mac_natives(MC_1_16.iter().copied()));
        assert!(!has_arm64_mac_natives(MC_1_12.iter().copied()));
    }

    #[test]
    fn release_file_architecture() {
        assert_eq!(release_is_arm64("JAVA_VERSION=\"21\"\nOS_ARCH=\"aarch64\"\n"), Some(true));
        assert_eq!(release_is_arm64("OS_ARCH=\"x86_64\""), Some(false));
        assert_eq!(release_is_arm64(""), None);
    }

    #[test]
    fn x64_java_gets_its_own_folder_only_next_to_arm64() {
        assert_eq!(managed_dir_name(17, JavaArch::Native), "java-17");
        assert_eq!(managed_dir_name(17, JavaArch::Rosetta), "java-17-x64");
        assert_eq!(managed_dir_name(8, JavaArch::Rosetta), "java-8");
        assert_eq!(managed_dir_name(16, JavaArch::Rosetta), "java-16");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn java_is_found_inside_the_macos_bundle() {
        let root = std::env::temp_dir().join(format!("lion-java-bundle-{}", std::process::id()));
        let bin = root.join("Contents/Home/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("java"), "").unwrap();
        let found = crate::config::defaults::java_bin_in(&root);
        std::fs::remove_dir_all(&root).ok();
        assert_eq!(found, bin.join("java"));
    }
}
