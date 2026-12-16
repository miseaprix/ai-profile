//! Runs Claude Code and curl to read usage, and GitHub for new versions.
use crate::envfile::GatewayEnv;
use crate::error::{Result, err};
use crate::launch::{clean_env, create_private_dir};
use crate::profile::{Config, Harness, Paths};
use crate::usage::{Fetched, month_reading, parse_claude, parse_gateway_page};
use chrono::{Datelike, Local, TimeZone};
use serde_json::Value;
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn unavailable(reason: &str) -> Fetched {
    Fetched::Unavailable(reason.into())
}

// ---- claude.ai accounts ----

/// An app opened from the Finder has a short PATH: also look where Claude Code and Codex install themselves.
fn search_dirs(home: &Path, path: &OsStr) -> Vec<PathBuf> {
    let usual = [home.join(".local/bin"), "/opt/homebrew/bin".into(), "/usr/local/bin".into(), home.join(".claude/local")];
    std::env::split_paths(path).chain(usual).collect()
}

/// PATH, then the usual folders.
pub fn search_path(home: &Path) -> Option<std::ffi::OsString> {
    std::env::join_paths(search_dirs(home, &std::env::var_os("PATH").unwrap_or_default())).ok()
}

pub fn find(h: Harness, home: &Path, path: &OsStr) -> Option<PathBuf> {
    search_dirs(home, path).into_iter().map(|d| d.join(h.name())).find(|f| f.is_file())
}

/// Starts no session, loads no hook or MCP server, and sends nothing to the model.
pub fn claude_command(exe: &Path, p: &Config, paths: &Paths) -> Command {
    let mut c = Command::new(exe);
    clean_env(&mut c);
    if !p.is_default() {
        c.env("CLAUDE_CONFIG_DIR", &p.config_dir);
    }
    if let Some(path) = search_path(&paths.home) {
        c.env("PATH", path);
    }
    c.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"]);
    c.args(["--no-session-persistence", "--strict-mcp-config", "--setting-sources", ""]);
    c.current_dir(paths.run());
    c
}

const REQUESTS: &str = r#"{"type":"control_request","request_id":"i","request":{"subtype":"initialize"}}
{"type":"control_request","request_id":"u","request":{"subtype":"get_usage"}}
"#;

fn claude_usage(exe: &Path, p: &Config, paths: &Paths, now: i64, limit: Duration) -> Fetched {
    let end = Instant::now() + limit;
    let command = || claude_command(exe, p, paths).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    let Ok(mut child) = create_private_dir(&paths.run()).and_then(|_| Ok(command()?)) else {
        return unavailable("claude_failed");
    };
    let mut stdin = child.stdin.take().expect("piped");
    let stdout = child.stdout.take().expect("piped");
    let _ = stdin.write_all(REQUESTS.as_bytes());
    let (send, answer) = mpsc::channel();
    std::thread::spawn(move || {
        let lines = BufReader::new(stdout).lines().map_while(std::io::Result::ok);
        let found = lines.filter_map(|l| serde_json::from_str::<Value>(&l).ok()).find(|j| j["type"] == "control_response" && j["response"]["request_id"] == "u");
        let _ = send.send(found);
    });
    let got = answer.recv_timeout(limit);
    // Claude Code stops by itself once its input is closed.
    drop(stdin);
    let end = end.min(Instant::now() + Duration::from_secs(3));
    while got.is_ok() && Instant::now() < end && matches!(child.try_wait(), Ok(None)) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
    match got {
        Err(_) => unavailable("timeout"),
        Ok(None) => unavailable("claude_failed"),
        Ok(Some(j)) if j["response"]["subtype"] == "success" => parse_claude(&j["response"]["response"], now),
        Ok(Some(_)) => unavailable("claude_too_old"),
    }
}

pub fn read_claude_usage(p: &Config, paths: &Paths, now: i64) -> Fetched {
    match find(Harness::Claude, &paths.home, &std::env::var_os("PATH").unwrap_or_default()) {
        Some(exe) => claude_usage(&exe, p, paths, now, Duration::from_secs(20)),
        None => unavailable("claude_not_found"),
    }
}

// ---- HTTP, with the certificates the system trusts ----

/// The address and the key come through stdin: arguments are visible to every process.
fn curl_command() -> Command {
    let mut c = Command::new("/usr/bin/curl");
    c.args(["-q", "-sS", "--max-time", "15", "--proto", "=https,http", "-w", "\n%{http_code}", "-K", "-"]);
    c
}

fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Status and body. None when there is no answer.
fn curl(config: &str) -> Option<(u16, String)> {
    let mut child = curl_command().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let sent = child.stdin.take().expect("piped").write_all(config.as_bytes());
    let out = child.wait_with_output().ok()?;
    sent.ok()?;
    let text = String::from_utf8(out.stdout).ok().filter(|_| out.status.success())?;
    let (body, status) = text.rsplit_once('\n')?;
    Some((status.parse().ok()?, body.into()))
}

// ---- Gateways ----

fn gateway_config(env: &GatewayEnv, page: u32, now: i64, seconds: f64) -> String {
    let today = Local.timestamp_opt(now, 0).earliest().expect("valid time").date_naive();
    let start = today.with_day(1).expect("valid day");
    let url = format!("{}/user/daily/activity?start_date={start}&end_date={today}&page_size=100&page={page}", env.base_url.trim_end_matches('/'));
    format!("url = {}\nheader = {}\nmax-time = {seconds:.3}\n", quoted(&url), quoted(&format!("Authorization: Bearer {}", env.token)))
}

/// What the key spent this month.
pub fn gateway_usage(env: &GatewayEnv, budget: Option<f64>, now: i64) -> Fetched {
    gateway_usage_within(env, budget, now, Duration::from_secs(20))
}

fn gateway_usage_within(env: &GatewayEnv, budget: Option<f64>, now: i64, limit: Duration) -> Fetched {
    let end = Instant::now() + limit;
    let mut spend = 0.;
    for page in 1..=50 {
        // Never 0: curl would wait forever.
        let left = end.saturating_duration_since(Instant::now()).as_secs_f64().max(0.01);
        let Some((200, body)) = curl(&gateway_config(env, page, now, left)) else {
            return unavailable("gateway_http");
        };
        let Some(got) = serde_json::from_str(&body).ok().and_then(|j| parse_gateway_page(&j, page)) else {
            return unavailable("gateway_format");
        };
        spend += got.spend;
        if !got.more {
            return Fetched::Ok(vec![month_reading(spend, budget, now)]);
        }
    }
    unavailable("gateway_format")
}

fn api_config(env: &GatewayEnv, route: &str) -> String {
    let base = env.base_url.trim_end_matches('/');
    let url = format!("{}{route}", base.strip_suffix("/v1").unwrap_or(base));
    format!("url = {}\nheader = {}\n", quoted(&url), quoted(&format!("Authorization: Bearer {}", env.token)))
}

/// Models the key gives access to.
pub fn models(env: &GatewayEnv) -> Result<Vec<String>> {
    let Some((200, body)) = curl(&api_config(env, "/v1/models")) else {
        return err("no_models", "");
    };
    let v: Value = serde_json::from_str(&body).unwrap_or_default();
    let mut ids: Vec<String> = v["data"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str().map(Into::into)).collect();
    ids.sort();
    if ids.is_empty() { err("no_models", "") } else { Ok(ids) }
}

/// Codex only speaks the Responses API. The request names no model, so the gateway
/// refuses it without running anything: only a missing route matters.
pub fn check_responses(env: &GatewayEnv) -> Result<()> {
    let post = "header = \"Content-Type: application/json\"\ndata = \"{}\"\n";
    match curl(&(api_config(env, "/v1/responses") + post)) {
        Some((404 | 405, _)) => err("no_responses", ""),
        _ => Ok(()),
    }
}

// ---- New versions ----

/// Tag and page of the latest release. Ok(None): nothing published yet.
pub fn latest_release(repo: &str) -> crate::error::Result<Option<(String, String)>> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    match curl(&format!("url = {}\n", quoted(&url))) {
        Some((404, _)) => Ok(None),
        Some((200, body)) => {
            let j: Value = serde_json::from_str(&body).unwrap_or_default();
            let text = |k: &str| j[k].as_str().map(String::from);
            Ok(text("tag_name").zip(text("html_url")))
        }
        _ => crate::error::err("update_failed", "GitHub"),
    }
}

