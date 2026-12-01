//! Ausweich-Server für Horizon, solange `github.com/horizon-rust` nicht erreichbar ist.
//!
//! GitHub bleibt immer die erste Wahl. Der Mirror wird nur gefragt, wenn GitHub nicht antwortet –
//! wie ein zweiter DNS-Server. Ist GitHub wieder da, läuft automatisch alles wieder darüber.
//!
//! Vertrauen:
//! - Spiel-Builds, Horizon-Werkzeuge und das SDK für native Mods sind auf dem Mirror die
//!   offiziellen, mit Horizons Release-Schlüssel signierten Archive. Geprüft wird genau wie bei
//!   GitHub (Builds und Werkzeuge hier im Launcher, das SDK vom Horizon-Werkzeug selbst).
//! - Mods werden, wo es geht, gegen Horizons zuletzt von GitHub geladenen Index geprüft
//!   (Größe, SHA-256 und Signatur des Autors). Nur Dateien, die dieser Index nicht kennt,
//!   verlassen sich auf die Prüfsumme des Mirrors – und das nur bei Projekten ohne
//!   Autorenschlüssel.

use super::registry::{Index, Project, Revoked, Version, VersionFile};
use serde::Deserialize;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Wurzel des Mirrors (auch `HORIZON_SDK_BASE` für native Bauten: `sdk-<commit>/…`).
pub const BASE: &str = "https://horizon-mirror.nikitagrimm.de";
const MODS_INDEX: &str = "https://horizon-mirror.nikitagrimm.de/mods/index.json";
/// Mod-Dateien des Mirrors.
pub const MOD_FILES: &str = "https://horizon-mirror.nikitagrimm.de/mods/files/";
/// Signierte Prüfsummen und Build-Beschreibung des aktuellen Nightlys.
pub const NIGHTLY: &str = "https://horizon-mirror.nikitagrimm.de/nightly/";
/// Daran wird erkannt, ob Horizons GitHub-Projekt wieder erreichbar ist.
const GITHUB_PROBE: &str = "https://github.com/horizon-rust/horizon";
const PROBE_MAX_AGE: Duration = Duration::from_secs(5 * 60);
const INDEX_MAX_AGE: Duration = Duration::from_secs(10 * 60);

static GITHUB: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
static MOD_INDEX: Mutex<Option<(Instant, Arc<MirrorIndex>)>> = Mutex::new(None);

/// Offline-Paket des Mirrors für dieses System (enthält die offiziellen Archive und ihre
/// signierten Prüfsummen unter `assets/`).
pub fn bundle_name() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("Horizon-Offline-Windows-x64.zip"),
        ("windows", "aarch64") => Some("Horizon-Offline-Windows-ARM64.zip"),
        ("linux", "x86_64") => Some("Horizon-Offline-Linux-x64.tar.gz"),
        ("macos", "aarch64") => Some("Horizon-Offline-macOS-AppleSilicon.zip"),
        ("macos", "x86_64") => Some("Horizon-Offline-macOS-Intel.zip"),
        _ => None,
    }
}

/// Antwortet Horizons GitHub-Projekt? (fünf Minuten gemerkt)
pub async fn github_reachable() -> bool {
    if let Some((checked, reachable)) = *GITHUB.lock().unwrap_or_else(|e| e.into_inner()) {
        if checked.elapsed() < PROBE_MAX_AGE {
            return reachable;
        }
    }
    let reachable = crate::core::http::HTTP_CLIENT
        .head(GITHUB_PROBE)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .is_ok_and(|r| r.status().is_success());
    *GITHUB.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), reachable));
    reachable
}

/// SDK-Quelle für native Bauten: nur solange GitHub fehlt der Mirror, sonst Horizons Standard.
pub async fn sdk_base() -> Option<&'static str> {
    (!github_reachable().await).then_some(BASE)
}

/// `index.json` des Mirrors (eigenes, flaches Format – ohne Signaturen und API-Angaben).
#[derive(Debug, Default, Deserialize)]
pub struct MirrorIndex {
    #[serde(default)]
    pub mods: Vec<MirrorMod>,
    /// Zurückgezogene Projekte, die der Mirror deshalb nicht anbietet
    #[serde(default)]
    pub skipped_revoked: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct MirrorMod {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub published: Option<String>,
    #[serde(default)]
    pub game: Option<String>,
    pub file: String,
    pub sha256: String,
    #[serde(default)]
    pub size: u64,
}

impl MirrorMod {
    /// Adresse der Datei – nur für unverdächtige Dateinamen.
    fn url(&self) -> Option<String> {
        let name = self.file.as_str();
        let plain = !name.is_empty()
            && name.len() <= 128
            && !name.starts_with('.')
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+'));
        plain.then(|| format!("{MOD_FILES}{}", name.replace('+', "%2B")))
    }

