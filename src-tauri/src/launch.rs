//! Opens a profile, in Claude Desktop or in a terminal.
use crate::envfile::{GatewayEnv, read_gateway_env};
use crate::error::{Error, Result, err};
use crate::profile::{DEFAULT, Kind, Paths, Profile, Store};
use crate::{gateway, os, procs};
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq)]
pub enum Opened {
    Launched,
    Activated,
}

/// Variables that would send a profile to another account or gateway.
pub fn should_drop(key: &str, inside_claude: bool) -> bool {
    key.starts_with("ANTHROPIC_")
        || key.starts_with("CLAUDE_CODE_USE_")
        || key.starts_with("ELECTRON_")
        || ["CLAUDE_CONFIG_DIR", "CLAUDECODE", "CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CODE_ENTRYPOINT"].contains(&key)
        || (inside_claude && key.starts_with("CLAUDE"))
}

pub fn clean_env(c: &mut Command) {
    let inside_claude = std::env::var_os("CLAUDECODE").is_some();
    for (key, _) in std::env::vars_os() {
        if should_drop(&key.to_string_lossy(), inside_claude) {
            c.env_remove(key);
        }
    }
}

fn assignment(key: &str, value: &Path) -> OsString {
    let mut s = OsString::from(key);
    s.push("=");
    s.push(value);
    s
}

/// `new: false` shows the instance already running from `app`, and reopens its window if closed.
#[cfg(target_os = "macos")]
pub fn desktop_command(p: &Profile, app: &Path, new: bool) -> Command {
    let mut c = Command::new("/usr/bin/open");
    clean_env(&mut c);
    // -n: the copies share Claude's bundle id, so a plain `open` could show one of them instead.
    if new {
        c.arg("-n");
    }
    match &p.desktop_dir {
        Some(dir) if !p.is_default() => {
            c.arg("--env").arg(assignment("CLAUDE_CONFIG_DIR", &p.config_dir));
            c.arg(app).arg("--args").arg(assignment("--user-data-dir", dir));
        }
        _ => {
            c.arg(app);
        }
    }
    c
}

/// Windows: the same command opens or shows the profile, since a second Claude on the same
/// folder hands over to the first one and quits. The default profile opens as from the Start menu.
#[cfg(windows)]
pub fn desktop_command(p: &Profile, exe: &Path, _new: bool) -> Command {
    match &p.desktop_dir {
        Some(dir) if !p.is_default() => {
            let mut c = Command::new(exe);
            clean_env(&mut c);
            c.env("CLAUDE_CONFIG_DIR", &p.config_dir);
            if p.kind == Kind::Gateway {
                c.env("LOCALAPPDATA", gateway::local_dir(dir));
            }
            c.arg(assignment("--user-data-dir", dir));
            c
        }
        _ => {
            let mut c = Command::new("explorer.exe");
            clean_env(&mut c);
            c.arg(os::DEFAULT_TARGET);
            c
        }
    }
}

pub fn cli_command(p: &Profile, env: Option<&GatewayEnv>, args: &[OsString]) -> Command {
    claude_command(Path::new("claude"), p, env, args)
}

/// Claude Code for a profile: its folder, and its gateway through variables, never arguments.
pub fn claude_command(program: &Path, p: &Profile, env: Option<&GatewayEnv>, args: &[OsString]) -> Command {
    let mut c = Command::new(program);
    clean_env(&mut c);
    if !p.is_default() {
        c.env("CLAUDE_CONFIG_DIR", &p.config_dir);
    }
    if let Some(env) = env {
        c.env("ANTHROPIC_BASE_URL", &env.base_url).env("ANTHROPIC_AUTH_TOKEN", &env.token);
        if let Some(model) = &env.model {
            c.arg("--model").arg(model);
        }
    }
    c.args(args);
    c
}

pub fn gateway_env(p: &Profile) -> Result<Option<GatewayEnv>> {
    match (p.kind, &p.env_file) {
        (Kind::Account, _) => Ok(None),
        (Kind::Gateway, Some(f)) => read_gateway_env(f).map(Some),
        (Kind::Gateway, None) => err("env_missing", &p.name),
    }
}

