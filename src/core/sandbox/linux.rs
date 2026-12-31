//! Linux: Bubblewrap (`bwrap`), der Unterbau von Flatpak. Das Spiel sieht ein eigenes
//! Dateisystem aus dem schreibgeschützten System, seinem Profil und einem leeren
//! Benutzerordner. Grafik, Ton, Controller und Netzwerk gehen direkt an den Kernel.

use super::Policy;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// Liegt oft nicht unter /home und kann private Dateien enthalten.
const HIDDEN: &[&str] = &[
    "/home", "/root", "/tmp", "/var/tmp", "/media", "/mnt", "/run", "/srv", "/var/mail",
];
/// Teile von /run, ohne die Grafik (NixOS), DNS oder Controller nicht gehen.
const RUN_PATHS: &[&str] = &[
    "/run/opengl-driver",
    "/run/opengl-driver-32",
    "/run/current-system",
    "/run/systemd/resolve",
    "/run/NetworkManager",
    "/run/resolvconf",
    "/run/nscd",
    "/run/udev",
];
const DEVICES: &[&str] = &[
    "/dev/dri",
    "/dev/kfd",
    "/dev/nvidiactl",
    "/dev/nvidia0",
    "/dev/nvidia1",
    "/dev/nvidia-modeset",
    "/dev/nvidia-uvm",
    "/dev/nvidia-uvm-tools",
    "/dev/nvidia-caps",
    "/dev/input",
    "/dev/snd",
];
/// Eigene Prozessliste (fremde Programme sind unsichtbar und nicht angreifbar), keine Rechte,
/// kein Zugriff auf das Terminal. Absichtlich ohne `--die-with-parent`: Das Spiel läuft weiter,
/// wenn der Launcher beendet wird.
const ISOLATION: &[&str] = &[
    "--unshare-user", "--unshare-pid", "--unshare-uts", "--unshare-cgroup-try", "--new-session",
];

fn bwrap() -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .chain(["/usr/bin", "/bin", "/usr/local/bin"].map(PathBuf::from))
        .map(|dir| dir.join("bwrap"))
        .find(|path| path.is_file())
}

/// Probiert die Sandbox wirklich aus: Manche Systeme verbieten Bubblewrap, obwohl es da ist.
pub fn support() -> Result<(), String> {
    if Path::new("/.flatpak-info").exists() || std::env::var_os("SNAP").is_some() {
        return Err("Als Flatpak oder Snap kann der Launcher Minecraft nicht zusätzlich \
                    schützen. Nutze dafür das AppImage, .deb oder .rpm."
            .to_string());
    }
    let Some(bwrap) = bwrap() else {
        return Err("Das Paket „bubblewrap“ fehlt. Installiere es über deine Paketverwaltung."
            .to_string());
    };
    let probe = Command::new(bwrap)
        .args(["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc"])
        .args(ISOLATION)
        .args(["--", "/bin/sh", "-c", "exit 0"])
        .output()
        .map_err(|e| e.to_string())?;
    if probe.status.success() {
        return Ok(());
    }
    tracing::warn!("bwrap: {}", String::from_utf8_lossy(&probe.stderr).trim());
    if std::fs::read_to_string("/proc/sys/kernel/apparmor_restrict_unprivileged_userns")
        .is_ok_and(|value| value.trim() == "1")
    {
        Err("Ubuntu erlaubt bubblewrap hier nicht (AppArmor). Das .deb des Launchers richtet \
             die Erlaubnis ein."
            .to_string())
    } else {
        Err("Dieses System erlaubt bubblewrap nicht (User-Namespaces sind aus).".to_string())
    }
}

