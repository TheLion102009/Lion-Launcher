//! JVM-Argumente für Client-Starts.
//!
//! Führt die plattform-optimierten Standard-Flags des Launchers mit den pro Profil
//! gespeicherten Java-Argumenten (`Profile::java_args`) zusammen und wählt den GC.
//! Alles hier ist rein (kein I/O), damit es ohne laufende JVM getestet werden kann.
//! Prozessaufrufe (Java-Version, Trockenlauf) und Systemabfragen macht `mod.rs`.
//!
//! Regeln:
//! - `-Xmx`/`-Xms` kommen immer aus `memory_mb`. Gleichnamige Profil-Argumente werden
//!   verworfen, sonst würde der Speicher-Regler im Profil still überschrieben.
//! - `-XX:+UnlockExperimentalVMOptions` steht immer vorne. Die JVM wertet Flags der Reihe
//!   nach aus; experimentelle Flags wie `G1NewSizePercent` brauchen das Unlock davor.
//! - GC-Wahl ([`decide_gc`]): Wählt das Profil selbst einen GC, gewinnt das Profil.
//!   Sonst ZGC automatisch, wenn Java ≥ 21, mehr als 4096 MB, mehr als 4 physische Kerne
//!   und genug System-RAM; in allen anderen Fällen G1 wie bisher.
//! - Profil-Argumente stehen hinter den Standard-Flags. Bei doppelten `-XX`/`-D`-Optionen
//!   gilt der letzte Wert, das Profil gewinnt also.
//! - Sicherheitsnetz ([`plan_jvm_flags`], [`next_step`]): Alles, was von den bisherigen
//!   Standard-Flags abweicht (Auto-ZGC, Profil-Argumente), wird vorher per Trockenlauf
//!   `java <flags> -version` geprüft. Schlägt er fehl oder hängt er, kommt der nächste
//!   Versuch; am Ende stehen immer die bisherigen Standard-Flags.

use std::time::Duration;

/// Flags, mit denen HotSpot einen Garbage Collector auswählt.
const GC_SELECTOR_FLAGS: &[&str] = &[
    "-XX:+UseG1GC",
    "-XX:+UseZGC",
    "-XX:+UseShenandoahGC",
    "-XX:+UseParallelGC",
    "-XX:+UseParallelOldGC",
    "-XX:+UseSerialGC",
    "-XX:+UseConcMarkSweepGC",
    "-XX:+UseParNewGC",
    "-XX:+UseEpsilonGC",
];

const UNLOCK_EXPERIMENTAL: &str = "-XX:+UnlockExperimentalVMOptions";

/// Standard-G1-Tuning (wie Prism/Modrinth).
const DEFAULT_G1_FLAGS: &[&str] = &[
    "-XX:+UseG1GC",
    "-XX:G1NewSizePercent=20",
    "-XX:G1ReservePercent=20",
    "-XX:MaxGCPauseMillis=50",
    "-XX:G1HeapRegionSize=32M",
];

/// Auto-ZGC: Java-Version, ab der ZGC mit Generationen verfügbar ist.
const AUTO_ZGC_MIN_JAVA: u32 = 21;
/// Auto-ZGC: Heap muss größer sein als dieser Wert (genau 4096 MB → kein ZGC).
const AUTO_ZGC_MEMORY_ABOVE_MB: u32 = 4096;
/// Auto-ZGC: physische Kerne müssen mehr sein als dieser Wert (genau 4 → kein ZGC).
const AUTO_ZGC_CORES_ABOVE: usize = 4;
/// Auto-ZGC: so viel System-RAM muss neben dem Heap frei bleiben.
const AUTO_ZGC_RAM_HEADROOM_MB: u64 = 4096;

/// Zeitlimit für einen Trockenlauf. `java -version` braucht normalerweise unter einer Sekunde.
pub(crate) const DRY_RUN_TIMEOUT: Duration = Duration::from_secs(10);

// ── Säubern ──────────────────────────────────────────────────────────────────

/// Säubert gespeicherte Java-Argumente.
///
/// Jeder Eintrag wird an Whitespace (Leerzeichen, Tabs, Zeilenumbrüche) aufgeteilt,
/// leere Teile fallen weg. Das UI trennte die Textarea früher nur an Leerzeichen, deshalb
/// landen Zeilenumbrüche sonst im Argument (`"-XX:G1MixedGCLiveThresholdPercent=90\n"`)
/// oder zwei Zeilen werden zu einem einzigen, ungültigen Argument.
pub(crate) fn sanitize_java_args<S: AsRef<str>>(args: &[S]) -> Vec<String> {
    args.iter()
        .flat_map(|arg| arg.as_ref().split_whitespace())
        .map(str::to_string)
        .collect()
}

/// Gibt das erste GC-Auswahl-Flag in `args` zurück, falls vorhanden.
pub(crate) fn selected_gc<S: AsRef<str>>(args: &[S]) -> Option<&str> {
    args.iter()
        .map(AsRef::as_ref)
        .find(|arg| GC_SELECTOR_FLAGS.contains(arg))
}

/// Setzt `-Xmx`/`-Xms` (Speicher kommt aus `memory_mb`)?
fn is_heap_size_flag(arg: &str) -> bool {
    arg.starts_with("-Xmx") || arg.starts_with("-Xms")
}

/// Profil-Argumente, wie sie hinter die Standard-Flags kommen: gesäubert, ohne `-Xmx`/`-Xms`
/// (Speicher kommt aus `memory_mb`) und ohne doppeltes `UnlockExperimentalVMOptions`.
fn effective_profile_args(profile_args: Option<&[String]>) -> Vec<String> {
    profile_args
        .map(sanitize_java_args)
        .unwrap_or_default()
        .into_iter()
        .filter(|arg| !is_heap_size_flag(arg) && arg != UNLOCK_EXPERIMENTAL)
        .collect()
}

// ── Flags bauen ──────────────────────────────────────────────────────────────

/// GC-Block der Standard-Flags (nur relevant, wenn das Profil keinen GC wählt).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DefaultGc {
    /// G1 mit Tuning und `UseStringDeduplication`, wie vor dieser Änderung.
    G1,
    /// ZGC mit den angegebenen Flags (siehe [`zgc_flags`]).
    Zgc(Vec<String>),
}

/// Baut die JVM-Flags mit G1 als Standard-GC.
///
/// Ohne (oder mit leeren) Profil-Argumenten entspricht das Ergebnis exakt den
/// bisherigen Standard-Flags.
pub(crate) fn build_jvm_flags(
    os: &str,
    java_version: u32,
    memory_mb: u32,
    profile_args: Option<&[String]>,
) -> Vec<String> {
    build_jvm_flags_with_gc(os, java_version, memory_mb, &DefaultGc::G1, profile_args)
}

