//! macOS: Seatbelt über `/usr/bin/sandbox-exec` – derselbe Mechanismus im Kernel, der auch
//! App-Store-Apps und Browser-Tabs einsperrt. `sandbox-exec` ersetzt sich durch das Spiel.

use super::Policy;
use std::path::{Path, PathBuf};
use std::process::Command;

const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

pub fn support() -> Result<(), String> {
    if Path::new(SANDBOX_EXEC).exists() {
        Ok(())
    } else {
        Err("Dieses macOS enthält kein sandbox-exec mehr.".to_string())
    }
}

pub fn wrap(command: &Command, policy: &Policy) -> Command {
    let mut wrapped = Command::new(SANDBOX_EXEC);
    wrapped.arg("-p").arg(profile(policy));
    wrapped.arg(command.get_program());
    let is_java = Path::new(command.get_program())
        .file_name()
        .is_some_and(|name| name == "java");
    if is_java {
        // Java fragt auf macOS nicht die Umgebung, sondern das System nach diesen Ordnern
        wrapped.arg(format!("-Djava.io.tmpdir={}", policy.private_tmp.display()));
        wrapped.arg(format!("-Duser.home={}", policy.private_home.display()));
    }
    wrapped.args(command.get_args());
    wrapped.env("TMPDIR", &policy.private_tmp);
    wrapped.env("HOME", &policy.private_home);
    wrapped
}

/// Seatbelt-Profil. Bei mehreren passenden Regeln gilt die letzte.
fn profile(policy: &Policy) -> String {
    let subpaths = |paths: &[PathBuf]| -> String {
        paths.iter().map(|p| format!(" (subpath {})", quote(p))).collect()
    };
    let hidden = subpaths(&[policy.user_home.clone(), policy.launcher_dir.clone()]);
    let read_only = subpaths(&policy.read_only);
    let read_write = subpaths(&policy.read_write);
    let user_fonts = subpaths(&[
        policy.user_home.join("Library/Fonts"),
        policy.user_home.join("Library/Keyboard Layouts"),
    ]);

    // Java löst Pfade Ordner für Ordner auf und muss dafür wissen, dass es sie gibt
    let mut parents: Vec<&Path> = policy
        .read_only
        .iter()
        .chain(&policy.read_write)
        .flat_map(|p| p.ancestors().skip(1))
        .chain(policy.links.iter().flat_map(|(link, _)| link.ancestors()))
        .collect();
    parents.sort();
    parents.dedup();
    let parents: String = parents.iter().map(|p| format!(" (literal {})", quote(p))).collect();

    format!(
        r#"(version 1)
(allow default)

; Dateien: schreiben nur im Profil, Benutzerordner und fremde Temp-Dateien unsichtbar
(deny file-write*)
(deny file-read* (subpath "/Users") (subpath "/Volumes") (subpath "/private/tmp") (subpath "/private/var/folders") (subpath "/private/var/tmp"){hidden})
(allow file-read-metadata{parents})
(allow file-read*{read_only}{user_fonts})
(allow file-read* file-write*{read_write})
; Shader-Cache des Grafiktreibers. Ohne ihn würden bei jedem Start alle Shader neu übersetzt.
; Der Ordner heißt wie das Programm: com.oracle.java.java, net.java.openjdk.java, horizon-client …
(allow file-read* file-write* (regex #"^/private/var/folders/[^/]+/[^/]+/C/([^/]*java[^/]*|[^/]*[hH]orizon[^/]*|com\.apple\.(metal|metalfe|opengl))(/|$)"))
(allow file-read-metadata (subpath "/private/var/folders"))
(allow file-write* (literal "/dev/null") (literal "/dev/zero") (literal "/dev/random") (literal "/dev/urandom") (regex #"^/dev/(tty|fd/|dtracehelper)"))
; Ohne Links kann eine Mod den Launcher nicht dazu bringen, an anderer Stelle zu schreiben
(deny file-write-create (vnode-type SYMLINK))

; Nichts außerhalb der Sandbox starten oder fernsteuern
(deny lsopen)
(deny job-creation)
(deny appleevent-send)
(deny mach-priv-task-port)
(deny signal (target others))

; Schlüsselbund
(deny mach-lookup (global-name "com.apple.SecurityServer") (global-name "com.apple.secd") (global-name-prefix "com.apple.securityd"))

; Lokale Dienste wie Docker oder der SSH-Agent
(deny network-outbound (remote unix-socket))
(allow network-outbound (literal "/private/var/run/mDNSResponder") (literal "/private/var/run/syslog"))
(allow network-outbound network-bind (remote unix-socket{read_write}))
"#
    )
}

/// Zeichenkette für das Profil.
fn quote(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{text}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_cannot_break_out_of_the_profile() {
        assert_eq!(quote(Path::new("/a\") (allow x) (\"")), r#""/a\") (allow x) (\"""#);
        assert_eq!(quote(Path::new(r"/a\b")), r#""/a\\b""#);
    }

    /// Führt echte Befehle in der Sandbox aus.
    #[test]
    fn sandbox_blocks_everything_outside_the_profile() {
        let root = std::env::temp_dir().canonicalize().unwrap();
        let root = root.join(format!("lion-sandbox-{}", std::process::id()));
        let (home, launcher, own) = (root.join("home"), root.join("launcher"), root.join("own"));
        let private = own.join(".sandbox");
        for dir in [&home, &launcher.join("java"), &private.join("home"), &private.join("tmp")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(home.join("secret"), "x").unwrap();
        std::fs::write(launcher.join("auth.json"), "x").unwrap();
        std::fs::write(launcher.join("java/release"), "x").unwrap();
        let policy = Policy {
            user_home: home.clone(),
            launcher_dir: launcher.clone(),
            read_only: vec![launcher.join("java")],
            read_write: vec![own.clone()],
            private_home: private.join("home"),
            private_tmp: private.join("tmp"),
            helpers: launcher.join("bin"),
            links: Vec::new(),
        };
        let run = |script: String| {
            let mut command = Command::new("/bin/sh");
            command.arg("-c").arg(script);
            let mut wrapped = wrap(&command, &policy);
            wrapped.current_dir(&own).output().unwrap().status.success()
        };
        let q = |p: PathBuf| format!("'{}'", p.display());

        let allowed = [
            run(format!("echo x > {}", q(own.join("options.txt")))),
            run(format!("cat {}", q(launcher.join("java/release")))),
            run("touch \"$TMPDIR/a\" \"$HOME/b\"".to_string()),
        ];
        let blocked = [
            run(format!("cat {}", q(home.join("secret")))),
            run(format!("cat {}", q(launcher.join("auth.json")))),
            run(format!("ls {}", q(launcher.clone()))),
            run(format!("touch {}", q(home.join("new")))),
            run(format!("touch {}", q(launcher.join("java/evil")))),
            run("touch /tmp/lion-sandbox-evil".to_string()),
            run(format!("ln -s /etc/hosts {}", q(own.join("link")))),
            run(format!("ln {} {}", q(launcher.join("auth.json")), q(own.join("hard")))),
            run("/usr/bin/open -g /tmp".to_string()),
            run("echo '* * * * * true' | crontab -".to_string()),
        ];
        std::fs::remove_dir_all(&root).ok();
        assert_eq!(allowed, [true; 3]);
        assert_eq!(blocked, [false; 10]);
    }
}
