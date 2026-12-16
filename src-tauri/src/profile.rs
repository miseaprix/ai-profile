//! Profiles, their configurations, and the file that lists them.
use crate::error::{Error, Result, err};
use crate::usage::Window;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const DEFAULT: &str = "default";
pub const DEFAULT_CODEX: &str = "default-codex";

/// Every location used by the app, so that tests never touch the real ones.
#[derive(Debug, Clone)]
pub struct Paths {
    pub home: PathBuf,
    pub app_support: PathBuf,
    pub applications: PathBuf,
    pub claude_app: PathBuf,
    /// Orca (orca.dev).
    pub orca_app: PathBuf,
}

impl Paths {
    pub fn system() -> Self {
        let home = dirs::home_dir().expect("no home directory");
        Paths {
            app_support: dirs::config_dir().expect("no config directory"),
            applications: home.join("Applications"),
            claude_app: "/Applications/Claude.app".into(),
            orca_app: "/Applications/Orca.app".into(),
            home,
        }
    }

    /// Everything a profile's harnesses keep, except the data of desktop apps.
    pub fn profile_dir(&self, profile: &str) -> PathBuf {
        self.home.join(".ai-profile").join(profile)
    }
    /// Root folder of a new configuration: `claude` for the first one of a harness, then `claude-<name>`.
    pub fn config_dir(&self, profile: &str, harness: Harness, id: &str) -> PathBuf {
        let name = harness.name();
        let own = id.strip_prefix(profile).map_or(id, |rest| rest.trim_start_matches('-'));
        self.profile_dir(profile).join(if own.is_empty() || own == name { name.into() } else { format!("{name}-{own}") })
    }
    /// Claude Desktop's data for a Claude configuration.
    pub fn desktop_dir(&self, id: &str) -> PathBuf {
        self.app_support.join(format!("Claude-Profile-{id}"))
    }
    /// Data of the profile's own Orca.
    pub fn orca_dir(&self, profile: &str) -> PathBuf {
        self.app_support.join(format!("Orca-Profile-{profile}"))
    }
    /// What the app gives a profile's Orca. Outside Application Support: Orca's command
    /// setting is a command line, where a space would need quotes.
    pub fn tools(&self, profile: &str) -> PathBuf {
        self.profile_dir(profile).join("orca")
    }
    pub fn secret(&self, profile: &str, id: &str) -> PathBuf {
        self.root().join("secrets").join(profile).join(format!("{id}.key"))
    }
    pub fn root(&self) -> PathBuf {
        self.app_support.join("ai-profile")
    }
    /// Folder that holds the profile's copy of Claude (.noindex hides it from Spotlight).
    pub fn apps(&self, id: &str) -> PathBuf {
        self.root().join("apps.noindex").join(id)
    }
    pub fn icon(&self, id: &str) -> PathBuf {
        self.root().join("icons").join(format!("{id}.png"))
    }
    /// Same icon, sized for the interface.
    pub fn small_icon(&self, id: &str) -> PathBuf {
        self.root().join("icons").join(format!("{id}.small.png"))
    }
    /// Usage readings of the last weeks.
    pub fn usage(&self, id: &str) -> PathBuf {
        self.root().join("usage").join(format!("{id}.jsonl"))
    }
    pub fn run(&self) -> PathBuf {
        self.root().join("run")
    }
    /// Held until dropped, across processes.
    pub fn lock(&self, name: &str) -> Result<fs::File> {
        fs::create_dir_all(self.run())?;
        let f = fs::File::create(self.run().join(format!("{name}.lock")))?;
        f.lock()?;
        Ok(f)
    }
    pub fn store(&self) -> PathBuf {
        self.root().join("profiles.json")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Harness {
    Claude,
    Codex,
}

impl Harness {
    /// Its command, and its folder in a profile.
    pub fn name(self) -> &'static str {
        match self {
            Harness::Claude => "claude",
            Harness::Codex => "codex",
        }
    }
}

/// How a configuration signs in: with the user's own account, or a gateway address and key.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Account,
    Gateway,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Color {
    Orange,
    Red,
    Amber,
    Green,
    Cyan,
    Blue,
    Violet,
    Pink,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IconStyle {
    Color,
    Badge,
}

/// An identity (a client, oneself) and the keys its configurations share.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub secrets: Vec<Secret>,
    /// Orca's status hooks are copied into the profile's Codex configurations.
    #[serde(default)]
    pub orca_hooks: bool,
}

/// An API key, known by its name. The key itself is in a file of its own (see `secrets`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Secret {
    pub id: String,
    pub name: String,
}