/// Baut die JVM-Flags für einen Client-Start.
///
/// # Parameter
/// - `os`: Betriebssystem ("linux", "windows", "macos") via `std::env::consts::OS`
/// - `java_version`: Java-Major-Version für `UseStringDeduplication` (wie bisher die
///   von Mojang verlangte Version)
/// - `memory_mb`: Heap-Größe in Megabyte
/// - `default_gc`: GC-Block, falls das Profil keinen eigenen GC wählt
/// - `profile_args`: `Profile::java_args`, roh wie gespeichert (wird hier gesäubert)
pub(crate) fn build_jvm_flags_with_gc(
    os: &str,
    java_version: u32,
    memory_mb: u32,
    default_gc: &DefaultGc,
    profile_args: Option<&[String]>,
) -> Vec<String> {
    let profile_args = effective_profile_args(profile_args);
    let profile_picks_gc = selected_gc(&profile_args).is_some();

    let mut flags = vec![
        format!("-Xmx{}M", memory_mb),
        format!("-Xms{}M", memory_mb / 2),
        UNLOCK_EXPERIMENTAL.to_string(),
    ];

    if !profile_picks_gc {
        match default_gc {
            DefaultGc::G1 => flags.extend(DEFAULT_G1_FLAGS.iter().map(|f| f.to_string())),
            DefaultGc::Zgc(zgc) => flags.extend(zgc.iter().cloned()),
        }
    }

    flags.push("-Dfile.encoding=UTF-8".to_string());

    // AlwaysPreTouch: Reserviert physischen RAM beim Start → weniger GC-Jitter im Spiel.
    // Auf Windows unnötig (Windows Page-File-Management ist anders) und erhöht die Startzeit.
    // GC-neutral, bleibt also auch bei ZGC oder einem eigenen GC aus dem Profil.
    if os != "windows" {
        flags.push("-XX:+AlwaysPreTouch".to_string());
    }

    // Windows-spezifisch: Heap-Dump-Pfad der Mojang-Launcher-Konvention.
    // Verhindert Crash-Dump-Dateien im aktuellen Arbeitsverzeichnis.
    if os == "windows" {
        flags.push(
            "-XX:HeapDumpPath=MojangTricksIntelDriversForPerformance_javaw.exe_minecraft.exe.heapdump"
                .to_string(),
        );
    }

    // String-Deduplizierung ab Java 17: spart Heap-Speicher durch G1-interne Dedup-Threads.
    // Gehört zum Standard-G1-Setup; bei ZGC oder eigenem GC aus dem Profil fällt sie weg.
    if !profile_picks_gc
        && *default_gc == DefaultGc::G1
        && java_version >= 17
        && memory_mb >= 2048
    {
        flags.push("-XX:+UseStringDeduplication".to_string());
    }

    flags.extend(profile_args);
    flags
}

// ── GC-Wahl ──────────────────────────────────────────────────────────────────

/// Fakten über Rechner und Java-Laufzeit für einen Client-Start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LaunchEnv {
    /// `std::env::consts::OS`
    pub os: &'static str,
    /// Von Mojang verlangte Java-Version (bestimmt wie bisher `UseStringDeduplication`).
    pub required_java: u32,
    /// Java-Version der Laufzeit, mit der wirklich gestartet wird (`None` = unbekannt).
    pub actual_java: Option<u32>,
    /// Heap-Größe aus dem Profil.
    pub memory_mb: u32,
    /// Physische CPU-Kerne (keine logischen Threads; `None` = unbekannt).
    pub physical_cores: Option<usize>,
    /// Gesamter System-RAM in MB (`None` = unbekannt).
    pub total_ram_mb: Option<u64>,
}

/// Ergebnis der GC-Wahl für ein Profil.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GcDecision {
    /// Das Profil wählt selbst einen GC. Gewinnt immer (Opt-in und Opt-out pro Profil).
    Profile(String),
    /// Alle Bedingungen erfüllt: ZGC mit diesen Flags. `reason` ist für das Log.
    AutoZgc { flags: Vec<String>, reason: String },
    /// Mindestens eine Bedingung nicht erfüllt: G1 wie bisher. `reason` ist für das Log.
    G1 { reason: String },
}

/// ZGC-Flags für eine Java-Version. Java 21–22 brauchen `-XX:+ZGenerational`, sonst gibt es
/// das ältere ZGC ohne Generationen. Ab Java 23 ist das der Standard; ab Java 24 ist das Flag
/// veraltet und wird später ganz entfernt, deshalb dort nicht setzen.
pub(crate) fn zgc_flags(java_version: u32) -> Vec<String> {
    let mut flags = vec!["-XX:+UseZGC".to_string()];
    if java_version < 23 {
        flags.push("-XX:+ZGenerational".to_string());
    }
    flags
}

/// Wählt den GC für einen Client-Start.
///
/// ZGC nur, wenn alles davon gilt, sonst G1 wie bisher:
/// 1. Das Profil wählt keinen eigenen GC (sonst gewinnt das Profil) und setzt nicht
///    `-XX:-UseZGC` (Opt-out).
/// 2. Die tatsächlich genutzte Java ist bekannt und ≥ 21.
/// 3. `memory_mb` > 4096.
/// 4. Physische Kerne bekannt und > 4.
/// 5. System-RAM bekannt und ≥ `memory_mb` + 4096 MB.
pub(crate) fn decide_gc(env: &LaunchEnv, profile_args: Option<&[String]>) -> GcDecision {
    let args = effective_profile_args(profile_args);
    if let Some(gc) = selected_gc(&args) {
        return GcDecision::Profile(gc.to_string());
    }

    let mut blockers = Vec::new();

    // Explizites Opt-out ohne eigenen GC: `-XX:-UseZGC` im Profil.
    if args.iter().any(|arg| arg == "-XX:-UseZGC") {
        blockers.push("Profil setzt -XX:-UseZGC".to_string());
    }

    match env.actual_java {
        None => blockers.push("Java-Version unbekannt".to_string()),
        Some(v) if v < AUTO_ZGC_MIN_JAVA => {
            blockers.push(format!("Java {v} < {AUTO_ZGC_MIN_JAVA}"))
        }
        Some(_) => {}
    }

    if env.memory_mb <= AUTO_ZGC_MEMORY_ABOVE_MB {
        blockers.push(format!(
            "nur {} MB im Profil (braucht > {AUTO_ZGC_MEMORY_ABOVE_MB})",
            env.memory_mb
        ));
    }

    match env.physical_cores {
        None => blockers.push("Kernzahl unbekannt".to_string()),
        Some(c) if c <= AUTO_ZGC_CORES_ABOVE => blockers.push(format!("nur {c} Kerne")),
        Some(_) => {}
    }

    let needed_ram_mb = u64::from(env.memory_mb) + AUTO_ZGC_RAM_HEADROOM_MB;
    match env.total_ram_mb {
        None => blockers.push("RAM unbekannt".to_string()),
        Some(ram) if ram < needed_ram_mb => blockers.push(format!(
            "nur {ram} MB RAM (braucht ≥ {needed_ram_mb})"
        )),
        Some(_) => {}
    }

    if !blockers.is_empty() {
        return GcDecision::G1 {
            reason: format!("auto aus: {}", blockers.join(", ")),
        };
    }

    // Alle Werte sind hier bekannt (sonst gäbe es einen Blocker).
    let java = env.actual_java.unwrap_or_default();
    GcDecision::AutoZgc {
        flags: zgc_flags(java),
        reason: format!(
            "auto: Java {java}, {} MB, {} Kerne, {} GB RAM",
            env.memory_mb,
            env.physical_cores.unwrap_or_default(),
            env.total_ram_mb.unwrap_or_default() / 1024
        ),
    }
}

