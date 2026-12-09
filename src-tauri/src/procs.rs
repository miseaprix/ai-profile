//! Which Claude Desktop instances are open, and on which data folder.
use crate::error::{Error, Result};
use crate::profile::{Paths, Profile, Store};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Proc {
    pub pid: i32,
    pub app: PathBuf,
    /// None: opened without `--user-data-dir`, so on the default profile.
    pub data_dir: Option<PathBuf>,
    /// Windows: CLAUDE_CONFIG_DIR and LOCALAPPDATA the instance runs with. Unread on macOS.
    pub config_dir: Option<PathBuf>,
    pub local_dir: Option<PathBuf>,
    /// The variables could be read. If not, nothing is concluded from them.
    pub env_known: bool,
}

#[cfg(windows)]
fn same(a: &std::path::Path, b: &std::path::Path) -> bool {
    crate::win::same_path(a, b)
}
#[cfg(not(windows))]
fn same(a: &std::path::Path, b: &std::path::Path) -> bool {
    a == b
}

/// Claude Desktop's own executable, inside its package (Windows).
pub fn is_claude_exe(exe: &std::path::Path) -> bool {
    let s = exe.to_string_lossy().to_lowercase().replace('/', "\\");
    s.contains("\\windowsapps\\claude_") && s.ends_with("\\app\\claude.exe")
}

/// Main processes from their arguments: helpers carry `--type=`.
pub fn from_args(pid: i32, exe: &std::path::Path, args: &[String], env: &[(String, String)]) -> Option<Proc> {
    if !is_claude_exe(exe) || args.iter().any(|a| a.starts_with("--type=")) {
        return None;
    }
    let data_dir = args.iter().enumerate().find_map(|(i, a)| match a.trim_matches('"').strip_prefix("--user-data-dir") {
        Some(v) if v.starts_with('=') => Some(v[1..].trim_matches('"').into()),
        Some("") => args.get(i + 1).map(|v| v.trim_matches('"').into()),
        _ => None,
    });
    let var = |k: &str| env.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| PathBuf::from(v));
    Some(Proc { pid, app: exe.into(), data_dir, config_dir: var("CLAUDE_CONFIG_DIR"), local_dir: var("LOCALAPPDATA"), env_known: !env.is_empty() })
}

/// Keeps main processes only: no helpers, no shell command that merely mentions Claude.
#[cfg(not(windows))]
pub fn parse(ps: &str) -> Vec<Proc> {
    ps.lines().filter_map(parse_line).collect()
}

#[cfg(not(windows))]
fn parse_line(line: &str) -> Option<Proc> {
    let (pid, command) = line.trim_start().split_once(' ')?;
    let (app, args) = command.trim_start().split_once(".app/Contents/MacOS/Claude")?;
    let is_main = app.starts_with('/') && !app.contains("/Contents/") && !app.contains(" /");
    if !is_main || !(args.is_empty() || args.starts_with(' ')) {
        return None;
    }
    let data_dir = args.split_once("--user-data-dir=").map(|(_, v)| v.split(" --").next().unwrap_or(v).trim_end().into());
    Some(Proc { pid: pid.parse().ok()?, app: format!("{app}.app").into(), data_dir, ..Proc::default() })
}

/// Apps opened from the Finder have no locale, and `ps` then garbles accented paths.
#[cfg(not(windows))]
pub fn list() -> Result<Vec<Proc>> {
    let out = std::process::Command::new("/bin/ps").env("LC_ALL", "en_US.UTF-8").args(["-axww", "-o", "pid=,command="]).output()?;
    if !out.status.success() {
        return Err(Error::new("io", "ps"));
    }
    Ok(parse(&String::from_utf8_lossy(&out.stdout)))
}

/// Main Claude processes, with the arguments and variables they run with.
#[cfg(windows)]
pub fn list() -> Result<Vec<Proc>> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System, UpdateKind};
    let mut s = System::new_with_specifics(RefreshKind::nothing()).map_err(|e| Error::new("io", e))?;
    s.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_exe(UpdateKind::Always));
    let pids: Vec<_> = s.processes().iter().filter(|(_, x)| x.exe().is_some_and(is_claude_exe)).map(|(pid, _)| *pid).collect();
    if pids.is_empty() {
        return Ok(vec![]);
    }
    let details = ProcessRefreshKind::nothing().with_exe(UpdateKind::Always).with_cmd(UpdateKind::Always).with_environ(UpdateKind::Always);
    s.refresh_processes_specifics(ProcessesToUpdate::Some(&pids), true, details);
    let text = |v: &[std::ffi::OsString]| v.iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>();
    Ok(pids
        .iter()
        .filter_map(|pid| {
            let x = s.process(*pid)?;
            let env: Vec<(String, String)> = text(x.environ()).iter().filter_map(|kv| kv.split_once('=').map(|(k, v)| (k.into(), v.into()))).collect();
            from_args(pid.as_u32() as i32, x.exe()?, text(x.cmd()).get(1..).unwrap_or_default(), &env)
        })
        .collect())
}

