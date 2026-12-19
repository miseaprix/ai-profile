//! What a profile's launches use: commands, folders and settings files. Reads only, and
//! takes the commands from the code that runs them. Every text leaves through `Mask`.
use crate::error::{Error, Result};
use crate::mask::Mask;
use crate::profile::{Config, Harness, Kind, Paths, Store};
use crate::{gateway, launch, orca, secrets};
use serde::Serialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

const MANAGED: &str = "/Library/Application Support/ClaudeCode/managed-settings.json";

#[derive(Debug, Serialize)]
pub struct Section {
    /// claude, codex or orca.
    kind: &'static str,
    name: String,
    /// Runs on the user's usual folders.
    usual: bool,
    launches: Vec<Launch>,
    places: Vec<Place>,
    files: Vec<File>,
}

#[derive(Debug, Serialize)]
struct Launch {
    kind: &'static str,
    command: Vec<String>,
    env: Vec<(String, String)>,
    /// Variables of this app that the launch takes away.
    removed: Vec<String>,
    /// Why the launch would fail.
    problem: Option<Error>,
}

#[derive(Debug, Serialize)]
struct Place {
    kind: &'static str,
    path: PathBuf,
    exists: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Ok,
    Missing,
    Unreadable,
    /// Not what it should be: shown as broken, never as it is, since nothing can be masked in it.
    Invalid,
    /// Holds a key: only its presence is told.
    Secret,
    /// Written when the app opens.
    Planned,
}

#[derive(Debug, Serialize)]
struct File {
    path: PathBuf,
    state: State,
    text: String,
    /// The only part shown.
    part: Option<&'static str>,
}

