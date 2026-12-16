//! Hides secrets in anything shown to the user. When in doubt, hides.
use serde_json::{Map, Value};

pub const HIDDEN: &str = "••••••";

/// Keys the app knows: hidden wherever they appear.
pub struct Mask(Vec<String>);

const SENSITIVE: &[&str] = &[
    "token", "secret", "password", "passwd", "passphrase", "apikey", "accesskey", "privatekey", "credential", "authorization", "cookie", "bearer", "header", "jwt",
    "connectionstring", "dsn", "webhook", "signature",
];
/// How well-known keys start.
const PREFIXES: &[&str] = &["sk-", "sk_", "pk_", "rk_", "ghp_", "gho_", "ghu_", "ghs_", "github_pat_", "glpat-", "xox", "xapp-", "AKIA", "ASIA", "AIza", "ntn_", "hf_", "npm_", "pypi-", "eyJ", "whsec_", "lin_api_", "ATATT", "dop_v1_"];
/// Variables of the harnesses themselves: their value is worth showing when the name is not sensitive.
const KNOWN_VARS: &[&str] = &["ANTHROPIC_", "CLAUDE_", "CODEX_", "AI_PROFILE_", "DISABLE_", "ENABLE_"];

fn letters(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn sensitive(name: &str) -> bool {
    let n = letters(name);
    SENSITIVE.iter().any(|s| n.contains(s)) || ["auth", "pat", "pwd", "pass"].contains(&n.as_str()) || ["key", "auth", "pwd"].iter().any(|s| n.ends_with(s)) && !n.ends_with("hotkey")
}

fn is_env_map(name: &str) -> bool {
    let n = letters(name);
    n == "set" || ["env", "environment", "envvars", "environmentvariables"].iter().any(|s| n.ends_with(s))
}

/// Long and mixed enough to be a key rather than a word.
fn random(word: &str, length: usize) -> bool {
    word.len() >= length && word.bytes().any(|b| b.is_ascii_digit()) && word.bytes().any(|b| b.is_ascii_alphabetic())
}

fn looks_secret(word: &str) -> bool {
    let start = word.trim_start_matches(|c: char| !c.is_alphanumeric());
    let dense = start.len() >= 32 && !start.contains(['/', '.', ':']) && start.bytes().filter(u8::is_ascii_digit).count() > 2 && start.bytes().any(|b| b.is_ascii_uppercase()) && start.bytes().any(|b| b.is_ascii_lowercase());
    dense || (start.len() >= 12 && PREFIXES.iter().any(|p| start.starts_with(p))) || word.split(|c: char| !c.is_alphanumeric()).any(|w| random(w, 20))
}

/// A word, or a path where only the parts that look like a key are hidden.
fn word_or_path(word: &str) -> String {
    let parts = || word.split('/').map(|x| if looks_secret(x) { HIDDEN } else { x });
    if looks_secret(word) && !parts().any(|x| x == HIDDEN) { HIDDEN.into() } else { parts().collect::<Vec<_>>().join("/") }
}

/// Scheme, host and path stay readable. Whatever can carry a key does not.
fn url(text: &str) -> String {
    let (scheme, rest) = text.split_once("://").unwrap_or(("", text));
    let (rest, fragment) = rest.split_once('#').map_or((rest, ""), |(r, _)| (r, "#••••••"));
    let (rest, query) = rest.split_once('?').map_or((rest, None), |(r, q)| (r, Some(q)));
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let host = host.rsplit_once('@').map_or(host.to_string(), |(_, h)| format!("{HIDDEN}@{h}"));
    let path: Vec<&str> = path.split('/').map(|x| if random(x, 16) || looks_secret(x) { HIDDEN } else { x }).collect();
    let query = query.map(|q| q.split('&').map(|x| x.split_once('=').map_or(HIDDEN.into(), |(k, _)| format!("{k}={HIDDEN}"))).collect::<Vec<_>>().join("&"));
    format!("{scheme}://{host}{}{}{fragment}", path.join("/"), query.map_or(String::new(), |q| format!("?{q}")))
}

impl Mask {
    pub fn new(known: Vec<String>) -> Self {
        // Too short to be told from an ordinary word.
        Mask(known.into_iter().filter(|k| k.len() >= 6).collect())
    }

    /// A command line, a header or a sentence: hides the values, keeps the words around them.
    pub fn text(&self, text: &str) -> String {
        let text = self.0.iter().fold(text.to_string(), |t, k| t.replace(k.as_str(), HIDDEN));
        let quote = |c: char| matches!(c, '"' | '\'' | '`');
        let end = |c: char| c.is_whitespace() || quote(c);
        let delimiter = |c: char| end(c) || matches!(c, ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '|' | '&' | '\\');
        let (mut out, mut rest) = (String::new(), text.as_str());
        // `hide`: a secret comes next. `named`: the last word was the name of one.
        // `line`: up to the end of the line, as after a header's name.
        let (mut hide, mut named, mut line) = (false, false, false);
        // The outer quote: a value with spaces ends with it.
        let mut open = None;
        while let Some(c) = rest.chars().next() {
            let after = &rest[c.len_utf8()..];
            if hide && quote(c) && open != Some(c) {
                let (_, next) = after.split_once(c).unwrap_or(("", ""));
                out.extend([&c.to_string(), HIDDEN, &c.to_string()]);
                (rest, hide, named) = (next, false, false);
                continue;
            }
            if quote(c) {
                open = if open == Some(c) { None } else { open.or(Some(c)) };
                hide = false;
            }
            if end(c) || (c == '\\' && after.starts_with(quote)) || (!hide && delimiter(c)) {
                out.push(c);
                rest = after;
                continue;
            }
            let long = &rest[..rest.find(end).unwrap_or(rest.len())];
            if hide {
                let scheme = ["bearer", "basic", "token", "=", ":"].contains(&long.to_lowercase().as_str());
                let stop = |x: char| if open.is_some() { open == Some(x) } else if line { x == '\n' || quote(x) } else { end(x) };
                let long = if scheme { long } else { &rest[..rest.find(stop).unwrap_or(rest.len())] };
                out.push_str(if scheme { long } else { HIDDEN });
                rest = &rest[long.len()..];
                // `abc"def"` is one value.
                (hide, named) = (scheme || rest.starts_with(|x| quote(x) && open != Some(x)), false);
                continue;
            }
            // An address is read whole: it can hold delimiters.
            let address = long.find("://").map(|i| long[..i].rfind(|c: char| !c.is_ascii_alphanumeric() && !"+-.".contains(c)).map_or(0, |j| j + long[j..].chars().next().map_or(1, char::len_utf8)));
            if address == Some(0) {
                out.push_str(&url(long));
                (rest, named) = (&rest[long.len()..], false);
                continue;
            }
            let word = &long[..long.find(delimiter).unwrap_or(long.len()).min(address.unwrap_or(long.len()))];
            if let Some(i) = word.find(['=', ':']) {
                let name = &word[..i];
                // `name=value`, `name: value`, or `"name": value`.
                hide = sensitive(name) || (name.is_empty() && named);
                out.push_str(&word_or_path(name));
                line = &word[i..=i] == ":";
                out.push_str(&word[i..=i]);
                (rest, named) = (&rest[i + 1..], false);
                continue;
            }
            (named, line) = (sensitive(word), false);
            hide = word.eq_ignore_ascii_case("bearer") || word == "-u" || (word.starts_with('-') && named);
            out.push_str(&word_or_path(word));
            rest = &rest[word.len()..];
        }
        out
    }

    /// Arguments: the one after `--token` is hidden too.
    pub fn args(&self, args: &[String]) -> Vec<String> {
        let flag = |a: &String| a == "-u" || (a.starts_with('-') && !a.contains('=') && sensitive(a));
        args.iter().enumerate().map(|(i, a)| if i > 0 && flag(&args[i - 1]) { HIDDEN.into() } else { self.text(a) }).collect()
    }

    /// An environment variable. Any name is possible, so only values known to be harmless are shown.
    pub fn var(&self, name: &str, value: &str) -> String {
        let plain = value.is_empty() || value.parse::<f64>().is_ok() || ["true", "false"].contains(&value) || value.starts_with(['/', '~']) || value.contains("://") || KNOWN_VARS.iter().any(|p| name.starts_with(p));
        match self.field(name, &value.into()) {
            Value::String(v) if plain => v,
            _ => HIDDEN.into(),
        }
    }

    fn hidden(&self, v: &Value) -> Value {
        match v {
            Value::Null | Value::Bool(_) => v.clone(),
            Value::String(s) if s.is_empty() => v.clone(),
            Value::String(_) | Value::Number(_) => HIDDEN.into(),
            Value::Array(a) => a.iter().map(|x| self.hidden(x)).collect(),
            Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (self.text(k), self.hidden(x))).collect()),
        }
    }

    /// The value of `name` in a settings file.
    fn field(&self, name: &str, v: &Value) -> Value {
        let n = letters(name);
        // Names a variable, a kind or a program, not a key.
        let names_one = n.starts_with("env") || n.ends_with("envvar") || n.ends_with("envkey");
        let variable = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
        let count = n.contains("tokens") && (v.is_number() || v.as_str().is_some_and(|s| s.len() < 10 && s.bytes().all(|b| b.is_ascii_digit())));
        let harmless = count || ["kind", "type", "helper"].iter().any(|s| n.ends_with(s)) && v.is_string() || names_one && v.as_str().is_some_and(variable);
        if sensitive(name) && !harmless { self.hidden(v) } else { self.value(v) }
    }

    pub fn value(&self, v: &Value) -> Value {
        match v {
            Value::String(s) => self.text(s).into(),
            Value::Array(a) => {
                let flag = |x: &Value| x.as_str().is_some_and(|a| a == "-u" || (a.starts_with('-') && !a.contains('=') && sensitive(a)));
                a.iter().enumerate().map(|(i, x)| if i > 0 && flag(&a[i - 1]) { self.hidden(x) } else { self.value(x) }).collect()
            }
            Value::Object(o) => {
                // {"name": "API_KEY", "value": "…"}
                let named = ["name", "key"].iter().filter_map(|k| o.get(*k)?.as_str()).any(sensitive);
                let field = |(k, x): (&String, &Value)| {
                    let x = match x {
                        Value::Object(vars) if is_env_map(k) => Value::Object(vars.iter().map(|(k, x)| (self.text(k), self.env(k, x))).collect::<Map<_, _>>()),
                        x if named && k == "value" => self.hidden(x),
                        x => self.field(k, x),
                    };
                    (self.text(k), x)
                };
                Value::Object(o.iter().map(field).collect())
            }
            _ => v.clone(),
        }
    }

    fn env(&self, name: &str, v: &Value) -> Value {
        match v {
            Value::String(s) => self.var(name, s).into(),
            // Variables by agent: {"codex": {"NAME": "…"}}
            Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (self.text(k), self.env(k, x))).collect()),
            v => self.field(name, v),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn no_secret_is_left_in_settings() {
        // Every secret holds "LEAK".
        let v = json!({
            "apiKey": "LEAK", "API-KEY": "LEAK", "key": "LEAK", "auth": {"user": "LEAK", "list": ["LEAK", 1234]}, "refresh_token": "LEAK", "pin_password": 4821, "env_key": "LEAK value", "sessionCookie": "LEAK",
            "headers": {"X-Anything": "LEAK"}, "http_headers": {"X": "LEAK"},
            "mcpServers": {"x": {"command": "npx", "args": ["-y", "server", "--api-key", "LEAK", "--token=LEAK", "-u", "me:LEAK"], "env": {"NOTION": "LEAK", "DB": "postgres://u:LEAK@db.test/x?password=LEAK"}, "url": "https://u:LEAK@mcp.test/s/LEAK5f3a9c1b7d2e4f60/mcp?k=LEAK&b=LEAK#LEAK"}},
            "agentDefaultEnv": {"codex": {"ANY": "LEAK"}},
            "vars": [{"name": "MY_TOKEN", "value": "LEAK"}],
            "hooks": [
                {"command": "curl -H 'Authorization: Bearer LEAK' -H \"X-Api-Key: LEAK LEAK\" https://x.test/hook?t=LEAK&b=(LEAK)"},
                {"command": "PASSWORD='LEAK LEAK' TOKEN=LEAK,LEAK;LEAK run --password LEAK -u me:LEAK --secret \"LEAK LEAK\""},
                {"command": "TOKEN=LEAK\"LEAK LEAK\" x; curl -H Authorization:LEAK -H 'Cookie: a=LEAK; b=LEAK'"},
                {"command": "echo '{\"token\": \"LEAK\", \"password\" : \"LEAK\"}' | x \\\"secret\\\":\\\"LEAK\\\""},
            ],
            "note": "see sk-ant-api03-LEAK and ghp_LEAKLEAK1234 or LEAKa8f5f167f44f4964e6c998dee827110c, known-LEAK",
            "sk-ant-api03-LEAK": 1,
        });
        let m = Mask::new(vec!["known-LEAK".into()]);
        let got = serde_json::to_string_pretty(&m.value(&v)).unwrap();
        assert!(!got.contains("LEAK") && !got.contains("4821") && !got.contains("1234"), "{got}");
        for kept in ["\"NOTION\"", "db.test/x", "mcp.test/s/", "Authorization: Bearer", "--password", "npx", "X-Anything"] {
            assert!(got.contains(kept), "{kept}: {got}");
        }
    }

    #[test]
    fn ordinary_settings_stay_readable() {
        let v = json!({
            "model": "claude-opus-4-5-20251101", "env": {"CLAUDE_CODE_MAX_OUTPUT_TOKENS": "32000", "ANTHROPIC_BASE_URL": "https://gw.test/v1", "DEBUG": "true", "DIR": "/Users/x"},
            "permissions": {"allow": ["Bash(git status:*)", "mcp__github__list_issues"], "defaultMode": "acceptEdits"}, "maxTokens": 8000, "inferenceCredentialKind": "static",
            "env_key": "AI_PROFILE_API_KEY", "apiKeyHelper": "~/bin/key.sh", "agentWorkspaceTrustEnabled": false, "token": "", "none": null,
            "agentCmdOverrides": {"codex": "/Users/x/.ai-profile/acme/orca/codex"}, "id": "0d0c4f4a-8a53-4a3e-9d57-1c2f6a7b8c9d",
        });
        assert_eq!(Mask::new(vec![]).value(&v), v);
    }

    #[test]
    fn variables_and_arguments() {
        let m = Mask::new(vec![]);
        assert_eq!(m.var("ANTHROPIC_AUTH_TOKEN", "abc"), HIDDEN);
        assert_eq!(m.var("ANTHROPIC_MODEL", "m1"), "m1");
        assert_eq!(m.var("ANYTHING", "abc"), HIDDEN);
        assert_eq!(m.args(&["claude".into(), "--model".into(), "m1".into(), "--key".into(), "abc".into()]), ["claude", "--model", "m1", "--key", HIDDEN]);
        // Nothing to cut a letter in half.
        assert_eq!(m.text("é=à ”://x «https://h.test/é»"), "é=à ”://x «https://h.test/é»");
    }
}
