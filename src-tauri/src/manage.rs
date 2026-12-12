//! Creates, edits and removes profiles.
use crate::envfile::{GatewayEnv, write_gateway_env};
use crate::error::{Result, err};
use crate::profile::{Color, IconStyle, Kind, Paths, Profile, Store, write_private};
use crate::{gateway, icon, launch, os, procs};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
pub struct NewProfile {
    /// None: derived from the name.
    pub id: Option<String>,
    pub name: String,
    pub kind: Kind,
    pub gateway: Option<GatewayInput>,
    pub color: Color,
    pub badge: Option<Vec<u8>>,
    /// Profile whose Claude Code settings are copied once. None: nothing copied.
    #[serde(default)]
    pub copy_from: Option<String>,
    /// None: ~/.claude-<id>. An existing folder is shared, kept when the profile goes.
    #[serde(default)]
    pub config_dir: Option<String>,
    /// Keeps the claude.ai account's connectors and skills out of this profile.
    #[serde(default)]
    pub isolate: bool,
}

/// What the form asks for a gateway profile. No Debug: the key must not end up in a log.
#[derive(Deserialize)]
pub struct GatewayInput {
    pub base_url: String,
    pub token: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub budget_usd: Option<f64>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Removal {
    pub delete: Vec<PathBuf>,
    pub trash: Vec<PathBuf>,
    pub keep: Vec<PathBuf>,
}

pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        out.push_str(match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => "a",
            'ç' => "c",
            'è' | 'é' | 'ê' | 'ë' => "e",
            'ì' | 'í' | 'î' | 'ï' => "i",
            'ñ' => "n",
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => "o",
            'ù' | 'ú' | 'û' | 'ü' => "u",
            'ÿ' | 'ý' => "y",
            'œ' => "oe",
            'æ' => "ae",
            c if c.is_ascii_alphanumeric() => {
                out.push(c);
                continue;
            }
            _ if out.is_empty() || out.ends_with('-') => continue,
            _ => "-",
        });
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() { "profile".into() } else { out.into() }
}

fn dirs(paths: &Paths, id: &str) -> (PathBuf, PathBuf) {
    paths.profile_dirs(id)
}

/// `~/x` or an absolute path inside the home folder, never the home folder itself.
fn chosen_config(paths: &Paths, dir: &str) -> Result<PathBuf> {
    let dir = dir.trim();
    let path = match dir.strip_prefix("~/").or(dir.strip_prefix("~\\")) {
        Some(rest) => paths.home.join(rest),
        None => PathBuf::from(dir),
    };
    let inside = path.is_absolute() && path.starts_with(&paths.home) && path != paths.home;
    if !inside || path.components().any(|c| c == std::path::Component::ParentDir) {
        return err("bad_config_dir", dir);
    }
    Ok(path)
}

fn free_id(paths: &Paths, store: &Store, name: &str) -> String {
    let base = slug(name);
    let free = |id: &String| {
        let (desktop, config) = dirs(paths, id);
        store.get(id).is_err() && !desktop.exists() && !config.exists()
    };
    std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}-{n}"))).find(free).expect("endless")
}