/// One harness on a root folder of its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    pub id: String,
    /// Id of the profile it belongs to.
    pub profile: String,
    pub harness: Harness,
    /// The one the profile's Orca uses for this harness.
    #[serde(default)]
    pub main: bool,
    pub name: String,
    pub kind: Kind,
    /// Gateway address, key and model.
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub secret: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    pub color: Color,
    pub icon_style: IconStyle,
    /// None: terminal only.
    pub desktop_dir: Option<PathBuf>,
    pub config_dir: PathBuf,
    #[serde(default)]
    pub imported: bool,
    /// The first sign-in guide was followed (claude.ai accounts).
    #[serde(default)]
    pub login_done: bool,
    #[serde(default)]
    pub last_dir: Option<PathBuf>,
    /// Read and show what is left.
    #[serde(default = "yes")]
    pub usage: bool,
    /// Monthly budget of a gateway.
    #[serde(default)]
    pub budget_usd: Option<f64>,
}

fn yes() -> bool {
    true
}

impl Config {
    pub fn is_default(&self) -> bool {
        [DEFAULT, DEFAULT_CODEX].contains(&self.id.as_str())
    }
}

/// The gauge shown next to the menu bar icon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MenuBar {
    pub id: String,
    pub window: Window,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub lang: Option<String>,
    pub terminal: Option<String>,
    /// The import dialog was answered: do not open it again by itself.
    pub import_seen: bool,
    pub usage_minutes: u32,
    pub menubar: Option<MenuBar>,
    pub update_check: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { lang: None, terminal: None, import_seen: false, usage_minutes: 5, menubar: None, update_check: true }
    }
}

impl Settings {
    /// Time between two usage readings.
    pub fn interval(&self) -> Duration {
        let minutes = if [1, 5, 15].contains(&self.usage_minutes) { self.usage_minutes } else { 5 };
        Duration::from_secs(minutes as u64 * 60)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Store {
    version: u32,
    pub profiles: Vec<Profile>,
    pub configs: Vec<Config>,
    #[serde(default)]
    pub settings: Settings,
}

impl Store {
    pub fn load(paths: &Paths) -> Result<Store> {
        let file = paths.store();
        let text = match fs::read_to_string(&file) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Store::new(paths)),
            Err(e) => return Err(e.into()),
        };
        match serde_json::from_str::<Store>(&text) {
            Ok(s) if s.version == 2 && s.is_sound() => Ok(s),
            _ => err("store_corrupt", file.display()),
        }
    }

    /// Loads, changes and saves the list while no other process does.
    pub fn update<T>(paths: &Paths, change: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
        let _lock = paths.lock("_store")?;
        let mut store = Store::load(paths)?;
        let out = change(&mut store)?;
        store.save(paths)?;
        Ok(out)
    }

    fn is_sound(&self) -> bool {
        let has = |id: &str| self.configs.iter().any(|c| c.id == id);
        let secrets = || self.profiles.iter().flat_map(|p| &p.secrets).map(|x| &x.id);
        let ids = self.profiles.iter().map(|p| &p.id).chain(self.configs.iter().map(|c| &c.id)).chain(secrets());
        ids.into_iter().all(|id| valid_id(id)) && self.profile(DEFAULT).is_ok() && has(DEFAULT) && has(DEFAULT_CODEX) && self.configs.iter().all(|c| self.check_links(c).is_ok())
    }

    /// The profile and the key a configuration refers to exist.
    fn check_links(&self, c: &Config) -> Result<()> {
        let p = self.profile(&c.profile)?;
        match &c.secret {
            Some(id) if !p.secrets.iter().any(|x| x.id == *id) => err("secret_missing", id),
            _ => Ok(()),
        }
    }

