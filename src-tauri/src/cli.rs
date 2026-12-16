//! `ai-profile list | add | app | cli | remove`
use crate::error::{Error, Result};
use crate::manage::{self, NewConfig, NewGateway, SecretChoice};
use crate::orca::{self, CodexState};
use crate::profile::{Color, Harness, Paths, Profile, Store};
use crate::{envfile, gui, launch, procs};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The interface's translations, built in: the terminal has no access to the app's files.
/// A new file in ui/i18n needs its line here too (checked by a test).
const LANGUAGES: &[(&str, &str)] = &[("en", include_str!("../../ui/i18n/en.json")), ("fr", include_str!("../../ui/i18n/fr.json"))];

type Strings = HashMap<String, String>;

/// The language the interface would use: its setting, else the system's, else English.
fn strings(paths: &Paths) -> Strings {
    let setting = Store::load(paths).ok().and_then(|s| s.settings.lang);
    let codes: Vec<String> = LANGUAGES.iter().map(|(c, _)| c.to_string()).collect();
    let lang = gui::pick_lang(setting.as_deref(), &gui::system_languages(), &codes);
    let json = LANGUAGES.iter().find(|(c, _)| *c == lang).map_or(LANGUAGES[0].1, |(_, j)| j);
    serde_json::from_str(json).unwrap_or_default()
}

fn t(s: &Strings, key: &str) -> String {
    s.get(key).cloned().unwrap_or_else(|| key.into())
}

fn error_text(s: &Strings, e: &Error) -> String {
    s.get(&format!("error.{}", e.code)).map_or_else(|| e.to_string(), |m| m.replace("{detail}", &e.detail))
}

/// An error in the user's language, for messages written before a command runs.
pub fn error_message(e: &Error) -> String {
    error_text(&strings(&Paths::system()), e)
}

#[derive(Debug, PartialEq)]
pub struct Add {
    id: String,
    name: String,
    /// None: a profile with the same id, created when there is none.
    profile: Option<String>,
    harness: Harness,
    gateway: Option<PathBuf>,
    model: Option<String>,
    color: Color,
    badge: Option<PathBuf>,
    config: Option<String>,
    copy_from: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum Cmd {
    List,
    Add(Add),
    App(String),
    Orca(String),
    Cli(String, Vec<OsString>),
    Remove(String),
    Help,
}

/// None: not a command, open the interface. Err: wrong usage.
pub fn parse(args: &[OsString]) -> Option<std::result::Result<Cmd, ()>> {
    let text: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let words: Vec<&str> = text.iter().map(String::as_str).collect();
    Some(match words.as_slice() {
        [] => return None,
        // Added by older macOS versions when an app is opened from the Finder.
        [first, ..] if first.starts_with("-psn") => return None,
        ["list"] => Ok(Cmd::List),
        ["help" | "-h" | "--help"] => Ok(Cmd::Help),
        ["app", id] => Ok(Cmd::App(id.to_string())),
        ["orca", id] => Ok(Cmd::Orca(id.to_string())),
        ["remove", id] => Ok(Cmd::Remove(id.to_string())),
        ["cli", id] => Ok(Cmd::Cli(id.to_string(), vec![])),
        ["cli", id, "--", ..] => Ok(Cmd::Cli(id.to_string(), args[3..].to_vec())),
        ["add", id, options @ ..] if options.len() % 2 == 0 => parse_add(id, options).ok_or(()),
        _ => Err(()),
    })
}

fn parse_add(id: &str, options: &[&str]) -> Option<Cmd> {
    let mut a = Add { id: id.into(), name: id.into(), profile: None, harness: Harness::Claude, gateway: None, model: None, color: Color::Violet, badge: None, config: None, copy_from: None };
    for pair in options.chunks(2) {
        let value = pair[1];
        match pair[0] {
            "--name" => a.name = value.into(),
            "--profile" => a.profile = Some(value.into()),
            "--harness" => a.harness = serde_json::from_value(value.into()).ok()?,
            "--gateway" => a.gateway = Some(value.into()),
            "--model" => a.model = Some(value.into()),
            "--badge" => a.badge = Some(value.into()),
            "--config" => a.config = Some(value.into()),
            "--copy-from" => a.copy_from = Some(value.into()),
            "--color" => a.color = serde_json::from_value(value.into()).ok()?,
            _ => return None,
        }
    }
    Some(Cmd::Add(a))
}

fn add(paths: &Paths, a: Add, exe: &Path) -> Result<String> {
    // The file is read once: the app keeps its own copy of the address and key.
    let gateway = a.gateway.map(|f| -> Result<NewGateway> {
        let env = envfile::read_gateway_env(&f)?;
        Ok(NewGateway { base_url: env.base_url, secret: SecretChoice::New { name: a.name.clone(), key: env.token }, model: a.model.or(env.model), budget_usd: envfile::budget(&f) })
    });
    let gateway = gateway.transpose()?;
    let badge = a.badge.map(std::fs::read).transpose()?;
    let own = a.profile.is_none() && Store::load(paths)?.profile(&a.id).is_err();
    if own {
        Store::update(paths, |s| s.insert_profile(Profile { id: a.id.clone(), name: a.name.clone(), secrets: vec![], orca_hooks: false }))?;
    }
    let profile = a.profile.unwrap_or_else(|| a.id.clone());
    let new = NewConfig { id: Some(a.id), profile: profile.clone(), harness: a.harness, name: a.name, gateway, color: a.color, badge, copy_from: a.copy_from, config_dir: a.config, isolate: false };
    manage::create(paths, new, exe).inspect_err(|_| {
        if own {
            let _ = manage::remove_profile(paths, &profile, true, exe);
        }
    })
}

/// Runs a command and returns the exit code.
pub fn run(cmd: std::result::Result<Cmd, ()>) -> i32 {
    let paths = Paths::system();
    let s = strings(&paths);
    let Ok(cmd) = cmd else {
        eprintln!("{}", t(&s, "cli_usage"));
        return 2;
    };
    match execute(&paths, &s, cmd) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{}", error_text(&s, &e));
            1
        }
    }
}