/// Only plain x.y.z versions count.
pub fn newer(current: &str, tag: &str) -> bool {
    let parse = |s: &str| s.trim_start_matches('v').split('.').map(|n| n.parse().ok()).collect::<Option<Vec<u32>>>().filter(|v| v.len() == 3);
    parse(tag).zip(parse(current)).is_some_and(|(new, old)| new > old)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::profile::testing::*;
    use crate::usage::Window;
    use std::fs;

    const NOW: i64 = 1_796_757_641;

    /// A shell script standing for Claude Code.
    fn fake(dir: &Path, body: &str) -> PathBuf {
        let f = dir.join("claude");
        fs::write(&f, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&f, <fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755)).unwrap();
        f
    }
    fn usage_of(script: &str, limit: Duration) -> Fetched {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        claude_usage(&fake(d.path(), script), &config(&p, "pro", "Pro"), &p, NOW, limit)
    }
    const LIMIT: Duration = Duration::from_secs(20);

    #[test]
    fn claude_command_is_isolated() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let c = claude_command(Path::new("/x/claude"), &config(&p, "pro", "Pro"), &p);
        let args: Vec<_> = c.get_args().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(args, ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--no-session-persistence", "--strict-mcp-config", "--setting-sources", ""]);
        let dir = |c: &Command| c.get_envs().find(|(k, _)| *k == "CLAUDE_CONFIG_DIR").and_then(|(_, v)| v.map(PathBuf::from));
        assert_eq!(dir(&c), Some(p.home.join(".ai-profile/default/claude-pro")));
        let store = crate::profile::Store::load(&p).unwrap();
        assert_eq!(dir(&claude_command(Path::new("/x/claude"), store.get("default").unwrap(), &p)), None);
    }

    #[test]
    fn claude_is_found_outside_path() {
        let d = tempfile::tempdir().unwrap();
        let bin = d.path().join(".local/bin");
        fs::create_dir_all(&bin).unwrap();
        let f = fake(&bin, "");
        assert_eq!(find(Harness::Claude, d.path(), "/nowhere".as_ref()), Some(f.clone()));
        assert_eq!(find(Harness::Codex, d.path(), "/nowhere".as_ref()), None);
        assert_eq!(find(Harness::Claude, Path::new("/nowhere"), bin.as_os_str()), Some(f));
    }

    #[test]
    fn claude_usage_from_fake_claude() {
        let script = format!("read a; read b; case \"$b\" in *get_usage*) ;; *) exit 1;; esac\necho '{{\"type\":\"system\"}}'\ncat <<'E'\n{}E\ncat >/dev/null", include_str!("testdata/get_usage.json"));
        let Fetched::Ok(r) = usage_of(&script, LIMIT) else { panic!() };
        assert_eq!(r.iter().map(|r| r.window).collect::<Vec<_>>(), [Window::FiveHour, Window::SevenDay]);
    }

    #[test]
    fn claude_usage_fake_not_signed_in() {
        let answer = r#"{"type":"control_response","response":{"subtype":"success","request_id":"u","response":{"subscription_type":null,"rate_limits_available":false,"rate_limits":null}}}"#;
        assert_eq!(usage_of(&format!("echo '{answer}'; cat >/dev/null"), LIMIT), Fetched::LoginNeeded);
    }

    #[test]
    fn claude_usage_failures() {
        let old = r#"{"type":"control_response","response":{"subtype":"error","request_id":"u","error":"Unsupported"}}"#;
        assert_eq!(usage_of(&format!("echo '{old}'; cat >/dev/null"), LIMIT), Fetched::Unavailable("claude_too_old".into()));
        assert_eq!(usage_of("exit 1", LIMIT), Fetched::Unavailable("claude_failed".into()));
    }

    #[test]
    fn claude_usage_fake_hangs() {
        let start = Instant::now();
        assert_eq!(usage_of("exec sleep 60", Duration::from_secs(1)), Fetched::Unavailable("timeout".into()));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn gateway_command_keeps_token_off_argv() {
        let env = GatewayEnv { base_url: "https://gw.test/".into(), token: "sekret\"\\x".into(), model: None };
        let c = curl_command();
        let args: Vec<_> = c.get_args().map(|a| a.to_str().unwrap()).collect();
        // -q first: a ~/.curlrc could turn certificate checks off.
        assert_eq!(args[0], "-q");
        assert!(!args.iter().any(|a| a.contains("sekret") || a.contains("Bearer") || ["-k", "--insecure", "-L"].contains(a)), "{args:?}");
        assert!(args.windows(2).any(|w| w == ["-K", "-"]));
        assert_eq!(
            gateway_config(&env, 2, NOW, 7.5),
            "url = \"https://gw.test/user/daily/activity?start_date=2026-12-01&end_date=2026-12-08&page_size=100&page=2\"\nheader = \"Authorization: Bearer sekret\\\"\\\\x\"\nmax-time = 7.500\n"
        );
    }

    /// Answers each connection with the next (status, body).
    pub(crate) fn serve(answers: Vec<(u16, &'static str)>) -> String {
        use std::io::Read;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for (status, body) in answers {
                let (mut s, _) = server.accept().unwrap();
                let _ = s.read(&mut [0; 4096]);
                let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        url
    }

    #[test]
    fn gateway_models_and_responses() {
        let env = |answers| GatewayEnv { base_url: format!("{}/v1/", serve(answers)), token: "t".into(), model: None };
        assert_eq!(models(&env(vec![(200, r#"{"data":[{"id":"gpt-5.4"},{"id":"claude-x"},{"no":1}]}"#)])).unwrap(), ["claude-x", "gpt-5.4"]);
        assert_eq!(models(&env(vec![(401, "{}")])).unwrap_err().code, "no_models");
        for (status, want) in [(404, Err("no_responses")), (405, Err("no_responses")), (400, Ok(())), (401, Ok(())), (403, Ok(()))] {
            assert_eq!(check_responses(&env(vec![(status, "{}")])).map_err(|e| e.code), want, "{status}");
        }
        // Not reachable right now: says nothing about what the gateway offers.
        assert_eq!(check_responses(&env(vec![])), Ok(()));
        let text = api_config(&env(vec![]), "/v1/responses");
        assert!(text.contains("/v1/responses\"") && !text.contains("/v1/v1"), "{text}");
    }

    #[test]
    fn gateway_spend() {
        let spend = |answers| gateway_usage(&GatewayEnv { base_url: serve(answers), token: "t".into(), model: None }, Some(100.), NOW);
        let Fetched::Ok(r) = spend(vec![
            (200, r#"{"results":[{"metrics":{"spend":10}}],"metadata":{"has_more":true}}"#),
            (200, r#"{"results":[{"metrics":{"spend":5}}],"metadata":{"has_more":false}}"#),
        ]) else {
            panic!()
        };
        assert_eq!((r[0].used_usd, r[0].used_pct), (Some(15.), Some(15.)));
        assert_eq!(spend(vec![(401, "{}")]), Fetched::Unavailable("gateway_http".into()));
        assert_eq!(spend(vec![(200, "<html>")]), Fetched::Unavailable("gateway_format".into()));
        assert_eq!(spend(vec![]), Fetched::Unavailable("gateway_http".into()));
        // A failure on page 2 must not show page 1 as the total.
        assert_eq!(spend(vec![(200, r#"{"results":[{"metrics":{"spend":10}}],"metadata":{"has_more":true}}"#), (500, "")]), Fetched::Unavailable("gateway_http".into()));
    }

    #[test]
    fn gateway_has_one_deadline_for_all_pages() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        // Each page takes 0.7 s, and there is always another one.
        std::thread::spawn(move || {
            use std::io::Read;
            while let Ok((mut s, _)) = server.accept() {
                let _ = s.read(&mut [0; 4096]);
                std::thread::sleep(Duration::from_millis(700));
                let body = r#"{"results":[],"metadata":{"has_more":true}}"#;
                let _ = write!(s, "HTTP/1.1 200 X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        let start = Instant::now();
        let env = GatewayEnv { base_url: url, token: "t".into(), model: None };
        assert_eq!(gateway_usage_within(&env, None, NOW, Duration::from_secs(2)), Fetched::Unavailable("gateway_http".into()));
        assert!(start.elapsed() < Duration::from_secs(4), "{:?}", start.elapsed());
    }

    #[test]
    fn newer_versions() {
        assert!(newer("0.1.1", "v0.1.2") && newer("0.1.9", "0.1.10") && newer("0.1.1", "v1.0.0"));
        assert!(!newer("0.1.1", "0.1.1") && !newer("0.1.10", "0.1.9") && !newer("0.1.1", "nightly") && !newer("0.1.1", "v0.2.0-beta"));
    }

    /// Reads the real default account: run by hand.
    #[test]
    #[ignore]
    fn real_claude_usage() {
        let p = Paths::system();
        let store = crate::profile::Store::load(&p).unwrap();
        let got = read_claude_usage(store.get("default").unwrap(), &p, chrono::Local::now().timestamp());
        println!("{got:?}");
        assert!(!matches!(got, Fetched::Unavailable(_)));
    }
}