/// The Claude a no-option instance belongs to: on macOS the one in /Applications.
fn is_default_app(x: &Proc, paths: &Paths) -> bool {
    cfg!(windows) || x.app == paths.claude_app
}

pub fn running<'a>(procs: &'a [Proc], p: &Profile, paths: &Paths) -> Option<&'a Proc> {
    let dir = p.desktop_dir.as_ref()?;
    procs.iter().find(|x| match &x.data_dir {
        Some(d) => same(d, dir),
        None => p.is_default() && is_default_app(x, paths),
    })
}

/// Instances that do not run as their profile expects.
/// macOS: our copies opened without their options, on the default profile by mistake.
/// Windows: a profile's data folder without its CLAUDE_CONFIG_DIR (or LOCALAPPDATA for a
/// gateway), as after a restart that dropped the variables. Its Code tab would write elsewhere.
pub fn strays<'a>(procs: &'a [Proc], store: &Store, paths: &Paths) -> Vec<(&'a Proc, String)> {
    let mine = |x: &Proc, p: &Profile| {
        if p.is_default() {
            return false;
        }
        if cfg!(windows) {
            let wrong = |got: &Option<PathBuf>, want: &std::path::Path| got.as_deref().is_none_or(|g| !same(g, want));
            let dir = p.desktop_dir.as_deref();
            x.env_known
                && x.data_dir.as_deref().zip(dir).is_some_and(|(d, want)| same(d, want))
                && (wrong(&x.config_dir, &p.config_dir)
                    || (p.kind == crate::profile::Kind::Gateway && dir.is_some_and(|d| wrong(&x.local_dir, &crate::gateway::local_dir(d)))))
        } else {
            x.data_dir.is_none() && x.app.starts_with(paths.apps(&p.id))
        }
    };
    procs.iter().filter_map(|x| Some((x, store.profiles.iter().find(|p| mine(x, p))?.id.clone()))).collect()
}