// ── Plan mit Sicherheitsnetz ─────────────────────────────────────────────────

/// Ergebnis eines Trockenlaufs `java <flags> -version`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DryRunOutcome {
    /// Java ist mit Exit-Code 0 beendet.
    Passed,
    /// Exit-Code ≠ 0, per Signal beendet (`exit_code: None`) oder nicht startbar.
    Failed {
        exit_code: Option<i32>,
        stderr: String,
    },
    /// Nicht innerhalb von [`DRY_RUN_TIMEOUT`] fertig geworden.
    TimedOut,
}

/// Was ein Versuch gegenüber den Standard-Flags ändert (bestimmt die Warnung beim Scheitern).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AttemptKind {
    /// Automatisch gewähltes ZGC (ggf. mit Profil-Argumenten).
    AutoZgc,
    /// Profil-Argumente mit G1 oder dem GC des Profils.
    ProfileArgs,
}

/// Ein Startversuch, der vorher per Trockenlauf geprüft werden muss.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Attempt {
    pub kind: AttemptKind,
    /// Flags für den echten Start.
    pub flags: Vec<String>,
    /// Argumente für den Trockenlauf (endet mit `-version`).
    pub dry_run_args: Vec<String>,
    /// Für das Log: welcher GC und warum.
    pub gc_label: String,
}

/// Versuche in Reihenfolge, danach immer die bisherigen Standard-Flags (ohne Trockenlauf).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JvmPlan {
    pub attempts: Vec<Attempt>,
    pub fallback_flags: Vec<String>,
    pub fallback_label: String,
}

/// Finale Flags für einen Start, dazu Warnungen zu verworfenen Versuchen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedJvmFlags {
    pub flags: Vec<String>,
    /// Für die Log-Zeile `GC: …`.
    pub gc_label: String,
    pub warnings: Vec<String>,
}

/// Nächster Schritt beim Abarbeiten eines [`JvmPlan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step<'a> {
    /// Diesen Trockenlauf ausführen und das Ergebnis an `outcomes` anhängen.
    DryRun(&'a [String]),
    /// Fertig: mit diesen Flags starten.
    Done(ResolvedJvmFlags),
}

/// Trockenlauf-Argumente für Start-Flags: dieselben Flags ohne `-XX:+AlwaysPreTouch` und ohne
/// `-Xms`, damit kein RAM vorab belegt wird, plus `-version`. `-Xmx` bleibt drin, weil manche
/// Flags relativ zur Heap-Größe geprüft werden.
fn dry_run_args_for(flags: &[String]) -> Vec<String> {
    let mut args: Vec<String> = flags
        .iter()
        .filter(|arg| *arg != "-XX:+AlwaysPreTouch" && !arg.starts_with("-Xms"))
        .cloned()
        .collect();
    args.push("-version".to_string());
    args
}

/// Plant die Startversuche für einen Client-Start.
///
/// - Auto-ZGC (falls [`decide_gc`] es wählt): ZGC + Profil-Argumente, mit Trockenlauf.
/// - Profil-Argumente vorhanden: G1 (oder GC des Profils) + Profil-Argumente, mit Trockenlauf.
/// - Immer zuletzt: die bisherigen Standard-Flags, ohne Trockenlauf.
///
/// Ohne Profil-Argumente und ohne Auto-ZGC gibt es keinen Versuch, also auch keinen
/// Trockenlauf, und es bleibt exakt bei den bisherigen Flags.
pub(crate) fn plan_jvm_flags(env: &LaunchEnv, profile_args: Option<&[String]>) -> JvmPlan {
    let decision = decide_gc(env, profile_args);
    let has_profile_args = !effective_profile_args(profile_args).is_empty();
    let mut attempts = Vec::new();

    if let GcDecision::AutoZgc { flags, reason } = &decision {
        let start_flags = build_jvm_flags_with_gc(
            env.os,
            env.required_java,
            env.memory_mb,
            &DefaultGc::Zgc(flags.clone()),
            profile_args,
        );
        attempts.push(Attempt {
            kind: AttemptKind::AutoZgc,
            dry_run_args: dry_run_args_for(&start_flags),
            flags: start_flags,
            gc_label: format!("ZGC ({reason})"),
        });
    }

    if has_profile_args {
        let start_flags = build_jvm_flags(env.os, env.required_java, env.memory_mb, profile_args);
        let gc_label = match &decision {
            GcDecision::Profile(gc) => format!("vom Profil gewählt ({gc})"),
            GcDecision::G1 { reason } => format!("G1 ({reason})"),
            GcDecision::AutoZgc { .. } => "G1 (ZGC-Trockenlauf fehlgeschlagen)".to_string(),
        };
        attempts.push(Attempt {
            kind: AttemptKind::ProfileArgs,
            dry_run_args: dry_run_args_for(&start_flags),
            flags: start_flags,
            gc_label,
        });
    }

    let fallback_label = match (&decision, attempts.is_empty()) {
        (GcDecision::G1 { reason }, true) => format!("G1 ({reason})"),
        _ => "G1 (Standard-Flags, Trockenlauf fehlgeschlagen)".to_string(),
    };

    JvmPlan {
        attempts,
        fallback_flags: build_jvm_flags(env.os, env.required_java, env.memory_mb, None),
        fallback_label,
    }
}

