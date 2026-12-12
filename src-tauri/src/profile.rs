//! Profiles and the file that lists them.
use crate::error::{Error, Result, err};
use crate::usage::Window;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const DEFAULT: &str = "default";

/// Every location used by the app, so that tests never touch the real ones.
#[derive(Debug, Clone)]
pub struct Paths {
    pub home: PathBuf,
    pub app_support: PathBuf,
    pub applications: PathBuf,
    pub claude_app: PathBuf,
    /// Orca (orca.dev). Only used on macOS.
    pub orca_app: PathBuf,
}

impl Paths {
    #[cfg(target_os = "macos")]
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

    /// `app_support` is %APPDATA%: only the app's own files go there, never a profile's,
    /// because Windows redirects what packaged Claude writes under AppData.
    /// `claude_app` is the package folder found at start; launching looks it up again.
    #[cfg(windows)]
    pub fn system() -> Self {
        let home = dirs::home_dir().expect("no home directory");
        let app_support = dirs::config_dir().expect("no config directory");
        Paths {
            applications: app_support.join(r"Microsoft\Windows\Start Menu\Programs\claude-profile"),
            claude_app: crate::win::claude_dir().unwrap_or_else(|| PathBuf::from(r"C:\Program Files\WindowsApps").join(crate::win::FAMILY)),
            orca_app: PathBuf::new(),
            app_support,
            home,
        }
    }