#[cfg(unix)]
pub fn create_private_dir(dir: &Path) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    Ok(fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?)
}

/// In the user's profile, private by default.
#[cfg(windows)]
pub fn create_private_dir(dir: &Path) -> Result<()> {
    Ok(fs::create_dir_all(dir)?)
}

fn wait_until(seconds: u64, done: impl Fn(&[procs::Proc]) -> bool) -> Result<bool> {
    let end = Instant::now() + Duration::from_secs(seconds);
    loop {
        if done(&procs::list()?) {
            return Ok(true);
        }
        if Instant::now() > end {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(target_os = "macos")]
fn run_open(mut c: Command) -> Result<()> {
    let out = c.output()?;
    if out.status.success() { Ok(()) } else { err("open_failed", String::from_utf8_lossy(&out.stderr).trim()) }
}

/// Starts Claude on its own: it outlives this app and owns no console.
#[cfg(windows)]
fn run_open(mut c: Command) -> Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    const DETACHED_PROCESS: u32 = 0x8;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
    os::allow_foreground();
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    c.spawn().map(drop).or_else(|e| err("open_failed", e))
}

/// Windows: Claude.exe, looked up again each time because its folder changes with updates.
#[cfg(windows)]
fn claude_for(_: &Paths, _: &Profile) -> Result<std::path::PathBuf> {
    os::claude_exe()
}

#[cfg(target_os = "macos")]
fn claude_for(paths: &Paths, p: &Profile) -> Result<std::path::PathBuf> {
    if p.is_default() {
        if !paths.claude_app.exists() {
            return err("claude_missing", paths.claude_app.display());
        }
        Ok(paths.claude_app.clone())
    } else {
        Ok(crate::mac::ensure_copy(paths, p)?.0)
    }
}

/// Seconds a new instance has to show up. A first gateway start on Windows is slow.
const OPEN_WAIT: u64 = if cfg!(windows) { 30 } else { 10 };

/// Opens the profile in Claude Desktop, or brings it to the front.
/// Claude does not prevent two instances on the same data folder, so one opening runs
/// at a time per profile, and it lasts until the new process is visible.
pub fn desktop(paths: &Paths, id: &str) -> Result<Opened> {
    let store = Store::load(paths)?;
    let p = store.get(id)?;
    let _lock = paths.lock(id)?;
    let Some(dir) = &p.desktop_dir else {
        return err("terminal_only", &p.name);
    };
    // Before anything else: a stray can be open next to the right instance.
    close_strays(paths, &store, id)?;
    let procs = procs::list()?;
    if let Some(x) = procs::running(&procs, p, paths) {
        let app = if cfg!(windows) { claude_for(paths, p)? } else { x.app.clone() };
        run_open(desktop_command(p, &app, false))?;
        return Ok(Opened::Activated);
    }
    if !p.is_default() {
        // Without its gateway settings, the profile would open on a claude.ai login screen.
        if p.kind == Kind::Gateway && !gateway::configured(dir)?
            && let Some(env) = gateway_env(p)?
        {
            gateway::ensure(dir, &env)?;
        }
        create_private_dir(&p.config_dir)?;
    }
    let app = claude_for(paths, p)?;
    check_login(&procs, &store, p, paths)?;
    run_open(desktop_command(p, &app, true))?;
    if !wait_until(OPEN_WAIT, |procs| procs::running(procs, p, paths).is_some())? {
        return err("open_failed", &p.name);
    }
    if needs_login(p) {
        Store::update(paths, |s| {
            s.get_mut(id)?.login_done = true;
            Ok(())
        })?;
    }
    Ok(Opened::Launched)
}

/// Orca on the profile's Claude Code folder, in an Orca of its own like Claude Desktop.
/// The default profile opens the user's usual Orca. Orca keeps one instance per data folder,
/// so starting it again brings the running one to the front.
#[cfg(target_os = "macos")]
pub fn orca_command(paths: &Paths, p: &Profile, env: Option<&GatewayEnv>) -> Command {
    // Started directly rather than through `open`, so the gateway key stays out of arguments.
    let mut c = Command::new(if p.is_default() { "/usr/bin/open".into() } else { paths.orca_app.join("Contents/MacOS/Orca") });
    clean_env(&mut c);
    // Started from an Orca terminal, its own variables would tie the new Orca to that one.
    for (k, _) in std::env::vars_os().filter(|(k, _)| k.to_string_lossy().starts_with("ORCA_")) {
        c.env_remove(k);
    }
    if p.is_default() {
        c.arg(&paths.orca_app);
        return c;
    }
    c.arg(assignment("--user-data-dir", &paths.orca_dir(&p.id)));
    c.env("CLAUDE_CONFIG_DIR", &p.config_dir);
    if let Some(env) = env {
        c.env("ANTHROPIC_BASE_URL", &env.base_url).env("ANTHROPIC_AUTH_TOKEN", &env.token);
        if let Some(model) = &env.model {
            c.env("ANTHROPIC_MODEL", model);
        }
    }
    c
}

/// Orca starts Claude by default: its setting says "claude" (alone or as agent teams), or nothing, which means the
/// first agent found, Claude when installed. The profile's own Orca decides once opened,
/// the user's usual Orca before that. Read from Orca's own files, which are not a public
/// format: when they cannot be read, the answer is yes, so an Orca update cannot hide it.
#[cfg(target_os = "macos")]
pub fn orca_uses_claude(paths: &Paths, id: &str) -> bool {
    let own = paths.orca_dir(id);
    let data = if id != DEFAULT && own.exists() { own } else { paths.app_support.join("Orca") };
    orca_default_agent(&data).is_none_or(|a| ["claude", "claude-agent-teams"].contains(&a.as_str()))
}

#[cfg(target_os = "macos")]
fn orca_default_agent(data: &Path) -> Option<String> {
    let db = data.join("profiles/local-default/profile-state.db");
    if !db.exists() {
        return None;
    }
    let sql = "select json_extract(payload, '$.defaultTuiAgent') from profile_state_documents where domain = 'settings'";
    let read = |target: &std::ffi::OsStr, readonly: bool| -> Option<String> {
        let mut c = Command::new("/usr/bin/sqlite3");
        if readonly {
            c.arg("-readonly");
        }
        let out = c.arg(target).arg(sql).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    // Orca closed: no -shm file, so read-only fails, and nothing writes: read it as it stands.
    let path = db.to_string_lossy().replace('%', "%25").replace('?', "%3f").replace('#', "%23");
    let agent = read(db.as_os_str(), true).or_else(|| read(format!("file:{path}?immutable=1").as_ref(), false))?;
    (!agent.is_empty()).then_some(agent)
}

#[cfg(windows)]
pub fn orca_uses_claude(_: &Paths, _: &str) -> bool {
    false
}

#[cfg(target_os = "macos")]
pub fn orca(paths: &Paths, id: &str) -> Result<()> {
    if !paths.orca_app.exists() {
        return err("orca_missing", paths.orca_app.display());
    }
    let p = Store::load(paths)?.get(id)?.clone();
    let env = gateway_env(&p)?;
    if !p.is_default() {
        create_private_dir(&p.config_dir)?;
    }
    let mut c = orca_command(paths, &p, env.as_ref());
    if p.is_default() {
        return run_open(c);
    }
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    // Its own process group: Orca outlives this app and ignores its Ctrl+C.
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    c.spawn().map(drop).or_else(|e| err("open_failed", e))
}

#[cfg(windows)]
pub fn orca(paths: &Paths, _: &str) -> Result<()> {
    err("orca_missing", paths.orca_app.display())
}

/// Quits a profile's Claude. On Windows, closing its window leaves it in the tray, where
/// nothing tells it apart from the others. Never the default profile: that one is the user's.
pub fn quit(paths: &Paths, id: &str) -> Result<()> {
    let store = Store::load(paths)?;
    let p = store.get(id)?;
    if p.is_default() {
        return Ok(());
    }
    let _lock = paths.lock(id)?;
    let Some(x) = procs::running(&procs::list()?, p, paths).cloned() else {
        return Ok(());
    };
    os::terminate(x.pid);
    if wait_until(15, |procs| procs::running(procs, p, paths).is_none())? { Ok(()) } else { err("running", &p.name) }
}

/// Every stray sits on the default data folder, so opening the default profile closes them all.
fn strays_for(procs: &[procs::Proc], store: &Store, paths: &Paths, id: &str) -> Vec<i32> {
    procs::strays(procs, store, paths).into_iter().filter(|(_, x)| id == DEFAULT || x == id).map(|(x, _)| x.pid).collect()
}

pub fn needs_login(p: &Profile) -> bool {
    p.kind == Kind::Account && !p.is_default() && !p.login_done
}

/// A sign-in link opens in any running Claude, so the first sign-in needs to be alone.
fn check_login(procs: &[procs::Proc], store: &Store, p: &Profile, paths: &Paths) -> Result<()> {
    let others = procs::others(procs, store, &p.id, paths);
    if needs_login(p) && !others.is_empty() { err("login_first", others.join(", ")) } else { Ok(()) }
}

fn close_strays(paths: &Paths, store: &Store, id: &str) -> Result<()> {
    let mine = |procs: &[procs::Proc]| strays_for(procs, store, paths, id);
    let pids = mine(&procs::list()?);
    if pids.is_empty() {
        return Ok(());
    }
    pids.into_iter().for_each(|pid| {
        os::terminate(pid);
    });
    if wait_until(20, |procs| mine(procs).is_empty())? { Ok(()) } else { err("stray_stuck", id) }
}

/// Replaces this process with `claude`. Only returns on failure.
pub fn cli(paths: &Paths, id: &str, args: &[OsString]) -> Error {
    let run = || -> Result<Command> {
        let cwd = std::env::current_dir().ok();
        let p = Store::update(paths, |s| {
            let p = s.get_mut(id)?;
            p.last_dir = cwd;
            Ok(p.clone())
        })?;
        let env = gateway_env(&p)?;
        if !p.is_default() {
            create_private_dir(&p.config_dir)?;
        }
        Ok(cli_command(&p, env.as_ref(), args))
    };
    match run() {
        Ok(c) => run_cli(c),
        Err(e) => e,
    }
}

#[cfg(unix)]
fn run_cli(mut c: Command) -> Error {
    match std::os::unix::process::CommandExt::exec(&mut c) {
        e if e.kind() == std::io::ErrorKind::NotFound => Error::new("claude_not_found", ""),
        e => e.into(),
    }
}

/// Windows cannot replace a process: claude runs as a child and its exit code is passed on.
/// Ctrl+C is left to claude, which uses it to interrupt, instead of ending this process.
#[cfg(windows)]
fn run_cli(mut c: Command) -> Error {
    os::ignore_ctrl_c();
    match c.status() {
        Ok(s) => std::process::exit(s.code().unwrap_or(1)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Error::new("claude_not_found", ""),
        Err(e) => e.into(),
    }
}

#[cfg(target_os = "macos")]
fn terminal_script(p: &Profile, exe: &Path, claude_args: &[&str]) -> String {
    use crate::mac;
    let cd = p.last_dir.as_ref().filter(|d| d.is_dir()).map(|d| format!("cd {}\n", mac::sh(&d.to_string_lossy())));
    let args: String = claude_args.iter().map(|a| format!(" {a}")).collect();
    let args = if args.is_empty() { args } else { format!(" --{args}") };
    format!("#!/bin/bash\n{}exec {} cli {}{args}\n", cd.unwrap_or_default(), mac::sh(&exe.to_string_lossy()), p.id)
}

/// Claude Code itself in a console window of its own, which Windows 11 shows in its default
/// terminal. The variables reach it directly: Windows Terminal started by name would not pass them on.
#[cfg(windows)]
fn terminal_command(p: &Profile, claude: &Path, env: Option<&GatewayEnv>, claude_args: &[&str]) -> Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x10;
    let args: Vec<OsString> = claude_args.iter().map(OsString::from).collect();
    let mut c = claude_command(claude, p, env, &args);
    c.creation_flags(CREATE_NEW_CONSOLE);
    if let Some(d) = p.last_dir.as_ref().filter(|d| d.is_dir()) {
        c.current_dir(d);
    }
    c
}

#[cfg(windows)]
pub fn terminal(paths: &Paths, id: &str, claude_args: &[&str]) -> Result<()> {
    let store = Store::load(paths)?;
    let p = store.get(id)?;
    let env = gateway_env(p)?; // report a bad .env here rather than in a closing window
    let Some(claude) = crate::fetch::find_claude(&paths.home, &std::env::var_os("PATH").unwrap_or_default()) else {
        return err("claude_not_found", "");
    };
    if !p.is_default() {
        create_private_dir(&p.config_dir)?;
    }
    terminal_command(p, &claude, env.as_ref(), claude_args).spawn().map(drop).or_else(|e| err("open_failed", e))
}

/// Opens a terminal window that runs `claude-profile cli <id>`. `claude_args` are plain words.
#[cfg(target_os = "macos")]
pub fn terminal(paths: &Paths, id: &str, claude_args: &[&str]) -> Result<()> {
    let store = Store::load(paths)?;
    let p = store.get(id)?;
    gateway_env(p)?; // report a bad .env here rather than in a closing window
    let file = paths.run().join(format!("{id}.command"));
    create_private_dir(&paths.run())?;
    crate::mac::write_script(&file, &terminal_script(p, &std::env::current_exe()?, claude_args))?;
    let mut c = Command::new("/usr/bin/open");
    clean_env(&mut c);
    if let Some(t) = &store.settings.terminal {
        c.args(["-a", t]);
    }
    c.arg(&file);
    run_open(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testing::*;

    fn args(c: &Command) -> Vec<String> {
        std::iter::once(c.get_program()).chain(c.get_args()).map(|a| a.to_string_lossy().into_owned()).collect()
    }
    fn set(c: &Command) -> Vec<(String, String)> {
        c.get_envs().filter_map(|(k, v)| Some((k.to_string_lossy().into_owned(), v?.to_string_lossy().into_owned()))).collect()
    }

    #[test]
    fn inherited_variables_cannot_change_the_account() {
        for k in ["ANTHROPIC_API_KEY", "ANTHROPIC_BASE_URL", "CLAUDE_CONFIG_DIR", "CLAUDECODE", "CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY", "CLAUDE_CODE_ENTRYPOINT"] {
            assert!(should_drop(k, false), "{k}");
        }
        for k in ["CLAUDE_CODE_MAX_OUTPUT_TOKENS", "PATH", "NODE_EXTRA_CA_CERTS"] {
            assert!(!should_drop(k, false), "{k}");
        }
        // Started from a Claude Code session: its internal variables must not leak either.
        assert!(should_drop("CLAUDE_CODE_SDK_HAS_HOST_AUTH_REFRESH", true));
        assert!(!should_drop("PATH", true));
    }

    #[test]
    fn default_profile_closes_every_stray() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = Store::load(&p).unwrap();
        for id in ["a", "b"] {
            s.insert(profile(&p, id, id)).unwrap();
        }
        #[cfg(not(windows))]
        let stray = |pid, id| procs::Proc { pid, app: p.apps(id).join("Claude X.app"), ..Default::default() };
        // Windows: on the profile's folder, without its CLAUDE_CONFIG_DIR.
        #[cfg(windows)]
        let stray = |pid, id: &str| procs::Proc { pid, data_dir: s.get(id).unwrap().desktop_dir.clone(), env_known: true, ..Default::default() };
        let open = [stray(1, "a"), stray(2, "b")];
        assert_eq!(strays_for(&open, &s, &p, "a"), [1]);
        assert_eq!(strays_for(&open, &s, &p, "default"), [1, 2]);
    }

    #[test]
    fn first_sign_in_waits_for_other_claudes() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = Store::load(&p).unwrap();
        s.insert(profile(&p, "client", "Client")).unwrap();
        let open = [procs::Proc { pid: 1, app: p.claude_app.clone(), ..Default::default() }];
        let check = |s: &Store, open: &[procs::Proc], id| check_login(open, s, s.get(id).unwrap(), &p).map_err(|e| (e.code, e.detail));
        assert_eq!(check(&s, &open, "client"), Err(("login_first", "Claude".into())));
        assert_eq!(check(&s, &[], "client"), Ok(()));
        assert_eq!(check(&s, &open, "default"), Ok(()));
        s.get_mut("client").unwrap().login_done = true;
        assert_eq!(check(&s, &open, "client"), Ok(()));
        let x = s.get_mut("client").unwrap();
        (x.login_done, x.kind) = (false, Kind::Gateway);
        assert_eq!(check(&s, &open, "client"), Ok(()));
    }

    #[test]
    #[cfg(windows)]
    fn windows_commands() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let s = Store::load(&p).unwrap();
        let exe = Path::new(r"C:\Claude\app\Claude.exe");
        let c = desktop_command(s.get("default").unwrap(), exe, true);
        assert_eq!(args(&c), ["explorer.exe", r"shell:AppsFolder\Claude_pzs8sxrjxfjjc!Claude"]);

        let mut x = profile(&p, "entreprise", "Entreprise");
        let data = format!("--user-data-dir={}", x.desktop_dir.as_ref().unwrap().display());
        let c = desktop_command(&x, exe, true);
        assert_eq!(args(&c), [r"C:\Claude\app\Claude.exe", &data]);
        assert_eq!(set(&c), [("CLAUDE_CONFIG_DIR".to_string(), x.config_dir.display().to_string())]);
        x.kind = Kind::Gateway;
        let mut e = set(&desktop_command(&x, exe, false));
        e.sort();
        let local = gateway::local_dir(x.desktop_dir.as_ref().unwrap());
        assert_eq!(e[1], ("LOCALAPPDATA".to_string(), local.display().to_string()));

        // Terminal: Claude Code from the last folder, the key in its variables only.
        x.last_dir = Some(d.path().into());
        let env = GatewayEnv { base_url: "https://gw".into(), token: "SECRET".into(), model: None };
        let c = terminal_command(&x, Path::new(r"C:\bin\claude.exe"), Some(&env), &["auth", "login"]);
        assert_eq!(args(&c), [r"C:\bin\claude.exe", "auth", "login"]);
        assert_eq!(c.get_current_dir(), Some(d.path()));
        assert!(set(&c).contains(&("ANTHROPIC_AUTH_TOKEN".into(), "SECRET".into())));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn desktop_commands() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let s = Store::load(&p).unwrap();
        let claude = p.claude_app.display().to_string();
        let c = desktop_command(s.get("default").unwrap(), &p.claude_app, true);
        // -n: the copies share Claude's bundle id, so a plain `open` could show one of them instead.
        assert_eq!(args(&c), ["/usr/bin/open", "-n", &claude]);

        let x = profile(&p, "entreprise", "Entreprise");
        let copy = Path::new("/copies/Claude Entreprise.app");
        let c = desktop_command(&x, copy, true);
        let config = format!("CLAUDE_CONFIG_DIR={}", x.config_dir.display());
        let data = format!("--user-data-dir={}", x.desktop_dir.as_ref().unwrap().display());
        assert_eq!(args(&c), ["/usr/bin/open", "-n", "--env", &config, "/copies/Claude Entreprise.app", "--args", &data]);
        // Already open: same command without -n, so it stays right even if Claude quits meanwhile.
        let c = desktop_command(&x, copy, false);
        assert_eq!(args(&c), ["/usr/bin/open", "--env", &config, "/copies/Claude Entreprise.app", "--args", &data]);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn orca_commands() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let s = Store::load(&p).unwrap();
        let orca = p.orca_app.display().to_string();
        let c = orca_command(&p, s.get("default").unwrap(), None);
        assert_eq!((args(&c), set(&c)), (vec!["/usr/bin/open".to_string(), orca], vec![]));

        let x = profile(&p, "entreprise", "Entreprise");
        let env = GatewayEnv { base_url: "https://gw".into(), token: "SECRET".into(), model: Some("m1".into()) };
        let c = orca_command(&p, &x, Some(&env));
        let data = format!("--user-data-dir={}", p.orca_dir("entreprise").display());
        assert_eq!(args(&c), [p.orca_app.join("Contents/MacOS/Orca").to_str().unwrap(), &data]);
        let mut e = set(&c);
        e.sort();
        let want = [("ANTHROPIC_AUTH_TOKEN", "SECRET"), ("ANTHROPIC_BASE_URL", "https://gw"), ("ANTHROPIC_MODEL", "m1"), ("CLAUDE_CONFIG_DIR", x.config_dir.to_str().unwrap())];
        assert_eq!(e, want.map(|(k, v)| (k.to_string(), v.to_string())));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn orca_is_offered_when_its_agent_is_claude() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let set_agent = |data: &Path, agent: &str| {
            let dir = data.join("profiles/local-default");
            fs::create_dir_all(&dir).unwrap();
            let db = dir.join("profile-state.db");
            let _ = fs::remove_file(&db);
            // WAL, like Orca: once closed, it cannot be opened read-only without its -shm file.
            let sql = format!("pragma journal_mode = wal; create table profile_state_documents (domain text primary key, payload text); insert into profile_state_documents values ('settings', '{{\"defaultTuiAgent\": {agent}}}');");
            let sql = format!("{sql} pragma wal_checkpoint(truncate);");
            assert!(Command::new("/usr/bin/sqlite3").arg(&db).arg(sql).output().unwrap().status.success());
            // Orca removes them when it quits; macOS's sqlite3 keeps them.
            for x in ["-wal", "-shm"] {
                fs::remove_file(dir.join(format!("profile-state.db{x}"))).unwrap();
            }
        };
        // Nothing to read: offered, so a change inside Orca cannot hide it.
        assert!(orca_uses_claude(&p, "client"));
        set_agent(&p.app_support.join("Orca"), "\"codex\"");
        assert!(!orca_uses_claude(&p, "client"));
        assert!(!orca_uses_claude(&p, DEFAULT));
        // The profile's own Orca, once opened, decides for it.
        set_agent(&p.orca_dir("client"), "\"claude\"");
        assert!(orca_uses_claude(&p, "client"));
        // null: the first agent found, Claude when it is installed.
        set_agent(&p.orca_dir("client"), "null");
        assert!(orca_uses_claude(&p, "client"));
        set_agent(&p.orca_dir("client"), "\"claude-agent-teams\"");
        assert!(orca_uses_claude(&p, "client"));
        set_agent(&p.orca_dir("client"), "\"blank\"");
        assert!(!orca_uses_claude(&p, "client"));
    }

    #[test]
    fn terminal_commands_keep_the_key_out_of_arguments() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let s = Store::load(&p).unwrap();
        let c = cli_command(s.get("default").unwrap(), None, &["-p".into()]);
        assert_eq!((args(&c), set(&c)), (vec!["claude".to_string(), "-p".into()], vec![]));

        let x = profile(&p, "entreprise", "Entreprise");
        let env = GatewayEnv { base_url: "https://gw".into(), token: "SECRET".into(), model: Some("m1".into()) };
        let c = cli_command(&x, Some(&env), &["-p".into(), "x".into()]);
        assert_eq!(args(&c), ["claude", "--model", "m1", "-p", "x"]);
        let mut e = set(&c);
        e.sort();
        let want = [("ANTHROPIC_AUTH_TOKEN", "SECRET"), ("ANTHROPIC_BASE_URL", "https://gw"), ("CLAUDE_CONFIG_DIR", x.config_dir.to_str().unwrap())];
        assert_eq!(e, want.map(|(k, v)| (k.to_string(), v.to_string())));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn terminal_script_is_quoted() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("l'été $(touch X)");
        fs::create_dir(&dir).unwrap();
        let p = paths(d.path());
        let mut x = profile(&p, "entreprise", "Entreprise");
        x.last_dir = Some(dir.clone());
        // echo stands in for the app.
        let file = d.path().join("s.command");
        fs::write(&file, terminal_script(&x, Path::new("/bin/echo"), &[]).replace("exec ", "pwd; exec ")).unwrap();
        let out = Command::new("bash").arg(&file).output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.contains("l'été $(touch X)\n"), "{text}");
        assert!(text.ends_with("cli entreprise\n"), "{text}");
        assert!(terminal_script(&x, Path::new("/a"), &["auth", "login"]).ends_with("cli entreprise -- auth login\n"));
    }
}