pub fn create(paths: &Paths, n: NewProfile, exe: &Path) -> Result<String> {
    Store::update(paths, |store| {
        let id = n.id.unwrap_or_else(|| free_id(paths, store, &n.name));
        let (desktop, derived) = dirs(paths, &id);
        let chosen = n.config_dir.as_deref().map(str::trim).filter(|d| !d.is_empty());
        let config = chosen.map(|d| chosen_config(paths, d)).transpose()?.unwrap_or(derived);
        // A folder picked by hand may already hold a sign-in, history or settings: left as it is.
        let shared = chosen.is_some() && config.exists();
        let source = n.copy_from.as_deref().map(|from| store.get(from).map(|x| x.config_dir.clone())).transpose()?;
        let gw = n.gateway.filter(|_| n.kind == Kind::Gateway);
        if n.kind == Kind::Gateway && gw.is_none() {
            return err("gateway_url", "");
        }
        let env_file = paths.gateway_env(&id);
        let p = Profile {
            id: id.clone(),
            name: n.name,
            kind: n.kind,
            env_file: gw.is_some().then(|| env_file.clone()),
            color: n.color,
            icon_style: if n.badge.is_some() { IconStyle::Badge } else { IconStyle::Color },
            desktop_dir: Some(desktop.clone()),
            config_dir: config.clone(),
            imported: shared,
            login_done: false,
            last_dir: None,
            usage: true,
            budget_usd: gw.as_ref().and_then(|g| g.budget_usd).filter(|b| b.is_finite() && *b > 0.),
        };
        store.insert(p.clone())?;
        if let Some(dir) = [&desktop, &config].into_iter().find(|d| d.exists() && !(shared && *d == &config)) {
            return err("dir_exists", dir.display());
        }
        if let Some(g) = gw {
            write_gateway_env(&env_file, &GatewayEnv { base_url: g.base_url.trim().into(), token: g.token.trim().into(), model: g.model })?;
        }
        let finish = || {
            write_icon(paths, &p, n.badge.as_deref())?;
            os::write_launcher(paths, &p, exe)?;
            if let Some(from) = source.as_deref().filter(|_| !shared) {
                copy_settings(from, &config)?;
            }
            if n.isolate { isolate(&config) } else { Ok(()) }
        };
        finish().inspect_err(|_| {
            // Everything below was created a moment ago by this call.
            let _ = fs::remove_file(paths.icon(&id));
            let _ = fs::remove_file(paths.small_icon(&id));
            let _ = os::remove_launcher(paths, &id);
            if !shared {
                let _ = fs::remove_dir_all(&config);
            }
            let _ = fs::remove_file(&env_file);
        })?;
        Ok(id)
    })
}

/// New address and key for a gateway profile, also given to its copy of Claude.
/// A profile still reading a .env of its own moves to the file the app keeps.
pub fn set_gateway(paths: &Paths, id: &str, base_url: &str, token: &str) -> Result<()> {
    let _opening = paths.lock(id)?;
    Store::update(paths, |store| {
        let p = store.get_mut(id)?;
        if p.kind != Kind::Gateway {
            return err("not_gateway", &p.name);
        }
        if procs::running(&procs::list()?, p, paths).is_some() {
            return err("running", &p.name);
        }
        let model = launch::gateway_env(p).ok().flatten().and_then(|e| e.model);
        let env = GatewayEnv { base_url: base_url.trim().into(), token: token.trim().into(), model };
        let file = paths.gateway_env(id);
        write_gateway_env(&file, &env)?;
        p.env_file = Some(file);
        match &p.desktop_dir {
            Some(dir) => gateway::update_key(dir, &env),
            None => Ok(()),
        }
    })
}

/// Without Claude Desktop there is nothing to draw on: the interface shows an initial instead.
pub fn write_icon(paths: &Paths, p: &Profile, badge: Option<&[u8]>) -> Result<()> {
    if !paths.claude_app.exists() {
        return Ok(());
    }
    let badge = badge.map(icon::decode).transpose()?;
    save_icon(paths, &p.id, &icon::compose(&icon::claude_icon(paths)?, p.color, badge.as_ref()))
}

pub fn save_icon(paths: &Paths, id: &str, img: &image::RgbaImage) -> Result<()> {
    fs::create_dir_all(paths.root().join("icons"))?;
    fs::write(paths.small_icon(id), icon::encode(&icon::small(img))?)?;
    Ok(fs::write(paths.icon(id), icon::encode(img)?)?)
}

pub fn rename(paths: &Paths, id: &str, name: &str, exe: &Path) -> Result<()> {
    Store::update(paths, |store| {
        store.check_name(name, id)?;
        let p = store.get_mut(id)?;
        p.name = name.into();
        // The copy itself is renamed at the next launch.
        if p.desktop_dir.is_some() && !p.is_default() { os::write_launcher(paths, p, exe) } else { Ok(()) }
    })
}

pub fn change_icon(paths: &Paths, id: &str, color: Color, badge: Option<&[u8]>, exe: &Path) -> Result<()> {
    Store::update(paths, |store| {
        let p = store.get_mut(id)?;
        p.color = color;
        if p.is_default() {
            return Ok(());
        }
        p.icon_style = if badge.is_some() { IconStyle::Badge } else { IconStyle::Color };
        write_icon(paths, p, badge)?;
        #[cfg(target_os = "macos")]
        if let Some(app) = crate::mac::current_copy(paths, id) {
            crate::mac::apply_icon(paths, id, &app)?;
        }
        if p.desktop_dir.is_some() { os::write_launcher(paths, p, exe) } else { Ok(()) }
    })
}

