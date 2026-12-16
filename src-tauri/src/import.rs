//! Profiles of claude-profile, taken over without moving or changing anything of theirs.
use crate::envfile::{self, plain};
use crate::error::{Error, Result, err};
use crate::profile::{Color, Config, DEFAULT, Harness, IconStyle, Kind, Paths, Profile, Secret, Store};
use crate::{mac, manage, secrets};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize)]
pub struct Candidate {
    pub id: String,
    pub name: String,
    pub gateway: bool,
}

#[derive(Deserialize)]
struct List {
    version: u32,
    profiles: Vec<Old>,
}

/// A profile as claude-profile writes it.
#[derive(Deserialize)]
struct Old {
    id: String,
    name: String,
    kind: Kind,
    env_file: Option<PathBuf>,
    color: Color,
    icon_style: IconStyle,
    desktop_dir: Option<PathBuf>,
    config_dir: PathBuf,
    #[serde(default)]
    login_done: bool,
    #[serde(default)]
    last_dir: Option<PathBuf>,
    #[serde(default)]
    usage: Option<bool>,
    #[serde(default)]
    budget_usd: Option<f64>,
}

fn source(paths: &Paths) -> PathBuf {
    paths.app_support.join("claude-profile")
}

fn available(paths: &Paths, s: &Store) -> Vec<Old> {
    let list = fs::read(source(paths).join("profiles.json")).ok().and_then(|b| serde_json::from_slice::<List>(&b).ok());
    let known = |o: &Old| s.profile(&o.id).is_ok() || s.get(&o.id).is_ok() || s.configs.iter().any(|c| c.desktop_dir.is_some() && c.desktop_dir == o.desktop_dir);
    list.filter(|l| l.version == 1).map_or(vec![], |l| l.profiles.into_iter().filter(|o| o.id != DEFAULT && !known(o)).collect())
}

/// Profiles of claude-profile that are not here yet.
pub fn scan(paths: &Paths, s: &Store) -> Vec<Candidate> {
    available(paths, s).into_iter().map(|o| Candidate { id: o.id, name: o.name, gateway: o.kind == Kind::Gateway }).collect()
}