/// Erste Zeilen von stderr, gekürzt für Log und Warnung. Die zwei Standardzeilen, mit
/// denen jeder JVM-Startfehler endet, sagen nichts über die Ursache und fallen weg.
fn stderr_excerpt(stderr: &str) -> String {
    const MAX_CHARS: usize = 300;
    const GENERIC: &[&str] = &[
        "Error: Could not create the Java Virtual Machine",
        "Error: A fatal exception has occurred",
    ];
    let excerpt = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter(|line| !GENERIC.iter().any(|g| line.starts_with(g)))
        .take(3)
        .collect::<Vec<_>>()
        .join(" | ");
    if excerpt.chars().count() > MAX_CHARS {
        let cut: String = excerpt.chars().take(MAX_CHARS).collect();
        format!("{cut}…")
    } else {
        excerpt
    }
}

/// Warum ein Trockenlauf gescheitert ist, als Nebensatz.
fn failure_reason(outcome: &DryRunOutcome) -> String {
    match outcome {
        DryRunOutcome::Passed => String::new(),
        DryRunOutcome::Failed { exit_code, stderr } => {
            let code = exit_code
                .map(|c| format!(" (Exit-Code {c})"))
                .unwrap_or_default();
            let excerpt = stderr_excerpt(stderr);
            let reason = if excerpt.is_empty() {
                format!("Java damit nicht startet{code}")
            } else {
                format!("Java damit nicht startet{code}: {excerpt}")
            };
            reason.trim_end_matches('.').to_string()
        }
        DryRunOutcome::TimedOut => format!(
            "der Java-Testlauf nach {} s nicht fertig war",
            DRY_RUN_TIMEOUT.as_secs()
        ),
    }
}

fn failure_warning(kind: AttemptKind, outcome: &DryRunOutcome) -> String {
    let reason = failure_reason(outcome);
    match kind {
        AttemptKind::AutoZgc => format!(
            "Automatisches ZGC wird für diesen Start nicht verwendet, weil {reason}. \
             Minecraft startet mit G1."
        ),
        AttemptKind::ProfileArgs => format!(
            "Die Java-Argumente des Profils werden für diesen Start ignoriert, weil {reason}. \
             Minecraft startet mit den Standard-Einstellungen des Launchers."
        ),
    }
}