pub fn wrap(command: &Command, policy: &Policy) -> std::io::Result<Command> {
    let bwrap = bwrap().ok_or_else(|| std::io::Error::other("bwrap nicht gefunden"))?;
    let filter = policy.launcher_dir.join("sandbox").join("seccomp.bpf");
    let bytes = seccomp_filter();
    if std::fs::read(&filter).ok().as_ref() != Some(&bytes) {
        std::fs::write(&filter, &bytes)?;
    }

    // bwrap liest den Filter aus einem offenen Dateideskriptor
    let mut wrapped = Command::new("/bin/sh");
    wrapped
        .args(["-c", r#"exec 9<"$0" && exec "$@""#])
        .arg(&filter)
        .arg(bwrap)
        .args(["--seccomp", "9"])
        .args(ISOLATION);
    add_mounts(&mut wrapped, policy);
    wrapped.arg("--").arg(command.get_program()).args(command.get_args());
    wrapped.env("TMPDIR", "/tmp");
    Ok(wrapped)
}

fn add_mounts(wrapped: &mut Command, policy: &Policy) {
    fn mount(wrapped: &mut Command, kind: &str, from: &Path, to: &Path) {
        wrapped.arg(kind).arg(from).arg(to);
    }
    let same = |wrapped: &mut Command, kind: &str, path: &Path| mount(wrapped, kind, path, path);

    wrapped.args(["--ro-bind", "/", "/"]);
    let mut hidden: Vec<PathBuf> = HIDDEN
        .iter()
        .filter_map(|path| Path::new(path).canonicalize().ok())
        .chain([policy.launcher_dir.clone()])
        .collect();
    hidden.sort();
    hidden.dedup();
    for path in &hidden {
        wrapped.arg("--tmpfs").arg(path);
    }
    mount(wrapped, "--bind", &policy.private_tmp, Path::new("/tmp"));
    mount(wrapped, "--bind", &policy.private_home, &policy.user_home);

    wrapped.args(["--dev", "/dev", "--proc", "/proc"]);
    for device in DEVICES {
        same(wrapped, "--dev-bind-try", Path::new(device));
    }
    for path in RUN_PATHS {
        same(wrapped, "--ro-bind-try", Path::new(path));
    }
    for font_dir in [".local/share/fonts", ".fonts"] {
        same(wrapped, "--ro-bind-try", &policy.user_home.join(font_dir));
    }
    for path in desktop_sockets(&policy.user_home) {
        same(wrapped, "--ro-bind-try", &path);
    }

    for (link, target) in &policy.links {
        mount(wrapped, "--symlink", target, link);
    }
    for path in &policy.read_only {
        same(wrapped, "--ro-bind", path);
    }
    for path in &policy.read_write {
        same(wrapped, "--bind", path);
    }
}

/// Bildschirm und Ton: X11, Wayland, PipeWire, PulseAudio. Nicht dabei ist der D-Bus, über den
/// sich Programme starten und der Schlüsselbund lesen lassen.
fn desktop_sockets(user_home: &Path) -> Vec<PathBuf> {
    let variable = |name| std::env::var_os(name).map(PathBuf::from);
    let mut paths = vec![PathBuf::from("/tmp/.X11-unix"), PathBuf::from("/tmp/.ICE-unix")];
    paths.push(variable("XAUTHORITY").unwrap_or_else(|| user_home.join(".Xauthority")));
    if let Some(runtime) = variable("XDG_RUNTIME_DIR") {
        paths.push(runtime.join(variable("WAYLAND_DISPLAY").unwrap_or("wayland-0".into())));
        paths.push(runtime.join("pipewire-0"));
        paths.push(runtime.join("pulse"));
    }
    paths.retain(|path| path.is_absolute());
    paths
}

/// Sucht den ersten Nachfahren, der nicht mehr zum Start der Sandbox gehört. Direkt nach dem
/// Start gibt es ihn noch nicht, deshalb wird kurz gewartet.
pub fn game_pid(pid: u32) -> u32 {
    let is_wrapper = |pid: u32| {
        std::fs::read_to_string(format!("/proc/{pid}/comm"))
            .is_ok_and(|name| matches!(name.trim(), "sh" | "dash" | "bash" | "bwrap"))
    };
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut current = pid;
    while Instant::now() < deadline {
        if !Path::new("/proc").join(current.to_string()).exists() {
            return pid;
        }
        if !is_wrapper(current) {
            return current;
        }
        match child_of(current) {
            Some(child) => current = child,
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    pid
}

fn child_of(parent: u32) -> Option<u32> {
    std::fs::read_dir("/proc").ok()?.flatten().find_map(|entry| {
        let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
        let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
        // „pid (name) zustand elternprozess …“ – der Name darf Klammern enthalten
        let ppid = stat.rsplit(") ").next()?.split(' ').nth(1)?.parse::<u32>().ok()?;
        (ppid == parent).then_some(pid)
    })
}

/// Filter für Systemaufrufe (klassisches BPF, `struct sock_filter`):
/// - keine Symlinks – sonst könnte eine Mod den Launcher dazu bringen, an anderer Stelle zu
///   schreiben oder zu lesen (`io_uring` kann das ebenfalls und fällt deshalb weg; Java und
///   Netty kommen ohne aus)
/// - kein Zugriff auf den Schlüsselspeicher des Kernels, den Namespaces nicht trennen
fn seccomp_filter() -> Vec<u8> {
    const LOAD: u16 = 0x20; // BPF_LD | BPF_W | BPF_ABS
    const IF_EQUAL: u16 = 0x15; // BPF_JMP | BPF_JEQ | BPF_K
    const IF_AT_LEAST: u16 = 0x35; // BPF_JMP | BPF_JGE | BPF_K
    const RETURN: u16 = 0x06; // BPF_RET | BPF_K
    const ALLOW: u32 = 0x7fff_0000;
    const EPERM: u32 = 0x0005_0001;
    const ENOSYS: u32 = 0x0005_0026;
    const X32_BIT: u32 = 0x4000_0000;

    // Nummern: symlink (nur x86_64), symlinkat, add_key, request_key, keyctl; io_uring überall 425
    #[cfg(target_arch = "aarch64")]
    let (arch, denied): (u32, &[u32]) = (0xC000_00B7, &[36, 217, 218, 219]);
    #[cfg(not(target_arch = "aarch64"))]
    let (arch, denied): (u32, &[u32]) = (0xC000_003E, &[88, 266, 248, 249, 250]);

    let mut program: Vec<(u16, u8, u8, u32)> = vec![
        (LOAD, 0, 0, 4), // Architektur
        (IF_EQUAL, 1, 0, arch),
        (RETURN, 0, 0, ENOSYS), // 32-Bit-Aufrufe haben andere Nummern
        (LOAD, 0, 0, 0),        // Nummer des Aufrufs
        (IF_AT_LEAST, 0, 1, X32_BIT),
        (RETURN, 0, 0, ENOSYS),
        (IF_EQUAL, 0, 1, 425),
        (RETURN, 0, 0, ENOSYS),
    ];
    for number in denied {
        program.push((IF_EQUAL, 0, 1, *number));
        program.push((RETURN, 0, 0, EPERM));
    }
    program.push((RETURN, 0, 0, ALLOW));

    program
        .into_iter()
        .flat_map(|(code, yes, no, value)| {
            let mut bytes = code.to_ne_bytes().to_vec();
            bytes.extend([yes, no]);
            bytes.extend(value.to_ne_bytes());
            bytes
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_is_a_valid_program() {
        let filter = seccomp_filter();
        assert_eq!(filter.len() % 8, 0);
        // Endet immer mit einer Entscheidung, sonst lehnt der Kernel den Filter ab
        assert_eq!(filter[filter.len() - 8..][..2], 0x06u16.to_ne_bytes());
    }

    /// Führt echte Befehle in der Sandbox aus (nur wenn das System Bubblewrap erlaubt).
    #[test]
    fn sandbox_blocks_everything_outside_the_profile() {
        if let Err(reason) = support() {
            eprintln!("übersprungen: {reason}");
            return;
        }
        let home = directories::BaseDirs::new().unwrap().home_dir().canonicalize().unwrap();
        let root = home.join(format!(".lion-sandbox-test-{}", std::process::id()));
        let (launcher, own) = (root.join("launcher"), root.join("launcher/profiles/own"));
        let private = own.join(".sandbox");
        let dirs = [
            launcher.join("java"),
            launcher.join("sandbox/bin"),
            private.join("home"),
            private.join("tmp"),
        ];
        for dir in &dirs {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(root.join("secret"), "x").unwrap();
        std::fs::write(launcher.join("auth.json"), "x").unwrap();
        std::fs::write(launcher.join("java/release"), "x").unwrap();
        let policy = Policy {
            user_home: home,
            launcher_dir: launcher.clone(),
            read_only: vec![launcher.join("java")],
            read_write: vec![own.clone()],
            private_home: private.join("home"),
            private_tmp: private.join("tmp"),
            helpers: launcher.join("sandbox/bin"),
            links: Vec::new(),
        };
        let run = |script: String| {
            let mut command = Command::new("/bin/sh");
            command.arg("-c").arg(script);
            let mut wrapped = wrap(&command, &policy).unwrap();
            wrapped.current_dir(&own).output().unwrap().status.success()
        };
        let q = |p: PathBuf| format!("'{}'", p.display());

        let allowed = [
            run(format!("echo x > {}", q(own.join("options.txt")))),
            run(format!("cat {}", q(launcher.join("java/release")))),
            run("touch /tmp/a \"$HOME/b\" && ls /dev/null && cat /etc/hosts".to_string()),
        ];
        let blocked = [
            run(format!("cat {}", q(root.join("secret")))),
            run(format!("cat {}", q(launcher.join("auth.json")))),
            run(format!("touch {}", q(launcher.join("java/evil")))),
            run("touch /usr/evil".to_string()),
            run(format!("ln -s /etc/hosts {}", q(own.join("link")))),
            run(format!("kill -0 {}", std::process::id())),
            run("ls /run/user/*/bus".to_string()),
        ];
        // Der Launcher muss das Spiel selbst treffen, nicht bwrap davor
        let mut command = Command::new("/bin/sleep");
        command.arg("30");
        let mut child = wrap(&command, &policy).unwrap().current_dir(&own).spawn().unwrap();
        let game = game_pid(child.id());
        let name = std::fs::read_to_string(format!("/proc/{game}/comm")).unwrap_or_default();
        unsafe { libc::kill(game as libc::pid_t, libc::SIGTERM) };
        let ended = child.wait().is_ok();

        std::fs::remove_dir_all(&root).ok();
        assert_eq!(allowed, [true; 3]);
        assert_eq!(blocked, [false; 7]);
        assert_eq!((name.trim(), ended), ("sleep", true));
    }
}