/// Same folders, so sign-ins, history and settings are the same in both apps. The key is copied.
pub fn import(paths: &Paths, id: &str, exe: &Path) -> Result<()> {
    Store::update(paths, |s| {
        let o = available(paths, s).into_iter().find(|o| o.id == id).ok_or_else(|| Error::new("not_found", id))?;
        let env_file = o.env_file.unwrap_or_default();
        let env = (o.kind == Kind::Gateway).then(|| envfile::read_gateway_env(&env_file)).transpose()?;
        if env.as_ref().is_some_and(|e| !plain(&e.token)) {
            return err("gateway_token", "");
        }
        let secret = env.as_ref().map(|_| Secret { id: id.into(), name: o.name.clone() });
        let c = Config {
            id: id.into(),
            profile: id.into(),
            harness: Harness::Claude,
            main: true,
            name: o.name.clone(),
            kind: o.kind,
            base_url: env.as_ref().map(|e| e.base_url.clone()),
            secret: secret.as_ref().map(|x| x.id.clone()),
            model: env.as_ref().and_then(|e| e.model.clone()),
            color: o.color,
            icon_style: o.icon_style,
            desktop_dir: o.desktop_dir,
            config_dir: o.config_dir,
            imported: true,
            login_done: o.login_done,
            last_dir: o.last_dir,
            usage: o.usage.unwrap_or(true),
            budget_usd: o.budget_usd.or_else(|| envfile::budget(&env_file)),
        };
        s.insert_profile(Profile { id: id.into(), name: o.name, secrets: secret.into_iter().collect(), orca_hooks: false })?;
        s.insert(c.clone())?;
        let icons = [(paths.icon(id), "png"), (paths.small_icon(id), "small.png")];
        fs::create_dir_all(paths.root().join("icons"))?;
        for (to, kind) in icons {
            let _ = fs::copy(source(paths).join("icons").join(format!("{id}.{kind}")), to);
        }
        if !paths.icon(id).exists() {
            manage::write_icon(paths, &c, None)?;
        }
        if c.desktop_dir.is_some() {
            mac::write_launcher(paths, &c, exe)?;
        }
        env.map_or(Ok(()), |e| secrets::write(paths, id, id, &e.token))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testing::*;
    use serde_json::json;

    const EXE: &str = "/x/ai-profile";

    fn source(p: &Paths) -> PathBuf {
        let root = p.app_support.join("claude-profile");
        fs::create_dir_all(root.join("gateways")).unwrap();
        fs::create_dir_all(root.join("icons")).unwrap();
        image::RgbaImage::from_pixel(64, 64, image::Rgba([90, 0, 200, 255])).save(root.join("icons/compagnie.png")).unwrap();
        fs::write(root.join("gateways/compagnie.env"), "ANTHROPIC_BASE_URL='https://gw.test'\nANTHROPIC_AUTH_TOKEN='SECRET'\nCLAUDE_MODEL='m1'\n").unwrap();
        let item = |id: &str, name: &str, env: Option<PathBuf>| json!({
            "id": id, "name": name, "kind": if env.is_some() { "gateway" } else { "account" }, "env_file": env, "color": "pink", "icon_style": "badge",
            "desktop_dir": p.app_support.join(format!("Claude-{id}")), "config_dir": p.home.join(".claude-compagnie"), "login_done": true, "budget_usd": 300.0,
        });
        let list = json!({"version": 1, "settings": {}, "profiles": [item("default", "Claude", None), item("compagnie", "Compagnie", Some(root.join("gateways/compagnie.env"))), item("perso", "Compagnie Perso", None)]});
        fs::write(root.join("profiles.json"), list.to_string()).unwrap();
        root
    }
    fn offered(p: &Paths) -> Vec<(String, bool)> {
        scan(p, &Store::load(p).unwrap()).into_iter().map(|c| (c.id, c.gateway)).collect()
    }

    #[test]
    fn imports_a_gateway_profile() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        assert_eq!(offered(&p), []);
        let root = source(&p);
        let files = || ["profiles.json", "gateways/compagnie.env"].map(|f| fs::read(root.join(f)).unwrap());
        let before = files();
        assert_eq!(offered(&p), [("compagnie".to_string(), true), ("perso".into(), false)]);
        import(&p, "compagnie", Path::new(EXE)).unwrap();

        let s = Store::load(&p).unwrap();
        assert_eq!(s.profile("compagnie").unwrap().name, "Compagnie");
        let c = s.get("compagnie").unwrap();
        assert_eq!((c.harness, c.kind, c.main, c.imported, c.login_done), (Harness::Claude, Kind::Gateway, true, true, true));
        assert_eq!((&c.config_dir, c.desktop_dir.clone()), (&p.home.join(".claude-compagnie"), Some(p.app_support.join("Claude-compagnie"))));
        assert_eq!((c.color, c.icon_style, c.budget_usd), (crate::profile::Color::Pink, crate::profile::IconStyle::Badge, Some(300.)));
        let env = crate::launch::gateway_env(&p, c).unwrap().unwrap();
        assert_eq!((env.base_url.as_str(), env.token.as_str(), env.model.as_deref()), ("https://gw.test", "SECRET", Some("m1")));
        assert_eq!(fs::read(p.icon("compagnie")).unwrap(), fs::read(root.join("icons/compagnie.png")).unwrap());
        assert_eq!(files(), before);
        assert_eq!(offered(&p), [("perso".to_string(), false)]);
        // Both profiles of claude-profile use the same Claude Code folder.
        import(&p, "perso", Path::new(EXE)).unwrap();
        assert!(Store::load(&p).unwrap().get("perso").unwrap().secret.is_none());
        assert_eq!(import(&p, "perso", Path::new(EXE)).unwrap_err().code, "not_found");
    }

    #[test]
    fn unreadable_env_imports_nothing() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        fs::remove_file(source(&p).join("gateways/compagnie.env")).unwrap();
        assert_eq!(import(&p, "compagnie", Path::new(EXE)).unwrap_err().code, "env_missing");
        assert_eq!(Store::load(&p).unwrap().profiles.len(), 1);
        assert!(!p.root().join("secrets").exists());
    }

    #[test]
    fn another_version_offers_nothing() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        fs::write(source(&p).join("profiles.json"), r#"{"version":2,"profiles":[]}"#).unwrap();
        assert_eq!(offered(&p), []);
    }
}
