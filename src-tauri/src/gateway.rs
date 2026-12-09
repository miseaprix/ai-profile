//! Claude Desktop's third-party inference settings (`<desktop_dir>-3p/configLibrary`).
use crate::envfile::GatewayEnv;
use crate::error::{Error, Result};
use crate::profile::write_private;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

/// The sibling folder Claude uses in gateway mode.
#[cfg(not(windows))]
pub fn dir_3p(desktop_dir: &Path) -> PathBuf {
    let mut s = desktop_dir.as_os_str().to_owned();
    s.push("-3p");
    s.into()
}

/// On Windows, Claude reads `%LOCALAPPDATA%\Claude-3p` whatever `--user-data-dir` says,
/// so each gateway profile runs with its own LOCALAPPDATA, next to its desktop folder.
#[cfg(windows)]
pub fn dir_3p(desktop_dir: &Path) -> PathBuf {
    local_dir(desktop_dir).join("Claude-3p")
}

/// LOCALAPPDATA of a gateway profile on Windows.
pub fn local_dir(desktop_dir: &Path) -> PathBuf {
    desktop_dir.parent().unwrap_or(desktop_dir).join("local")
}

#[cfg(unix)]
fn make_private(dir: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    Ok(fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?)
}

/// Inside the user's profile, already private.
#[cfg(windows)]
fn make_private(_: &Path) -> Result<()> {
    Ok(())
}

/// Reads `_meta.json` and the path of the applied settings, if any.
fn applied(lib: &Path) -> Result<(Value, Option<PathBuf>)> {
    let file = lib.join("_meta.json");
    let invalid = || Error::new("gateway_config_invalid", file.display());
    let meta: Value = match fs::read(&file) {
        Ok(b) => serde_json::from_slice(&b).map_err(|_| invalid())?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e.into()),
    };
    if !meta.is_object() {
        return Err(invalid());
    }
    let Some(id) = meta["appliedId"].as_str().filter(|id| !id.is_empty()) else {
        return Ok((meta, None));
    };
    if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err(invalid());
    }
    let config = Some(lib.join(format!("{id}.json"))).filter(|f| f.exists());
    Ok((meta, config))
}

fn write_json(file: &Path, v: &Value) -> Result<()> {
    write_private(file, v.to_string().as_bytes())
}

pub fn configured(desktop_dir: &Path) -> Result<bool> {
    Ok(applied(&dir_3p(desktop_dir).join("configLibrary"))?.1.is_some())
}

/// Writes the settings unless some are already applied. Returns whether it wrote.
pub fn ensure(desktop_dir: &Path, env: &GatewayEnv) -> Result<bool> {
    let dir = dir_3p(desktop_dir);
    let lib = dir.join("configLibrary");
    let (mut meta, config) = applied(&lib)?;
    if config.is_some() {
        return Ok(false);
    }
    fs::create_dir_all(&lib)?;
    for d in [&dir, &lib] {
        make_private(d)?;
    }
    let id = uuid::Uuid::new_v4().to_string();
    let settings = json!({
        "inferenceProvider": "gateway",
        "inferenceGatewayBaseUrl": env.base_url,
        "inferenceGatewayApiKey": env.token,
        "inferenceCredentialKind": "static",
        // The copy is refreshed from Claude.app instead: a self-update can reopen it on the default profile.
        "disableAutoUpdates": true,
    });
    write_json(&lib.join(format!("{id}.json")), &settings)?;
    let mut entries = meta["entries"].as_array().cloned().unwrap_or_default();
    entries.push(json!({ "id": id, "name": "Default" }));
    meta["appliedId"] = json!(id);
    meta["entries"] = json!(entries);
    write_json(&lib.join("_meta.json"), &meta)?;
    Ok(true)
}