    /// The user's usual folders, as a first profile.
    fn new(paths: &Paths) -> Store {
        let usual = |id: &str, harness, name: &str, color, dir: &str, desktop_dir| Config {
            id: id.into(),
            profile: DEFAULT.into(),
            harness,
            main: true,
            name: name.into(),
            kind: Kind::Account,
            base_url: None,
            secret: None,
            model: None,
            color,
            icon_style: IconStyle::Color,
            desktop_dir,
            config_dir: paths.home.join(dir),
            imported: false,
            login_done: false,
            last_dir: None,
            usage: harness == Harness::Claude,
            budget_usd: None,
        };
        let configs = vec![
            usual(DEFAULT, Harness::Claude, "Claude", Color::Orange, ".claude", Some(paths.app_support.join("Claude"))),
            usual(DEFAULT_CODEX, Harness::Codex, "Codex", Color::Green, ".codex", None),
        ];
        let profile = Profile { id: DEFAULT.into(), name: "Default".into(), secrets: vec![], orca_hooks: false };
        Store { version: 2, profiles: vec![profile], configs, settings: Settings::default() }
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        fs::create_dir_all(paths.root())?;
        let text = serde_json::to_vec_pretty(self).map_err(|e| Error::new("io", e))?;
        write_private(&paths.store(), &text)
    }

    pub fn get(&self, id: &str) -> Result<&Config> {
        self.configs.iter().find(|p| p.id == id).ok_or_else(|| Error::new("not_found", id))
    }

    pub fn get_mut(&mut self, id: &str) -> Result<&mut Config> {
        self.configs.iter_mut().find(|p| p.id == id).ok_or_else(|| Error::new("not_found", id))
    }

    pub fn profile(&self, id: &str) -> Result<&Profile> {
        self.profiles.iter().find(|p| p.id == id).ok_or_else(|| Error::new("not_found", id))
    }

    pub fn profile_mut(&mut self, id: &str) -> Result<&mut Profile> {
        self.profiles.iter_mut().find(|p| p.id == id).ok_or_else(|| Error::new("not_found", id))
    }

    /// The configuration the profile's Orca uses for this harness.
    pub fn main(&self, profile: &str, harness: Harness) -> Option<&Config> {
        self.configs.iter().find(|c| c.main && c.profile == profile && c.harness == harness)
    }

    pub fn set_main(&mut self, id: &str) -> Result<()> {
        let (profile, harness) = self.get(id).map(|c| (c.profile.clone(), c.harness))?;
        for c in self.configs.iter_mut().filter(|c| c.profile == profile && c.harness == harness) {
            c.main = c.id == id;
        }
        Ok(())
    }

    pub fn insert_profile(&mut self, p: Profile) -> Result<()> {
        if !valid_id(&p.id) {
            return err("bad_id", p.id);
        }
        if self.profile(&p.id).is_ok() {
            return err("id_taken", p.id);
        }
        self.check_profile_name(&p.name, &p.id)?;
        self.profiles.push(p);
        Ok(())
    }

    /// The first configuration of a harness is the profile's main one.
    pub fn insert(&mut self, mut p: Config) -> Result<()> {
        if !valid_id(&p.id) || p.is_default() {
            return err("bad_id", p.id);
        }
        if self.get(&p.id).is_ok() {
            return err("id_taken", p.id);
        }
        self.check_name(&p.name, &p.id)?;
        self.check_links(&p)?;
        p.main = self.main(&p.profile, p.harness).is_none();
        self.configs.push(p);
        Ok(())
    }

    /// Names become file names, so they must be unique and safe.
    pub fn check_name(&self, name: &str, own_id: &str) -> Result<()> {
        name_ok(name, self.configs.iter().filter(|c| c.id != own_id).map(|c| c.name.as_str()))
    }

    pub fn check_profile_name(&self, name: &str, own_id: &str) -> Result<()> {
        name_ok(name, self.profiles.iter().filter(|p| p.id != own_id).map(|p| p.name.as_str()))
    }
}

fn name_ok<'a>(name: &str, mut others: impl Iterator<Item = &'a str>) -> Result<()> {
    let bad = name.trim() != name
        || name.is_empty()
        || name.starts_with('.')
        || name.chars().count() > 40
        || name.chars().any(|c| c == '/' || c == ':' || c.is_control());
    if bad {
        return err("bad_name", name.escape_debug());
    }
    if others.any(|o| o.to_lowercase() == name.to_lowercase()) { err("name_taken", name) } else { Ok(()) }
}

/// Ids become folder names.
pub fn valid_id(id: &str) -> bool {
    let ok = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    !id.is_empty() && !id.starts_with('-') && id.bytes().all(ok)
}

