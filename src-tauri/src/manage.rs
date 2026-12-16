//! Creates, edits and removes profiles and their configurations.
use crate::envfile::{GatewayEnv, check_url, plain};
use crate::error::{Result, err};
use crate::profile::{Color, Config, DEFAULT, Harness, IconStyle, Kind, Paths, Profile, Secret, Store, write_private};
use crate::{codex, fetch, gateway, icon, launch, mac, orca, procs, secrets};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
pub struct NewConfig {
    /// None: derived from the profile and the name.
    pub id: Option<String>,
    pub profile: String,
    pub harness: Harness,
    pub name: String,
    /// None: the user's own account, signed in from the harness.
    pub gateway: Option<NewGateway>,
    pub color: Color,
    pub badge: Option<Vec<u8>>,
    /// Claude configuration whose settings are copied once. None: nothing copied.
    #[serde(default)]
    pub copy_from: Option<String>,
    /// None: the usual folder for this id. An existing folder is shared, kept when the configuration goes.
    #[serde(default)]
    pub config_dir: Option<String>,
    /// Keeps the claude.ai account's connectors and skills out of this configuration.
    #[serde(default)]
    pub isolate: bool,
}

#[derive(Deserialize)]
pub struct NewGateway {
    pub base_url: String,
    pub secret: SecretChoice,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub budget_usd: Option<f64>,
}

/// No Debug: the key must not end up in a log.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SecretChoice {
    /// Id of a key the profile already has.
    Existing(String),
    New { name: String, key: String },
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

/// `base`, or the first free `base-2`, `base-3`…
fn free(base: String, taken: impl Fn(&str) -> bool) -> String {
    std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}-{n}"))).find(|id| !taken(id)).expect("endless")
}

/// `compagnie` for a profile's first Claude, `compagnie-codex` for its first Codex, then `compagnie-<name>`.
fn free_id(paths: &Paths, store: &Store, n: &NewConfig) -> String {
    let folder_taken = |dir: PathBuf| dir.exists() || store.configs.iter().any(|c| c.config_dir == dir);
    let taken = |id: &str| store.get(id).is_ok() || paths.desktop_dir(id).exists() || folder_taken(paths.config_dir(&n.profile, n.harness, id));
    let base = match (store.configs.iter().any(|c| c.profile == n.profile && c.harness == n.harness), n.harness) {
        (false, Harness::Claude) => n.profile.clone(),
        (false, Harness::Codex) => format!("{}-codex", n.profile),
        _ => format!("{}-{}", n.profile, slug(&n.name)),
    };
    free(base, taken)
}

pub fn create_profile(paths: &Paths, name: &str) -> Result<String> {
    Store::update(paths, |store| {
        let taken = |id: &str| store.profile(id).is_ok() || paths.orca_dir(id).exists() || paths.profile_dir(id).exists();
        let id = free(slug(name), taken);
        store.insert_profile(Profile { id: id.clone(), name: name.into(), secrets: vec![], orca_hooks: false })?;
        Ok(id)
    })
}

pub fn rename_profile(paths: &Paths, id: &str, name: &str) -> Result<()> {
    Store::update(paths, |store| {
        store.check_profile_name(name, id)?;
        store.profile_mut(id)?.name = name.into();
        Ok(())
    })
}

/// Checked first: these go to curl as settings, where a quote or a line break would be a new one.
fn gateway_env(base_url: &str, token: &str) -> Result<GatewayEnv> {
    let (base_url, token) = (base_url.trim(), token.trim());
    check_url(base_url)?;
    if plain(token) { Ok(GatewayEnv { base_url: base_url.into(), token: token.into(), model: None }) } else { err("gateway_token", "") }
}

/// A gateway that is not a configuration yet.
pub fn gateway_to_try(paths: &Paths, profile: &str, base_url: &str, secret: &SecretChoice) -> Result<GatewayEnv> {
    let store = Store::load(paths)?;
    let token = match secret {
        SecretChoice::Existing(id) if store.profile(profile)?.secrets.iter().any(|x| x.id == *id) => secrets::read(paths, profile, id)?,
        SecretChoice::Existing(id) => return err("secret_missing", id),
        SecretChoice::New { key, .. } => key.clone(),
    };
    gateway_env(base_url, &token)
}

/// Tells Codex about its gateway. The provider carries the name of the key.
fn write_provider(store: &Store, c: &Config) -> Result<()> {
    let (Harness::Codex, Some(url), Some(secret)) = (c.harness, &c.base_url, &c.secret) else {
        return Ok(());
    };
    let name = store.profile(&c.profile)?.secrets.iter().find(|x| x.id == *secret).map_or(secret.as_str(), |x| &x.name);
    codex::set_provider(&c.config_dir, name, url, c.model.as_deref())
}

fn model_name(model: Option<&str>) -> Option<String> {
    model.map(str::trim).filter(|m| !m.is_empty()).map(Into::into)
}