fn place(kind: &'static str, path: &Path) -> Place {
    Place { kind, path: path.into(), exists: path.exists() }
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

/// The command as it would run.
fn launch(kind: &'static str, command: Result<Command>, m: &Mask) -> Launch {
    let c = match command {
        Ok(c) => c,
        Err(e) => return Launch { kind, command: vec![], env: vec![], removed: vec![], problem: Some(e) },
    };
    let text = |s: &std::ffi::OsStr| s.to_string_lossy().into_owned();
    let mut env: Vec<(String, String)> = vec![];
    let mut removed = vec![];
    for (k, v) in c.get_envs() {
        match v {
            Some(v) => env.push((text(k), m.var(&text(k), &text(v)))),
            None => removed.push(text(k)),
        }
    }
    let args: Vec<String> = std::iter::once(c.get_program()).chain(c.get_args()).map(text).collect();
    // `open --env NAME=value`: a variable of the app.
    env.extend(args.windows(2).filter(|w| w[0] == "--env").filter_map(|w| w[1].split_once('=')).map(|(k, v)| (k.into(), m.var(k, v))));
    Launch { kind, command: m.args(&args), env, removed, problem: None }
}

fn file(path: PathBuf, show: impl FnOnce(&str) -> Option<String>) -> File {
    let (state, text) = match std::fs::read(&path) {
        Ok(b) => match std::str::from_utf8(&b).ok().and_then(show) {
            Some(text) => (State::Ok, text),
            None => (State::Invalid, String::new()),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (State::Missing, String::new()),
        Err(_) => (State::Unreadable, String::new()),
    };
    File { path, state, text, part: None }
}

fn json_file(path: PathBuf, m: &Mask) -> File {
    file(path, |t| Some(pretty(&m.value(&serde_json::from_str(t).ok()?))))
}

/// Never opened.
fn secret_file(path: PathBuf) -> File {
    File { state: if path.exists() { State::Secret } else { State::Missing }, path, text: String::new(), part: None }
}

fn toml_value(v: &toml_edit::Value) -> Value {
    use toml_edit::Value as T;
    match v {
        T::String(s) => s.value().as_str().into(),
        T::Integer(n) => (*n.value()).into(),
        T::Float(n) => (*n.value()).into(),
        T::Boolean(b) => (*b.value()).into(),
        T::Datetime(d) => d.value().to_string().into(),
        T::Array(a) => a.iter().map(toml_value).collect(),
        T::InlineTable(t) => Value::Object(t.iter().map(|(k, v)| (k.into(), toml_value(v))).collect()),
    }
}

fn toml_item(i: &toml_edit::Item) -> Value {
    use toml_edit::Item as I;
    match i {
        I::None => Value::Null,
        I::Value(v) => toml_value(v),
        I::Table(t) => Value::Object(t.iter().map(|(k, v)| (k.into(), toml_item(v))).collect()),
        I::ArrayOfTables(a) => a.iter().map(|t| toml_item(&I::Table(t.clone()))).collect(),
    }
}

fn toml_key(k: &str) -> String {
    let bare = !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if bare { k.into() } else { json!(k).to_string() }
}

fn toml_inline(v: &Value) -> String {
    match v {
        Value::Array(a) => format!("[{}]", a.iter().map(toml_inline).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => format!("{{{}}}", o.iter().map(|(k, v)| format!("{} = {}", toml_key(k), toml_inline(v))).collect::<Vec<_>>().join(", ")),
        v => v.to_string(),
    }
}

/// One `a.b = value` per line, which is TOML too. Comments are left out: they can hold a key.
fn toml_lines(prefix: &str, v: &Value, out: &mut String) {
    match v {
        Value::Object(o) if prefix.is_empty() || !o.is_empty() => {
            for (k, v) in o {
                let k = toml_key(k);
                toml_lines(&if prefix.is_empty() { k } else { format!("{prefix}.{k}") }, v, out);
            }
        }
        v => *out += &format!("{prefix} = {}\n", toml_inline(v)),
    }
}

fn toml_file(path: PathBuf, m: &Mask) -> File {
    file(path, |t| {
        let doc: toml_edit::DocumentMut = t.parse().ok()?;
        let mut out = String::new();
        toml_lines("", &m.value(&toml_item(doc.as_item())), &mut out);
        Some(out)
    })
}

/// The key file of a gateway configuration.
fn key_file(paths: &Paths, c: &Config) -> Option<File> {
    Some(secret_file(paths.secret(&c.profile, c.secret.as_deref()?)))
}

fn claude(paths: &Paths, c: &Config, m: &Mask) -> Section {
    let mut launches = vec![];
    let mut places = vec![place("config_dir", &c.config_dir)];
    let mut files = vec![json_file(c.config_dir.join("settings.json"), m)];
    if Path::new(MANAGED).exists() {
        files.push(json_file(MANAGED.into(), m));
    }
    // Claude Code's own file: history, accounts, and the MCP servers, the only part that is a setting.
    let state = if c.is_default() { paths.home.join(".claude.json") } else { c.config_dir.join(".claude.json") };
    files.push(File { part: Some("mcpServers"), ..file(state, |t| Some(pretty(&m.value(&json!({"mcpServers": serde_json::from_str::<Value>(t).ok()?["mcpServers"]}))))) });
    if let Some(dir) = &c.desktop_dir {
        let app = launch::claude_app(paths, c);
        // What `launch::desktop` stops on.
        let command = if !paths.claude_app.exists() { Err(Error::new("claude_missing", paths.claude_app.display())) } else { Ok(launch::desktop_command(c, &app, true)) };
        launches.push(launch("desktop", command, m));
        places.push(place("app", &app));
        let data = if c.kind == Kind::Gateway { gateway::dir_3p(dir) } else { dir.clone() };
        places.push(place("data_dir", &data));
        files.push(json_file(data.join("claude_desktop_config.json"), m));
        if c.kind == Kind::Gateway {
            files.extend(gateway::files(dir).into_iter().map(|f| json_file(f, m)));
            if !gateway::configured(dir).unwrap_or(true)
                && let Ok(Some(env)) = launch::gateway_env(paths, c)
            {
                files.push(File { path: data.join("configLibrary"), state: State::Planned, text: pretty(&m.value(&gateway::settings(&env))), part: None });
            }
        }
    }
    launches.push(launch("claude_code", launch::ready_command(paths, c, &[]), m));
    places.extend(c.last_dir.iter().map(|d| place("last_dir", d)));
    places.push(place("instructions", &c.config_dir.join("CLAUDE.md")));
    files.extend(key_file(paths, c));
    Section { kind: "claude", name: c.name.clone(), usual: c.is_default(), launches, places, files }
}

fn codex(paths: &Paths, c: &Config, m: &Mask) -> Section {
    let mut places = vec![place("config_dir", &c.config_dir)];
    places.extend(c.last_dir.iter().map(|d| place("last_dir", d)));
    places.push(place("instructions", &c.config_dir.join("AGENTS.md")));
    let mut files = vec![toml_file(c.config_dir.join("config.toml"), m), json_file(c.config_dir.join("hooks.json"), m), secret_file(c.config_dir.join("auth.json"))];
    files.extend(key_file(paths, c));
    Section { kind: "codex", name: c.name.clone(), usual: c.is_default(), launches: vec![launch("codex", launch::ready_command(paths, c, &[]), m)], places, files }
}

fn orca(paths: &Paths, s: &Store, id: &str, m: &Mask) -> Result<Section> {
    let usual = id == crate::profile::DEFAULT;
    let mut places = vec![place("app", &paths.orca_app), place("data_dir", &orca::data_dir(paths, id))];
    let (path, found, planned) = orca::settings(paths, s, id)?;
    let state = if planned { State::Planned } else if found.is_some() { State::Ok } else if path.exists() { State::Invalid } else { State::Missing };
    let mut files = vec![File { state, text: found.map(|v| pretty(&m.value(&v))).unwrap_or_default(), path, part: Some("settings") }];
    if !usual {
        places.push(place("orca_claude", &orca::claude_dir(paths, s, id)));
        if s.main(id, Harness::Codex).is_some() {
            files.push(file(orca::wrapper(paths, id), |t| Some(m.text(t))));
        }
        files.extend(s.main(id, Harness::Claude).and_then(|c| key_file(paths, c)));
    }
    Ok(Section { kind: "orca", name: s.profile(id)?.name.clone(), usual, launches: vec![launch("orca", orca::command(paths, s, id), m)], places, files })
}

/// The whole configuration of a profile. Starts, writes and changes nothing.
pub fn view(paths: &Paths, id: &str) -> Result<Vec<Section>> {
    let s = Store::load(paths)?;
    s.profile(id)?;
    let keys = s.profiles.iter().flat_map(|p| p.secrets.iter().filter_map(|x| secrets::read(paths, &p.id, &x.id).ok()));
    let m = Mask::new(keys.map(|k| k.trim().to_string()).collect());
    let of = |h: Harness| s.configs.iter().filter(move |c| c.profile == id && c.harness == h);
    let mut all: Vec<Section> = of(Harness::Claude).map(|c| claude(paths, c, &m)).collect();
    if paths.orca_app.exists() {
        all.push(orca(paths, &s, id, &m)?);
    }
    all.extend(of(Harness::Codex).map(|c| codex(paths, c, &m)));
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testing::*;
    use crate::profile::{DEFAULT, Secret};
    use std::fs;

    const KEY: &str = "known-LEAK";

    // In /tmp: the long names of the usual temporary folder look like keys.
    /// A gateway profile with both harnesses and settings full of keys.
    fn acme(p: &Paths) -> Store {
        let mut s = Store::load(p).unwrap();
        s.insert_profile(profile("acme", "Acme")).unwrap();
        s.profile_mut("acme").unwrap().secrets.push(Secret { id: "k".into(), name: "Acme".into() });
        secrets::write(p, "acme", "k", KEY).unwrap();
        for (id, harness) in [("acme", Harness::Claude), ("acme-codex", Harness::Codex)] {
            let desktop_dir = (harness == Harness::Claude).then(|| p.desktop_dir(id));
            let c = Config { profile: "acme".into(), harness, kind: Kind::Gateway, base_url: Some("https://gw.test".into()), secret: Some("k".into()), model: Some("m1".into()), config_dir: p.config_dir("acme", harness, id), desktop_dir, ..config(p, id, id) };
            fs::create_dir_all(&c.config_dir).unwrap();
            s.insert(c).unwrap();
        }
        s.save(p).unwrap();
        for app in [&p.claude_app, &p.orca_app] {
            fs::create_dir_all(app).unwrap();
        }
        s
    }
    /// Every file below a folder, with its content and time.
    fn tree(dir: &Path) -> Vec<(PathBuf, std::time::SystemTime, Vec<u8>)> {
        let mut all = vec![];
        for e in fs::read_dir(dir).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() { all.extend(tree(&path)) }
            all.push((path.clone(), e.metadata().unwrap().modified().unwrap(), fs::read(&path).unwrap_or_default()));
        }
        all.sort();
        all
    }
    fn section<'a>(all: &'a [Section], kind: &str) -> &'a Section {
        all.iter().find(|x| x.kind == kind).unwrap()
    }
    fn state(s: &Section, end: &str) -> State {
        s.files.iter().find(|f| f.path.ends_with(end)).unwrap_or_else(|| panic!("{end}")).state
    }

    #[test]
    fn everything_is_shown_but_the_keys_and_nothing_is_written() {
        let d = tempfile::tempdir_in("/tmp").unwrap();
        let p = paths(d.path());
        let s = acme(&p);
        let (claude, codex) = (&s.get("acme").unwrap().config_dir, &s.get("acme-codex").unwrap().config_dir);
        fs::write(claude.join("settings.json"), r#"{"model":"opus","env":{"MY_VAR":"LEAK"},"hooks":{"Stop":[{"hooks":[{"command":"curl -H 'Authorization: Bearer LEAK' https://u:LEAK@x.test"}]}]}}"#).unwrap();
        fs::write(claude.join(".claude.json"), r#"{"oauthAccount":{"x":"LEAK"},"history":"LEAK","mcpServers":{"docs":{"headers":{"X":"LEAK"},"url":"https://docs.test/mcp"}}}"#).unwrap();
        fs::write(codex.join("config.toml"), "# LEAK\nmodel = \"m1\"\n[mcp_servers.\"a b\"]\nargs = [\"--token\", \"LEAK\"]\nenv = { A = \"LEAK\" }\n[[x]]\napi_key = \"LEAK\"\n").unwrap();
        fs::write(codex.join("auth.json"), r#"{"tokens":"LEAK"}"#).unwrap();
        let before = tree(d.path());
        let all = view(&p, "acme").unwrap();
        assert_eq!(tree(d.path()), before);

        let text = serde_json::to_string(&all).unwrap();
        assert!(!text.contains("LEAK"), "{text}");
        let [c, o, x] = ["claude", "orca", "codex"].map(|k| section(&all, k));
        // The same commands as the launches, key aside.
        assert_eq!(c.launches[0].command, ["/usr/bin/open".into(), "-n".into(), "--env".into(), format!("CLAUDE_CONFIG_DIR={}", claude.display()), p.apps("acme").join("Claude acme.app").display().to_string(), "--args".into(), format!("--user-data-dir={}", p.desktop_dir("acme").display())]);
        assert_eq!(c.launches[0].env, [("CLAUDE_CONFIG_DIR".to_string(), claude.display().to_string())]);
        assert_eq!(c.launches[1].command, ["claude", "--model", "m1"]);
        for (l, key) in [(&c.launches[1], "ANTHROPIC_AUTH_TOKEN"), (&o.launches[0], "ANTHROPIC_AUTH_TOKEN"), (&x.launches[0], "AI_PROFILE_API_KEY")] {
            assert!(l.env.contains(&(key.into(), crate::mask::HIDDEN.into())), "{:?}", l.env);
        }
        assert!(o.launches[0].env.contains(&("ANTHROPIC_BASE_URL".into(), "https://gw.test".into())));
        assert!(text.contains("docs.test/mcp") && text.contains("Authorization: Bearer"));
        assert!(x.files[0].text.starts_with("model = \"m1\"\nmcp_servers.\"a b\".args = "), "{}", x.files[0].text);
        assert!(x.files[0].text.parse::<toml_edit::DocumentMut>().is_ok());
        assert_eq!([state(x, "auth.json"), state(c, "k.key"), state(c, "configLibrary"), state(c, "_meta.json"), state(x, "hooks.json"), state(o, "orca-data.json")], [State::Secret, State::Secret, State::Planned, State::Missing, State::Missing, State::Planned]);
        assert!(o.files[0].text.contains("agentCmdOverrides"));
    }

    #[test]
    fn broken_files_and_missing_keys_do_not_stop_the_view() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir_in("/tmp").unwrap();
        let p = paths(d.path());
        let s = acme(&p);
        let (claude, codex) = (&s.get("acme").unwrap().config_dir, &s.get("acme-codex").unwrap().config_dir);
        fs::write(claude.join("settings.json"), "{\"apiKey\": \"LEAK\"").unwrap();
        fs::write(claude.join(".claude.json"), [0xff, 0xfe]).unwrap();
        fs::write(codex.join("config.toml"), "[oops LEAK").unwrap();
        fs::write(codex.join("hooks.json"), "{}").unwrap();
        fs::set_permissions(codex.join("hooks.json"), fs::Permissions::from_mode(0o000)).unwrap();
        fs::create_dir_all(p.orca_dir("acme")).unwrap();
        fs::write(p.orca_dir("acme").join("orca-data.json"), "LEAK").unwrap();
        fs::create_dir_all(gateway::dir_3p(&p.desktop_dir("acme")).join("configLibrary")).unwrap();
        fs::write(gateway::dir_3p(&p.desktop_dir("acme")).join("configLibrary/_meta.json"), "{LEAK").unwrap();
        fs::remove_file(p.secret("acme", "k")).unwrap();
        fs::remove_dir_all(&p.claude_app).unwrap();
        let all = view(&p, "acme").unwrap();
        assert!(!serde_json::to_string(&all).unwrap().contains("LEAK"));
        let [c, o, x] = ["claude", "orca", "codex"].map(|k| section(&all, k));
        assert_eq!([state(c, "settings.json"), state(c, ".claude.json"), state(c, "_meta.json"), state(x, "config.toml"), state(x, "hooks.json"), state(o, "orca-data.json"), state(c, "k.key")], [State::Invalid, State::Invalid, State::Invalid, State::Invalid, State::Unreadable, State::Invalid, State::Missing]);
        assert_eq!([&c.launches[0], &c.launches[1], &o.launches[0], &x.launches[0]].map(|l| l.problem.as_ref().unwrap().code), ["claude_missing", "secret_missing", "secret_missing", "secret_missing"]);
        assert_eq!(view(&p, "nope").unwrap_err().code, "not_found");
    }

    #[test]
    fn the_default_profile_shows_the_usual_folders() {
        let d = tempfile::tempdir_in("/tmp").unwrap();
        let p = paths(d.path());
        for app in [&p.claude_app, &p.orca_app] {
            fs::create_dir_all(app).unwrap();
        }
        let all = view(&p, DEFAULT).unwrap();
        let [c, o] = ["claude", "orca"].map(|k| section(&all, k));
        assert_eq!(c.launches[0].command, ["/usr/bin/open".into(), "-n".into(), p.claude_app.display().to_string()]);
        assert_eq!(o.launches[0].command, ["/usr/bin/open".into(), "-n".into(), p.orca_app.display().to_string()]);
        assert!(all.iter().all(|s| s.usual) && c.launches[0].env.is_empty() && c.files.iter().any(|f| f.path == p.home.join(".claude.json")));
        assert_eq!((o.files[0].state, o.places[1].path.clone()), (State::Missing, p.app_support.join("orca")));
        assert!(!p.root().exists());
    }
}