/// Opens a new file that only its owner can read.
pub fn private_options() -> fs::OpenOptions {
    let mut o = fs::OpenOptions::new();
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o
}

/// Writes a 600 file through a temporary one, so that a crash never leaves half a file.
pub fn write_private(file: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let tmp = file.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let written = private_options().write(true).create_new(true).open(&tmp).and_then(|mut f| {
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, file)
    });
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    Ok(written?)
}

#[cfg(test)]
pub mod testing {
    use super::*;

    pub fn paths(dir: &Path) -> Paths {
        let p = Paths {
            home: dir.join("home"),
            app_support: dir.join("home/Library/Application Support"),
            applications: dir.join("home/Applications"),
            claude_app: dir.join("Applications/Claude.app"),
            orca_app: dir.join("Applications/Orca.app"),
        };
        fs::create_dir_all(&p.app_support).unwrap();
        fs::create_dir_all(&p.applications).unwrap();
        p
    }

    pub fn profile(id: &str, name: &str) -> Profile {
        Profile { id: id.into(), name: name.into(), secrets: vec![], orca_hooks: false }
    }

    /// A claude.ai configuration of the default profile.
    pub fn config(paths: &Paths, id: &str, name: &str) -> Config {
        Config {
            id: id.into(),
            profile: DEFAULT.into(),
            harness: Harness::Claude,
            main: false,
            name: name.into(),
            kind: Kind::Account,
            base_url: None,
            secret: None,
            model: None,
            color: Color::Violet,
            icon_style: IconStyle::Color,
            desktop_dir: Some(paths.desktop_dir(id)),
            config_dir: paths.config_dir(DEFAULT, Harness::Claude, id),
            imported: false,
            login_done: false,
            last_dir: None,
            usage: true,
            budget_usd: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    #[test]
    fn new_store_has_the_usual_folders() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let s = Store::load(&p).unwrap();
        assert_eq!(s.profiles.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["default"]);
        let (claude, codex) = (s.get("default").unwrap(), s.get("default-codex").unwrap());
        assert_eq!((claude.harness, &claude.config_dir), (Harness::Claude, &p.home.join(".claude")));
        assert_eq!((codex.harness, &codex.config_dir), (Harness::Codex, &p.home.join(".codex")));
        assert_eq!((&claude.desktop_dir, &codex.desktop_dir), (&Some(p.app_support.join("Claude")), &None));
        assert!(s.configs.len() == 2 && s.configs.iter().all(|c| c.is_default() && c.main && c.profile == DEFAULT));
    }

    #[test]
    fn one_main_config_per_harness() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = Store::load(&p).unwrap();
        s.insert_profile(profile("compagnie", "Compagnie")).unwrap();
        for (id, harness) in [("a1", Harness::Claude), ("a2", Harness::Claude), ("a3", Harness::Codex)] {
            s.insert(Config { profile: "compagnie".into(), harness, ..config(&p, id, id) }).unwrap();
        }
        assert_eq!(s.main("compagnie", Harness::Claude).unwrap().id, "a1");
        s.set_main("a2").unwrap();
        assert_eq!(s.main("compagnie", Harness::Claude).unwrap().id, "a2");
        assert_eq!(s.main("compagnie", Harness::Codex).unwrap().id, "a3");
        assert_eq!(s.main("default", Harness::Claude).unwrap().id, "default");
        assert_eq!(s.configs.iter().filter(|c| c.profile == "compagnie" && c.main).count(), 2);
        assert_eq!(s.set_main("nope").unwrap_err().code, "not_found");
    }