/// The key a new gateway uses, stored first when the profile does not have it.
fn choose_secret(paths: &Paths, store: &mut Store, profile: &str, choice: SecretChoice) -> Result<String> {
    let p = store.profile_mut(profile)?;
    match choice {
        SecretChoice::Existing(id) if p.secrets.iter().any(|x| x.id == id) => Ok(id),
        SecretChoice::Existing(id) => err("secret_missing", id),
        SecretChoice::New { name, key } => {
            let same = |x: &&Secret| secrets::read(paths, profile, &x.id).is_ok_and(|k| k == key.trim());
            if let Some(known) = p.secrets.iter().find(same) {
                return Ok(known.id.clone());
            }
            let name = name.trim();
            let id = free(slug(name), |id| p.secrets.iter().any(|x| x.id == id));
            secrets::write(paths, profile, &id, &key)?;
            p.secrets.push(Secret { id: id.clone(), name: if name.is_empty() { id.clone() } else { name.into() } });
            Ok(id)
        }
    }
}

pub fn create(paths: &Paths, mut n: NewConfig, exe: &Path) -> Result<String> {
    let claude = n.harness == Harness::Claude;
    if let Some(g) = n.gateway.as_ref().filter(|_| !claude) {
        // Asked before anything is written: Codex needs the Responses API.
        fetch::check_responses(&gateway_to_try(paths, &n.profile, &g.base_url, &g.secret)?)?;
    }
    Store::update(paths, |store| {
        store.profile(&n.profile)?;
        let id = n.id.take().unwrap_or_else(|| free_id(paths, store, &n));
        let desktop = paths.desktop_dir(&id);
        let chosen = n.config_dir.as_deref().map(str::trim).filter(|d| !d.is_empty());
        let config = chosen.map(|d| chosen_config(paths, d)).transpose()?.unwrap_or_else(|| paths.config_dir(&n.profile, n.harness, &id));
        // A folder picked by hand may already hold a sign-in, history or settings: left as it is.
        let shared = chosen.is_some() && config.exists();
        let isolated = n.isolate && claude;
        // A folder another configuration uses can be shared, not changed from here.
        let real = |d: &Path| d.canonicalize().unwrap_or(d.into());
        if (isolated || (!claude && n.gateway.is_some())) && store.configs.iter().any(|c| real(&c.config_dir) == real(&config)) {
            return err("dir_protected", config.display());
        }
        let source = n.copy_from.as_deref().filter(|_| claude).map(|from| store.get(from).map(|x| x.config_dir.clone())).transpose()?;
        let mut c = Config {
            id: id.clone(),
            profile: n.profile.clone(),
            harness: n.harness,
            main: false,
            name: n.name,
            kind: if n.gateway.is_some() { Kind::Gateway } else { Kind::Account },
            base_url: None,
            secret: None,
            model: None,
            color: n.color,
            icon_style: if n.badge.is_some() { IconStyle::Badge } else { IconStyle::Color },
            desktop_dir: claude.then(|| desktop.clone()),
            config_dir: config.clone(),
            imported: shared,
            login_done: false,
            last_dir: None,
            // What is left of a Codex account is not read.
            usage: claude || n.gateway.is_some(),
            budget_usd: None,
        };
        // On a copy: refuses a bad id or name before anything is written.
        store.clone().insert(c.clone())?;
        if let Some(dir) = [&desktop, &config].into_iter().find(|d| d.exists() && !(shared && *d == &config)) {
            return err("dir_exists", dir.display());
        }
        // Not created yet, but another configuration's all the same.
        if chosen.is_none() && store.configs.iter().any(|x| x.config_dir == config) {
            return err("dir_exists", config.display());
        }
        let mut new_key = None;
        if let Some(g) = n.gateway {
            let url = g.base_url.trim().to_string();
            check_url(&url)?;
            let known = store.profile(&n.profile)?.secrets.len();
            let secret = choose_secret(paths, store, &n.profile, g.secret)?;
            new_key = (store.profile(&n.profile)?.secrets.len() > known).then(|| paths.secret(&n.profile, &secret));
            (c.base_url, c.secret, c.model) = (Some(url), Some(secret), model_name(g.model.as_deref()));
            c.budget_usd = g.budget_usd.filter(|b| b.is_finite() && *b > 0.);
        }
        let finish = |store: &mut Store| {
            store.insert(c.clone())?;
            if !claude {
                write_provider(store, &c)?;
                return orca::write_wrapper(paths, store, &c.profile, exe);
            }
            write_icon(paths, &c, n.badge.as_deref())?;
            mac::write_launcher(paths, &c, exe)?;
            if let Some(from) = source.as_deref().filter(|_| !shared) {
                copy_settings(from, &config)?;
            }
            if isolated { isolate(&config) } else { Ok(()) }
        };
        finish(store).inspect_err(|_| {
            // Everything below was created a moment ago by this call.
            let _ = fs::remove_file(paths.icon(&id));
            let _ = fs::remove_file(paths.small_icon(&id));
            let _ = mac::remove_launcher(paths, &id);
            if !shared {
                let _ = fs::remove_dir_all(&config);
            }
            if let Some(key) = new_key {
                let _ = fs::remove_file(key);
            }
        })?;
        Ok(id)
    })
}

