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
}

/// Keeps main processes only: no helpers, no shell command that merely mentions Claude.
pub fn parse(ps: &str) -> Vec<Proc> {
    ps.lines().filter_map(parse_line).collect()
}

fn parse_line(line: &str) -> Option<Proc> {
    let (pid, command) = line.trim_start().split_once(' ')?;
    let (app, args) = command.trim_start().split_once(".app/Contents/MacOS/Claude")?;
    let is_main = app.starts_with('/') && !app.contains("/Contents/") && !app.contains(" /");
    if !is_main || !(args.is_empty() || args.starts_with(' ')) {
        return None;
    }
    let data_dir = args.split_once("--user-data-dir=").map(|(_, v)| v.split(" --").next().unwrap_or(v).trim_end().into());
    Some(Proc { pid: pid.parse().ok()?, app: format!("{app}.app").into(), data_dir })
}

/// Apps opened from the Finder have no locale, and `ps` then garbles accented paths.
pub fn list() -> Result<Vec<Proc>> {
    let out = std::process::Command::new("/bin/ps").env("LC_ALL", "en_US.UTF-8").args(["-axww", "-o", "pid=,command="]).output()?;
    if !out.status.success() {
        return Err(Error::new("io", "ps"));
    }
    Ok(parse(&String::from_utf8_lossy(&out.stdout)))
}

pub fn running<'a>(procs: &'a [Proc], p: &Profile, paths: &Paths) -> Option<&'a Proc> {
    let dir = p.desktop_dir.as_ref()?;
    procs.iter().find(|x| match &x.data_dir {
        Some(d) => d == dir,
        None => p.is_default() && x.app == paths.claude_app,
    })
}

/// Instances that do not run as their profile expects.
/// Our copies opened without their options, on the default profile by mistake.
pub fn strays<'a>(procs: &'a [Proc], store: &Store, paths: &Paths) -> Vec<(&'a Proc, String)> {
    let mine = |x: &Proc, p: &Profile| {
        !p.is_default() && x.data_dir.is_none() && x.app.starts_with(paths.apps(&p.id))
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
            Proc { pid: 2, app: "/a/Claude Client.app".into(), data_dir: x.desktop_dir },
            Proc { pid: 3, app: "/a/Claude-Gateway.app".into(), data_dir: Some("/z".into()) },
        ];
        assert_eq!(others(&procs, &s, "client", &p), ["Claude", "Claude-Gateway.app"]);
        assert_eq!(others(&procs[1..2], &s, "client", &p), [""; 0]);
    }

    #[test]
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
