//! macOS: copies of Claude.app, Finder icons, launchers, and running instances.
use crate::error::{Result, err};
use crate::icon;
use crate::profile::{Paths, Config};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const LAUNCHER_ID: &str = "local.ai-profile.launcher.";
/// claude-profile's launchers open the same profiles under the same names.
const OTHER_LAUNCHER_ID: &str = "local.claude-profile.launcher.";

pub fn version(app: &Path) -> Option<String> {
    plist_value(app, "CFBundleShortVersionString")
}

fn plist_value(app: &Path, key: &str) -> Option<String> {
    let out = Command::new("/usr/bin/plutil").args(["-extract", key, "raw", "-o", "-"]).arg(app.join("Contents/Info.plist")).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Never goes back: a copy that updated itself past Claude.app is kept.
pub fn needs_refresh(copy: Option<&str>, source: &str) -> bool {
    let numbers = |v: &str| v.split('.').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u64>>();
    copy.is_none_or(|c| numbers(c) < numbers(source))
}

fn apps_in(dir: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    entries.map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "app")).collect()
}

pub fn current_copy(paths: &Paths, id: &str) -> Option<PathBuf> {
    apps_in(&paths.apps(id)).into_iter().next()
}

/// Where `ensure_copy` puts the profile's copy of Claude.
pub fn copy_path(paths: &Paths, p: &Config) -> PathBuf {
    paths.apps(&p.id).join(format!("Claude {}.app", p.name))
}

/// Returns the profile's copy of Claude, created, refreshed or renamed if needed,
/// and whether it had to keep the original icon. The profile must not be running.
pub fn ensure_copy(paths: &Paths, p: &Config) -> Result<(PathBuf, bool)> {
    let Some(source) = version(&paths.claude_app) else {
        return err("claude_missing", paths.claude_app.display());
    };
    let dir = paths.apps(&p.id);
    let app = copy_path(paths, p);
    let current = current_copy(paths, &p.id);
    if let Some(current) = &current
        && !needs_refresh(version(current).as_deref(), &source)
    {
        if *current != app {
            fs::rename(current, &app)?;
        }
        return Ok((app, false));
    }
    // Prepared aside, so that a failure leaves the previous copy usable.
    let staging = dir.join("new");
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    fs::create_dir_all(&staging)?;
    let fresh = staging.join("copy.app");
    // -c: APFS clone, takes almost no disk space.
    let out = Command::new("/bin/cp").arg("-cR").arg(&paths.claude_app).arg(&fresh).output()?;
    if !out.status.success() {
        return err("copy_failed", String::from_utf8_lossy(&out.stderr).trim());
    }
    let plain = apply_icon(paths, &p.id, &fresh)?;
    if let Some(current) = current {
        fs::remove_dir_all(current)?;
    }
    fs::rename(&fresh, &app)?;
    fs::remove_dir_all(&staging)?;
    Ok((app, plain))
}

/// Sets the profile's icon on its copy. Anthropic's signature must stay valid:
/// otherwise the icon is removed and `true` is returned.
pub fn apply_icon(paths: &Paths, id: &str, app: &Path) -> Result<bool> {
    let png = paths.icon(id);
    let set = png.exists() && set_icon(app, Some(&png));
    if set && signature_ok(app) {
        return Ok(false);
    }
    set_icon(app, None);
    if signature_ok(app) { Ok(true) } else { err("copy_failed", "codesign") }
}

fn signature_ok(app: &Path) -> bool {
    Command::new("/usr/bin/codesign").args(["--verify", "--deep"]).arg(app).output().is_ok_and(|o| o.status.success())
}