/// New address or model of a configuration that uses a gateway. `model: None`: the harness decides.
pub fn set_connection(paths: &Paths, id: &str, base_url: &str, model: Option<&str>) -> Result<()> {
    let url = base_url.trim();
    check_url(url)?;
    let store = Store::load(paths)?;
    let c = store.get(id)?;
    let Some(env) = launch::gateway_env(paths, c)? else {
        return err("not_gateway", &c.name);
    };
    if c.harness == Harness::Codex {
        fetch::check_responses(&gateway_env(url, &env.token)?)?;
    }
    Store::update(paths, |store| {
        let c = store.get_mut(id)?;
        if procs::running(&procs::list()?, c, paths).is_some() {
            return err("running", &c.name);
        }
        (c.base_url, c.model) = (Some(url.into()), model_name(model));
        let c = store.get(id)?;
        write_provider(store, c)?;
        update_desktop(paths, c)
    })
}

/// New key, also given to every copy of Claude Desktop that uses it.
pub fn set_secret(paths: &Paths, profile: &str, secret: &str, key: &str) -> Result<()> {
    Store::update(paths, |store| {
        if !store.profile(profile)?.secrets.iter().any(|x| x.id == secret) {
            return err("secret_missing", secret);
        }
        let users: Vec<&Config> = store.configs.iter().filter(|c| c.profile == profile && c.secret.as_deref() == Some(secret)).collect();
        let open = procs::list()?;
        if let Some(c) = users.iter().find(|c| procs::running(&open, c, paths).is_some()) {
            return err("running", &c.name);
        }
        secrets::write(paths, profile, secret, key)?;
        for c in users {
            update_desktop(paths, c)?;
        }
        Ok(())
    })
}

/// Gives Claude Desktop the configuration's current address and key.
fn update_desktop(paths: &Paths, c: &Config) -> Result<()> {
    match (&c.desktop_dir, launch::gateway_env(paths, c)?) {
        (Some(dir), Some(env)) => gateway::update_key(dir, &env),
        _ => Ok(()),
    }
}

