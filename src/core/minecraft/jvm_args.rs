//! JVM-Argumente für Client-Starts.
//!
//! Führt die plattform-optimierten Standard-Flags des Launchers mit den pro Profil
//! gespeicherten Java-Argumenten (`Profile::java_args`) zusammen. Alles hier ist eine
//! reine Funktion (kein I/O), damit es ohne laufende JVM getestet werden kann.
//!
//! Regeln:
//! - `-Xmx`/`-Xms` kommen immer aus `memory_mb`. Gleichnamige Profil-Argumente werden
//!   verworfen, sonst würde der Speicher-Regler im Profil still überschrieben.
//! - `-XX:+UnlockExperimentalVMOptions` steht immer vorne. Die JVM wertet Flags der Reihe
//!   nach aus; experimentelle Flags wie `G1NewSizePercent` brauchen das Unlock davor.
//! - Wählen die Profil-Argumente selbst einen GC (z. B. `-XX:+UseZGC`), fallen die
//!   Standard-G1-Flags samt `UseStringDeduplication` weg. Zwei GC-Flags gleichzeitig
//!   lassen die JVM mit „Conflicting collector combinations" abbrechen.
//! - Profil-Argumente stehen hinter den Standard-Flags. Bei doppelten `-XX`/`-D`-Optionen
//!   gilt der letzte Wert, das Profil gewinnt also.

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

/// Standard-G1-Tuning (wie Prism/Modrinth). Nur aktiv, wenn das Profil keinen GC wählt.
const DEFAULT_G1_FLAGS: &[&str] = &[
    "-XX:+UseG1GC",
    "-XX:G1NewSizePercent=20",
    "-XX:G1ReservePercent=20",
    "-XX:MaxGCPauseMillis=50",
    "-XX:G1HeapRegionSize=32M",
];

/// Säubert gespeicherte Java-Argumente.
///
/// Jeder Eintrag wird an Whitespace (Leerzeichen, Tabs, Zeilenumbrüche) aufgeteilt,
/// leere Teile fallen weg. Das UI trennt die Textarea nur an Leerzeichen, deshalb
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

/// Baut die JVM-Flags für einen Client-Start.
///
/// # Parameter
/// - `os`: Betriebssystem ("linux", "windows", "macos") via `std::env::consts::OS`
/// - `java_version`: Java-Major-Version (8, 17, 21, …)
/// - `memory_mb`: Heap-Größe in Megabyte
/// - `profile_args`: `Profile::java_args`, roh wie gespeichert (wird hier gesäubert)
///
/// Ohne (oder mit leeren) Profil-Argumenten entspricht das Ergebnis exakt den
/// bisherigen Standard-Flags.
pub(crate) fn build_jvm_flags(
    os: &str,
    java_version: u32,
    memory_mb: u32,
    profile_args: Option<&[String]>,
) -> Vec<String> {
    let profile_args: Vec<String> = profile_args
        .map(sanitize_java_args)
        .unwrap_or_default()
        .into_iter()
        .filter(|arg| !is_heap_size_flag(arg) && arg != UNLOCK_EXPERIMENTAL)
        .collect();
    let profile_picks_gc = selected_gc(&profile_args).is_some();

    let mut flags = vec![
        format!("-Xmx{}M", memory_mb),
        format!("-Xms{}M", memory_mb / 2),
        UNLOCK_EXPERIMENTAL.to_string(),
    ];

    if !profile_picks_gc {
        flags.extend(DEFAULT_G1_FLAGS.iter().map(|f| f.to_string()));
    }

    flags.push("-Dfile.encoding=UTF-8".to_string());

    // AlwaysPreTouch: Reserviert physischen RAM beim Start → weniger GC-Jitter im Spiel.
    // Auf Windows unnötig (Windows Page-File-Management ist anders) und erhöht die Startzeit.
    // GC-neutral, bleibt also auch bei einem eigenen GC aus dem Profil.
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
    // Gehört zum Standard-G1-Setup; wählt das Profil einen eigenen GC, entscheidet es selbst.
    if !profile_picks_gc && java_version >= 17 && memory_mb >= 2048 {
        flags.push("-XX:+UseStringDeduplication".to_string());
    }

    flags.extend(profile_args);
    flags
}

