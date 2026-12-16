//! Codex on a root folder of its own, with the user's account or a gateway.
use crate::envfile::GatewayEnv;
use crate::error::{Error, Result};
use crate::launch::{clean_env, create_private_dir};
use crate::profile::{Config, write_private};
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::process::Command;
use toml_edit::{DocumentMut, Item, Table, value};

/// Name of the provider the app writes in Codex's config.toml.
const PROVIDER: &str = "ai-profile";
/// Variable Codex reads the gateway key from: config.toml only names it.
pub const KEY_VAR: &str = "AI_PROFILE_API_KEY";

/// Variables that would send Codex to another account or folder.
fn should_drop(key: &str) -> bool {
    ["OPENAI_API_KEY", "OPENAI_BASE_URL", "CODEX_API_KEY", "CODEX_HOME", KEY_VAR].contains(&key)
}

pub fn command(c: &Config, env: Option<&GatewayEnv>, args: &[OsString]) -> Command {
    let mut cmd = Command::new("codex");
    clean_env(&mut cmd);
    for (key, _) in std::env::vars_os().filter(|(k, _)| should_drop(&k.to_string_lossy())) {
        cmd.env_remove(key);
    }
    if !c.is_default() {
        cmd.env("CODEX_HOME", &c.config_dir);
    }
    if let Some(env) = env {
        cmd.env(KEY_VAR, &env.token);
    }
    cmd.args(args);
    cmd
}

/// Points Codex's config.toml to a gateway and keeps everything else in it.
/// `model: None` leaves the model as it is.
pub fn set_provider(dir: &Path, name: &str, base_url: &str, model: Option<&str>) -> Result<()> {
    create_private_dir(dir)?;
    let file = dir.join("config.toml");
    // Through a link: the file it leads to is the one to change.
    let file = file.canonicalize().unwrap_or(file);
    let invalid = || Error::new("codex_config_invalid", file.display());
    let mut doc: DocumentMut = match fs::read_to_string(&file) {
        Ok(text) => text.parse().map_err(|_| invalid())?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => DocumentMut::new(),
        Err(e) => return Err(e.into()),
    };
    let base = base_url.trim_end_matches('/');
    let base = base.strip_suffix("/v1").unwrap_or(base);
    let mut provider = Table::new();
    for (key, text) in [("name", name), ("base_url", &format!("{base}/v1")), ("env_key", KEY_VAR), ("wire_api", "responses")] {
        provider[key] = value(text);
    }
    let providers = doc.entry("model_providers").or_insert_with(|| {
        let mut t = Table::new();
        t.set_implicit(true);
        Item::Table(t)
    });
    providers.as_table_like_mut().ok_or_else(invalid)?.insert(PROVIDER, Item::Table(provider));
    doc["model_provider"] = value(PROVIDER);
    if let Some(model) = model {
        doc["model"] = value(model);
    }
    write_private(&file, doc.to_string().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testing::*;
    use crate::profile::{DEFAULT_CODEX, Harness, Store};

    fn args(c: &Command) -> Vec<String> {
        std::iter::once(c.get_program()).chain(c.get_args()).map(|a| a.to_string_lossy().into_owned()).collect()
    }
    fn set(c: &Command) -> Vec<(String, String)> {
        c.get_envs().filter_map(|(k, v)| Some((k.to_string_lossy().into_owned(), v?.to_string_lossy().into_owned()))).collect()
    }

    #[test]
    fn codex_command_keeps_the_key_out_of_arguments() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let s = Store::load(&p).unwrap();
        let usual = command(s.get(DEFAULT_CODEX).unwrap(), None, &["-p".into()]);
        assert_eq!((args(&usual), set(&usual)), (vec!["codex".to_string(), "-p".into()], vec![]));

        let c = Config { harness: Harness::Codex, config_dir: p.config_dir("compagnie", Harness::Codex, "compagnie-codex"), ..config(&p, "compagnie-codex", "Compagnie Codex") };
        let env = GatewayEnv { base_url: "https://gw".into(), token: "SECRET".into(), model: Some("m1".into()) };
        let got = command(&c, Some(&env), &["login".into()]);
        assert_eq!(args(&got), ["codex", "login"]);
        assert_eq!(set(&got), [("AI_PROFILE_API_KEY".to_string(), "SECRET".to_string()), ("CODEX_HOME".into(), c.config_dir.display().to_string())]);
        for k in ["OPENAI_API_KEY", "OPENAI_BASE_URL", "CODEX_API_KEY", "CODEX_HOME", "AI_PROFILE_API_KEY"] {
            assert!(should_drop(k), "{k}");
        }
        assert!(!should_drop("ORCA_PANE_KEY") && !should_drop("PATH"));
    }

    #[test]
    fn provider_is_written_and_the_rest_is_kept() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("config.toml");
        let read = || fs::read_to_string(&file).unwrap();
        fs::write(&file, "# note\n[tui]\nx = true\n").unwrap();
        set_provider(d.path(), "CompagnieGPT", "https://gw/", Some("gpt-5.4")).unwrap();
        let text = read();
        assert!(text.contains("# note") && text.contains("[tui]\nx = true"), "{text}");
        let v: toml_edit::DocumentMut = text.parse().unwrap();
        assert_eq!((v["model_provider"].as_str(), v["model"].as_str()), (Some("ai-profile"), Some("gpt-5.4")));
        let x = &v["model_providers"]["ai-profile"];
        assert_eq!(["name", "base_url", "env_key", "wire_api"].map(|k| x[k].as_str().unwrap()), ["CompagnieGPT", "https://gw/v1", "AI_PROFILE_API_KEY", "responses"]);

        // Another address, the model chosen meanwhile in Codex stays.
        set_provider(d.path(), "CompagnieGPT", "https://gw2/v1", None).unwrap();
        let v: toml_edit::DocumentMut = read().parse().unwrap();
        assert_eq!((v["model_providers"]["ai-profile"]["base_url"].as_str(), v["model"].as_str()), (Some("https://gw2/v1"), Some("gpt-5.4")));
    }

    #[test]
    fn provider_is_created_and_links_are_followed() {
        let d = tempfile::tempdir().unwrap();
        let (real, dir) = (d.path().join("dotfiles.toml"), d.path().join("codex"));
        set_provider(&dir, "X", "https://gw", None).unwrap();
        assert!(fs::read_to_string(dir.join("config.toml")).unwrap().contains("https://gw/v1"));
        fs::write(&real, "a = 1\n").unwrap();
        fs::remove_file(dir.join("config.toml")).unwrap();
        std::os::unix::fs::symlink(&real, dir.join("config.toml")).unwrap();
        set_provider(&dir, "X", "https://gw", None).unwrap();
        assert!(dir.join("config.toml").is_symlink() && fs::read_to_string(&real).unwrap().contains("a = 1"));
    }

    #[test]
    fn broken_config_toml_is_left_alone() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("config.toml");
        for text in ["[oops", "model_providers = 3\n"] {
            fs::write(&file, text).unwrap();
            assert_eq!(set_provider(d.path(), "X", "https://gw", None).unwrap_err().code, "codex_config_invalid", "{text}");
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
    }
}