fn set_icon(app: &Path, png: Option<&Path>) -> bool {
    use objc2::AnyThread;
    use objc2_app_kit::{NSImage, NSWorkspace, NSWorkspaceIconCreationOptions};
    use objc2_foundation::NSString;
    let text = |p: &Path| NSString::from_str(&p.to_string_lossy());
    let image = png.and_then(|p| NSImage::initWithContentsOfFile(NSImage::alloc(), &text(p)));
    if png.is_some() && image.is_none() {
        return false;
    }
    NSWorkspace::sharedWorkspace().setIcon_forFile_options(image.as_deref(), &text(app), NSWorkspaceIconCreationOptions(0))
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Quotes a value for a shell script.
pub fn sh(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

pub fn launchers(paths: &Paths, id: &str) -> Vec<PathBuf> {
    let own = format!("{LAUNCHER_ID}{id}");
    apps_in(&paths.applications).into_iter().filter(|a| plist_value(a, "CFBundleIdentifier").as_deref() == Some(&own)).collect()
}

pub fn launcher_path(paths: &Paths, name: &str) -> PathBuf {
    paths.applications.join(format!("Claude {name}.app"))
}

pub fn launcher_is_current(paths: &Paths, p: &Config, exe: &Path) -> bool {
    let script = launcher_path(paths, &p.name).join("Contents/MacOS/launch");
    fs::read_to_string(script).is_ok_and(|s| s.contains(&format!("({} app {} ", sh(&exe.to_string_lossy()), p.id)))
}

/// Small app found by Spotlight as "Claude <Name>". It runs `ai-profile app <id>`.
pub fn write_launcher(paths: &Paths, p: &Config, exe: &Path) -> Result<()> {
    let app = launcher_path(paths, &p.name);
    let own = launchers(paths, &p.id);
    let foreign = app.exists() && !own.contains(&app);
    let other = foreign && plist_value(&app, "CFBundleIdentifier").is_some_and(|id| id.starts_with(OTHER_LAUNCHER_ID));
    if foreign && !other {
        return err("launcher_exists", app.display());
    }
    for old in own {
        fs::remove_dir_all(old)?;
    }
    if other {
        return Ok(());
    }
    let contents = app.join("Contents");
    fs::create_dir_all(contents.join("MacOS"))?;
    fs::create_dir_all(contents.join("Resources"))?;
    let name = xml(&format!("Claude {}", p.name));
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>{name}</string>
<key>CFBundleDisplayName</key><string>{name}</string>
<key>CFBundleExecutable</key><string>launch</string>
<key>CFBundleIdentifier</key><string>{LAUNCHER_ID}{id}</string>
<key>CFBundleIconFile</key><string>icon.icns</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSUIElement</key><true/>
</dict></plist>
"#,
        id = p.id
    );
    // First: the identifier is what allows a half-written launcher to be removed.
    fs::write(contents.join("Info.plist"), plist)?;
    if paths.icon(&p.id).exists() {
        icon::to_icns(&paths.icon(&p.id), &contents.join("Resources/icon.icns"))?;
    }
    let script = format!(
        "#!/bin/bash\nout=$({exe} app {id} 2>&1) || /usr/bin/osascript -e 'on run argv' -e 'display alert \"ai-profile\" message (item 1 of argv)' -e 'end run' -- \"$out\"\n",
        exe = sh(&exe.to_string_lossy()),
        id = p.id
    );
    write_script(&contents.join("MacOS/launch"), &script)
}

pub fn write_script(file: &Path, text: &str) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::write(file, text)?;
    Ok(fs::set_permissions(file, fs::Permissions::from_mode(0o700))?)
}

pub fn remove_launcher(paths: &Paths, id: &str) -> Result<()> {
    for app in launchers(paths, id) {
        fs::remove_dir_all(app)?;
    }
    Ok(())
}

