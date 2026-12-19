//! One Orca per profile, with the profile's main Claude and Codex configurations.
use crate::codex::KEY_VAR;
use crate::error::{Error, Result, err};
use crate::launch::{clean_env, create_private_dir, gateway_env, run_open};
use crate::{icon, mac};
use crate::profile::{Color, Config, DEFAULT, Harness, Paths, Store, write_private};
use serde::Serialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// What Codex does inside a profile's Orca.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CodexState {
    /// The profile has no Codex configuration: Codex would run on ~/.codex.
    Missing,
    /// Orca is not set to start the profile's Codex yet.
    Todo,
    Ready,
}

/// Orca on the profile's main Claude, in an Orca of its own like Claude Desktop.
/// The default profile opens the user's usual Orca. Orca keeps one instance per data folder,
/// so starting it again brings the running one to the front.
pub fn command(paths: &Paths, s: &Store, profile: &str) -> Result<Command> {
    let usual = profile == DEFAULT;
    // Started directly rather than through `open`, so the gateway key stays out of arguments.
    let mut c = Command::new(if usual { "/usr/bin/open".into() } else { program(paths) });
    clean_env(&mut c);
    for (k, _) in std::env::vars_os().filter(|(k, _)| inherited(&k.to_string_lossy(), usual)) {
        c.env_remove(k);
    }
    if usual {
        // -n: every profile runs the same app, so a plain `open` could show another one's Orca instead.
        c.arg("-n").arg(&paths.orca_app);
        return Ok(c);
    }
    c.arg(format!("--user-data-dir={}", paths.orca_dir(profile).display()));
    c.env("CLAUDE_CONFIG_DIR", claude_dir(paths, s, profile));
    if let Some(env) = s.main(profile, Harness::Claude).map(|x| gateway_env(paths, x)).transpose()?.flatten() {
        c.env("ANTHROPIC_BASE_URL", &env.base_url).env("ANTHROPIC_AUTH_TOKEN", &env.token);
        if let Some(model) = &env.model {
            c.env("ANTHROPIC_MODEL", model);
        }
    }
    Ok(c)
}

/// Started from an Orca terminal, its own variables would tie the new Orca to that one.
/// The usual Orca does not get the gateway key of a profile's Codex either.
fn inherited(key: &str, usual: bool) -> bool {
    key.starts_with("ORCA_") || (usual && key == KEY_VAR)
}

fn program(paths: &Paths) -> PathBuf {
    paths.orca_app.join("Contents/MacOS/Orca")
}

/// Without a Claude configuration, a folder of the profile's own rather than ~/.claude.
pub fn claude_dir(paths: &Paths, s: &Store, profile: &str) -> PathBuf {
    s.main(profile, Harness::Claude).map_or_else(|| paths.tools(profile).join("claude"), |c| c.config_dir.clone())
}

/// Opens the profile's Orca, and says what Codex does in it. `Todo`: its command has to be set by hand.
pub fn open(paths: &Paths, profile: &str) -> Result<CodexState> {
    if !paths.orca_app.exists() {
        return err("orca_missing", paths.orca_app.display());
    }
    let s = Store::load(paths)?;
    let hooks = s.profile(profile)?.orca_hooks;
    let mut c = command(paths, &s, profile)?;
    if profile == DEFAULT {
        return run_open(c).map(|_| CodexState::Ready);
    }
    create_private_dir(&claude_dir(paths, &s, profile))?;
    let configured = configure(paths, profile)?;
    let state = match codex_state(paths, &s, profile) {
        // Orca has not read what was just written for its first launch.
        CodexState::Todo if configured => CodexState::Ready,
        state => state,
    };
    if hooks {
        // Orca may have changed them since. Without them, only its status display is missing.
        let _ = copy_hooks(paths, &s, profile);
    }
    use std::os::unix::process::CommandExt;
    // Its own process group: Orca outlives this app and ignores its Ctrl+C.
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    c.spawn().or_else(|e| err("open_failed", e))?;
    Ok(state)
}

/// The profile's own Orca is open. Always false for the default profile, whose Orca is the user's.
pub fn running(paths: &Paths, profile: &str) -> Result<bool> {
    let out = Command::new("/bin/ps").env("LC_ALL", "en_US.UTF-8").args(["-axww", "-o", "pid=,command="]).output()?;
    if !out.status.success() {
        return err("io", "ps");
    }
    Ok(profile != DEFAULT && is_open(&String::from_utf8_lossy(&out.stdout), paths, profile))
}