/// Copies personal settings, never credentials, history or sessions.
pub fn copy_settings(from: &Path, to: &Path) -> Result<()> {
    let Ok(from) = from.canonicalize() else {
        return Ok(());
    };
    launch::create_private_dir(to)?;
    copy_markdown(&from, to, &from.join("CLAUDE.md"), 0)?;
    for dir in ["rules", "skills", "agents", "commands"] {
        if let Ok(top) = from.join(dir).canonicalize() {
            copy_tree(&from, &top, &top, &to.join(dir), &mut vec![])?;
        }
    }
    let settings = fs::read(from.join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if let Some(serde_json::Value::Object(mut v)) = settings {
        v.remove("apiKeyHelper");
        if let Some(env) = v.get_mut("env").and_then(|e| e.as_object_mut()) {
            env.retain(|k, _| !launch::should_drop(k, false));
        }
        write_private(&to.join("settings.json"), serde_json::to_string_pretty(&v).unwrap_or_default().as_bytes())?;
    }
    Ok(())
}

/// Turns off what Claude Code brings from a claude.ai account: its MCP connectors and its
/// skills. The rest of settings.json stays as it is; one that cannot be read is left untouched.
pub fn isolate(config: &Path) -> Result<()> {
    launch::create_private_dir(config)?;
    let file = config.join("settings.json");
    let mut v = match fs::read(&file) {
        Ok(b) => match serde_json::from_slice(&b) {
            Ok(serde_json::Value::Object(v)) => v,
            _ => return err("settings_invalid", file.display()),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::Map::new(),
        Err(e) => return Err(e.into()),
    };
    v.insert("disableClaudeAiConnectors".into(), true.into());
    v.insert("syncClaudeAiSkills".into(), false.into());
    write_private(&file, serde_json::to_string_pretty(&v).unwrap_or_default().as_bytes())
}

/// Follows `@file.md` imports that stay inside `from`.
fn copy_markdown(from: &Path, to: &Path, file: &Path, depth: u8) -> Result<()> {
    let Ok(file) = file.canonicalize() else {
        return Ok(());
    };
    let Ok(relative) = file.strip_prefix(from) else {
        return Ok(());
    };
    let target = to.join(relative);
    if depth > 5 || target.exists() || file.extension().is_none_or(|e| e != "md") {
        return Ok(());
    }
    let text = fs::read_to_string(&file)?;
    fs::create_dir_all(target.parent().unwrap_or(to))?;
    fs::write(&target, &text)?;
    for import in text.split_whitespace().filter_map(|w| w.strip_prefix('@')) {
        copy_markdown(from, to, &file.parent().unwrap_or(from).join(import), depth + 1)?;
    }
    Ok(())
}

/// Copies real files, following links. Skips broken links, loops, and links
/// that lead back to the rest of the Claude folder (credentials, sessions).
fn copy_tree(root: &Path, top: &Path, from: &Path, to: &Path, stack: &mut Vec<PathBuf>) -> Result<()> {
    let Ok(real) = from.canonicalize() else {
        return Ok(());
    };
    if root.starts_with(&real) || (real.starts_with(root) && !real.starts_with(top)) || stack.contains(&real) {
        return Ok(());
    }
    if real.is_file() {
        fs::copy(&real, to)?;
    } else if real.is_dir() {
        fs::create_dir_all(to)?;
        stack.push(real.clone());
        for entry in fs::read_dir(&real)? {
            let entry = entry?;
            copy_tree(root, top, &entry.path(), &to.join(entry.file_name()), stack)?;
        }
        stack.pop();
    }
    Ok(())
}

/// On Windows, the gateway folder is inside the profile's LOCALAPPDATA, which goes as a whole.
fn data_dirs(p: &Profile) -> Vec<PathBuf> {
    let extra = |d: &PathBuf| if cfg!(windows) { gateway::local_dir(d) } else { gateway::dir_3p(d) };
    let desktop = p.desktop_dir.iter().flat_map(|d| [d.clone(), extra(d)]);
    desktop.chain([p.config_dir.clone()]).collect()
}

pub fn plan_removal(paths: &Paths, store: &Store, id: &str, keep_data: bool) -> Result<Removal> {
    let p = store.get(id)?;
    if p.is_default() {
        return err("default_protected", "");
    }
    let data: Vec<_> = data_dirs(p).into_iter().chain([paths.orca_dir(id)]).filter(|d| d.exists()).collect();
    if !keep_data {
        let mut protected: Vec<PathBuf> = store.profiles.iter().filter(|x| x.id != id).flat_map(data_dirs).collect();
        protected.extend(store.profiles.iter().filter_map(|x| x.env_file.clone()));
        protected.push(paths.root());
        // Overlap in either direction: a parent takes the folder along, a child empties part of it.
        let unsafe_dir = |d: &&PathBuf| {
            !d.starts_with(&paths.home) || paths.app_support.starts_with(d) || protected.iter().any(|x| x.starts_with(d) || d.starts_with(x))
        };
        if let Some(d) = data.iter().find(unsafe_dir) {
            return err("dir_protected", d.display());
        }
    }
    let mut delete = vec![paths.apps(id), paths.gateway_env(id)];
    if p.desktop_dir.is_some() {
        delete.push(os::launcher_path(paths, &p.name));
    }
    delete.retain(|d| d.exists());
    let (trash, keep) = if keep_data { (vec![], data) } else { (data, vec![]) };
    Ok(Removal { delete, trash, keep })
}

pub fn remove(paths: &Paths, id: &str, keep_data: bool) -> Result<()> {
    let _opening = paths.lock(id)?;
    Store::update(paths, |store| {
        let plan = plan_removal(paths, store, id, keep_data)?;
        let p = store.get(id)?;
        let open = procs::list()?;
        if procs::running(&open, p, paths).is_some() || open.iter().any(|x| x.app.starts_with(paths.apps(id))) {
            return err("running", &p.name);
        }
        for dir in &plan.trash {
            move_to_trash(dir)?;
        }
        os::remove_launcher(paths, id)?;
        if paths.apps(id).exists() {
            fs::remove_dir_all(paths.apps(id))?;
        }
        let _ = fs::remove_file(paths.icon(id));
        let _ = fs::remove_file(paths.small_icon(id));
        let _ = fs::remove_file(paths.usage(id));
        let _ = fs::remove_file(paths.run().join(format!("{id}.command")));
        let _ = fs::remove_file(paths.gateway_env(id));
        #[cfg(windows)]
        {
            let _ = fs::remove_file(os::ico_path(paths, id));
            // The profile folder that held desktop/ and local/, once both are gone.
            if let Some(root) = p.desktop_dir.as_ref().and_then(|d| d.parent()) {
                let _ = fs::remove_dir(root);
            }
        }
        store.profiles.retain(|x| x.id != id);
        Ok(())
    })
}

#[cfg(windows)]
fn move_to_trash(dir: &Path) -> Result<()> {
    trash::delete(dir).or_else(|_| err("trash_failed", dir.display()))
}

#[cfg(target_os = "macos")]
fn move_to_trash(dir: &Path) -> Result<()> {
    use trash::macos::{DeleteMethod, TrashContextExtMacos};
    let mut t = trash::TrashContext::default();
    // The other method drives the Finder, which needs a permission.
    t.set_delete_method(DeleteMethod::NsFileManager);
    t.delete(dir).or_else(|_| err("trash_failed", dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::DEFAULT;
    use crate::profile::testing::*;
    #[cfg(unix)]
    use serde_json::{Value, json};

    #[cfg(not(windows))]
    const EXE: &str = "/x/claude-profile";
    #[cfg(windows)]
    const EXE: &str = r"C:\x\claude-profile.exe";

    fn new(id: Option<&str>, name: &str) -> NewProfile {
        NewProfile { id: id.map(Into::into), name: name.into(), kind: Kind::Account, gateway: None, color: Color::Violet, badge: None, copy_from: None, config_dir: None, isolate: false }
    }
    #[cfg(unix)]
    fn put(file: PathBuf, text: &str) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("Client Été 1"), "client-ete-1");
        assert_eq!(slug("  R&D / Œuvre!! "), "r-d-oeuvre");
        assert_eq!(slug("日本"), "profile");
    }

    #[test]
    fn create_never_adopts_an_existing_folder() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        fs::create_dir(p.home.join(".claude-secrets")).unwrap();
        assert_eq!(create(&p, new(Some("secrets"), "S"), Path::new(EXE)).unwrap_err().code, "dir_exists");
        assert_eq!(Store::load(&p).unwrap().profiles.len(), 1);
        assert_eq!(create(&p, new(None, "Secrets"), Path::new(EXE)).unwrap(), "secrets-2");
        assert_eq!(create(&p, new(None, "Default"), Path::new(EXE)).unwrap(), "default-2");
    }

    #[test]
    fn a_chosen_folder_is_shared_and_kept() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let shared = p.home.join(".claude-compagnie");
        fs::create_dir_all(&shared).unwrap();
        fs::write(shared.join("settings.json"), "{}").unwrap();
        for bad in ["/etc", "~/../x", "relative", "~/"] {
            let mut n = new(Some("bad"), "Bad");
            n.config_dir = Some(bad.into());
            assert_eq!(create(&p, n, Path::new(EXE)).unwrap_err().code, "bad_config_dir", "{bad}");
        }
        let mut n = new(Some("max"), "Max");
        (n.config_dir, n.copy_from) = (Some(" ~/.claude-compagnie ".into()), Some("default".into()));
        create(&p, n, Path::new(EXE)).unwrap();
        let store = Store::load(&p).unwrap();
        let x = store.get("max").unwrap();
        assert_eq!((&x.config_dir, x.imported), (&shared, true));
        assert_eq!(fs::read_to_string(shared.join("settings.json")).unwrap(), "{}");
        assert_eq!(plan_removal(&p, &store, "max", true).unwrap().keep, std::slice::from_ref(&shared));
        // A new folder is the profile's own.
        let mut n = new(Some("fresh"), "Fresh");
        n.config_dir = Some("~/work/claude".into());
        create(&p, n, Path::new(EXE)).unwrap();
        assert!(!Store::load(&p).unwrap().get("fresh").unwrap().imported);
    }

    #[test]
    fn settings_come_from_the_chosen_profile() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        fs::create_dir_all(p.home.join(".claude")).unwrap();
        fs::write(p.home.join(".claude/CLAUDE.md"), "perso").unwrap();
        create(&p, new(Some("pro"), "Pro"), Path::new(EXE)).unwrap();
        fs::create_dir_all(p.home.join(".claude-pro")).unwrap();
        fs::write(p.home.join(".claude-pro/CLAUDE.md"), "pro").unwrap();
        let mut n = new(Some("pro2"), "Pro 2");
        n.copy_from = Some("pro".into());
        create(&p, n, Path::new(EXE)).unwrap();
        assert_eq!(fs::read_to_string(p.home.join(".claude-pro2/CLAUDE.md")).unwrap(), "pro");
        let mut n = new(Some("x"), "X");
        n.copy_from = Some("nope".into());
        assert_eq!(create(&p, n, Path::new(EXE)).unwrap_err().code, "not_found");
    }

    #[test]
    fn isolation_keeps_the_rest_of_the_settings() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("c");
        isolate(&dir).unwrap();
        let read = || fs::read_to_string(dir.join("settings.json")).unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&read()).unwrap(), serde_json::json!({"disableClaudeAiConnectors": true, "syncClaudeAiSkills": false}));
        fs::write(dir.join("settings.json"), r#"{"theme":"dark","syncClaudeAiSkills":true,"deniedMcpServers":[{"serverName":"claude.ai Gmail"}]}"#).unwrap();
        isolate(&dir).unwrap();
        let v: serde_json::Value = serde_json::from_str(&read()).unwrap();
        assert_eq!(v, serde_json::json!({"theme": "dark", "syncClaudeAiSkills": false, "deniedMcpServers": [{"serverName": "claude.ai Gmail"}], "disableClaudeAiConnectors": true}));
        fs::write(dir.join("settings.json"), "{oops").unwrap();
        assert_eq!(isolate(&dir).unwrap_err().code, "settings_invalid");
        assert_eq!(read(), "{oops");
    }

    #[test]
    fn failed_creation_leaves_nothing() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut n = new(None, "Gw");
        n.kind = Kind::Gateway;
        n.gateway = Some(GatewayInput { base_url: "gw.test".into(), token: "k".into(), model: None, budget_usd: None });
        n.copy_from = Some("default".into());
        assert_eq!(create(&p, n, Path::new(EXE)).unwrap_err().code, "gateway_url");
        assert!(!p.gateway_env("gw").exists());
        fs::create_dir_all(os::launcher_path(&p, "Taken")).unwrap();
        let mut n = new(None, "Taken");
        n.copy_from = Some("default".into());
        assert_eq!(create(&p, n, Path::new(EXE)).unwrap_err().code, "launcher_exists");
        assert_eq!(Store::load(&p).unwrap().profiles.len(), 1);
        assert!(!p.home.join(".claude-gw").exists() && !p.home.join(".claude-taken").exists());
    }

    /// Windows needs a privilege for links.
    #[test]
    #[cfg(unix)]
    fn settings_are_copied_without_secrets() {
        let d = tempfile::tempdir().unwrap();
        let (from, to) = (d.path().join(".claude"), d.path().join("to"));
        put(from.join("CLAUDE.md"), "@RTK.md\nvoir @../secret.md et @.credentials.json\n");
        put(from.join("RTK.md"), "rtk @sub/deep.md");
        put(from.join("sub/deep.md"), "deep @../RTK.md");
        put(d.path().join("secret.md"), "s");
        put(from.join(".credentials.json"), "s");
        put(from.join("history.jsonl"), "s");
        put(from.join("projects/a.jsonl"), "s");
        for x in ["rules/a.md", "agents/b.md", "commands/c.md", "skills/s/SKILL.md"] {
            put(from.join(x), x);
        }
        put(d.path().join("outside/SKILL.md"), "linked");
        std::os::unix::fs::symlink(d.path().join("outside"), from.join("skills/linked")).unwrap();
        std::os::unix::fs::symlink("nowhere", from.join("skills/broken")).unwrap();
        std::os::unix::fs::symlink(&from, from.join("skills/loop")).unwrap();
        std::os::unix::fs::symlink(from.join("skills"), from.join("skills/self")).unwrap();
        put(from.join("settings.json"), &json!({"env": {"ANTHROPIC_API_KEY": "k", "CLAUDE_CODE_OAUTH_TOKEN": "t", "CLAUDE_CODE_USE_BEDROCK": "1", "CLAUDE_CONFIG_DIR": "/x", "FOO": "1"}, "apiKeyHelper": "x", "theme": "dark"}).to_string());

        copy_settings(&from, &to).unwrap();
        for x in ["CLAUDE.md", "RTK.md", "sub/deep.md", "rules/a.md", "agents/b.md", "commands/c.md", "skills/s/SKILL.md", "skills/linked/SKILL.md"] {
            assert!(to.join(x).is_file(), "{x}");
        }
        assert!(!to.join("skills/linked").is_symlink());
        for x in [".credentials.json", "history.jsonl", "projects", "secret.md", "skills/broken", "skills/self", "skills/loop/.credentials.json"] {
            assert!(!to.join(x).exists(), "{x}");
        }
        let v: Value = serde_json::from_slice(&fs::read(to.join("settings.json")).unwrap()).unwrap();
        assert_eq!(v, json!({"env": {"FOO": "1"}, "theme": "dark"}));
    }

    #[test]
    fn removal_protects_important_folders() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = Store::load(&p).unwrap();
        assert_eq!(plan_removal(&p, &s, "default", true).unwrap_err().code, "default_protected");
        let mut other = profile(&p, "other", "Other");
        other.config_dir = p.home.join(".claude-x/nested");
        s.insert(other).unwrap();
        let env_dir = p.home.join(".claude-env");
        for (i, dir) in [p.home.clone(), p.home.join(".claude"), p.app_support.clone(), p.app_support.join("Claude"), p.home.join(".claude-x"), p.home.join(".claude-x/nested/deeper"), "/".into(), d.path().join("outside"), env_dir.clone()].into_iter().enumerate() {
            let id = format!("x{i}");
            let mut x = profile(&p, &id, &id);
            x.config_dir = dir.clone();
            x.env_file = Some(env_dir.join("a.env"));
            s.insert(x).unwrap();
            fs::create_dir_all(&dir).unwrap();
            assert_eq!(plan_removal(&p, &s, &id, false).map(|_| ()).unwrap_err().code, "dir_protected", "{dir:?}");
            s.profiles.pop();
        }
    }

    #[test]
    fn gateway_from_the_form() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut n = new(None, "Entreprise");
        n.kind = Kind::Gateway;
        n.gateway = Some(GatewayInput { base_url: " https://gw.test ".into(), token: "sk-1 ".into(), model: None, budget_usd: Some(300.) });
        let id = create(&p, n, Path::new(EXE)).unwrap();
        let x = Store::load(&p).unwrap().get(&id).unwrap().clone();
        assert_eq!((x.env_file.as_deref(), x.budget_usd), (Some(p.gateway_env(&id).as_path()), Some(300.)));
        assert_eq!(launch::gateway_env(&x).unwrap().unwrap().token, "sk-1");

        // An older profile reading its own .env moves to the app's file and keeps its model.
        let own = p.home.join(".claude-old.env");
        fs::write(&own, "ANTHROPIC_BASE_URL=https://old.test\nANTHROPIC_AUTH_TOKEN=old\nCLAUDE_MODEL=m1\n").unwrap();
        Store::update(&p, |s| {
            s.get_mut(&id)?.env_file = Some(own.clone());
            Ok(())
        })
        .unwrap();
        set_gateway(&p, &id, "https://new.test", "new").unwrap();
        let x = Store::load(&p).unwrap().get(&id).unwrap().clone();
        let env = launch::gateway_env(&x).unwrap().unwrap();
        assert_eq!((env.base_url.as_str(), env.token.as_str(), env.model.as_deref()), ("https://new.test", "new", Some("m1")));
        assert_eq!(fs::read_to_string(&own).unwrap().lines().nth(1), Some("ANTHROPIC_AUTH_TOKEN=old"));
        assert_eq!(set_gateway(&p, &id, "https://new.test", "").unwrap_err().code, "gateway_token");
        assert_eq!(set_gateway(&p, DEFAULT, "https://new.test", "k").unwrap_err().code, "not_gateway");

        remove(&p, &id, false).unwrap();
        assert!(!p.gateway_env(&id).exists() && own.exists());
    }

    #[test]
    fn removal_plan_and_kept_data() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let id = create(&p, new(None, "Client"), Path::new(EXE)).unwrap();
        #[cfg(not(windows))]
        let data = [p.app_support.join("Claude-Profile-client"), p.app_support.join("Claude-Profile-client-3p"), p.home.join(".claude-client"), p.orca_dir("client")];
        #[cfg(windows)]
        let data = [p.home.join(r".claude-profile\client\desktop"), p.home.join(r".claude-profile\client\local"), p.home.join(".claude-client")];
        data.iter().for_each(|x| fs::create_dir_all(x).unwrap());
        fs::create_dir_all(p.apps(&id)).unwrap();
        let s = Store::load(&p).unwrap();
        let r = plan_removal(&p, &s, &id, false).unwrap();
        assert_eq!((r.trash.as_slice(), r.keep.len()), (&data[..], 0));
        let r = plan_removal(&p, &s, &id, true).unwrap();
        assert_eq!((r.keep.as_slice(), r.trash.len()), (&data[..], 0));
        assert!(os::launcher_path(&p, "Client").exists());

        rename(&p, &id, "Client B", Path::new(EXE)).unwrap();
        assert!(os::launcher_path(&p, "Client B").exists() && !os::launcher_path(&p, "Client").exists());

        remove(&p, &id, true).unwrap();
        assert!(data.iter().all(|x| x.exists()));
        assert!(!os::launcher_path(&p, "Client B").exists() && !p.apps(&id).exists());
        assert_eq!(Store::load(&p).unwrap().profiles.len(), 1);
    }
}