/// Entscheidet anhand der bisherigen Trockenlauf-Ergebnisse, was als Nächstes passiert.
///
/// `outcomes[i]` ist das Ergebnis des Trockenlaufs von `plan.attempts[i]`. Der erste Versuch,
/// dessen Trockenlauf besteht, wird genommen. Fehlt ein Ergebnis, kommt [`Step::DryRun`].
/// Scheitern alle Versuche (Fehler oder Timeout), bleiben die bisherigen Standard-Flags.
pub(crate) fn next_step<'a>(plan: &'a JvmPlan, outcomes: &[DryRunOutcome]) -> Step<'a> {
    let mut warnings = Vec::new();
    for (i, attempt) in plan.attempts.iter().enumerate() {
        match outcomes.get(i) {
            None => return Step::DryRun(&attempt.dry_run_args),
            Some(DryRunOutcome::Passed) => {
                return Step::Done(ResolvedJvmFlags {
                    flags: attempt.flags.clone(),
                    gc_label: attempt.gc_label.clone(),
                    warnings,
                })
            }
            Some(failed) => warnings.push(failure_warning(attempt.kind, failed)),
        }
    }
    Step::Done(ResolvedJvmFlags {
        flags: plan.fallback_flags.clone(),
        gc_label: plan.fallback_label.clone(),
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    fn count_gc_selectors(flags: &[String]) -> usize {
        flags
            .iter()
            .filter(|f| GC_SELECTOR_FLAGS.contains(&f.as_str()))
            .count()
    }

    /// Wörtliche Kopie von `get_jvm_flags` vor dieser Änderung (Commit c5ddc95).
    /// Nicht anpassen: Sie sichert ab, dass sich ohne Profil-Argumente und ohne Auto-ZGC
    /// nichts ändert.
    fn legacy_get_jvm_flags(os: &str, java_version: u32, memory_mb: u32) -> Vec<String> {
        let mut flags = vec![
            format!("-Xmx{}M", memory_mb),
            format!("-Xms{}M", memory_mb / 2),
            "-XX:+UnlockExperimentalVMOptions".to_string(),
            "-XX:+UseG1GC".to_string(),
            "-XX:G1NewSizePercent=20".to_string(),
            "-XX:G1ReservePercent=20".to_string(),
            "-XX:MaxGCPauseMillis=50".to_string(),
            "-XX:G1HeapRegionSize=32M".to_string(),
            "-Dfile.encoding=UTF-8".to_string(),
        ];
        if os != "windows" {
            flags.push("-XX:+AlwaysPreTouch".to_string());
        }
        if os == "windows" {
            flags.push(
                "-XX:HeapDumpPath=MojangTricksIntelDriversForPerformance_javaw.exe_minecraft.exe.heapdump"
                    .to_string(),
            );
        }
        if java_version >= 17 && memory_mb >= 2048 {
            flags.push("-XX:+UseStringDeduplication".to_string());
        }
        flags
    }

    const OSES: &[&str] = &["linux", "windows", "macos"];
    const JAVAS: &[u32] = &[8, 16, 17, 21, 25];
    const MEMORIES: &[u32] = &[512, 1024, 2047, 2048, 4096, 10240, 22016];

    /// Rechner, auf dem Auto-ZGC greift: Java 25, 6 Kerne, 32 GB RAM, 10 GB Heap.
    fn zgc_env() -> LaunchEnv {
        LaunchEnv {
            os: "linux",
            required_java: 21,
            actual_java: Some(25),
            memory_mb: 10240,
            physical_cores: Some(6),
            total_ram_mb: Some(32028),
        }
    }

    fn passed() -> DryRunOutcome {
        DryRunOutcome::Passed
    }

    fn failed() -> DryRunOutcome {
        DryRunOutcome::Failed {
            exit_code: Some(1),
            stderr: "Unrecognized VM option 'UseFooGC'\n\
                     Error: Could not create the Java Virtual Machine.\n\
                     Error: A fatal exception has occurred. Program will exit.\n"
                .to_string(),
        }
    }

    /// Spielt einen Plan mit festen Trockenlauf-Ergebnissen durch, wie `mod.rs` es tut.
    fn run_plan(plan: &JvmPlan, results: &[DryRunOutcome]) -> (ResolvedJvmFlags, usize) {
        let mut outcomes = Vec::new();
        loop {
            match next_step(plan, &outcomes) {
                Step::DryRun(args) => {
                    assert_eq!(args.last().map(String::as_str), Some("-version"));
                    let next = results
                        .get(outcomes.len())
                        .cloned()
                        .expect("mehr Trockenläufe als erwartet");
                    outcomes.push(next);
                }
                Step::Done(resolved) => return (resolved, outcomes.len()),
            }
        }
    }

    // ── Bisherige Flags bleiben gleich ──────────────────────────────────────

    #[test]
    fn defaults_match_legacy_flags_exactly_in_every_combination() {
        let empty: Vec<String> = Vec::new();
        let blank = strings(&["", " ", "\n"]);
        for os in OSES {
            for &java in JAVAS {
                for &mem in MEMORIES {
                    let legacy = legacy_get_jvm_flags(os, java, mem);
                    let ctx = format!("{os} java {java} {mem} MB");
                    assert_eq!(build_jvm_flags(os, java, mem, None), legacy, "{ctx}");
                    assert_eq!(build_jvm_flags(os, java, mem, Some(&empty)), legacy, "{ctx}");
                    assert_eq!(build_jvm_flags(os, java, mem, Some(&blank)), legacy, "{ctx}");
                }
            }
        }
    }

    #[test]
    fn without_auto_zgc_and_profile_args_plan_is_legacy_without_dry_run() {
        // Jede Kombination, in der eine Auto-ZGC-Bedingung fehlt.
        for &os in OSES {
            for &java in JAVAS {
                for &mem in MEMORIES {
                    for cores in [None, Some(1), Some(4)] {
                        let env = LaunchEnv {
                            os,
                            required_java: java,
                            actual_java: Some(25),
                            memory_mb: mem,
                            physical_cores: cores,
                            total_ram_mb: Some(65536),
                        };
                        let ctx = format!("{os} java {java} {mem} MB {cores:?} Kerne");
                        let plan = plan_jvm_flags(&env, None);
                        assert!(plan.attempts.is_empty(), "{ctx}");
                        let (resolved, dry_runs) = run_plan(&plan, &[]);
                        assert_eq!(dry_runs, 0, "{ctx}");
                        assert_eq!(resolved.flags, legacy_get_jvm_flags(os, java, mem), "{ctx}");
                        assert!(resolved.warnings.is_empty(), "{ctx}");
                    }
                }
            }
        }
    }

    #[test]
    fn windows_defaults_keep_heap_dump_path_and_skip_pretouch() {
        let flags = build_jvm_flags("windows", 17, 4096, None);
        assert!(flags.iter().any(|f| f.starts_with("-XX:HeapDumpPath=")));
        assert!(!flags.contains(&"-XX:+AlwaysPreTouch".to_string()));
        assert!(flags.contains(&"-XX:+UseG1GC".to_string()));
    }

    // ── Profil-Argumente zusammenführen ─────────────────────────────────────

    #[test]
    fn profile_args_without_gc_are_appended_after_defaults() {
        let profile = strings(&["-XX:MaxGCPauseMillis=100", "-Dfoo=bar"]);
        let flags = build_jvm_flags("linux", 21, 8192, Some(&profile));

        let mut expected = build_jvm_flags("linux", 21, 8192, None);
        expected.extend(profile.clone());
        assert_eq!(flags, expected);

        // Profil-Wert steht hinter dem Standard und gewinnt damit in der JVM.
        let default_pos = flags.iter().position(|f| f == "-XX:MaxGCPauseMillis=50");
        let profile_pos = flags.iter().position(|f| f == "-XX:MaxGCPauseMillis=100");
        assert!(profile_pos > default_pos);
    }

    #[test]
    fn profile_gc_replaces_default_g1_flags() {
        let profile = strings(&["-XX:+UseZGC", "-XX:+UseTransparentHugePages"]);
        let flags = build_jvm_flags("linux", 25, 10240, Some(&profile));

        assert_eq!(count_gc_selectors(&flags), 1);
        assert!(flags.contains(&"-XX:+UseZGC".to_string()));
        assert!(!flags.contains(&"-XX:+UseG1GC".to_string()));
        assert!(!flags.iter().any(|f| f.starts_with("-XX:G1")));
        assert!(!flags.contains(&"-XX:+UseStringDeduplication".to_string()));
        assert_eq!(
            &flags[..3],
            &strings(&["-Xmx10240M", "-Xms5120M", "-XX:+UnlockExperimentalVMOptions"])[..]
        );
        assert!(flags.contains(&"-Dfile.encoding=UTF-8".to_string()));
        assert!(flags.contains(&"-XX:+AlwaysPreTouch".to_string()));
    }

    #[test]
    fn every_gc_selector_suppresses_default_g1() {
        for gc in GC_SELECTOR_FLAGS {
            let profile = strings(&[gc]);
            let flags = build_jvm_flags("linux", 21, 4096, Some(&profile));
            assert_eq!(count_gc_selectors(&flags), 1, "{gc}");
            assert!(!flags.iter().any(|f| f.starts_with("-XX:G1")), "{gc}");
            assert!(!flags.contains(&"-XX:+UseStringDeduplication".to_string()), "{gc}");
        }
    }

    #[test]
    fn disabling_a_gc_does_not_count_as_choosing_one() {
        let profile = strings(&["-XX:-UseZGC"]);
        let flags = build_jvm_flags("linux", 21, 4096, Some(&profile));
        assert!(flags.contains(&"-XX:+UseG1GC".to_string()));
    }

    #[test]
    fn minus_use_zgc_in_profile_opts_out_of_auto_zgc() {
        let profile = strings(&["-XX:-UseZGC"]);
        assert_eq!(
            decide_gc(&zgc_env(), Some(&profile)),
            GcDecision::G1 {
                reason: "auto aus: Profil setzt -XX:-UseZGC".to_string()
            }
        );
        let plan = plan_jvm_flags(&zgc_env(), Some(&profile));
        assert_eq!(plan.attempts.len(), 1);
        assert_eq!(plan.attempts[0].kind, AttemptKind::ProfileArgs);
        assert!(plan.attempts[0].flags.contains(&"-XX:+UseG1GC".to_string()));
    }

    #[test]
    fn real_profile_with_own_g1_tuning_and_trailing_newline() {
        // So steht es in profiles.json (Profil „creater of crateas").
        let profile = strings(&[
            "-XX:+UseG1GC",
            "-XX:+ParallelRefProcEnabled",
            "-XX:MaxGCPauseMillis=50",
            "-XX:+UnlockExperimentalVMOptions",
            "-XX:+DisableExplicitGC",
            "-XX:G1NewSizePercent=30",
            "-XX:G1MaxNewSizePercent=40",
            "-XX:G1HeapRegionSize=16M",
            "-XX:G1ReservePercent=20",
            "-XX:InitiatingHeapOccupancyPercent=15",
            "-XX:G1MixedGCLiveThresholdPercent=90\n",
        ]);
        let expected = strings(&[
            "-Xmx10240M",
            "-Xms5120M",
            "-XX:+UnlockExperimentalVMOptions",
            "-Dfile.encoding=UTF-8",
            "-XX:+AlwaysPreTouch",
            "-XX:+UseG1GC",
            "-XX:+ParallelRefProcEnabled",
            "-XX:MaxGCPauseMillis=50",
            "-XX:+DisableExplicitGC",
            "-XX:G1NewSizePercent=30",
            "-XX:G1MaxNewSizePercent=40",
            "-XX:G1HeapRegionSize=16M",
            "-XX:G1ReservePercent=20",
            "-XX:InitiatingHeapOccupancyPercent=15",
            "-XX:G1MixedGCLiveThresholdPercent=90",
        ]);
        assert_eq!(build_jvm_flags("linux", 21, 10240, Some(&profile)), expected);

        // Auch auf einem ZGC-tauglichen Rechner gewinnt das G1 des Profils.
        let plan = plan_jvm_flags(&zgc_env(), Some(&profile));
        assert_eq!(plan.attempts.len(), 1);
        let (resolved, _) = run_plan(&plan, &[passed()]);
        assert_eq!(resolved.flags, expected);
        assert_eq!(resolved.gc_label, "vom Profil gewählt (-XX:+UseG1GC)");
    }

    #[test]
    fn unlock_experimental_comes_before_profile_experimental_flags() {
        let profile = strings(&["-XX:G1NewSizePercent=30"]);
        let flags = build_jvm_flags("linux", 21, 4096, Some(&profile));
        let unlock = flags.iter().position(|f| f == UNLOCK_EXPERIMENTAL).unwrap();
        let experimental = flags.iter().position(|f| f == "-XX:G1NewSizePercent=30").unwrap();
        assert!(unlock < experimental);
        assert_eq!(flags.iter().filter(|f| *f == UNLOCK_EXPERIMENTAL).count(), 1);
    }

    #[test]
    fn sanitize_trims_splits_and_drops_empty_entries() {
        let raw = strings(&[
            "  -XX:+UseG1GC ",
            "-XX:G1MixedGCLiveThresholdPercent=90\n",
            "",
            "\n",
            "-XX:+DisableExplicitGC\n-XX:+ParallelRefProcEnabled",
            "\t-Dfoo=bar\r\n",
        ]);
        assert_eq!(
            sanitize_java_args(&raw),
            strings(&[
                "-XX:+UseG1GC",
                "-XX:G1MixedGCLiveThresholdPercent=90",
                "-XX:+DisableExplicitGC",
                "-XX:+ParallelRefProcEnabled",
                "-Dfoo=bar",
            ])
        );
    }

    #[test]
    fn gc_selector_found_after_sanitizing() {
        let profile = strings(&["-XX:+UseZGC\n"]);
        let flags = build_jvm_flags("linux", 21, 4096, Some(&profile));
        assert_eq!(count_gc_selectors(&flags), 1);
        assert!(flags.contains(&"-XX:+UseZGC".to_string()));
    }

    #[test]
    fn heap_size_comes_from_memory_mb_not_profile() {
        let profile = strings(&["-Xmx2G", "-Xms1G", "-XX:+DisableExplicitGC"]);
        let flags = build_jvm_flags("linux", 21, 6144, Some(&profile));
        let heap: Vec<&String> = flags.iter().filter(|f| is_heap_size_flag(f)).collect();
        assert_eq!(heap, vec!["-Xmx6144M", "-Xms3072M"]);
        assert!(flags.contains(&"-XX:+DisableExplicitGC".to_string()));
    }

    // ── Auto-ZGC: Bedingungen ───────────────────────────────────────────────

    fn is_auto_zgc(env: &LaunchEnv) -> bool {
        matches!(decide_gc(env, None), GcDecision::AutoZgc { .. })
    }

    fn g1_reason(env: &LaunchEnv) -> String {
        match decide_gc(env, None) {
            GcDecision::G1 { reason } => reason,
            other => panic!("G1 erwartet, war {other:?}"),
        }
    }

    #[test]
    fn auto_zgc_when_all_conditions_hold() {
        match decide_gc(&zgc_env(), None) {
            GcDecision::AutoZgc { flags, reason } => {
                assert_eq!(flags, strings(&["-XX:+UseZGC"]));
                assert_eq!(reason, "auto: Java 25, 10240 MB, 6 Kerne, 31 GB RAM");
            }
            other => panic!("ZGC erwartet, war {other:?}"),
        }
    }

    #[test]
    fn auto_zgc_needs_java_21_of_the_actual_runtime() {
        let mut env = zgc_env();
        env.actual_java = Some(17);
        env.required_java = 25; // nur die echte Laufzeit zählt
        assert_eq!(g1_reason(&env), "auto aus: Java 17 < 21");
        env.actual_java = Some(20);
        assert!(!is_auto_zgc(&env));
        env.actual_java = Some(21);
        env.required_java = 17;
        assert!(is_auto_zgc(&env));
    }

    #[test]
    fn auto_zgc_off_when_java_version_unknown() {
        let mut env = zgc_env();
        env.actual_java = None;
        assert_eq!(g1_reason(&env), "auto aus: Java-Version unbekannt");
    }

    #[test]
    fn auto_zgc_needs_more_than_4096_mb() {
        let mut env = zgc_env();
        env.memory_mb = 4096;
        assert_eq!(g1_reason(&env), "auto aus: nur 4096 MB im Profil (braucht > 4096)");
        env.memory_mb = 4097;
        assert!(is_auto_zgc(&env));
    }

    #[test]
    fn auto_zgc_needs_more_than_4_physical_cores() {
        let mut env = zgc_env();
        env.physical_cores = Some(4); // z. B. 4 Kerne / 8 Threads
        assert_eq!(g1_reason(&env), "auto aus: nur 4 Kerne");
        env.physical_cores = Some(5);
        assert!(is_auto_zgc(&env));
    }

    #[test]
    fn auto_zgc_off_when_core_count_unknown() {
        let mut env = zgc_env();
        env.physical_cores = None;
        assert_eq!(g1_reason(&env), "auto aus: Kernzahl unbekannt");
    }

    #[test]
    fn auto_zgc_needs_heap_plus_4_gb_of_system_ram() {
        let mut env = zgc_env();
        env.memory_mb = 10240;
        env.total_ram_mb = Some(10240 + 4096 - 1);
        assert_eq!(g1_reason(&env), "auto aus: nur 14335 MB RAM (braucht ≥ 14336)");
        env.total_ram_mb = Some(10240 + 4096);
        assert!(is_auto_zgc(&env));
    }

    #[test]
    fn auto_zgc_off_when_ram_unknown() {
        let mut env = zgc_env();
        env.total_ram_mb = None;
        assert_eq!(g1_reason(&env), "auto aus: RAM unbekannt");
    }

    #[test]
    fn auto_zgc_lists_every_missing_condition() {
        let env = LaunchEnv {
            os: "linux",
            required_java: 17,
            actual_java: Some(17),
            memory_mb: 4096,
            physical_cores: Some(4),
            total_ram_mb: None,
        };
        assert_eq!(
            g1_reason(&env),
            "auto aus: Java 17 < 21, nur 4096 MB im Profil (braucht > 4096), nur 4 Kerne, RAM unbekannt"
        );
    }

    #[test]
    fn zgc_generational_flag_only_for_java_21_and_22() {
        assert_eq!(zgc_flags(21), strings(&["-XX:+UseZGC", "-XX:+ZGenerational"]));
        assert_eq!(zgc_flags(22), strings(&["-XX:+UseZGC", "-XX:+ZGenerational"]));
        assert_eq!(zgc_flags(23), strings(&["-XX:+UseZGC"]));
        assert_eq!(zgc_flags(25), strings(&["-XX:+UseZGC"]));

        let mut env = zgc_env();
        env.actual_java = Some(21);
        match decide_gc(&env, None) {
            GcDecision::AutoZgc { flags, .. } => {
                assert_eq!(flags, strings(&["-XX:+UseZGC", "-XX:+ZGenerational"]))
            }
            other => panic!("ZGC erwartet, war {other:?}"),
        }
    }

    #[test]
    fn profile_gc_always_wins_over_auto_rule() {
        for gc in ["-XX:+UseG1GC", "-XX:+UseZGC", "-XX:+UseShenandoahGC"] {
            let profile = strings(&[gc]);
            // ZGC-tauglicher Rechner: Profil-G1 bleibt G1.
            assert_eq!(decide_gc(&zgc_env(), Some(&profile)), GcDecision::Profile(gc.to_string()));
            // Untauglicher Rechner: Profil-ZGC bleibt ZGC.
            let mut weak = zgc_env();
            weak.physical_cores = Some(2);
            weak.actual_java = None;
            assert_eq!(decide_gc(&weak, Some(&profile)), GcDecision::Profile(gc.to_string()));

            let plan = plan_jvm_flags(&weak, Some(&profile));
            let (resolved, _) = run_plan(&plan, &[passed()]);
            assert!(resolved.flags.contains(&gc.to_string()), "{gc}");
            assert_eq!(count_gc_selectors(&resolved.flags), 1, "{gc}");
        }
    }

    // ── Auto-ZGC: Flags und Plan ────────────────────────────────────────────

    #[test]
    fn auto_zgc_flags_replace_g1_and_keep_the_rest() {
        let plan = plan_jvm_flags(&zgc_env(), None);
        assert_eq!(plan.attempts.len(), 1);
        let attempt = &plan.attempts[0];
        assert_eq!(attempt.kind, AttemptKind::AutoZgc);
        assert_eq!(
            attempt.flags,
            strings(&[
                "-Xmx10240M",
                "-Xms5120M",
                "-XX:+UnlockExperimentalVMOptions",
                "-XX:+UseZGC",
                "-Dfile.encoding=UTF-8",
                "-XX:+AlwaysPreTouch",
            ])
        );
        assert_eq!(
            attempt.dry_run_args,
            strings(&[
                "-Xmx10240M",
                "-XX:+UnlockExperimentalVMOptions",
                "-XX:+UseZGC",
                "-Dfile.encoding=UTF-8",
                "-version",
            ])
        );
        assert_eq!(attempt.gc_label, "ZGC (auto: Java 25, 10240 MB, 6 Kerne, 31 GB RAM)");
        assert_eq!(plan.fallback_flags, legacy_get_jvm_flags("linux", 21, 10240));
    }

    #[test]
    fn auto_zgc_on_windows_keeps_heap_dump_path() {
        let mut env = zgc_env();
        env.os = "windows";
        env.actual_java = Some(21);
        let plan = plan_jvm_flags(&env, None);
        let flags = &plan.attempts[0].flags;
        assert!(flags.contains(&"-XX:+ZGenerational".to_string()));
        assert!(flags.iter().any(|f| f.starts_with("-XX:HeapDumpPath=")));
        assert!(!flags.contains(&"-XX:+AlwaysPreTouch".to_string()));
        assert!(!flags.contains(&"-XX:+UseStringDeduplication".to_string()));
    }

    #[test]
    fn auto_zgc_passed_dry_run_starts_with_zgc() {
        let plan = plan_jvm_flags(&zgc_env(), None);
        let (resolved, dry_runs) = run_plan(&plan, &[passed()]);
        assert_eq!(dry_runs, 1);
        assert_eq!(resolved.flags, plan.attempts[0].flags);
        assert!(resolved.warnings.is_empty());
        assert!(resolved.gc_label.starts_with("ZGC (auto:"));
    }

    #[test]
    fn auto_zgc_failed_dry_run_falls_back_to_legacy_g1() {
        let plan = plan_jvm_flags(&zgc_env(), None);
        let (resolved, dry_runs) = run_plan(&plan, &[failed()]);
        assert_eq!(dry_runs, 1);
        assert_eq!(resolved.flags, legacy_get_jvm_flags("linux", 21, 10240));
        assert_eq!(resolved.warnings.len(), 1);
        assert!(resolved.warnings[0].starts_with("Automatisches ZGC"), "{:?}", resolved.warnings);
        assert!(resolved.gc_label.starts_with("G1"));
    }

    #[test]
    fn auto_zgc_timed_out_dry_run_falls_back_to_legacy_g1() {
        let plan = plan_jvm_flags(&zgc_env(), None);
        let (resolved, _) = run_plan(&plan, &[DryRunOutcome::TimedOut]);
        assert_eq!(resolved.flags, legacy_get_jvm_flags("linux", 21, 10240));
        assert!(resolved.warnings[0].contains("10 s"), "{:?}", resolved.warnings);
    }

    #[test]
    fn auto_zgc_with_profile_args_tries_zgc_then_g1_with_args_then_legacy() {
        let profile = strings(&["-XX:+DisableExplicitGC"]);
        let plan = plan_jvm_flags(&zgc_env(), Some(&profile));
        assert_eq!(plan.attempts.len(), 2);
        assert_eq!(plan.attempts[0].kind, AttemptKind::AutoZgc);
        assert!(plan.attempts[0].flags.contains(&"-XX:+UseZGC".to_string()));
        assert!(plan.attempts[0].flags.ends_with(&profile));
        assert_eq!(plan.attempts[1].kind, AttemptKind::ProfileArgs);
        assert_eq!(
            plan.attempts[1].flags,
            build_jvm_flags("linux", 21, 10240, Some(&profile))
        );

        // ZGC klappt
        let (resolved, n) = run_plan(&plan, &[passed()]);
        assert_eq!((resolved.flags, n), (plan.attempts[0].flags.clone(), 1));

        // ZGC scheitert, G1 + Profil-Argumente klappen
        let (resolved, n) = run_plan(&plan, &[failed(), passed()]);
        assert_eq!(n, 2);
        assert_eq!(resolved.flags, plan.attempts[1].flags);
        assert_eq!(resolved.warnings.len(), 1);

        // Beides scheitert → bisherige Standard-Flags
        let (resolved, n) = run_plan(&plan, &[failed(), DryRunOutcome::TimedOut]);
        assert_eq!(n, 2);
        assert_eq!(resolved.flags, legacy_get_jvm_flags("linux", 21, 10240));
        assert_eq!(resolved.warnings.len(), 2);
    }

    // ── Sicherheitsnetz für Profil-Argumente ────────────────────────────────

    /// Rechner ohne Auto-ZGC (4 Kerne), damit nur die Profil-Argumente geprüft werden.
    fn g1_env() -> LaunchEnv {
        LaunchEnv {
            physical_cores: Some(4),
            ..zgc_env()
        }
    }

    #[test]
    fn profile_args_dry_run_checks_merged_flags_without_pretouch_or_xms() {
        let profile = strings(&["-XX:+UseZGC", "-XX:+AlwaysPreTouch\n"]);
        let plan = plan_jvm_flags(&g1_env(), Some(&profile));
        assert_eq!(plan.attempts.len(), 1);
        assert_eq!(
            plan.attempts[0].dry_run_args,
            strings(&[
                "-Xmx10240M",
                "-XX:+UnlockExperimentalVMOptions",
                "-Dfile.encoding=UTF-8",
                "-XX:+UseZGC",
                "-version",
            ])
        );
    }

    #[test]
    fn heap_only_profile_args_need_no_dry_run() {
        let profile = strings(&["-Xmx4G", "-Xms2G", "  ", "\n"]);
        let plan = plan_jvm_flags(&g1_env(), Some(&profile));
        assert!(plan.attempts.is_empty());
    }

    #[test]
    fn passed_dry_run_uses_profile_args() {
        let profile = strings(&["-XX:+UseZGC\n"]);
        let plan = plan_jvm_flags(&g1_env(), Some(&profile));
        let (resolved, _) = run_plan(&plan, &[passed()]);
        assert_eq!(resolved.flags, build_jvm_flags("linux", 21, 10240, Some(&profile)));
        assert!(resolved.warnings.is_empty());
        assert_eq!(resolved.gc_label, "vom Profil gewählt (-XX:+UseZGC)");
    }

    #[test]
    fn failed_dry_run_falls_back_to_legacy_defaults_with_warning() {
        let profile = strings(&["-XX:+UseFooGC"]);
        for &os in OSES {
            let env = LaunchEnv { os, ..g1_env() };
            let plan = plan_jvm_flags(&env, Some(&profile));
            let (resolved, _) = run_plan(&plan, &[failed()]);
            assert_eq!(resolved.flags, legacy_get_jvm_flags(os, 21, 10240), "{os}");
            assert_eq!(resolved.warnings.len(), 1);
            let warning = &resolved.warnings[0];
            assert!(warning.contains("ignoriert"), "{warning}");
            assert!(
                warning.contains("Exit-Code 1): Unrecognized VM option 'UseFooGC'. Minecraft"),
                "{warning}"
            );
            assert!(!warning.contains("Could not create"), "{warning}");
        }
    }

    #[test]
    fn failed_dry_run_without_exit_code_or_stderr_still_warns() {
        let profile = strings(&["-XX:+UseZGC"]);
        let plan = plan_jvm_flags(&g1_env(), Some(&profile));
        let outcome = DryRunOutcome::Failed {
            exit_code: None,
            stderr: String::new(),
        };
        let (resolved, _) = run_plan(&plan, &[outcome]);
        assert_eq!(resolved.flags, legacy_get_jvm_flags("linux", 21, 10240));
        let warning = &resolved.warnings[0];
        assert!(warning.contains("Java damit nicht startet. Minecraft"), "{warning}");
        assert!(!warning.contains("Exit-Code"), "{warning}");
    }

    #[test]
    fn timed_out_dry_run_falls_back_to_legacy_defaults_with_warning() {
        let profile = strings(&["-XX:+UseZGC", "-XX:+UseTransparentHugePages"]);
        let plan = plan_jvm_flags(&g1_env(), Some(&profile));
        let (resolved, _) = run_plan(&plan, &[DryRunOutcome::TimedOut]);
        assert_eq!(resolved.flags, legacy_get_jvm_flags("linux", 21, 10240));
        assert!(!resolved.flags.contains(&"-XX:+UseZGC".to_string()));
        assert!(resolved.warnings[0].contains("10 s"), "{:?}", resolved.warnings);
    }

    #[test]
    fn stderr_excerpt_is_short() {
        assert_eq!(stderr_excerpt("\n\n  a  \n\nb\nc\nd\n"), "a | b | c");
        assert_eq!(
            stderr_excerpt(
                "Error: Could not create the Java Virtual Machine.\n\
                 Error: A fatal exception has occurred. Program will exit.\n"
            ),
            ""
        );
        let long = "x".repeat(1000);
        let excerpt = stderr_excerpt(&long);
        assert_eq!(excerpt.chars().count(), 301);
        assert!(excerpt.ends_with('…'));
    }
}