    /// Folder of a new profile's data. On Windows, outside AppData (see `system`).
    pub fn profile_dirs(&self, id: &str) -> (PathBuf, PathBuf) {
        let config = self.home.join(format!(".claude-{id}"));
        if cfg!(windows) {
            (self.home.join(".claude-profile").join(id).join("desktop"), config)
        } else {
            (self.app_support.join(format!("Claude-Profile-{id}")), config)
        }
    }
    /// Data of the profile's own Orca, next to its Claude Desktop data.
    pub fn orca_dir(&self, id: &str) -> PathBuf {
        self.app_support.join(format!("Orca-Profile-{id}"))
    }
    pub fn root(&self) -> PathBuf {
        self.app_support.join("claude-profile")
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
    /// Gateway address and key of a profile created in the app.
    pub fn gateway_env(&self, id: &str) -> PathBuf {
        self.root().join("gateways").join(format!("{id}.env"))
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub env_file: Option<PathBuf>,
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
    /// Monthly budget of a gateway. None: the one in the .env file, if any.
    #[serde(default)]
    pub budget_usd: Option<f64>,
}

fn yes() -> bool {
    true
}

impl Profile {
    pub fn is_default(&self) -> bool {
        self.id == DEFAULT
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
            Ok(s) if s.version == 1 && s.profiles.iter().any(Profile::is_default) && s.profiles.iter().all(|p| valid_id(&p.id)) => Ok(s),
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

    fn new(paths: &Paths) -> Store {
        let default = Profile {
            id: DEFAULT.into(),
            name: "Claude".into(),
            kind: Kind::Account,
            env_file: None,
            color: Color::Orange,
            icon_style: IconStyle::Color,
            desktop_dir: Some(paths.app_support.join("Claude")),
            config_dir: paths.home.join(".claude"),
            imported: false,
            login_done: false,
            last_dir: None,
            usage: true,
            budget_usd: None,
        };
        Store { version: 1, profiles: vec![default], settings: Settings::default() }
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        fs::create_dir_all(paths.root())?;
        let text = serde_json::to_vec_pretty(self).map_err(|e| Error::new("io", e))?;
        write_private(&paths.store(), &text)
    }

    pub fn get(&self, id: &str) -> Result<&Profile> {
        self.profiles.iter().find(|p| p.id == id).ok_or_else(|| Error::new("not_found", id))
    }

    pub fn get_mut(&mut self, id: &str) -> Result<&mut Profile> {
        self.profiles.iter_mut().find(|p| p.id == id).ok_or_else(|| Error::new("not_found", id))
    }

    pub fn insert(&mut self, p: Profile) -> Result<()> {
        if !valid_id(&p.id) || p.id == DEFAULT {
            return err("bad_id", p.id);
        }
        if self.get(&p.id).is_ok() {
            return err("id_taken", p.id);
        }
        self.check_name(&p.name, &p.id)?;
        self.profiles.push(p);
        Ok(())
    }

    /// Names become file names, so they must be unique and safe.
    pub fn check_name(&self, name: &str, own_id: &str) -> Result<()> {
        let bad = name.trim() != name
            || name.is_empty()
            || name.starts_with('.')
            || name.chars().count() > 40
            || name.chars().any(|c| c == '/' || c == ':' || c.is_control());
        if bad {
            return err("bad_name", name.escape_debug());
        }
        if self.profiles.iter().any(|p| p.id != own_id && p.name.to_lowercase() == name.to_lowercase()) {
            return err("name_taken", name);
        }
        Ok(())
    }
}

/// Ids become folder names.
fn valid_id(id: &str) -> bool {
    let ok = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    !id.is_empty() && !id.starts_with('-') && id.bytes().all(ok)
}

/// Opens a new file that only its owner can read. On Windows, the folders used are in the
/// user's profile, whose permissions already keep other users out.
pub fn private_options() -> fs::OpenOptions {
    #[allow(unused_mut)]
    let mut o = fs::OpenOptions::new();
    #[cfg(unix)]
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

    pub fn profile(paths: &Paths, id: &str, name: &str) -> Profile {
        let (desktop, config) = paths.profile_dirs(id);
        Profile {
            id: id.into(),
            name: name.into(),
            kind: Kind::Account,
            env_file: None,
            color: Color::Violet,
            icon_style: IconStyle::Color,
            desktop_dir: Some(desktop),
            config_dir: config,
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
    fn load_without_file_gives_default() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let s = Store::load(&p).unwrap();
        assert_eq!(s.profiles.len(), 1);
        assert_eq!(s.profiles[0].id, "default");
        assert_eq!(s.profiles[0].config_dir, p.home.join(".claude"));
        assert_eq!(s.profiles[0].desktop_dir, Some(p.app_support.join("Claude")));
    }

    #[test]
    fn corrupt_file_is_kept() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        fs::create_dir_all(p.root()).unwrap();
        // A hand-edited ".." would make the app's own folder look like a profile's copy.
        let mut s = Store::load(&p).unwrap();
        s.profiles.push(profile(&p, "..", "X"));
        let bad_id = serde_json::to_string(&s).unwrap();
        for text in ["{oops", "", r#"{"version":2,"profiles":[]}"#, r#"{"version":1,"profiles":[]}"#, &bad_id] {
            fs::write(p.store(), text).unwrap();
            assert_eq!(Store::load(&p).unwrap_err().code, "store_corrupt", "{text}");
            assert_eq!(fs::read_to_string(p.store()).unwrap(), text);
        }
    }

    #[test]
    fn insert_rejects_bad_ids_and_names() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = Store::load(&p).unwrap();
        s.insert(profile(&p, "entreprise", "Entreprise")).unwrap();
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
            assert_eq!(s.insert(profile(&p, id, name)).unwrap_err().code, code, "{id:?} {name:?}");
        }
        assert_eq!(s.profiles.len(), 2);
    }

    #[test]
    fn roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut s = Store::load(&p).unwrap();
        s.insert(profile(&p, "client-1", "Client Été")).unwrap();
        s.save(&p).unwrap();
        assert_eq!(Store::load(&p).unwrap(), s);
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(p.store()).unwrap().permissions()) & 0o777, 0o600);
        assert_eq!(s.get("client-1").unwrap().name, "Client Été");
        assert_eq!(s.get("x").unwrap_err().code, "not_found");
    }

    #[test]
    fn v010_store_loads_and_keeps_fields() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        fs::create_dir_all(p.root()).unwrap();
        fs::write(p.store(), include_str!("testdata/profiles-0.1.0.json")).unwrap();
        let s = Store::load(&p).unwrap();
        let x = s.get("entreprise").unwrap();
        assert_eq!((x.usage, x.budget_usd, x.imported, x.env_file.as_deref()), (true, None, true, Some(Path::new("/Users/x/.claude-entreprise.env"))));
        assert_eq!((s.settings.usage_minutes, s.settings.menubar.clone(), s.settings.update_check, s.settings.import_seen), (5, None, true, true));
        s.save(&p).unwrap();
        assert_eq!(Store::load(&p).unwrap(), s);
        assert_eq!(Settings::default(), Settings { import_seen: false, ..s.settings });
    }

    #[test]
    fn usage_interval_is_one_of_the_choices() {
        let every = |n| Settings { usage_minutes: n, ..Settings::default() }.interval().as_secs() / 60;
        assert_eq!([0, 1, 5, 7, 15].map(every), [5, 1, 5, 5, 15]);
    }
}