/// Without Claude Desktop there is nothing to draw on: the interface shows an initial instead.
pub fn write_icon(paths: &Paths, p: &Config, badge: Option<&[u8]>) -> Result<()> {
    if !paths.claude_app.exists() || p.harness != Harness::Claude {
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
        if p.desktop_dir.is_some() && !p.is_default() { mac::write_launcher(paths, p, exe) } else { Ok(()) }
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
        if let Some(app) = crate::mac::current_copy(paths, id) {
            crate::mac::apply_icon(paths, id, &app)?;
        }
        if p.desktop_dir.is_some() { mac::write_launcher(paths, p, exe) } else { Ok(()) }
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

fn data_dirs(p: &Config) -> Vec<PathBuf> {
    let desktop = p.desktop_dir.iter().flat_map(|d| [d.clone(), gateway::dir_3p(d)]);
    desktop.chain([p.config_dir.clone()]).collect()
}

pub fn plan_removal(paths: &Paths, store: &Store, id: &str, keep_data: bool) -> Result<Removal> {
    let p = store.get(id)?;
    if p.is_default() {
        return err("default_protected", "");
    }
    plan(paths, store, &[p], data_dirs(p), keep_data || p.imported)
}

/// The profile with its configurations, its keys and its Orca. The folders of an imported
/// configuration are kept in any case: claude-profile can still use them.
pub fn plan_profile_removal(paths: &Paths, store: &Store, id: &str, keep_data: bool) -> Result<Removal> {
    store.profile(id)?;
    if id == DEFAULT {
        return err("default_protected", "");
    }
    let going: Vec<&Config> = store.configs.iter().filter(|c| c.profile == id).collect();
    let mut foreign: Vec<PathBuf> = going.iter().filter(|c| c.imported).flat_map(|c| data_dirs(c)).collect();
    let mut data: Vec<PathBuf> = going.iter().flat_map(|c| data_dirs(c)).filter(|d| !foreign.contains(d)).collect();
    data.push(paths.tools(id));
    // claude-profile names Orca's data after its own profile, whose id an import keeps.
    let shared = going.iter().any(|c| c.imported && c.id == id);
    if shared { &mut foreign } else { &mut data }.push(paths.orca_dir(id));
    let mut removal = plan(paths, store, &going, data, keep_data)?;
    foreign.retain(|d| d.exists());
    foreign.sort();
    foreign.dedup();
    removal.keep.extend(foreign);
    removal.delete.extend(Some(paths.root().join("secrets").join(id)).filter(|d| d.exists()));
    Ok(removal)
}

fn plan(paths: &Paths, store: &Store, going: &[&Config], mut data: Vec<PathBuf>, keep_data: bool) -> Result<Removal> {
    data.retain(|d| d.exists());
    data.sort();
    // Sorted, a folder comes before what it holds, which goes along with it.
    data.dedup_by(|d, parent| d.starts_with(parent));
    if !keep_data {
        let stays = |c: &&Config| !going.iter().any(|g| g.id == c.id);
        let mut protected: Vec<PathBuf> = store.configs.iter().filter(stays).flat_map(data_dirs).collect();
        protected.push(paths.root());
        // Overlap in either direction: a parent takes the folder along, a child empties part of it.
        let unsafe_dir = |d: &&PathBuf| {
            !d.starts_with(&paths.home) || paths.app_support.starts_with(d) || protected.iter().any(|x| x.starts_with(d) || d.starts_with(x))
        };
        if let Some(d) = data.iter().find(unsafe_dir) {
            return err("dir_protected", d.display());
        }
    }
    let apps = going.iter().map(|c| paths.apps(&c.id));
    let launchers = going.iter().flat_map(|c| mac::launchers(paths, &c.id));
    let delete = apps.chain(launchers).filter(|d| d.exists()).collect();
    let (trash, keep) = if keep_data { (vec![], data) } else { (data, vec![]) };
    Ok(Removal { delete, trash, keep })
}

pub fn remove(paths: &Paths, id: &str, keep_data: bool, exe: &Path) -> Result<()> {
    let _opening = paths.lock(id)?;
    Store::update(paths, |store| {
        let plan = plan_removal(paths, store, id, keep_data)?;
        let p = store.get(id)?;
        let profile = p.profile.clone();
        if p.main {
            orca_is_closed(paths, store, &profile)?;
        }
        remove_configs(paths, store, &[id.into()], &plan)?;
        orca::write_wrapper(paths, store, &profile, exe)
    })
}

pub fn remove_profile(paths: &Paths, id: &str, keep_data: bool, exe: &Path) -> Result<()> {
    let ids = |s: &Store| s.configs.iter().filter(|c| c.profile == id).map(|c| c.id.clone()).collect::<Vec<_>>();
    let _opening = ids(&Store::load(paths)?).iter().map(|x| paths.lock(x)).collect::<Result<Vec<_>>>()?;
    Store::update(paths, |store| {
        let plan = plan_profile_removal(paths, store, id, keep_data)?;
        orca_is_closed(paths, store, id)?;
        let ids = ids(store);
        remove_configs(paths, store, &ids, &plan)?;
        orca::write_wrapper(paths, store, id, exe)?;
        let keys = paths.root().join("secrets").join(id);
        if keys.exists() {
            fs::remove_dir_all(keys)?;
        }
        // Only when empty: it can hold kept data.
        let _ = fs::remove_dir(paths.profile_dir(id));
        store.profiles.retain(|p| p.id != id);
        Ok(())
    })
}

fn orca_is_closed(paths: &Paths, store: &Store, profile: &str) -> Result<()> {
    if orca::running(paths, profile)? { err("running", format!("Orca {}", store.profile(profile)?.name)) } else { Ok(()) }
}

/// The configuration the profile's Orca uses for its harness. An open Orca keeps its Claude
/// until it is started again; Codex follows at its next launch.
pub fn set_main(paths: &Paths, id: &str, exe: &Path) -> Result<()> {
    Store::update(paths, |store| {
        store.set_main(id)?;
        let profile = store.get(id)?.profile.clone();
        orca::write_wrapper(paths, store, &profile, exe)
    })
}

fn remove_configs(paths: &Paths, store: &mut Store, ids: &[String], plan: &Removal) -> Result<()> {
    let open = procs::list()?;
    for id in ids {
        let p = store.get(id)?;
        if procs::running(&open, p, paths).is_some() || open.iter().any(|x| x.app.starts_with(paths.apps(id))) {
            return err("running", &p.name);
        }
    }
    for dir in &plan.trash {
        move_to_trash(dir)?;
    }
    for id in ids {
        mac::remove_launcher(paths, id)?;
        if paths.apps(id).exists() {
            fs::remove_dir_all(paths.apps(id))?;
        }
        let _ = fs::remove_file(paths.icon(id));
        let _ = fs::remove_file(paths.small_icon(id));
        let _ = fs::remove_file(paths.usage(id));
        let _ = fs::remove_file(paths.run().join(format!("{id}.command")));
        let gone = store.get(id)?.clone();
        store.configs.retain(|x| x.id != *id);
        let next = store.configs.iter().find(|c| c.profile == gone.profile && c.harness == gone.harness).map(|c| c.id.clone());
        if let Some(next) = next.filter(|_| gone.main) {
            store.set_main(&next)?;
        }
    }
    Ok(())
}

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
    use crate::profile::testing::*;
    use serde_json::{Value, json};

    const EXE: &str = "/x/ai-profile";

    fn new(id: Option<&str>, name: &str) -> NewConfig {
        NewConfig { id: id.map(Into::into), profile: DEFAULT.into(), harness: Harness::Claude, name: name.into(), gateway: None, color: Color::Violet, badge: None, copy_from: None, config_dir: None, isolate: false }
    }
    fn gateway(url: &str, key: &str) -> Option<NewGateway> {
        Some(NewGateway { base_url: url.into(), secret: SecretChoice::New { name: "Gw".into(), key: key.into() }, model: None, budget_usd: Some(300.) })
    }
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
        fs::create_dir_all(p.home.join(".ai-profile/default/claude-secrets")).unwrap();
        assert_eq!(create(&p, new(Some("secrets"), "S"), Path::new(EXE)).unwrap_err().code, "dir_exists");
        assert_eq!(Store::load(&p).unwrap().configs.len(), 2);
        assert_eq!(create(&p, new(None, "Secrets"), Path::new(EXE)).unwrap(), "default-secrets-2");
        // "default-codex" is the usual Codex folder.
        assert_eq!(create(&p, new(None, "Codex B"), Path::new(EXE)).unwrap(), "default-codex-b");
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
        fs::create_dir_all(p.home.join(".ai-profile/default/claude-pro")).unwrap();
        fs::write(p.home.join(".ai-profile/default/claude-pro/CLAUDE.md"), "pro").unwrap();
        let mut n = new(Some("pro2"), "Pro 2");
        n.copy_from = Some("pro".into());
        create(&p, n, Path::new(EXE)).unwrap();
        assert_eq!(fs::read_to_string(p.home.join(".ai-profile/default/claude-pro2/CLAUDE.md")).unwrap(), "pro");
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
        n.gateway = gateway("gw.test", "k");
        n.copy_from = Some("default".into());
        assert_eq!(create(&p, n, Path::new(EXE)).unwrap_err().code, "gateway_url");
        assert!(!p.secret(DEFAULT, "gw").exists());
        fs::create_dir_all(mac::launcher_path(&p, "Taken")).unwrap();
        let mut n = new(None, "Taken");
        n.gateway = gateway("https://gw.test", "k");
        n.copy_from = Some("default".into());
        assert_eq!(create(&p, n, Path::new(EXE)).unwrap_err().code, "launcher_exists");
        let s = Store::load(&p).unwrap();
        assert_eq!((s.configs.len(), s.profiles[0].secrets.len(), p.secret(DEFAULT, "gw").exists()), (2, 0, false));
        assert!(!p.home.join(".ai-profile/default/claude-gw").exists() && !p.home.join(".ai-profile/default/claude-taken").exists());
    }

    #[test]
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
        let mut other = config(&p, "other", "Other");
        other.config_dir = p.home.join(".claude-x/nested");
        s.insert(other).unwrap();
        for (i, dir) in [p.home.clone(), p.home.join(".claude"), p.app_support.clone(), p.app_support.join("Claude"), p.home.join(".claude-x"), p.home.join(".claude-x/nested/deeper"), "/".into(), d.path().join("outside")].into_iter().enumerate() {
            let id = format!("x{i}");
            let mut x = config(&p, &id, &id);
            x.config_dir = dir.clone();
            s.insert(x).unwrap();
            fs::create_dir_all(&dir).unwrap();
            assert_eq!(plan_removal(&p, &s, &id, false).map(|_| ()).unwrap_err().code, "dir_protected", "{dir:?}");
            s.configs.pop();
        }
    }

    #[test]
    fn new_key_reaches_claude_desktop() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut n = new(None, "Entreprise");
        n.gateway = gateway(" https://gw.test ", "sk-1 ");
        let id = create(&p, n, Path::new(EXE)).unwrap();
        let c = Store::load(&p).unwrap().get(&id).unwrap().clone();
        assert_eq!((c.kind, c.secret.as_deref(), c.budget_usd), (Kind::Gateway, Some("gw"), Some(300.)));
        let desktop = c.desktop_dir.clone().unwrap();
        let mut n = new(None, "Autre");
        n.gateway = Some(NewGateway { secret: SecretChoice::Existing("gw".into()), ..gateway("https://gw2.test", "").unwrap() });
        create(&p, n, Path::new(EXE)).unwrap();

        set_secret(&p, DEFAULT, "gw", "sk-2").unwrap();
        let key = || launch::gateway_env(&p, &c).unwrap().unwrap().token;
        assert_eq!(key(), "sk-2");
        for (dir, url) in [(&desktop, "https://gw.test"), (&p.desktop_dir("default-autre"), "https://gw2.test")] {
            let lib = gateway::dir_3p(dir).join("configLibrary");
            let meta: Value = serde_json::from_slice(&fs::read(lib.join("_meta.json")).unwrap()).unwrap();
            let v: Value = serde_json::from_slice(&fs::read(lib.join(format!("{}.json", meta["appliedId"].as_str().unwrap()))).unwrap()).unwrap();
            assert_eq!((&v["inferenceGatewayApiKey"], &v["inferenceGatewayBaseUrl"]), (&json!("sk-2"), &json!(url)));
        }
        assert_eq!(set_secret(&p, DEFAULT, "gw", "").unwrap_err().code, "gateway_token");
        assert_eq!(set_secret(&p, DEFAULT, "nope", "k").unwrap_err().code, "secret_missing");
        assert_eq!(key(), "sk-2");
    }

    #[test]
    fn removal_plan_and_kept_data() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let id = create(&p, new(None, "Client"), Path::new(EXE)).unwrap();
        let data = [p.home.join(".ai-profile/default/claude-client"), p.app_support.join("Claude-Profile-default-client"), p.app_support.join("Claude-Profile-default-client-3p")];
        data.iter().for_each(|x| fs::create_dir_all(x).unwrap());
        fs::create_dir_all(p.apps(&id)).unwrap();
        let s = Store::load(&p).unwrap();
        let r = plan_removal(&p, &s, &id, false).unwrap();
        assert_eq!((r.trash.as_slice(), r.keep.len()), (&data[..], 0));
        let r = plan_removal(&p, &s, &id, true).unwrap();
        assert_eq!((r.keep.as_slice(), r.trash.len()), (&data[..], 0));
        assert!(mac::launcher_path(&p, "Client").exists());

        rename(&p, &id, "Client B", Path::new(EXE)).unwrap();
        assert!(mac::launcher_path(&p, "Client B").exists() && !mac::launcher_path(&p, "Client").exists());

        remove(&p, &id, true, Path::new(EXE)).unwrap();
        assert!(data.iter().all(|x| x.exists()));
        assert!(!mac::launcher_path(&p, "Client B").exists() && !p.apps(&id).exists());
        assert_eq!(Store::load(&p).unwrap().configs.len(), 2);
    }

    fn of(profile: &str, harness: Harness, name: &str) -> NewConfig {
        NewConfig { profile: profile.into(), harness, ..new(None, name) }
    }
    fn existing(url: &str, secret: &str) -> Option<NewGateway> {
        Some(NewGateway { base_url: url.into(), secret: SecretChoice::Existing(secret.into()), model: Some("gpt-5.4".into()), budget_usd: None })
    }
    use crate::fetch::tests::serve;

    #[test]
    fn creates_claude_and_codex_on_one_key() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        assert_eq!(create_profile(&p, "Compagnie").unwrap(), "compagnie");
        assert_eq!(create_profile(&p, "compagnie").unwrap_err().code, "name_taken");
        let claude = NewConfig { gateway: gateway("https://gw.test", "SECRET"), ..of("compagnie", Harness::Claude, "Claude Compagnie") };
        assert_eq!(create(&p, claude, Path::new(EXE)).unwrap(), "compagnie");
        let url = serve(vec![(400, "{}")]);
        let codex = NewConfig { gateway: existing(&url, "gw"), ..of("compagnie", Harness::Codex, "Codex Compagnie") };
        assert_eq!(create(&p, codex, Path::new(EXE)).unwrap(), "compagnie-codex");
        assert_eq!(create(&p, of("compagnie", Harness::Codex, "Essai"), Path::new(EXE)).unwrap(), "compagnie-essai");

        let s = Store::load(&p).unwrap();
        let c = s.get("compagnie-codex").unwrap();
        assert_eq!((&c.desktop_dir, c.secret.as_deref(), c.main), (&None, Some("gw"), true));
        assert!(!s.get("compagnie-essai").unwrap().main);
        let toml = fs::read_to_string(p.home.join(".ai-profile/compagnie/codex/config.toml")).unwrap();
        assert!(toml.contains(&format!("{url}/v1")) && toml.contains("gpt-5.4") && toml.contains("\"Gw\"") && !toml.contains("SECRET"), "{toml}");
        assert!(!mac::launcher_path(&p, "Codex Compagnie").exists() && !p.desktop_dir("compagnie-codex").exists());
        assert_eq!(fs::read_dir(p.root().join("secrets/compagnie")).unwrap().count(), 1);
    }

    #[test]
    fn codex_needs_a_gateway_that_speaks_its_language() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        create_profile(&p, "Compagnie").unwrap();
        let url = serve(vec![(404, "{}")]);
        let n = NewConfig { gateway: gateway(&url, "k"), ..of("compagnie", Harness::Codex, "Codex Compagnie") };
        assert_eq!(create(&p, n, Path::new(EXE)).unwrap_err().code, "no_responses");
        assert!(!p.home.join(".ai-profile/compagnie/codex").exists() && !p.root().join("secrets").exists());
        let s = Store::load(&p).unwrap();
        assert_eq!((s.configs.len(), s.profile("compagnie").unwrap().secrets.len()), (2, 0));
    }

    #[test]
    fn another_configurations_folder_is_never_changed() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        for x in [".codex", ".claude"] {
            fs::create_dir(p.home.join(x)).unwrap();
        }
        std::os::unix::fs::symlink(p.home.join(".codex"), p.home.join("link")).unwrap();
        for dir in ["~/.codex", "~/link"] {
            let n = NewConfig { gateway: gateway("https://gw.test", "k"), config_dir: Some(dir.into()), ..of("default", Harness::Codex, "X") };
            assert_eq!(create(&p, n, Path::new(EXE)).unwrap_err().code, "dir_protected", "{dir}");
        }
        let n = NewConfig { isolate: true, config_dir: Some("~/.claude".into()), ..of("default", Harness::Claude, "Y") };
        assert_eq!(create(&p, n, Path::new(EXE)).unwrap_err().code, "dir_protected");
        for x in [".codex", ".claude"] {
            assert_eq!(fs::read_dir(p.home.join(x)).unwrap().count(), 0);
        }
    }

    #[test]
    fn connection_changes_reach_the_harness() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        create_profile(&p, "Compagnie").unwrap();
        create(&p, NewConfig { gateway: gateway("https://gw.test", "k"), ..of("compagnie", Harness::Claude, "A") }, Path::new(EXE)).unwrap();
        create(&p, NewConfig { gateway: existing(&serve(vec![(400, "{}")]), "gw"), ..of("compagnie", Harness::Codex, "B") }, Path::new(EXE)).unwrap();
        let url = serve(vec![(400, "{}"), (404, "{}")]);
        set_connection(&p, "compagnie-codex", &url, Some("m2")).unwrap();
        let toml = || fs::read_to_string(p.home.join(".ai-profile/compagnie/codex/config.toml")).unwrap();
        assert!(toml().contains(&url) && toml().contains("m2"));
        let before = (toml(), Store::load(&p).unwrap());
        assert_eq!(set_connection(&p, "compagnie-codex", &url, Some("m3")).unwrap_err().code, "no_responses");
        assert_eq!((toml(), Store::load(&p).unwrap()), before);

        set_connection(&p, "compagnie", " https://gw2.test ", None).unwrap();
        let c = Store::load(&p).unwrap().get("compagnie").unwrap().clone();
        assert_eq!((c.base_url.as_deref(), c.model), (Some("https://gw2.test"), None));
        let lib = gateway::dir_3p(&p.desktop_dir("compagnie")).join("configLibrary");
        assert!(fs::read_dir(lib).unwrap().any(|f| fs::read_to_string(f.unwrap().path()).unwrap().contains("https://gw2.test")));
        assert_eq!(set_connection(&p, "compagnie", "gw", None).unwrap_err().code, "gateway_url");
        assert_eq!(set_connection(&p, "default", "https://gw.test", None).unwrap_err().code, "not_gateway");
    }

    #[test]
    fn plugin_stays_in_its_config() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        create_profile(&p, "Compagnie").unwrap();
        create(&p, of("compagnie", Harness::Claude, "Production"), Path::new(EXE)).unwrap();
        put(p.home.join(".ai-profile/compagnie/claude/plugins/x/plugin.json"), "{}");
        let id = create(&p, NewConfig { copy_from: Some("compagnie".into()), ..of("compagnie", Harness::Claude, "Essai") }, Path::new(EXE)).unwrap();
        assert_eq!(id, "compagnie-essai");
        assert!(!p.home.join(".ai-profile/compagnie/claude-essai/plugins").exists());
    }

    #[test]
    fn profile_is_renamed() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        create_profile(&p, "Compagnie").unwrap();
        assert_eq!(rename_profile(&p, "compagnie", "default").unwrap_err().code, "name_taken");
        rename_profile(&p, "compagnie", "Compagnie 2").unwrap();
        assert_eq!(Store::load(&p).unwrap().profile("compagnie").unwrap().name, "Compagnie 2");
        // Another app's Orca data is not adopted.
        fs::create_dir_all(p.orca_dir("perso")).unwrap();
        assert_eq!(create_profile(&p, "Perso").unwrap(), "perso-2");
    }

    #[test]
    fn removing_a_profile_takes_everything_it_owns() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        create_profile(&p, "Compagnie").unwrap();
        fs::create_dir_all(p.home.join("mine")).unwrap();
        create(&p, NewConfig { gateway: gateway("https://gw.test", "k"), ..of("compagnie", Harness::Claude, "A") }, Path::new(EXE)).unwrap();
        create(&p, of("compagnie", Harness::Codex, "B"), Path::new(EXE)).unwrap();
        create(&p, NewConfig { config_dir: Some("~/mine".into()), ..of("compagnie", Harness::Claude, "C") }, Path::new(EXE)).unwrap();
        let (claude, codex, orca, keys, tools) = (p.home.join(".ai-profile/compagnie/claude"), p.home.join(".ai-profile/compagnie/codex"), p.orca_dir("compagnie"), p.root().join("secrets/compagnie"), p.tools("compagnie"));
        for x in [&claude, &codex, &orca, &tools] {
            fs::create_dir_all(x).unwrap();
        }
        let s = Store::load(&p).unwrap();
        let r = plan_profile_removal(&p, &s, "compagnie", false).unwrap();
        for x in [&claude, &codex, &orca, &tools] {
            assert!(r.trash.contains(x), "{x:?}");
        }
        assert!(r.delete.contains(&keys) && r.delete.contains(&mac::launcher_path(&p, "A")));
        // A folder the app did not create stays, whatever was asked.
        assert_eq!(r.keep, [p.home.join("mine")]);
        assert_eq!(plan_profile_removal(&p, &s, "default", false).unwrap_err().code, "default_protected");
        let mut shared = s.clone();
        shared.insert(Config { config_dir: claude.join("sub"), ..config(&p, "other", "Other") }).unwrap();
        assert_eq!(plan_profile_removal(&p, &shared, "compagnie", false).unwrap_err().code, "dir_protected");

        remove_profile(&p, "compagnie", true, Path::new(EXE)).unwrap();
        assert!([&claude, &codex, &orca, &tools].iter().all(|x| x.exists()) && !keys.exists() && !mac::launcher_path(&p, "A").exists());
        let s = Store::load(&p).unwrap();
        assert_eq!((s.profiles.len(), s.configs.len()), (1, 2));
    }

    #[test]
    fn removing_the_main_config_promotes_the_next() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        create_profile(&p, "Compagnie").unwrap();
        for name in ["A", "B"] {
            create(&p, of("compagnie", Harness::Claude, name), Path::new(EXE)).unwrap();
        }
        remove(&p, "compagnie", true, Path::new(EXE)).unwrap();
        let s = Store::load(&p).unwrap();
        assert_eq!(s.main("compagnie", Harness::Claude).unwrap().id, "compagnie-b");
        assert!(s.main("default", Harness::Claude).unwrap().is_default());
    }

    #[test]
    fn orca_script_follows_the_main_codex() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        create_profile(&p, "Compagnie").unwrap();
        for name in ["A", "B"] {
            create(&p, of("compagnie", Harness::Codex, name), Path::new(EXE)).unwrap();
        }
        let script = || fs::read_to_string(orca::wrapper(&p, "compagnie")).unwrap_or_default();
        assert!(script().contains(" cli compagnie-codex "), "{}", script());
        set_main(&p, "compagnie-b", Path::new(EXE)).unwrap();
        assert!(script().contains(" cli compagnie-b "));
        remove(&p, "compagnie-b", true, Path::new(EXE)).unwrap();
        assert!(script().contains(" cli compagnie-codex "));
        remove(&p, "compagnie-codex", true, Path::new(EXE)).unwrap();
        assert_eq!(script(), "");
    }

    #[test]
    fn folders_of_an_imported_configuration_are_kept() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        create_profile(&p, "Compagnie").unwrap();
        let mine = p.home.join(".claude-compagnie");
        fs::create_dir_all(&mine).unwrap();
        create(&p, NewConfig { config_dir: Some("~/.claude-compagnie".into()), ..of("compagnie", Harness::Claude, "A") }, Path::new(EXE)).unwrap();
        let (desktop, orca) = (p.desktop_dir("compagnie"), p.orca_dir("compagnie"));
        for x in [&desktop, &orca] {
            fs::create_dir_all(x).unwrap();
        }
        let s = Store::load(&p).unwrap();
        let r = plan_removal(&p, &s, "compagnie", false).unwrap();
        assert!(r.trash.is_empty() && [&mine, &desktop].iter().all(|x| r.keep.contains(x)), "{r:?}");
        // claude-profile may use the same Orca data.
        let r = plan_profile_removal(&p, &s, "compagnie", false).unwrap();
        assert!(r.trash.is_empty() && [&mine, &desktop, &orca].iter().all(|x| r.keep.contains(x)), "{r:?}");
    }

    #[test]
    fn two_configurations_never_get_the_same_new_folder() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        create_profile(&p, "Compagnie").unwrap();
        create(&p, of("compagnie", Harness::Claude, "A"), Path::new(EXE)).unwrap();
        assert!(!p.home.join(".ai-profile/compagnie/claude").exists());
        let id = create(&p, of("compagnie", Harness::Claude, "Claude!"), Path::new(EXE)).unwrap();
        let s = Store::load(&p).unwrap();
        assert_ne!(s.get(&id).unwrap().config_dir, s.get("compagnie").unwrap().config_dir);
        let n = NewConfig { id: Some("claude".into()), ..of("compagnie", Harness::Claude, "B") };
        assert_eq!(create(&p, n, Path::new(EXE)).unwrap_err().code, "dir_exists");
    }
}