fn is_open(ps: &str, paths: &Paths, profile: &str) -> bool {
    let main = format!("{} --user-data-dir={}", program(paths).display(), paths.orca_dir(profile).display());
    ps.lines().filter_map(|l| l.trim().split_once(' ')?.1.trim_start().strip_prefix(&main)).any(|rest| rest.is_empty() || rest.starts_with(' '))
}

// ---- Codex inside Orca ----

/// Script Orca starts instead of `codex`: Orca gives Codex a home folder of its own, whatever
/// the environment says, and only this command is left to choose.
pub fn wrapper(paths: &Paths, profile: &str) -> PathBuf {
    paths.tools(profile).join("codex")
}

/// Keeps the script on the profile's main Codex configuration. Without one, no script.
pub fn write_wrapper(paths: &Paths, s: &Store, profile: &str, exe: &Path) -> Result<()> {
    let file = wrapper(paths, profile);
    match s.main(profile, Harness::Codex).filter(|_| profile != DEFAULT) {
        Some(c) => {
            create_private_dir(&paths.tools(profile))?;
            mac::write_script(&file, &format!("#!/bin/sh\nexec {} cli {} -- \"$@\"\n", mac::sh(&exe.to_string_lossy()), c.id))
        }
        None if file.exists() => Ok(fs::remove_file(file)?),
        None => Ok(()),
    }
}

pub fn codex_state(paths: &Paths, s: &Store, profile: &str) -> CodexState {
    if s.main(profile, Harness::Codex).is_none() {
        return CodexState::Missing;
    }
    let command = || read_settings(&database(paths, profile)).map(|r| r.settings["agentCmdOverrides"]["codex"].clone());
    if profile == DEFAULT || command() == Some(json!(wrapper(paths, profile))) { CodexState::Ready } else { CodexState::Todo }
}

/// Settings the profile's Orca needs: the profile's Codex, and no folder approved on the
/// user's behalf, which Orca would write to ~/.codex. None: not the expected shape.
fn patch(paths: &Paths, s: &Store, profile: &str, settings: &mut Value) -> Option<()> {
    let settings = settings.as_object_mut()?;
    settings.insert("agentWorkspaceTrustEnabled".into(), false.into());
    if s.main(profile, Harness::Codex).is_some() {
        let commands = settings.entry("agentCmdOverrides").or_insert_with(|| json!({}));
        commands.as_object_mut()?.insert("codex".into(), json!(wrapper(paths, profile)));
    }
    if own_icon(paths, s, profile, settings) {
        settings.insert("appIcon".into(), "custom".into());
    }
    Some(())
}

// ---- Icon: Orca shows its `app-icon/custom.png` in the Dock and Cmd+Tab while it runs ----

/// The colour of the configuration Orca runs.
pub fn color(s: &Store, profile: &str) -> Option<Color> {
    s.main(profile, Harness::Claude).or_else(|| s.main(profile, Harness::Codex)).map(|c| c.color)
}

fn icon_file(paths: &Paths, profile: &str) -> PathBuf {
    paths.orca_dir(profile).join("app-icon/custom.png")
}

/// Colour and hash of the icon the app wrote: what tells it from one chosen in Orca.
fn icon_mark(paths: &Paths, profile: &str) -> Option<(String, String)> {
    let text = fs::read_to_string(icon_file(paths, profile).with_extension("ai-profile")).ok()?;
    text.split_once(' ').map(|(color, hash)| (color.into(), hash.into()))
}

/// The icon is the app's to set: never over one the user chose in Orca, nor after they went back to Orca's own.
fn own_icon(paths: &Paths, s: &Store, profile: &str, settings: &Map<String, Value>) -> bool {
    let mark = icon_mark(paths, profile);
    let ours = match settings.get("appIcon").and_then(Value::as_str) {
        None | Some("classic") => mark.is_none(),
        Some("custom") => fs::read(icon_file(paths, profile)).map_or(true, |b| mark.is_some_and(|(_, hash)| hash == sha256(b))),
        _ => false,
    };
    ours && color(s, profile).is_some() && icon::orca_source(paths).exists()
}

