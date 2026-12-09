//! Finds what the earlier setup scripts created, and adds it without moving anything.
use crate::error::{Result, err};
use crate::profile::{Color, IconStyle, Kind, Paths, Profile, Store};
use crate::{manage, os};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct Candidate {
    pub profile: Profile,
    pub checked: bool,
    #[serde(skip)]
    pub icon: Option<PathBuf>,
    /// Earlier Code tab sessions stay in ~/.claude.
    pub history_notice: bool,
}

pub fn scan(paths: &Paths, store: &Store) -> Vec<Candidate> {
    let entreprise_env = paths.home.join(".claude-entreprise.env");
    let candidate = |id: &str, name: &str, color, env: PathBuf, desktop: Option<&str>| Candidate {
        profile: Profile {
            id: id.into(),
            name: name.into(),
            kind: Kind::Gateway,
            env_file: Some(env),
            color,
            icon_style: if desktop.is_some() { IconStyle::Badge } else { IconStyle::Color },
            desktop_dir: desktop.map(|d| paths.app_support.join(d)),
            config_dir: paths.home.join(format!(".claude-{id}")),
            imported: true,
            login_done: false,
            last_dir: None,
            usage: true,
            budget_usd: None,
        },
        checked: id == "entreprise",
        icon: desktop.map(|d| paths.applications.join(format!("{d}.app/Contents/Resources/entreprise.icns"))).filter(|f| f.exists()),
        history_notice: desktop.is_some(),
    };
    let mut found = vec![
        candidate("entreprise", "Entreprise", Color::Blue, entreprise_env.clone(), Some("Claude-Gateway")),
        candidate("gateway-test", "Gateway Test", Color::Violet, entreprise_env, Some("Claude-Gateway-Test")),
        candidate("lmstudio", "LM Studio", Color::Green, paths.home.join(".claude-lmstudio.env"), None),
    ];
    let mut files: Vec<_> = fs::read_dir(&paths.home).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    files.sort();
    for file in files {
        if let Some(model) = file.strip_prefix(".claude-ollama-").and_then(|f| f.strip_suffix(".env")) {
            let id = format!("ollama-{}", manage::slug(model));
            found.push(candidate(&id, &format!("Ollama {model}"), Color::Cyan, paths.home.join(&file), None));
        }
    }
    found.retain(|c| {
        let p = &c.profile;
        let source = p.desktop_dir.as_ref().or(p.env_file.as_ref()).is_some_and(|f| f.exists());
        source && store.get(&p.id).is_err() && !store.profiles.iter().any(|x| x.desktop_dir.is_some() && x.desktop_dir == p.desktop_dir)
    });
    found
}

/// Icons of the earlier macOS scripts.
#[cfg(target_os = "macos")]
fn read_icon(f: &Path) -> Option<image::RgbaImage> {
    crate::icon::read_icns(f).ok()
}
#[cfg(windows)]
fn read_icon(_: &Path) -> Option<image::RgbaImage> {
    None
}

pub fn import(paths: &Paths, ids: &[String], exe: &Path) -> Result<()> {
    Store::update(paths, |store| {
        let found = scan(paths, store);
        for id in ids {
            let Some(c) = found.iter().find(|c| c.profile.id == *id) else {
                return err("not_found", id);
            };
            store.insert(c.profile.clone())?;
            match c.icon.as_deref().and_then(read_icon) {
                Some(img) => manage::save_icon(paths, id, &img)?,
                None => manage::write_icon(paths, &c.profile, None)?,
            }
            if c.profile.desktop_dir.is_some() {
                os::write_launcher(paths, &c.profile, exe)?;
            }
        }
        Ok(())
    })
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use crate::icon;
    use crate::profile::testing::*;

    #[test]
    #[cfg(target_os = "macos")]
    fn finds_and_imports_without_touching_sources() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        for x in ["Claude-Gateway", "Claude-Gateway-3p", "Claude-Gateway-Test", "Claude-Gateway-Test-3p", "Claude"] {
            fs::create_dir_all(p.app_support.join(x)).unwrap();
        }
        for x in [".claude-entreprise.env", ".claude-lmstudio.env", ".claude-ollama-Qwen3.env"] {
            fs::write(p.home.join(x), "A=1").unwrap();
        }
        fs::create_dir_all(p.home.join(".claude-secrets")).unwrap();
        let res = p.applications.join("Claude-Gateway.app/Contents/Resources");
        fs::create_dir_all(&res).unwrap();
        let png = d.path().join("i.png");
        image::RgbaImage::from_pixel(512, 512, image::Rgba([1, 2, 250, 255])).save(&png).unwrap();
        icon::to_icns(&png, &res.join("entreprise.icns")).unwrap();

        let found = scan(&p, &Store::load(&p).unwrap());
        let sup = |x: &str| Some(p.app_support.join(x));
        let got: Vec<_> = found.iter().map(|c| (c.profile.id.as_str(), c.checked, c.profile.desktop_dir.clone(), c.profile.config_dir.clone(), c.history_notice)).collect();
        assert_eq!(
            got,
            [
                ("entreprise", true, sup("Claude-Gateway"), p.home.join(".claude-entreprise"), true),
                ("gateway-test", false, sup("Claude-Gateway-Test"), p.home.join(".claude-gateway-test"), true),
                ("lmstudio", false, None, p.home.join(".claude-lmstudio"), false),
                ("ollama-qwen3", false, None, p.home.join(".claude-ollama-qwen3"), false),
            ]
        );
        assert_eq!(found[0].profile.env_file, Some(p.home.join(".claude-entreprise.env")));

        import(&p, &["entreprise".into()], Path::new("/x/claude-profile")).unwrap();
        let s = Store::load(&p).unwrap();
        assert!(s.get("entreprise").unwrap().imported);
        assert_eq!(icon::load(&p.icon("entreprise")).unwrap().get_pixel(200, 200)[2], 250);
        assert_eq!(fs::read_dir(p.app_support.join("Claude-Gateway")).unwrap().count(), 0);
        assert_eq!(fs::read_dir(p.app_support.join("Claude-Gateway-3p")).unwrap().count(), 0);
        assert!(res.join("entreprise.icns").exists() && os::launcher_path(&p, "Entreprise").exists());
        assert_eq!(scan(&p, &s).len(), 3);
        assert_eq!(import(&p, &["nope".into()], Path::new("/x")).unwrap_err().code, "not_found");
    }
}
