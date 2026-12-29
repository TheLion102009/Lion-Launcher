use std::path::{Path, PathBuf};

pub fn launcher_dir() -> PathBuf {
    directories::ProjectDirs::from("com", "lionlauncher", "Lion-Launcher")
        .map(|dirs| dirs.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".lion-launcher"))
}

pub fn data_dir() -> PathBuf {
    launcher_dir()
}

pub fn profiles_dir() -> PathBuf {
    launcher_dir().join("profiles")
}

pub fn servers_dir() -> PathBuf {
    launcher_dir().join("servers")
}

pub fn server_profiles_file() -> PathBuf {
    launcher_dir().join("server_profiles.json")
}

pub fn libraries_dir() -> PathBuf {
    launcher_dir().join("libraries")
}

pub fn assets_dir() -> PathBuf {
    launcher_dir().join("assets")
}

pub fn versions_dir() -> PathBuf {
    launcher_dir().join("versions")
}

pub fn mods_cache_dir() -> PathBuf {
    launcher_dir().join("cache").join("mods")
}

pub fn skins_dir() -> PathBuf {
    launcher_dir().join("skins")
}

pub fn java_dir() -> PathBuf {
    launcher_dir().join("java")
}

/// Pfad zu `java` in einer Java-Installation. Auf macOS liegt es im Bundle unter
/// `Contents/Home/bin`, überall sonst (und in manchen macOS-Archiven) direkt unter `bin`.
pub fn java_bin_in(java_root: &Path) -> PathBuf {
    let name = if cfg!(windows) { "java.exe" } else { "java" };
    if cfg!(target_os = "macos") {
        let bundled = java_root.join("Contents/Home/bin").join(name);
        if bundled.exists() {
            return bundled;
        }
    }
    java_root.join("bin").join(name)
}

pub fn shared_settings_file() -> PathBuf {
    launcher_dir().join("shared_options.txt")
}

pub fn default_memory_mb() -> u32 {
    4096
}

pub fn default_java_args() -> Vec<String> {
    vec![
        "-XX:+UnlockExperimentalVMOptions".to_string(),
        "-XX:+UseG1GC".to_string(),
        "-XX:G1NewSizePercent=20".to_string(),
        "-XX:G1ReservePercent=20".to_string(),
        "-XX:MaxGCPauseMillis=50".to_string(),
        "-XX:G1HeapRegionSize=32M".to_string(),
    ]
}