/// Without this file, Orca shows its usual icon.
fn write_icon(paths: &Paths, s: &Store, profile: &str) -> Result<()> {
    let file = icon_file(paths, profile);
    let Some(color) = color(s, profile) else { return Ok(()) };
    let name = format!("{color:?}").to_lowercase();
    if file.exists() && icon_mark(paths, profile).is_some_and(|(c, _)| c == name) {
        return Ok(());
    }
    let png = icon::encode(&icon::orca(paths, Some(color))?)?;
    create_private_dir(file.parent().unwrap_or(&file))?;
    write_private(&file, &png)?;
    write_private(&file.with_extension("ai-profile"), format!("{name} {}", sha256(&png)).as_bytes())
}

/// The profile's own Orca has been opened before.
pub fn opened(paths: &Paths, profile: &str) -> bool {
    database(paths, profile).exists()
}

/// Sets up the profile's Orca while it is closed. False: open, or its files do not look as
/// expected; nothing is written then. Never the user's usual Orca.
pub fn configure(paths: &Paths, profile: &str) -> Result<bool> {
    if profile == DEFAULT || running(paths, profile)? {
        return Ok(false);
    }
    let s = Store::load(paths)?;
    let db = database(paths, profile);
    let mut icon = false;
    let change = |v: &mut Value| {
        icon = v.as_object().is_some_and(|v| own_icon(paths, &s, profile, v));
        patch(paths, &s, profile, v)
    };
    let done = if db.exists() { update_database(&db, change) } else { seed(paths, profile, change)? };
    if done.is_some() && icon {
        // Only a look: Orca opens without it.
        let _ = write_icon(paths, &s, profile);
    }
    Ok(done.is_some())
}

/// Before its first launch: Orca takes its settings from this file, then keeps its own database.
fn seed(paths: &Paths, profile: &str, change: impl FnOnce(&mut Value) -> Option<()>) -> Result<Option<()>> {
    let file = paths.orca_dir(profile).join("orca-data.json");
    let mut data = match fs::read(&file) {
        Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
        Err(_) => json!({"settings": {}}),
    };
    let Some(()) = data.get_mut("settings").and_then(change) else {
        return Ok(None);
    };
    create_private_dir(&paths.orca_dir(profile))?;
    write_private(&file, data.to_string().as_bytes()).map(Some)
}

/// Data of the Orca a profile opens.
pub fn data_dir(paths: &Paths, profile: &str) -> PathBuf {
    if profile == DEFAULT { paths.app_support.join("orca") } else { paths.orca_dir(profile) }
}

/// The settings a profile's Orca opens with, and their file. Reads only: what `configure`
/// would write first is added to the answer, and `true` says so.
pub fn settings(paths: &Paths, s: &Store, profile: &str) -> Result<(PathBuf, Option<Value>, bool)> {
    let db = database_in(&data_dir(paths, profile));
    let (file, found) = if profile == DEFAULT || db.exists() {
        (db.clone(), read_settings(&db).map(|r| r.settings))
    } else {
        let seed = paths.orca_dir(profile).join("orca-data.json");
        let saved = fs::read(&seed).ok().map(|b| serde_json::from_slice::<Value>(&b).unwrap_or_default());
        (seed, saved.map_or(Some(json!({})), |v| v.get("settings").cloned()))
    };
    let mut new = found.clone();
    let closed = profile != DEFAULT && !running(paths, profile)?;
    if closed && new.as_mut().and_then(|v| patch(paths, s, profile, v)).is_some() && new != found {
        return Ok((file, new, true));
    }
    Ok((file, found, false))
}

// ---- Orca's settings database. Not a public format: every assumption is checked. ----

fn database(paths: &Paths, profile: &str) -> PathBuf {
    database_in(&paths.orca_dir(profile))
}

fn database_in(data_dir: &Path) -> PathBuf {
    data_dir.join("profiles/local-default/profile-state.db")
}

#[derive(PartialEq)]
struct Row {
    settings: Value,
    hash: String,
    revision: i64,
    /// Revision of the whole database, at least that of each row.
    last: i64,
}

fn sha256(text: impl AsRef<[u8]>) -> String {
    Sha256::digest(text).iter().map(|b| format!("{b:02x}")).collect()
}

