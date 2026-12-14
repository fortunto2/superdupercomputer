//! `duper install`: make this machine a worker that survives reboots, in one root command.
//! macOS: a LaunchDaemon (a daemon, not an agent: macOS Local Network privacy denies a detached user process the
//! LAN). Linux: a systemd unit. Either way the worker runs as the invoking user (SUDO_USER), from `<dir>`,
//! restarted on exit and at boot. Settings that change later go in `<dir>/cache/config.json`, no root needed.
use std::fs;
use std::os::unix::fs::{chown, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Opts {
    pub dir: Option<PathBuf>,
    pub server: String,
    pub token_file: PathBuf,
    /// the `duper work` flags after --server/--token-file/--cache
    pub work_args: Vec<String>,
    pub home_gw: Option<String>,
    pub uninstall: bool,
}

const LABEL: &str = "org.superdupercomputer.worker";
const PLIST: &str = "/Library/LaunchDaemons/org.superdupercomputer.worker.plist";
const UNIT: &str = "/etc/systemd/system/duper-worker.service";

fn sh(argv: &[&str]) -> Result<String, String> {
    let o = Command::new(argv[0])
        .args(&argv[1..])
        .output()
        .map_err(|e| format!("{}: {e}", argv[0]))?;
    if !o.status.success() {
        return Err(format!(
            "{}: {}",
            argv.join(" "),
            String::from_utf8_lossy(&o.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn run(o: Opts) -> Result<(), String> {
    if unsafe { libc::geteuid() } != 0 {
        return Err("run it with sudo: it installs a system service".into());
    }
    if o.uninstall {
        if cfg!(target_os = "macos") {
            let _ = sh(&["launchctl", "bootout", &format!("system/{LABEL}")]);
            let _ = fs::remove_file(PLIST);
        } else {
            let _ = sh(&["systemctl", "disable", "--now", "duper-worker"]);
            let _ = fs::remove_file(UNIT);
            let _ = sh(&["systemctl", "daemon-reload"]);
        }
        println!("worker service removed (its directory is kept)");
        return Ok(());
    }
    let user = std::env::var("SUDO_USER").map_err(|_| {
        "no SUDO_USER: run as `sudo duper install ...` from the user who should own the worker"
    })?;
    let uid: u32 = sh(&["id", "-u", &user])?.parse().map_err(|_| "id -u")?;
    let gid: u32 = sh(&["id", "-g", &user])?.parse().map_err(|_| "id -g")?;
    let home = if cfg!(target_os = "macos") {
        sh(&[
            "dscl",
            ".",
            "-read",
            &Path::new("/Users").join(&user).to_string_lossy(),
            "NFSHomeDirectory",
        ])?
        .trim_start_matches("NFSHomeDirectory:")
        .trim()
        .to_string()
    } else {
        sh(&["getent", "passwd", &user])?
            .split(':')
            .nth(5)
            .unwrap_or("")
            .to_string()
    };
    let dir = o.dir.unwrap_or_else(|| Path::new(&home).join("duper"));
    let cache = dir.join("cache");
    fs::create_dir_all(&cache).map_err(|e| format!("{}: {e}", cache.display()))?;
    let own = |p: &Path| {
        chown(p, Some(uid), Some(gid)).map_err(|e| format!("chown {}: {e}", p.display()))
    };
    own(&dir)?;
    own(&cache)?;
    // the binary: a copy of this one, unless it already is the one in <dir>
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let bin = dir.join("duper");
    if fs::canonicalize(&exe).ok() != fs::canonicalize(&bin).ok() {
        let tmp = dir.join("duper.new");
        fs::copy(&exe, &tmp).map_err(|e| format!("copy binary: {e}"))?;
        fs::rename(&tmp, &bin).map_err(|e| e.to_string())?;
    }
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    own(&bin)?;
    let token = dir.join("token");
    if fs::canonicalize(&o.token_file).ok() != fs::canonicalize(&token).ok() {
        fs::copy(&o.token_file, &token)
            .map_err(|e| format!("token {}: {e}", o.token_file.display()))?;
    }
    fs::set_permissions(&token, fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    own(&token)?;
    if let Some(g) = &o.home_gw {
        let f = cache.join("config.json");
        fs::write(&f, format!("{{\"home_gw\": \"{g}\"}}\n")).map_err(|e| e.to_string())?;
        own(&f)?;
    }
    let log = dir.join("worker.log");
    let mut argv: Vec<String> = vec![
        bin.display().to_string(),
        "work".into(),
        "--server".into(),
        o.server,
        "--token-file".into(),
        token.display().to_string(),
        "--cache".into(),
        cache.display().to_string(),
    ];
    argv.extend(o.work_args);
    if cfg!(target_os = "macos") {
        let args: String = argv
            .iter()
            .map(|a| format!("    <string>{}</string>\n", xml(a)))
            .collect();
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>UserName</key><string>{}</string>
  <key>ProgramArguments</key>
  <array>
{args}  </array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>Nice</key><integer>10</integer>
  <key>StandardErrorPath</key><string>{}</string>
</dict>
</plist>
"#,
            xml(&user),
            xml(&log.display().to_string())
        );
        let _ = sh(&["launchctl", "bootout", &format!("system/{LABEL}")]);
        fs::write(PLIST, plist).map_err(|e| format!("{PLIST}: {e}"))?;
        fs::set_permissions(PLIST, fs::Permissions::from_mode(0o644)).map_err(|e| e.to_string())?;
        sh(&["launchctl", "bootstrap", "system", PLIST])?;
        println!("installed {PLIST} (runs as {user}); log {}", log.display());
    } else {
        if !Path::new("/run/systemd/system").exists() {
            return Err("no systemd here: start `duper work` from the system's own boot hook (WSL: a Windows logon task, see DESIGN.md)".into());
        }
        let q = |a: &String| {
            if a.chars()
                .all(|c| c.is_ascii_alphanumeric() || "/._-:=,@".contains(c))
            {
                a.clone()
            } else {
                format!("\"{}\"", a.replace('\\', "\\\\").replace('"', "\\\""))
            }
        };
        let unit = format!(
            "[Unit]\nDescription=duper worker\nWants=network-online.target\nAfter=network-online.target\n\n\
             [Service]\nUser={user}\nExecStart={}\nRestart=always\nRestartSec=10\nNice=10\nKillMode=mixed\n\
             StandardError=append:{}\n\n[Install]\nWantedBy=multi-user.target\n",
            argv.iter().map(q).collect::<Vec<_>>().join(" "),
            log.display()
        );
        fs::write(UNIT, unit).map_err(|e| format!("{UNIT}: {e}"))?;
        sh(&["systemctl", "daemon-reload"])?;
        sh(&["systemctl", "enable", "duper-worker"])?;
        sh(&["systemctl", "restart", "duper-worker"])?;
        println!("installed {UNIT} (runs as {user}); log {}", log.display());
    }
    Ok(())
}