    fn file(&self, url: String) -> VersionFile {
        VersionFile {
            name: self.file.clone(),
            url,
            size: self.size,
            sha256: self.sha256.to_lowercase(),
            signature: None,
        }
    }
}

/// Liegt die Adresse auf dem Mirror (eine Datei direkt in `mods/files/`)?
pub fn is_mod_file_url(url: &str) -> bool {
    url.strip_prefix(MOD_FILES).is_some_and(|rest| {
        !rest.is_empty()
            && !rest.starts_with('.')
            && rest
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '%'))
    })
}

/// Mod-Index des Mirrors (höchstens alle zehn Minuten neu).
pub async fn mod_index() -> Result<Arc<MirrorIndex>, String> {
    if let Some((loaded, index)) = MOD_INDEX.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if loaded.elapsed() < INDEX_MAX_AGE {
            return Ok(index.clone());
        }
    }
    let index: MirrorIndex = crate::core::http::HTTP_CLIENT
        .get(MODS_INDEX)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Ausweich-Server nicht erreichbar: {e}"))?
        .json()
        .await
        .map_err(|e| format!("Ungültiger Index des Ausweich-Servers: {e}"))?;
    let index = Arc::new(index);
    *MOD_INDEX.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), index.clone()));
    Ok(index)
}

/// Dieselbe Datei (gleiche SHA-256) auf dem Mirror – für Downloads, wenn GitHub nicht liefert.
pub async fn mod_file_url(sha256: &str) -> Option<String> {
    mod_index()
        .await
        .ok()?
        .mods
        .iter()
        .find(|m| m.sha256.eq_ignore_ascii_case(sha256))
        .and_then(MirrorMod::url)
}