fn sqlite(db: &std::ffi::OsStr, options: &[&str], sql: &str) -> Option<String> {
    use std::io::Write;
    // Through stdin: settings are nobody else's business, and can be long.
    let mut child = Command::new("/usr/bin/sqlite3")
        .args(["-batch", "-bail", "-init", "/dev/null"])
        .args(options)
        .arg(db)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let sent = child.stdin.take()?.write_all(sql.as_bytes());
    let out = child.wait_with_output().ok()?;
    (sent.is_ok() && out.status.success()).then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn read_settings(db: &Path) -> Option<Row> {
    if !db.exists() {
        return None;
    }
    let sql = "select hex(payload), content_hash, revision, (select value from profile_state_meta where key = 'revision') from profile_state_documents where domain = 'settings' and domain_version = 1;";
    // Orca closed: no -shm file, so read-only fails, and nothing writes: read it as it stands.
    let path = db.to_string_lossy().replace('%', "%25").replace('?', "%3f").replace('#', "%23");
    let line = sqlite(db.as_os_str(), &["-readonly"], sql).or_else(|| sqlite(format!("file:{path}?immutable=1").as_ref(), &[], sql))?;
    let [payload, hash, revision, last] = line.split('|').collect::<Vec<_>>().try_into().ok()?;
    let bytes = (0..payload.len()).step_by(2).map(|i| u8::from_str_radix(payload.get(i..i + 2)?, 16).ok()).collect::<Option<Vec<u8>>>()?;
    let text = String::from_utf8(bytes).ok()?;
    let row = Row { settings: serde_json::from_str(&text).ok()?, hash: hash.into(), revision: revision.parse().ok()?, last: last.parse().ok()? };
    (sha256(&text) == row.hash && row.revision <= row.last).then_some(row)
}

fn update_database(db: &Path, change: impl FnOnce(&mut Value) -> Option<()>) -> Option<()> {
    let old = read_settings(db)?;
    let mut settings = old.settings.clone();
    change(&mut settings)?;
    if settings == old.settings {
        return Some(());
    }
    let text = settings.to_string();
    let hex: String = text.bytes().map(|b| format!("{b:02x}")).collect();
    let (hash, next, now) = (sha256(&text), old.last + 1, chrono::Local::now().timestamp_millis());
    // Only if nothing moved since the reading.
    let sql = format!(
        "begin immediate;
        update profile_state_documents set payload = cast(x'{hex}' as text), revision = {next}, updated_at = {now}, content_hash = '{hash}'
            where domain = 'settings' and content_hash = '{}' and revision = {} and (select value from profile_state_meta where key = 'revision') = '{}';
        update profile_state_meta set value = '{next}' where key = 'revision' and changes() = 1;
        commit;
        pragma wal_checkpoint(truncate);",
        old.hash, old.revision, old.last
    );
    sqlite(db.as_os_str(), &[], &sql)?;
    read_settings(db).filter(|r| r.settings == settings && r.last == next).map(drop)
}

// ---- Codex status in Orca ----

/// Orca follows Codex through hooks it installs in ~/.codex. Copies them to the profile's
/// Codex, or takes them away. Codex asks the user to accept them.
pub fn set_hooks(paths: &Paths, profile: &str, on: bool) -> Result<()> {
    if profile == DEFAULT {
        return err("default_protected", "");
    }
    Store::update(paths, |s| {
        s.profile_mut(profile)?.orca_hooks = on;
        if on {
            return copy_hooks(paths, s, profile);
        }
        s.configs.iter().filter(|c| c.profile == profile && c.harness == Harness::Codex).try_for_each(|c| write_hooks(paths, c, &Map::new()))
    })
}

fn copy_hooks(paths: &Paths, s: &Store, profile: &str) -> Result<()> {
    let mut hooks = fs::read(usual_hooks(paths)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| v["hooks"].as_object().cloned()).unwrap_or_default();
    for groups in hooks.values_mut().filter_map(Value::as_array_mut) {
        groups.retain(is_orca);
    }
    hooks.retain(|_, groups| groups.as_array().is_some_and(|g| !g.is_empty()));
    if hooks.is_empty() {
        return err("orca_hooks_missing", "");
    }
    s.main(profile, Harness::Codex).map_or(Ok(()), |c| write_hooks(paths, c, &hooks))
}

fn usual_hooks(paths: &Paths) -> PathBuf {
    paths.home.join(".codex/hooks.json")
}

fn is_orca(group: &Value) -> bool {
    group["hooks"].as_array().into_iter().flatten().any(|h| h["command"].as_str().is_some_and(|c| c.contains("/.orca/agent-hooks/")))
}

/// Replaces Orca's groups with these and keeps the others.
fn write_hooks(paths: &Paths, c: &Config, orca: &Map<String, Value>) -> Result<()> {
    let file = c.config_dir.join("hooks.json");
    let file = file.canonicalize().unwrap_or(file);
    if usual_hooks(paths).canonicalize().is_ok_and(|usual| usual == file) {
        return Ok(());
    }
    let invalid = || Error::new("codex_config_invalid", file.display());
    let old: Value = match fs::read(&file) {
        Ok(b) => serde_json::from_slice(&b).map_err(|_| invalid())?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e.into()),
    };
    let mut new = old.clone();
    let hooks = new.as_object_mut().ok_or_else(invalid)?.entry("hooks").or_insert_with(|| json!({})).as_object_mut().ok_or_else(invalid)?;
    for groups in hooks.values_mut() {
        groups.as_array_mut().ok_or_else(invalid)?.retain(|g| !is_orca(g));
    }
    for (event, groups) in orca {
        let all = hooks.entry(event).or_insert_with(|| json!([])).as_array_mut().ok_or_else(invalid)?;
        all.extend(groups.as_array().into_iter().flatten().cloned());
    }
    hooks.retain(|_, groups| groups.as_array().is_some_and(|g| !g.is_empty()));
    if new == old || (orca.is_empty() && !file.exists()) {
        return Ok(());
    }
    create_private_dir(&c.config_dir)?;
    write_private(&file, serde_json::to_string_pretty(&new).unwrap_or_default().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testing::*;

    const LAUNCHED: &str = "/Contents/MacOS/Orca";

    fn store(p: &Paths) -> Store {
        let mut s = Store::load(p).unwrap();
        s.insert_profile(profile("compagnie", "Compagnie")).unwrap();
        s
    }
    fn add(p: &Paths, s: &mut Store, harness: Harness, id: &str) {
        let c = Config { profile: "compagnie".into(), harness, config_dir: p.config_dir("compagnie", harness, id), ..config(p, id, id) };
        s.insert(c).unwrap();
        s.save(p).unwrap();
    }
    fn args(c: &Command) -> Vec<String> {
        std::iter::once(c.get_program()).chain(c.get_args()).map(|a| a.to_string_lossy().into_owned()).collect()
    }
    fn set(c: &Command) -> Vec<(String, String)> {
        c.get_envs().filter_map(|(k, v)| Some((k.to_string_lossy().into_owned(), v?.to_string_lossy().into_owned()))).collect()
    }
    fn sql(db: &Path, sql: &str) -> String {
        let out = Command::new("/usr/bin/sqlite3").arg(db).arg(sql).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().trim().into()
    }
    /// A closed Orca: WAL mode, without its side files.
    fn base(p: &Paths, settings: &str) -> PathBuf {
        let db = database(p, "compagnie");
        fs::create_dir_all(db.parent().unwrap()).unwrap();
        let _ = fs::remove_file(&db);
        sql(&db, &format!(
            "pragma journal_mode = wal;
            create table profile_state_meta (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);
            create table profile_state_documents (domain TEXT PRIMARY KEY NOT NULL, payload TEXT NOT NULL, domain_version INTEGER NOT NULL, revision INTEGER NOT NULL, updated_at INTEGER NOT NULL, content_hash TEXT NOT NULL);
            insert into profile_state_meta values ('profile_id', 'local-default'), ('revision', '12');
            insert into profile_state_documents values ('ui', '{{}}', 1, 12, 5, 'x'), ('settings', '{settings}', 1, 4, 5, '{}');
            pragma wal_checkpoint(truncate);", sha256(settings)));
        close(&db);
        db
    }
    fn close(db: &Path) {
        for x in ["-wal", "-shm"] {
            let _ = fs::remove_file(format!("{}{x}", db.display()));
        }
    }

    #[test]
    fn orca_gets_the_main_claude_config() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = store(&p);
        let (orca, data) = (format!("{}{LAUNCHED}", p.orca_app.display()), format!("--user-data-dir={}", p.orca_dir("compagnie").display()));
        assert_eq!(args(&command(&p, &s, DEFAULT).unwrap()), ["/usr/bin/open", "-n", p.orca_app.to_str().unwrap()]);
        assert_eq!(set(&command(&p, &s, DEFAULT).unwrap()), []);

        // Without a Claude configuration: an empty folder, never ~/.claude.
        let c = command(&p, &s, "compagnie").unwrap();
        assert_eq!((args(&c), set(&c)), (vec![orca.clone(), data.clone()], vec![("CLAUDE_CONFIG_DIR".to_string(), p.tools("compagnie").join("claude").display().to_string())]));

        s.profile_mut("compagnie").unwrap().secrets.push(crate::profile::Secret { id: "k".into(), name: "K".into() });
        crate::secrets::write(&p, "compagnie", "k", "SECRET").unwrap();
        for id in ["compagnie", "compagnie-b"] {
            add(&p, &mut s, Harness::Claude, id);
        }
        let x = s.get_mut("compagnie-b").unwrap();
        (x.kind, x.base_url, x.secret, x.model) = (crate::profile::Kind::Gateway, Some("https://gw".into()), Some("k".into()), Some("m1".into()));
        assert_eq!(set(&command(&p, &s, "compagnie").unwrap()), [("CLAUDE_CONFIG_DIR".to_string(), p.home.join(".ai-profile/compagnie/claude").display().to_string())]);
        s.set_main("compagnie-b").unwrap();
        let c = command(&p, &s, "compagnie").unwrap();
        assert_eq!(args(&c), [orca, data]);
        let dir = p.home.join(".ai-profile/compagnie/claude-b");
        let want = [("ANTHROPIC_AUTH_TOKEN", "SECRET"), ("ANTHROPIC_BASE_URL", "https://gw"), ("ANTHROPIC_MODEL", "m1"), ("CLAUDE_CONFIG_DIR", dir.to_str().unwrap())];
        assert_eq!(set(&c), want.map(|(k, v)| (k.to_string(), v.to_string())));
    }

    #[test]
    fn another_profile_s_variables_stay_out() {
        for (key, usual, other) in [("ORCA_USER_DATA_PATH", true, true), (KEY_VAR, true, false), ("PATH", false, false)] {
            assert_eq!((inherited(key, true), inherited(key, false)), (usual, other), "{key}");
        }
    }

    #[test]
    fn wrapper_runs_the_main_codex_config() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = store(&p);
        let exe = d.path().join("l'app test/ai-profile");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        crate::mac::write_script(&exe, "#!/bin/bash\nprintf '%s|' \"$@\"\n").unwrap();
        write_wrapper(&p, &s, "compagnie", &exe).unwrap();
        assert!(!p.tools("compagnie").exists());
        for id in ["compagnie-codex", "compagnie-b"] {
            add(&p, &mut s, Harness::Codex, id);
        }
        let run = || {
            let out = Command::new(wrapper(&p, "compagnie")).args(["-c", "a=b c", "app-server"]).output().unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        write_wrapper(&p, &s, "compagnie", &exe).unwrap();
        assert_eq!(wrapper(&p, "compagnie"), p.home.join(".ai-profile/compagnie/orca/codex"));
        assert_eq!(run(), "cli|compagnie-codex|--|-c|a=b c|app-server|");
        s.set_main("compagnie-b").unwrap();
        write_wrapper(&p, &s, "compagnie", &exe).unwrap();
        assert!(run().starts_with("cli|compagnie-b|"));
        s.configs.retain(|c| c.profile != "compagnie");
        write_wrapper(&p, &s, "compagnie", &exe).unwrap();
        assert!(!wrapper(&p, "compagnie").exists());
        // The default profile's Orca is the user's own: Codex already runs on ~/.codex there.
        write_wrapper(&p, &s, DEFAULT, &exe).unwrap();
        assert!(!p.tools(DEFAULT).exists());
    }

    #[test]
    fn codex_state_reads_orca_settings() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = store(&p);
        assert_eq!(codex_state(&p, &s, "compagnie"), CodexState::Missing);
        add(&p, &mut s, Harness::Codex, "compagnie-codex");
        assert_eq!(codex_state(&p, &s, "compagnie"), CodexState::Todo);
        base(&p, r#"{"agentCmdOverrides":{"codex":"codex2"}}"#);
        assert_eq!(codex_state(&p, &s, "compagnie"), CodexState::Todo);
        base(&p, &format!(r#"{{"agentCmdOverrides":{{"codex":"{}"}}}}"#, wrapper(&p, "compagnie").display()));
        assert_eq!(codex_state(&p, &s, "compagnie"), CodexState::Ready);
        assert_eq!(codex_state(&p, &s, DEFAULT), CodexState::Ready);
    }

    #[test]
    fn configure_seeds_a_new_orca() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = store(&p);
        add(&p, &mut s, Harness::Codex, "compagnie-codex");
        assert!(configure(&p, "compagnie").unwrap());
        let read = || serde_json::from_slice::<Value>(&fs::read(p.orca_dir("compagnie").join("orca-data.json")).unwrap()).unwrap();
        let want = json!({"settings": {"agentCmdOverrides": {"codex": wrapper(&p, "compagnie")}, "agentWorkspaceTrustEnabled": false}});
        assert_eq!(read(), want);
        assert!(configure(&p, "compagnie").unwrap());
        assert_eq!(read(), want);
        fs::write(p.orca_dir("compagnie").join("orca-data.json"), "{oops").unwrap();
        assert!(!configure(&p, "compagnie").unwrap());
    }

    #[test]
    fn configure_updates_a_closed_orca() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = store(&p);
        add(&p, &mut s, Harness::Codex, "compagnie-codex");
        let db = base(&p, r#"{"agentCmdOverrides":{"grok":"g"},"theme":"été","agentWorkspaceTrustEnabled":true}"#);
        assert!(configure(&p, "compagnie").unwrap());
        let payload = sql(&db, "select payload from profile_state_documents where domain = 'settings'");
        assert_eq!(serde_json::from_str::<Value>(&payload).unwrap(), json!({"agentCmdOverrides": {"grok": "g", "codex": wrapper(&p, "compagnie")}, "theme": "été", "agentWorkspaceTrustEnabled": false}));
        assert!(payload.contains("été"));
        let row = "select revision, content_hash, updated_at > 5, (select value from profile_state_meta where key = 'revision') from profile_state_documents where domain = 'settings'";
        assert_eq!(sql(&db, row), format!("13|{}|1|13", sha256(&payload)));
        assert_eq!(sql(&db, "select revision, content_hash from profile_state_documents where domain = 'ui'"), "12|x");
        close(&db);
        assert_eq!(codex_state(&p, &s, "compagnie"), CodexState::Ready);
        let before = fs::read(&db).unwrap();
        assert!(configure(&p, "compagnie").unwrap());
        assert_eq!(fs::read(&db).unwrap(), before);
    }

    #[test]
    fn each_orca_gets_the_icon_of_its_profile_unless_the_user_chose_one() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = store(&p);
        let id = &s.profiles.last().unwrap().id.clone();
        add(&p, &mut s, Harness::Claude, id);
        let logo = d.path().join("logo.png");
        image::RgbaImage::from_pixel(1024, 1024, image::Rgba([0, 0, 0, 255])).save(&logo).unwrap();
        fs::create_dir_all(icon::orca_source(&p).parent().unwrap()).unwrap();
        icon::to_icns(&logo, &icon::orca_source(&p)).unwrap();
        let file = icon_file(&p, id);
        let pixel = || *icon::load(&file).unwrap().get_pixel(500, 500);
        let run = |icon: Option<&str>| {
            let db = base(&p, &icon.map_or(json!({}), |i| json!({"appIcon": i})).to_string());
            // The view announces what the opening does.
            let seen = settings(&p, &Store::load(&p).unwrap(), id).unwrap().1.unwrap();
            assert!(configure(&p, id).unwrap());
            let new = read_settings(&db).unwrap().settings;
            assert_eq!(seen, new);
            new["appIcon"].as_str().unwrap().to_string()
        };
        // Before its first launch.
        assert!(configure(&p, id).unwrap());
        assert!(fs::read_to_string(p.orca_dir(id).join("orca-data.json")).unwrap().contains(r#""appIcon":"custom""#));
        let violet = pixel();
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 2);
        // An Orca already in use, then another colour.
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
        assert_eq!((run(Some("classic")).as_str(), pixel()), ("custom", violet));
        Store::update(&p, |s| { s.get_mut(id)?.color = Color::Green; Ok(()) }).unwrap();
        assert_eq!(run(Some("custom")), "custom");
        assert_ne!(pixel(), violet);
        // Back to Orca's own icon, another of its icons, then an image of the user's.
        assert_eq!([run(Some("classic")), run(Some("blue"))], ["classic", "blue"]);
        fs::write(&file, "mine").unwrap();
        assert_eq!((run(Some("custom")).as_str(), fs::read_to_string(&file).unwrap().as_str()), ("custom", "mine"));
        assert!(!configure(&p, DEFAULT).unwrap() && !p.orca_dir(DEFAULT).exists());
    }

    #[test]
    fn configure_leaves_an_unknown_base_alone() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = store(&p);
        add(&p, &mut s, Harness::Codex, "compagnie-codex");
        for change in [
            "update profile_state_documents set content_hash = 'x' where domain = 'settings'",
            "update profile_state_documents set domain_version = 2 where domain = 'settings'",
            "update profile_state_documents set revision = 13 where domain = 'settings'",
            "alter table profile_state_documents rename column content_hash to h",
            "delete from profile_state_documents where domain = 'settings'",
            "drop table profile_state_meta",
        ] {
            let db = base(&p, "{}");
            sql(&db, &format!("{change}; pragma wal_checkpoint(truncate);"));
            close(&db);
            let before = fs::read(&db).unwrap();
            assert!(!configure(&p, "compagnie").unwrap(), "{change}");
            assert_eq!(fs::read(&db).unwrap(), before, "{change}");
        }
        let db = base(&p, r#"{"agentCmdOverrides":3}"#);
        assert!(!configure(&p, "compagnie").unwrap());
        assert!(!configure(&p, DEFAULT).unwrap() && !p.orca_dir(DEFAULT).exists() && db.exists());
    }

    #[test]
    fn an_open_orca_is_recognised() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let (orca, dir) = (format!("{}{LAUNCHED}", p.orca_app.display()), p.orca_dir("compagnie").display().to_string());
        assert!(is_open(&format!("  12 {orca} --user-data-dir={dir}\n"), &p, "compagnie"));
        assert!(is_open(&format!("12 {orca} --user-data-dir={dir} --relaunched"), &p, "compagnie"));
        for other in [
            format!("12 {orca} --user-data-dir={dir}-2"),
            format!("12 {orca}"),
            // Orca's terminal host outlives it.
            format!("12 {dir}/daemon-host/Orca Agents.app/Contents/MacOS/Orca Agents --x {dir}"),
            format!("12 {}/Contents/Frameworks/Orca Helper.app/Contents/MacOS/Orca Helper --user-data-dir={dir}", p.orca_app.display()),
        ] {
            assert!(!is_open(&other, &p, "compagnie"), "{other}");
        }
    }

    #[test]
    fn only_orca_hooks_are_copied() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = store(&p);
        add(&p, &mut s, Harness::Codex, "compagnie-codex");
        let target = p.home.join(".ai-profile/compagnie/codex/hooks.json");
        fs::create_dir_all(p.home.join(".codex")).unwrap();
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        let group = |command: &str| json!({"hooks": [{"type": "command", "command": command}]});
        let (mine, orca, own) = (group("/me/hook"), group("sh '/h/.orca/agent-hooks/codex.sh'"), group("/compagnie/hook"));
        assert_eq!(set_hooks(&p, "compagnie", true).unwrap_err().code, "orca_hooks_missing");
        assert!(!Store::load(&p).unwrap().profile("compagnie").unwrap().orca_hooks);
        let source = json!({"hooks": {"Stop": [mine, orca], "SessionStart": [orca]}}).to_string();
        fs::write(p.home.join(".codex/hooks.json"), &source).unwrap();
        fs::write(&target, json!({"hooks": {"Stop": [own]}, "x": 1}).to_string()).unwrap();
        let read = || serde_json::from_slice::<Value>(&fs::read(&target).unwrap()).unwrap();
        for _ in 0..2 {
            set_hooks(&p, "compagnie", true).unwrap();
            assert_eq!(read(), json!({"hooks": {"Stop": [own, orca], "SessionStart": [orca]}, "x": 1}));
        }
        assert!(Store::load(&p).unwrap().profile("compagnie").unwrap().orca_hooks);
        set_hooks(&p, "compagnie", false).unwrap();
        assert_eq!(read(), json!({"hooks": {"Stop": [own]}, "x": 1}));
        assert_eq!(set_hooks(&p, DEFAULT, true).unwrap_err().code, "default_protected");
        // A configuration that shares ~/.codex: Orca's hooks are there for the usual Orca.
        Store::update(&p, |s| { s.get_mut("compagnie-codex")?.config_dir = p.home.join(".codex"); Ok(()) }).unwrap();
        set_hooks(&p, "compagnie", false).unwrap();
        assert_eq!(fs::read_to_string(p.home.join(".codex/hooks.json")).unwrap(), source);
    }
}