    #[test]
    fn config_needs_a_known_profile_and_secret() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = Store::load(&p).unwrap();
        s.insert_profile(profile("compagnie", "Compagnie")).unwrap();
        let mut c = config(&p, "a", "A");
        c.profile = "nope".into();
        assert_eq!(s.insert(c.clone()).unwrap_err().code, "not_found");
        (c.profile, c.secret) = ("compagnie".into(), Some("cle".into()));
        assert_eq!(s.insert(c.clone()).unwrap_err().code, "secret_missing");
        s.profile_mut("compagnie").unwrap().secrets.push(Secret { id: "cle".into(), name: "CompagnieGPT".into() });
        s.insert(c).unwrap();
    }

    #[test]
    fn profile_names_and_ids_are_checked() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::load(&paths(d.path())).unwrap();
        s.insert_profile(profile("compagnie", "Compagnie")).unwrap();
        for (id, name, code) in [("compagnie", "B", "id_taken"), ("..", "B", "bad_id"), ("b", "compagnie", "name_taken"), ("b", "", "bad_name")] {
            assert_eq!(s.insert_profile(profile(id, name)).unwrap_err().code, code, "{id:?} {name:?}");
        }
    }

    #[test]
    fn folders_follow_the_harness() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let dir = |harness, id| p.config_dir("compagnie", harness, id).strip_prefix(p.home.join(".ai-profile/compagnie")).unwrap().display().to_string();
        assert_eq!(dir(Harness::Claude, "compagnie"), "claude");
        assert_eq!(dir(Harness::Codex, "compagnie-codex"), "codex");
        assert_eq!(dir(Harness::Claude, "compagnie-essai"), "claude-essai");
        assert_eq!(dir(Harness::Codex, "compagnie-essai"), "codex-essai");
        assert_eq!(dir(Harness::Claude, "max"), "claude-max");
        assert_eq!(p.secret("compagnie", "cle"), p.root().join("secrets/compagnie/cle.key"));
        assert_eq!(p.tools("compagnie"), p.home.join(".ai-profile/compagnie/orca"));
    }

    #[test]
    fn corrupt_file_is_kept() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        fs::create_dir_all(p.root()).unwrap();
        let good = Store::load(&p).unwrap();
        let broken = |change: &dyn Fn(&mut Store)| {
            let mut s = good.clone();
            change(&mut s);
            serde_json::to_string(&s).unwrap()
        };
        let secret = |id: &str| Secret { id: id.into(), name: "X".into() };
        for text in [
            "{oops".to_string(),
            "".into(),
            r#"{"version":2,"profiles":[],"configs":[]}"#.into(),
            broken(&|s| s.version = 1),
            // A hand-edited ".." would make the app's own folder look like a profile's.
            broken(&|s| s.configs.push(config(&p, "..", "X"))),
            broken(&|s| s.profiles.push(profile("..", "X"))),
            broken(&|s| s.profiles[0].secrets.push(secret(".."))),
            broken(&|s| s.configs[0].profile = "nope".into()),
            broken(&|s| s.configs[0].secret = Some("nope".into())),
        ] {
            fs::write(p.store(), &text).unwrap();
            assert_eq!(Store::load(&p).unwrap_err().code, "store_corrupt", "{text}");
            assert_eq!(fs::read_to_string(p.store()).unwrap(), text);
        }
    }

    #[test]
    fn insert_rejects_bad_ids_and_names() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = Store::load(&p).unwrap();
        s.insert(config(&p, "entreprise", "Entreprise")).unwrap();
        let long = "x".repeat(41);
        for (id, name, code) in [
            ("default", "X", "bad_id"),
            ("Entreprise", "X", "bad_id"),
            ("a/b", "X", "bad_id"),
            ("", "X", "bad_id"),
            ("-a", "X", "bad_id"),
            ("entreprise", "X", "id_taken"),
            ("b", "", "bad_name"),
            ("b", "  ", "bad_name"),
            ("b", "a/b", "bad_name"),
            ("b", "a:b", "bad_name"),
            ("b", "a\nb", "bad_name"),
            ("b", &long, "bad_name"),
            ("b", "entreprise", "name_taken"),
        ] {
            assert_eq!(s.insert(config(&p, id, name)).unwrap_err().code, code, "{id:?} {name:?}");
        }
        assert_eq!(s.configs.len(), 3);
    }

    #[test]
    fn roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = Store::load(&p).unwrap();
        s.insert(config(&p, "client-1", "Client Été")).unwrap();
        s.save(&p).unwrap();
        assert_eq!(Store::load(&p).unwrap(), s);
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(p.store()).unwrap().permissions()) & 0o777, 0o600);
        assert_eq!(s.get("client-1").unwrap().name, "Client Été");
        assert_eq!(s.get("x").unwrap_err().code, "not_found");
    }

    #[test]
    fn usage_interval_is_one_of_the_choices() {
        let every = |n| Settings { usage_minutes: n, ..Settings::default() }.interval().as_secs() / 60;
        assert_eq!([0, 1, 5, 7, 15].map(every), [5, 1, 5, 5, 15]);
    }
}