/// ZGC-Vorgabe als Alternative zum Standard-G1 (ab Java 21).
///
/// Gedacht als Inhalt für `Profile::java_args`. Ergibt `None` unter Java 21.
/// `-XX:+UseTransparentHugePages` gibt es nur unter Linux; auf anderen Systemen
/// würde die JVM mit „Unrecognized VM option" abbrechen.
pub(crate) fn zgc_preset_args(os: &str, java_version: u32) -> Option<Vec<String>> {
    if java_version < 21 {
        return None;
    }
    let mut args = vec!["-XX:+UseZGC".to_string()];
    if os == "linux" {
        args.push("-XX:+UseTransparentHugePages".to_string());
    }
    Some(args)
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

    /// Die Standard-Flags von vor dieser Änderung (Linux, Java 21, 10 GB).
    fn legacy_linux_defaults() -> Vec<String> {
        strings(&[
            "-Xmx10240M",
            "-Xms5120M",
            "-XX:+UnlockExperimentalVMOptions",
            "-XX:+UseG1GC",
            "-XX:G1NewSizePercent=20",
            "-XX:G1ReservePercent=20",
            "-XX:MaxGCPauseMillis=50",
            "-XX:G1HeapRegionSize=32M",
            "-Dfile.encoding=UTF-8",
            "-XX:+AlwaysPreTouch",
            "-XX:+UseStringDeduplication",
        ])
    }

    #[test]
    fn without_profile_args_defaults_are_unchanged() {
        assert_eq!(
            build_jvm_flags("linux", 21, 10240, None),
            legacy_linux_defaults()
        );
    }

    #[test]
    fn empty_profile_args_fall_back_to_defaults() {
        let empty: Vec<String> = Vec::new();
        assert_eq!(
            build_jvm_flags("linux", 21, 10240, Some(&empty)),
            legacy_linux_defaults()
        );

        let blank = strings(&["", "   ", "\n", "\t\r\n"]);
        assert_eq!(
            build_jvm_flags("linux", 21, 10240, Some(&blank)),
            legacy_linux_defaults()
        );
    }

    #[test]
    fn windows_defaults_keep_heap_dump_path_and_skip_pretouch() {
        let flags = build_jvm_flags("windows", 17, 4096, None);
        assert!(flags.iter().any(|f| f.starts_with("-XX:HeapDumpPath=")));
        assert!(!flags.contains(&"-XX:+AlwaysPreTouch".to_string()));
        assert!(flags.contains(&"-XX:+UseG1GC".to_string()));
    }

    #[test]
    fn profile_args_without_gc_are_appended_after_defaults() {
        let profile = strings(&["-XX:MaxGCPauseMillis=100", "-Dfoo=bar"]);
        let flags = build_jvm_flags("linux", 21, 8192, Some(&profile));

        let mut expected = build_jvm_flags("linux", 21, 8192, None);
        expected.extend(profile.clone());
        assert_eq!(flags, expected);

        // Profil-Wert steht hinter dem Standard und gewinnt damit in der JVM.
        let default_pos = flags
            .iter()
            .position(|f| f == "-XX:MaxGCPauseMillis=50")
            .unwrap();
        let profile_pos = flags
            .iter()
            .position(|f| f == "-XX:MaxGCPauseMillis=100")
            .unwrap();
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
        assert!(!flags.contains(&"-XX:MaxGCPauseMillis=50".to_string()));
        assert!(!flags.contains(&"-XX:+UseStringDeduplication".to_string()));

        // Speicher, Encoding und GC-neutrale Flags bleiben erhalten.
        assert_eq!(&flags[..3], &strings(&[
            "-Xmx10240M",
            "-Xms5120M",
            "-XX:+UnlockExperimentalVMOptions",
        ])[..]);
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
            assert!(
                !flags.contains(&"-XX:+UseStringDeduplication".to_string()),
                "{gc}"
            );
        }
    }

    #[test]
    fn disabling_a_gc_does_not_count_as_choosing_one() {
        let profile = strings(&["-XX:-UseZGC"]);
        let flags = build_jvm_flags("linux", 21, 4096, Some(&profile));
        assert!(flags.contains(&"-XX:+UseG1GC".to_string()));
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
        let flags = build_jvm_flags("linux", 21, 10240, Some(&profile));

        assert_eq!(
            flags,
            strings(&[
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
            ])
        );
        assert!(flags.iter().all(|f| !f.contains(char::is_whitespace)));
    }

    #[test]
    fn unlock_experimental_comes_before_profile_experimental_flags() {
        // Profil setzt ein experimentelles Flag, ohne selbst zu entsperren.
        let profile = strings(&["-XX:G1NewSizePercent=30"]);
        let flags = build_jvm_flags("linux", 21, 4096, Some(&profile));
        let unlock = flags.iter().position(|f| f == UNLOCK_EXPERIMENTAL).unwrap();
        let experimental = flags
            .iter()
            .position(|f| f == "-XX:G1NewSizePercent=30")
            .unwrap();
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

    #[test]
    fn zgc_preset_requires_java_21_and_adds_thp_only_on_linux() {
        assert_eq!(zgc_preset_args("linux", 17), None);
        assert_eq!(
            zgc_preset_args("linux", 21),
            Some(strings(&["-XX:+UseZGC", "-XX:+UseTransparentHugePages"]))
        );
        assert_eq!(
            zgc_preset_args("windows", 25),
            Some(strings(&["-XX:+UseZGC"]))
        );
        assert_eq!(zgc_preset_args("macos", 21), Some(strings(&["-XX:+UseZGC"])));
    }

    #[test]
    fn zgc_preset_merges_without_gc_conflict() {
        let preset = zgc_preset_args("linux", 21).unwrap();
        let flags = build_jvm_flags("linux", 21, 10240, Some(&preset));
        assert_eq!(count_gc_selectors(&flags), 1);
        assert!(!flags.contains(&"-XX:+UseG1GC".to_string()));
    }
}