fn execute(paths: &Paths, s: &Strings, cmd: Cmd) -> Result<()> {
    match cmd {
        Cmd::Help => println!("{}", t(s, "cli_usage")),
        Cmd::List => {
            let open = procs::list()?;
            let store = Store::load(paths)?;
            for p in &store.configs {
                let state = t(s, match (&p.desktop_dir, procs::running(&open, p, paths)) {
                    (None, _) => "cli_terminal_only",
                    (_, Some(_)) => "cli_open",
                    _ => "cli_stopped",
                });
                println!("{:<20} {:<16} {:<7} {:<24} {state}", p.id, store.profile(&p.profile)?.name, p.harness.name(), p.name);
            }
        }
        Cmd::App(id) => {
            launch::desktop(paths, &id)?;
        }
        Cmd::Orca(id) => match orca::open(paths, &id)? {
            CodexState::Ready => {}
            CodexState::Missing => println!("{}", t(s, "orca_codex_missing")),
            CodexState::Todo => println!("{}\n{}\n  {}", t(s, "orca_codex_manual"), t(s, "orca_manual"), orca::wrapper(paths, &id).display()),
        },
        Cmd::Cli(id, args) => return Err(launch::cli(paths, &id, &args)),
        Cmd::Add(a) => println!("{}", add(paths, a, &std::env::current_exe()?)?),
        Cmd::Remove(id) => {
            let store = Store::load(paths)?;
            let keep_data = store.get(&id)?.imported;
            let plan = manage::plan_removal(paths, &store, &id, keep_data)?;
            for (label, dirs) in [("cli_delete", plan.delete), ("cli_trash", plan.trash), ("cli_keep", plan.keep)] {
                dirs.iter().for_each(|d| println!("{} : {}", t(s, label), d.display()));
            }
            print!("{} ", t(s, "cli_confirm"));
            std::io::Write::flush(&mut std::io::stdout())?;
            let mut answer = String::new();
            std::io::stdin().read_line(&mut answer)?;
            if ["y", "yes", "o", "oui"].contains(&answer.trim().to_lowercase().as_str()) {
                manage::remove(paths, &id, keep_data, &std::env::current_exe()?)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Option<std::result::Result<Cmd, ()>> {
        parse(&s.split_whitespace().map(OsString::from).collect::<Vec<_>>())
    }

    #[test]
    fn every_language_is_built_in() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui/i18n");
        let files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(files.len(), LANGUAGES.len());
        for (code, json) in LANGUAGES {
            let s: Strings = serde_json::from_str(json).unwrap();
            assert!(s.contains_key("cli_usage"), "{code}");
        }
    }

    #[test]
    fn commands() {
        assert_eq!(p(""), None);
        assert_eq!(p("-psn_0_123"), None);
        assert_eq!(p("list"), Some(Ok(Cmd::List)));
        assert_eq!(p("app entreprise"), Some(Ok(Cmd::App("entreprise".into()))));
        assert_eq!(p("cli entreprise -- -p --model x"), Some(Ok(Cmd::Cli("entreprise".into(), ["-p", "--model", "x"].map(Into::into).to_vec()))));
        assert_eq!(p("cli entreprise"), Some(Ok(Cmd::Cli("entreprise".into(), vec![]))));
        let base = |id: &str| Add { id: id.into(), name: id.into(), profile: None, harness: Harness::Claude, gateway: None, model: None, color: Color::Violet, badge: None, config: None, copy_from: None };
        let add = |s: &str| match p(s) {
            Some(Ok(Cmd::Add(a))) => a,
            other => panic!("{other:?}"),
        };
        assert_eq!(add("add client"), base("client"));
        assert_eq!(
            add("add client --name Client --gateway /a.env --color blue --badge /b.png"),
            Add { name: "Client".into(), gateway: Some("/a.env".into()), color: Color::Blue, badge: Some("/b.png".into()), ..base("client") }
        );
        assert_eq!(
            add("add compagnie-codex --profile compagnie --harness codex --gateway f.env --model gpt-5.4"),
            Add { profile: Some("compagnie".into()), harness: Harness::Codex, gateway: Some("f.env".into()), model: Some("gpt-5.4".into()), ..base("compagnie-codex") }
        );
        assert_eq!(add("add max --config ~/.claude-compagnie"), Add { config: Some("~/.claude-compagnie".into()), ..base("max") });
        for bad in ["app", "cli", "remove", "app a b", "cli a -p", "add", "add a --color mauve", "add a --name", "add a --x y", "add a --harness grok", "liste", "--oops"] {
            assert_eq!(p(bad), Some(Err(())), "{bad}");
        }
    }

    #[test]
    fn add_creates_the_profile_it_needs() {
        let d = tempfile::tempdir().unwrap();
        let paths = crate::profile::testing::paths(d.path());
        let env = d.path().join("f.env");
        std::fs::write(&env, "ANTHROPIC_BASE_URL=https://gw.test\nANTHROPIC_AUTH_TOKEN=SECRET\nCLAUDE_MODEL=m1\n").unwrap();
        let run = |s: &str| match p(&s.replace("ENV", &env.to_string_lossy())) {
            Some(Ok(Cmd::Add(a))) => add(&paths, a, Path::new("/x/ai-profile")),
            other => panic!("{other:?}"),
        };
        assert_eq!(run("add compagnie --gateway /nope").unwrap_err().code, "env_missing");
        assert_eq!(run("add compagnie --name a/b").unwrap_err().code, "bad_name");
        assert_eq!(Store::load(&paths).unwrap().profiles.len(), 1);
        assert_eq!(run("add compagnie --gateway ENV").unwrap(), "compagnie");
        assert_eq!(run("add compagnie-b --profile compagnie --gateway ENV --model m2").unwrap(), "compagnie-b");
        assert_eq!(run("add x --profile nope").unwrap_err().code, "not_found");
        let s = Store::load(&paths).unwrap();
        // The same key is kept once.
        assert_eq!((s.profiles.len(), s.profile("compagnie").unwrap().secrets.len()), (2, 1));
        let b = s.get("compagnie-b").unwrap();
        assert_eq!((b.profile.as_str(), b.model.as_deref(), &b.secret), ("compagnie", Some("m2"), &s.get("compagnie").unwrap().secret));
    }
}