/// Baut aus dem Mirror-Index einen Index im offiziellen Format. Was der zuletzt von GitHub
/// geladene Index (`official`) kennt, behält dessen Angaben samt Autorensignatur; nur die
/// Adresse zeigt auf den Mirror.
pub fn merge(official: Option<&Index>, mirror: &MirrorIndex) -> Index {
    let mut projects = Vec::new();
    for entry in &mirror.mods {
        let Some(url) = entry.url() else {
            continue;
        };
        let project = match official.and_then(|o| o.project(&entry.id)) {
            Some(known) => {
                let verified = known
                    .versions
                    .iter()
                    .find(|v| v.file.sha256.eq_ignore_ascii_case(&entry.sha256));
                let version = match verified {
                    Some(v) => Version {
                        file: VersionFile {
                            url,
                            ..v.file.clone()
                        },
                        ..v.clone()
                    },
                    // Neuere Version, deren Autorensignatur der Mirror nicht mitliefert:
                    // nicht prüfbar, also nicht anbieten
                    None if known.key.is_some() => continue,
                    // Neuere Version eines Projekts ohne Schlüssel: Angaben zur API wie bisher
                    None => {
                        let newest = known.versions.first().cloned().unwrap_or_default();
                        Version {
                            version: entry.version.clone(),
                            published: entry.published.clone(),
                            game: entry.game.clone().or(newest.game.clone()),
                            file: entry.file(url),
                            mirror_only: true,
                            ..newest
                        }
                    }
                };
                Project {
                    updated: version.published.clone().or(known.updated.clone()),
                    versions: vec![version],
                    ..known.clone()
                }
            }
            None => Project {
                id: entry.id.clone(),
                kind: entry.kind.clone(),
                name: entry.name.clone(),
                summary: entry.summary.clone(),
                description: entry.summary.clone(),
                authors: entry.authors.clone(),
                categories: entry.categories.clone(),
                tags: entry.tags.clone(),
                updated: entry.published.clone(),
                versions: vec![Version {
                    version: entry.version.clone(),
                    published: entry.published.clone(),
                    game: entry.game.clone(),
                    file: entry.file(url),
                    mirror_only: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
        };
        projects.push(project);
    }
    let mut revoked = official.map(|o| o.revoked.clone()).unwrap_or_default();
    for id in &mirror.skipped_revoked {
        if !revoked.iter().any(|r| &r.id == id && r.sha256.is_none()) {
            revoked.push(Revoked {
                id: id.clone(),
                sha256: None,
                reason: Some("zurückgezogen".into()),
            });
        }
    }
    Index {
        schema: 1,
        projects,
        revoked,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn official() -> Index {
        serde_json::from_str(
            r#"{"schema":1,"projects":[
                {"id":"signed","kind":"mod","key":"RWQ...","updated":"2026-11-01","versions":[
                    {"version":"1.0","api":"0.2","capabilities":["registries"],"game":"26.3",
                     "file":{"name":"signed.hmod","url":"https://github.com/horizon-rust/horizon-mods/releases/download/signed-1.0/signed.hmod","size":3,"sha256":"AA","signature":"sig"}}]},
                {"id":"plain","kind":"native-mod","versions":[
                    {"version":"0.1","api":"native-1/abc/def","game":"26.3",
                     "file":{"name":"plain.hmod","url":"https://github.com/x/y/releases/download/v/plain.hmod","size":3,"sha256":"bb"}}]}
            ],"revoked":[{"id":"gone","reason":"weg"}]}"#,
        )
        .unwrap()
    }

    fn mirror() -> MirrorIndex {
        serde_json::from_str(
            r#"{"mods":[
                {"id":"signed","kind":"mod","version":"1.0","file":"signed-1.0.hmod","sha256":"aa","size":3},
                {"id":"plain","kind":"native-mod","version":"0.2","published":"2026-11-25","file":"plain-0.2.hmod","sha256":"cc","size":4},
                {"id":"fresh","kind":"resourcepack","name":"Fresh","version":"1","game":"26.3","file":"fresh+1.zip","sha256":"dd","size":5},
                {"id":"evil","kind":"mod","version":"1","file":"../evil.hmod","sha256":"ee","size":5}
            ],"skipped_revoked":["gone","other"]}"#,
        )
        .unwrap()
    }

    #[test]
    fn known_files_keep_the_official_checks() {
        let merged = merge(Some(&official()), &mirror());
        let signed = merged.project("signed").unwrap();
        let version = &signed.versions[0];
        assert_eq!(signed.key.as_deref(), Some("RWQ..."));
        assert_eq!(version.file.signature.as_deref(), Some("sig"));
        assert_eq!(version.file.name, "signed.hmod");
        assert_eq!(version.api.as_deref(), Some("0.2"));
        assert_eq!(version.file.url, format!("{MOD_FILES}signed-1.0.hmod"));
        assert!(!version.mirror_only);
    }

    #[test]
    fn newer_versions_inherit_the_api_and_unknown_projects_come_from_the_mirror() {
        let merged = merge(Some(&official()), &mirror());
        let plain = &merged.project("plain").unwrap().versions[0];
        assert_eq!(plain.version, "0.2");
        assert_eq!(plain.api.as_deref(), Some("native-1/abc/def"));
        assert_eq!(plain.file.sha256, "cc");
        assert!(plain.mirror_only);

        let fresh = merged.project("fresh").unwrap();
        assert_eq!(fresh.name, "Fresh");
        assert_eq!(fresh.versions[0].file.url, format!("{MOD_FILES}fresh%2B1.zip"));
        assert!(merged.project("evil").is_none());
    }

    #[test]
    fn signed_projects_without_a_verifiable_version_are_left_out() {
        let mut changed = mirror();
        changed.mods[0].sha256 = "ff".into();
        assert!(merge(Some(&official()), &changed).project("signed").is_none());
        // Ohne gespeicherten Index gibt es nur die Angaben des Mirrors
        assert!(merge(None, &changed).project("signed").unwrap().versions[0].mirror_only);
    }

    #[test]
    fn revoked_entries_are_combined() {
        let merged = merge(Some(&official()), &mirror());
        let ids: Vec<&str> = merged.revoked.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["gone", "other"]);
    }

    #[test]
    fn only_plain_mirror_file_urls_are_accepted() {
        assert!(is_mod_file_url(&format!("{MOD_FILES}skins_3d-2.0.1.hmod")));
        assert!(is_mod_file_url(&format!("{MOD_FILES}fresh%2B1.zip")));
        assert!(!is_mod_file_url(&format!("{MOD_FILES}../index.json")));
        assert!(!is_mod_file_url(&format!("{MOD_FILES}a/b.hmod")));
        assert!(!is_mod_file_url("https://horizon-mirror.nikitagrimm.de/other/x.hmod"));
    }
}