/// Other running Claudes, by name: a sign-in link could open in any of them.
pub fn others(procs: &[Proc], store: &Store, id: &str, paths: &Paths) -> Vec<String> {
    let owner = |x: &Proc| store.profiles.iter().find(|p| running(std::slice::from_ref(x), p, paths).is_some());
    let name = |x: &Proc| match owner(x) {
        Some(p) if p.id == id => None,
        Some(p) => Some(p.name.clone()),
        None => Some(x.app.file_name()?.to_string_lossy().into_owned()),
    };
    procs.iter().filter_map(name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testing::*;

    #[test]
    #[cfg(not(windows))]
    fn accented_paths_are_read_without_a_locale() {
        use std::os::unix::process::CommandExt;
        let app = format!("/tmp/{}/Claude Été.app", uuid::Uuid::new_v4());
        let mut child = std::process::Command::new("/bin/sleep").arg0(format!("{app}/Contents/MacOS/Claude")).arg("5").spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let found = list().unwrap().iter().any(|x| x.app == std::path::Path::new(&app));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(found);
    }

    #[test]
    fn other_claudes_are_named() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = Store::load(&p).unwrap();
        let x = profile(&p, "client", "Client");
        s.insert(x.clone()).unwrap();
        let procs = [
            Proc { pid: 1, app: p.claude_app.clone(), ..Proc::default() },
            Proc { pid: 2, app: "/a/Claude Client.app".into(), data_dir: x.desktop_dir, ..Proc::default() },
            Proc { pid: 3, app: "/a/Claude-Gateway.app".into(), data_dir: Some("/z".into()), ..Proc::default() },
        ];
        assert_eq!(others(&procs, &s, "client", &p), ["Claude", "Claude-Gateway.app"]);
        assert_eq!(others(&procs[1..2], &s, "client", &p), [""; 0]);
    }

    #[test]
    #[cfg(windows)]
    fn windows_instances_are_matched_by_folder_and_variables() {
        use crate::profile::Kind;
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let exe = std::path::Path::new(r"C:\Program Files\WindowsApps\Claude_18.35363.2.0_x64__pzs8sxrjxfjjc\app\Claude.exe");
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let e = |v: &[(&str, &str)]| v.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
        let mut s = Store::load(&p).unwrap();
        let mut gw = profile(&p, "gw", "Gw");
        gw.kind = Kind::Gateway;
        let acc = profile(&p, "acc", "Acc");
        s.insert(gw.clone()).unwrap();
        s.insert(acc.clone()).unwrap();
        let (gw_dir, acc_dir) = (gw.desktop_dir.clone().unwrap(), acc.desktop_dir.clone().unwrap());
        let local = crate::gateway::local_dir(&gw_dir);
        let other = d.path().join("other");
        let flag = |dir: &std::path::Path| format!("--user-data-dir={}", dir.display());
        // A relaunch quotes the whole argument, and paths may differ in case.
        let quoted = format!("\"--user-data-dir={}\"", acc_dir.display().to_string().to_uppercase());
        let gw_ok = e(&[("CLAUDE_CONFIG_DIR", gw.config_dir.to_str().unwrap()), ("LocalAppData", local.to_str().unwrap())]);
        let gw_no_local = e(&[("CLAUDE_CONFIG_DIR", gw.config_dir.to_str().unwrap()), ("LOCALAPPDATA", other.to_str().unwrap())]);
        let acc_ok = e(&[("CLAUDE_CONFIG_DIR", acc.config_dir.to_str().unwrap())]);
        let procs: Vec<Proc> = [
            from_args(1, exe, &[], &e(&[("PATH", "x")])),
            from_args(2, exe, &a(&["--type=renderer", &flag(&gw_dir)]), &gw_ok),
            from_args(3, exe, &a(&[&flag(&gw_dir)]), &gw_no_local),
            from_args(4, exe, &a(&[&quoted, "--restarted-by-app"]), &acc_ok),
            from_args(5, std::path::Path::new(r"C:\Users\x\.local\bin\claude.exe"), &[], &[]),
        ]
        .into_iter()
        .flatten()
        .collect();
        assert_eq!(procs.iter().map(|x| x.pid).collect::<Vec<_>>(), [1, 3, 4]);
        let pid = |x: &Profile| running(&procs, x, &p).map(|r| r.pid);
        assert_eq!([pid(s.get("default").unwrap()), pid(&gw), pid(&acc)], [Some(1), Some(3), Some(4)]);
        let stray: Vec<_> = strays(&procs, &s, &p).into_iter().map(|(x, id)| (x.pid, id)).collect();
        assert_eq!(stray, [(3, "gw".to_string())]);
        // Variables that could not be read prove nothing.
        let unknown = [from_args(6, exe, &a(&[&flag(&acc_dir)]), &[]).unwrap()];
        assert!(strays(&unknown, &s, &p).is_empty());
        let missing = [from_args(7, exe, &a(&[&flag(&acc_dir)]), &e(&[("PATH", "x")])).unwrap()];
        assert_eq!(strays(&missing, &s, &p).len(), 1);
    }

    #[test]
    #[cfg(not(windows))]
    fn instances_are_matched_to_their_profile() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let sup = p.app_support.display();
        let ps = format!(
            "    1 {claude}/Contents/MacOS/Claude\n\
             \x20   2 {claude}/Contents/Frameworks/Claude Helper.app/Contents/MacOS/Claude Helper --type=gpu-process --user-data-dir={sup}/Claude\n\
             \x20   3 /Applications/Claude-Gateway-Test.noindex/Claude-Gateway-Test.app/Contents/MacOS/Claude --user-data-dir={sup}/Claude-Gateway-Test --autre\n\
             12345 {entreprise}/Claude Entreprise.app/Contents/MacOS/Claude\n\
             \x20   5 /bin/bash -c open {claude}/Contents/MacOS/Claude --user-data-dir={sup}/Claude-Gateway\n\
             \x20   6 /usr/sbin/cron\n",
            claude = p.claude_app.display(),
            entreprise = p.apps("entreprise").display(),
        );
        let procs = parse(&ps);
        assert_eq!(procs.iter().map(|x| x.pid).collect::<Vec<_>>(), [1, 3, 12345]);

        let mut s = Store::load(&p).unwrap();
        let mut entreprise = profile(&p, "entreprise", "Entreprise");
        entreprise.desktop_dir = Some(p.app_support.join("Claude-Gateway"));
        let mut test = profile(&p, "test", "Test");
        test.desktop_dir = Some(p.app_support.join("Claude-Gateway-Test"));
        let mut terminal_only = profile(&p, "ollama", "Ollama");
        terminal_only.desktop_dir = None;
        for x in [&entreprise, &test, &terminal_only] {
            s.insert(x.clone()).unwrap();
        }

        let pid = |x: &Profile| running(&procs, x, &p).map(|r| r.pid);
        assert_eq!(pid(s.get("default").unwrap()), Some(1));
        assert_eq!(pid(&entreprise), None);
        assert_eq!(pid(&test), Some(3));
        assert_eq!(pid(&terminal_only), None);

        let stray: Vec<_> = strays(&procs, &s, &p).into_iter().map(|(x, id)| (x.pid, id)).collect();
        assert_eq!(stray, [(12345, "entreprise".to_string())]);
    }
}
