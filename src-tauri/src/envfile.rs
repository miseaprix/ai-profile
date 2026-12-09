//! Reads gateway settings from a shell-style .env file without running it.
use crate::error::{Error, Result, err};
use std::path::Path;

/// No Debug on purpose: the token must not end up in a log.
pub struct GatewayEnv {
    pub base_url: String,
    pub token: String,
    pub model: Option<String>,
}

fn value(text: &str, key: &str) -> Option<String> {
    let raw = text.lines().rev().find_map(|line| {
        let line = line.trim();
        let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
        line.strip_prefix(key)?.strip_prefix('=')
    })?;
    let value = match raw.chars().next() {
        Some(q @ ('"' | '\'')) => raw[1..].split(q).next()?,
        _ => raw.split(" #").next()?.trim(),
    };
    (!value.is_empty()).then(|| value.to_string())
}

pub fn read_gateway_env(path: &Path) -> Result<GatewayEnv> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return err("env_missing", path.display());
    };
    let need = |key: &str| value(&text, key).ok_or_else(|| Error::new("env_incomplete", key));
    let env = GatewayEnv {
        token: need("ANTHROPIC_AUTH_TOKEN")?,
        base_url: need("ANTHROPIC_BASE_URL")?,
        model: value(&text, "CLAUDE_MODEL"),
    };
    if !env.base_url.starts_with("https://") && !env.base_url.starts_with("http://") {
        return err("env_bad_url", path.display());
    }
    Ok(env)
}

/// Monthly budget in dollars: the last usable `<SOMETHING>_BUDGET` of the file, token budgets aside.
pub fn budget(path: &Path) -> Option<f64> {
    let text = std::fs::read_to_string(path).ok()?;
    let keys = text.lines().rev().filter_map(|l| l.split_once('=')?.0.split_whitespace().last());
    keys.filter(|k| k.ends_with("_BUDGET") && !["#", "THINKING", "TOKEN"].iter().any(|x| k.contains(x))).find_map(|k| value(&text, k)?.parse().ok().filter(|b: &f64| b.is_finite() && *b > 0.))
}

#[cfg(unix)]
pub fn readable_by_others(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o077 != 0)
}

/// Files in the user's profile are private by default on Windows.
#[cfg(windows)]
pub fn readable_by_others(_: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn read(text: &str) -> Result<GatewayEnv> {
        let f = tempfile::NamedTempFile::new().unwrap();
        fs::write(f.path(), text).unwrap();
        read_gateway_env(f.path())
    }

    fn fails(text: &str) -> (&'static str, String) {
        let e = read(text).err().expect("should fail");
        (e.code, e.detail)
    }

    #[test]
    fn active_key_is_used_not_the_commented_one() {
        let e = read("#export ANTHROPIC_AUTH_TOKEN=old\nexport ANTHROPIC_AUTH_TOKEN=\"new\"\n# x\n#export ANTHROPIC_AUTH_TOKEN=older\nANTHROPIC_BASE_URL='https://gw.test'\nCLAUDE_MODEL=m1\n").unwrap();
        assert_eq!((e.token.as_str(), e.base_url.as_str(), e.model.as_deref()), ("new", "https://gw.test", Some("m1")));
    }

    #[test]
    fn commented_only_token() {
        assert_eq!(fails("#ANTHROPIC_AUTH_TOKEN=x\nANTHROPIC_BASE_URL=https://a\n"), ("env_incomplete", "ANTHROPIC_AUTH_TOKEN".into()));
    }

    #[test]
    fn last_assignment_wins() {
        let e = read("ANTHROPIC_AUTH_TOKEN=a\nANTHROPIC_AUTH_TOKEN=b\r\nANTHROPIC_BASE_URL=https://a\n").unwrap();
        assert_eq!(e.token, "b");
        assert_eq!(e.model, None);
    }

    #[test]
    fn trailing_comment_is_dropped() {
        let e = read("ANTHROPIC_AUTH_TOKEN=a # mine\nANTHROPIC_BASE_URL=\"https://a/#x\" # gw\n").unwrap();
        assert_eq!((e.token.as_str(), e.base_url.as_str()), ("a", "https://a/#x"));
    }

    #[test]
    fn shell_is_not_run() {
        let d = tempfile::tempdir().unwrap();
        let x = d.path().join("X");
        let v = format!("$(touch {})", x.display());
        let e = read(&format!("ANTHROPIC_AUTH_TOKEN=\"{v}\"\nANTHROPIC_BASE_URL=https://a\n")).unwrap();
        assert_eq!(e.token, v);
        assert!(!x.exists());
    }

    #[test]
    fn bad_url_and_missing_file() {
        assert_eq!(fails("ANTHROPIC_AUTH_TOKEN=a\nANTHROPIC_BASE_URL=ftp://x\n").0, "env_bad_url");
        assert_eq!(read_gateway_env(Path::new("/nope/.env")).err().unwrap().code, "env_missing");
    }

    #[test]
    #[cfg(unix)]
    fn permissions() {
        use std::os::unix::fs::PermissionsExt;
        let f = tempfile::NamedTempFile::new().unwrap();
        fs::set_permissions(f.path(), fs::Permissions::from_mode(0o600)).unwrap();
        assert!(!readable_by_others(f.path()));
        fs::set_permissions(f.path(), fs::Permissions::from_mode(0o644)).unwrap();
        assert!(readable_by_others(f.path()));
    }

    #[test]
    fn budget_from_any_variable() {
        let f = tempfile::NamedTempFile::new().unwrap();
        let of = |text: &str| {
            fs::write(f.path(), text).unwrap();
            budget(f.path())
        };
        assert_eq!(of("A=1\n#export OLD_BUDGET=5\nexport TEAM_GPT_BUDGET=\"300\"\n"), Some(300.));
        assert_eq!(of("TEAM_BUDGET=300 # per month"), Some(300.));
        for bad in ["X_BUDGET=abc", "X_BUDGET=-3", "X_BUDGET=0", "X_BUDGET=inf", "BUDGET_X=3", "MAX_THINKING_BUDGET=10000", "TOKEN_BUDGET=9"] {
            assert_eq!(of(bad), None, "{bad}");
        }
    }
}