/// Asks the app to quit, as Cmd+Q does. Never forces.
pub fn terminate(pid: i32) -> bool {
    objc2_app_kit::NSRunningApplication::runningApplicationWithProcessIdentifier(pid).is_some_and(|a| a.terminate())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testing::*;

    #[test]
    fn copy_is_refreshed_only_when_older() {
        assert!(needs_refresh(None, "18.2"));
        assert!(needs_refresh(Some("6.28899.6"), "18.35363.2"));
        assert!(needs_refresh(Some("18.9.0"), "18.10.0"));
        assert!(!needs_refresh(Some("18.35363.2"), "18.35363.2"));
        assert!(!needs_refresh(Some("19.0.0"), "18.35363.2"));
    }

    /// A tiny signed app standing in for Claude.app.
    fn fake_claude(app: &Path, version: &str) {
        let _ = fs::remove_dir_all(app);
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::copy("/usr/bin/true", app.join("Contents/MacOS/Claude")).unwrap();
        fs::write(
            app.join("Contents/Info.plist"),
            format!("<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>Claude</string><key>CFBundleIdentifier</key><string>test.claude</string><key>CFBundlePackageType</key><string>APPL</string><key>CFBundleShortVersionString</key><string>{version}</string></dict></plist>"),
        )
        .unwrap();
        assert!(Command::new("codesign").args(["-f", "-s", "-"]).arg(app).output().unwrap().status.success());
    }

    #[test]
    fn copy_lifecycle() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut x = config(&p, "entreprise", "Entreprise");
        assert_eq!(ensure_copy(&p, &x).unwrap_err().code, "claude_missing");

        fake_claude(&p.claude_app, "2.0");
        fs::create_dir_all(p.root().join("icons")).unwrap();
        image::RgbaImage::from_pixel(64, 64, image::Rgba([90, 0, 200, 255])).save(p.icon("entreprise")).unwrap();
        let (app, plain) = ensure_copy(&p, &x).unwrap();
        assert_eq!((app.clone(), plain), (p.apps("entreprise").join("Claude Entreprise.app"), false));
        assert!(app.join("Icon\r").exists());
        assert!(!p.claude_app.join("Icon\r").exists());

        fake_claude(&p.claude_app, "10.0");
        ensure_copy(&p, &x).unwrap();
        assert_eq!(version(&app).as_deref(), Some("10.0"));

        fake_claude(&p.claude_app, "9.0");
        x.name = "Entreprise 2".into();
        let (renamed, _) = ensure_copy(&p, &x).unwrap();
        assert_eq!(version(&renamed).as_deref(), Some("10.0"));
        assert_eq!(renamed, p.apps("entreprise").join("Claude Entreprise 2.app"));
        assert!(!app.exists());
    }

    #[test]
    fn launcher_of_claude_profile_is_left_in_place() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let x = config(&p, "compagnie", "Compagnie");
        let app = launcher_path(&p, "Compagnie");
        fs::create_dir_all(app.join("Contents")).unwrap();
        let plist = |id: &str| format!("<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>{id}</string></dict></plist>");
        let file = app.join("Contents/Info.plist");
        fs::write(&file, plist("local.claude-profile.launcher.compagnie")).unwrap();
        write_launcher(&p, &x, Path::new("/x/ai-profile")).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), plist("local.claude-profile.launcher.compagnie"));
        assert!(!app.join("Contents/MacOS").exists() && launchers(&p, "compagnie").is_empty());
        fs::write(&file, plist("com.other")).unwrap();
        assert_eq!(write_launcher(&p, &x, Path::new("/x/ai-profile")).unwrap_err().code, "launcher_exists");
    }

    #[test]
    fn launcher_escapes_names() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let x = config(&p, "rd", "R&D \"x\" <1>");
        write_launcher(&p, &x, Path::new("/tmp/it's here/ai-profile")).unwrap();
        let app = p.applications.join("Claude R&D \"x\" <1>.app");
        let ok = |c: &mut Command| assert!(c.output().unwrap().status.success());
        ok(Command::new("plutil").arg("-lint").arg(app.join("Contents/Info.plist")));
        ok(Command::new("bash").arg("-n").arg(app.join("Contents/MacOS/launch")));
    }

    #[test]
    fn half_written_launcher_can_be_removed() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        fs::create_dir_all(p.root().join("icons")).unwrap();
        fs::write(p.icon("a"), "not an image").unwrap();
        assert_eq!(write_launcher(&p, &config(&p, "a", "A"), Path::new("/x")).unwrap_err().code, "icon_failed");
        remove_launcher(&p, "a").unwrap();
        assert!(!launcher_path(&p, "A").exists());
    }

    #[test]
    fn launcher_never_replaces_another_app_and_follows_renames() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let exe = Path::new("/x/ai-profile");
        let foreign = p.applications.join("Claude Mine.app/Contents");
        fs::create_dir_all(&foreign).unwrap();
        fs::write(foreign.join("Info.plist"), "other").unwrap();
        let mut x = config(&p, "a", "Mine");
        assert_eq!(write_launcher(&p, &x, exe).unwrap_err().code, "launcher_exists");
        assert_eq!(fs::read_to_string(foreign.join("Info.plist")).unwrap(), "other");

        x.name = "One".into();
        write_launcher(&p, &x, exe).unwrap();
        write_launcher(&p, &config(&p, "a-b", "Other"), exe).unwrap();
        x.name = "Two".into();
        write_launcher(&p, &x, exe).unwrap();
        let exists = |n: &str| p.applications.join(n).exists();
        assert_eq!([exists("Claude One.app"), exists("Claude Two.app"), exists("Claude Other.app")], [false, true, true]);
        remove_launcher(&p, "a").unwrap();
        assert_eq!([exists("Claude Two.app"), exists("Claude Other.app"), exists("Claude Mine.app")], [false, true, true]);
    }
}