/// Replaces URL and key in the applied settings and keeps everything else.
pub fn update_key(desktop_dir: &Path, env: &GatewayEnv) -> Result<()> {
    let (_, Some(file)) = applied(&dir_3p(desktop_dir).join("configLibrary"))? else {
        return ensure(desktop_dir, env).map(|_| ());
    };
    let mut v: Value = serde_json::from_slice(&fs::read(&file)?).unwrap_or_default();
    if !v.is_object() {
        return Err(Error::new("gateway_config_invalid", file.display()));
    }
    v["inferenceGatewayBaseUrl"] = json!(env.base_url);
    v["inferenceGatewayApiKey"] = json!(env.token);
    if v.get("disableAutoUpdates").is_none() {
        v["disableAutoUpdates"] = json!(true);
    }
    write_json(&file, &v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(token: &str) -> GatewayEnv {
        GatewayEnv { base_url: "https://gw.test".into(), token: token.into(), model: None }
    }
    #[cfg(unix)]
    fn mode(p: &Path) -> u32 {
        std::os::unix::fs::PermissionsExt::mode(&fs::metadata(p).unwrap().permissions()) & 0o777
    }
    /// Windows keeps privacy through the folder's permissions.
    #[cfg(windows)]
    fn mode(p: &Path) -> u32 {
        if p.is_dir() { 0o700 } else { 0o600 }
    }
    fn json(p: &Path) -> Value {
        serde_json::from_slice(&fs::read(p).unwrap()).unwrap()
    }

    #[test]
    fn fresh_config_is_written_privately() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("Claude-X");
        assert!(ensure(&dir, &env("k1")).unwrap());
        let lib = dir_3p(&dir).join("configLibrary");
        #[cfg(not(windows))]
        assert_eq!(lib, d.path().join("Claude-X-3p/configLibrary"));
        #[cfg(windows)]
        assert_eq!(lib, d.path().join(r"local\Claude-3p\configLibrary"));
        let meta = json(&lib.join("_meta.json"));
        let id = meta["appliedId"].as_str().unwrap();
        assert_eq!(meta, json!({"appliedId": id, "entries": [{"id": id, "name": "Default"}]}));
        let file = lib.join(format!("{id}.json"));
        assert_eq!(
            json(&file),
            json!({"inferenceProvider": "gateway", "inferenceGatewayBaseUrl": "https://gw.test",
                   "inferenceGatewayApiKey": "k1", "inferenceCredentialKind": "static", "disableAutoUpdates": true})
        );
        assert_eq!([mode(&file), mode(&lib.join("_meta.json"))], [0o600; 2]);
        assert_eq!([mode(&lib), mode(lib.parent().unwrap())], [0o700; 2]);
    }

    #[test]
    fn existing_config_is_kept_and_key_update_preserves_the_rest() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("Claude-X");
        let lib = dir_3p(&dir).join("configLibrary");
        fs::create_dir_all(&lib).unwrap();
        fs::write(lib.join("_meta.json"), r#"{"appliedId":"abc-1","entries":[{"id":"abc-1","name":"Mien"}]}"#).unwrap();
        let file = lib.join("abc-1.json");
        fs::write(&file, r#"{"inferenceProvider":"gateway","inferenceGatewayApiKey":"old","autre":1}"#).unwrap();
        let before = fs::read(&file).unwrap();

        assert!(!ensure(&dir, &env("new")).unwrap());
        assert_eq!(fs::read(&file).unwrap(), before);

        update_key(&dir, &env("new")).unwrap();
        let v = json(&file);
        assert_eq!((&v["inferenceGatewayApiKey"], &v["inferenceGatewayBaseUrl"], &v["autre"]), (&json!("new"), &json!("https://gw.test"), &json!(1)));
        assert_eq!(v["disableAutoUpdates"], json!(true));
        assert_eq!(mode(&file), 0o600);
    }

    #[test]
    fn unsafe_or_broken_config_is_refused() {
        for meta in [r#"{"appliedId":"../x"}"#, "{oops"] {
            let d = tempfile::tempdir().unwrap();
            let dir = d.path().join("Claude-X");
            let lib = dir_3p(&dir).join("configLibrary");
            fs::create_dir_all(&lib).unwrap();
            fs::write(lib.join("_meta.json"), meta).unwrap();
            assert_eq!(ensure(&dir, &env("k")).unwrap_err().code, "gateway_config_invalid");
            assert_eq!(update_key(&dir, &env("k")).unwrap_err().code, "gateway_config_invalid");
            assert_eq!(fs::read_dir(&lib).unwrap().count(), 1);
        }
    }
}
