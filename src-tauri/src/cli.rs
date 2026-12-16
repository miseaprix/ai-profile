//! `ai-profile list | add | app | cli | remove`
use crate::error::{Error, Result};
use crate::manage::{self, NewConfig, NewGateway, SecretChoice};
use crate::profile::{Color, DEFAULT, Harness, Paths, Store};
use crate::{envfile, gui, launch, orca, procs};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::PathBuf;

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
pub enum Cmd {
    List,
    Add { id: String, name: String, gateway: Option<PathBuf>, color: Color, badge: Option<PathBuf>, config: Option<String>, copy_from: Option<String> },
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
    let (mut name, mut gateway, mut color, mut badge, mut config, mut copy_from) = (id.to_string(), None, Color::Violet, None, None, None);
    for pair in options.chunks(2) {
        match pair[0] {
            "--name" => name = pair[1].into(),
            "--gateway" => gateway = Some(pair[1].into()),
            "--badge" => badge = Some(pair[1].into()),
            "--config" => config = Some(pair[1].into()),
            "--copy-from" => copy_from = Some(pair[1].into()),
            "--color" => color = serde_json::from_value(pair[1].into()).ok()?,
            _ => return None,
        }
    }
    Some(Cmd::Add { id: id.into(), name, gateway, color, badge, config, copy_from })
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
            for p in Store::load(paths)?.configs {
                let state = t(s, match (&p.desktop_dir, procs::running(&open, &p, paths)) {
                    (None, _) => "cli_terminal_only",
                    (_, Some(_)) => "cli_open",
                    _ => "cli_stopped",
                });
                println!("{:<16} {:<24} {state}", p.id, p.name);
            }
        }
        Cmd::App(id) => {
            launch::desktop(paths, &id)?;
        }
        Cmd::Orca(id) => orca::open(paths, &id).map(drop)?,
        Cmd::Cli(id, args) => return Err(launch::cli(paths, &id, &args)),
        Cmd::Add { id, name, gateway, color, badge, config, copy_from } => {
            // The file is read once: the app keeps its own copy of the address and key.
            let gateway = gateway.map(|f| -> Result<NewGateway> {
                let env = envfile::read_gateway_env(&f)?;
                Ok(NewGateway { base_url: env.base_url, secret: SecretChoice::New { name: id.clone(), key: env.token }, model: env.model, budget_usd: envfile::budget(&f) })
            });
            let gateway = gateway.transpose()?;
            let badge = badge.map(std::fs::read).transpose()?;
            let new = NewConfig { id: Some(id), profile: DEFAULT.into(), harness: Harness::Claude, name, gateway, color, badge, copy_from, config_dir: config, isolate: false };
            println!("{}", manage::create(paths, new, &std::env::current_exe()?)?);
        }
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
        assert_eq!(
            p("add client --name Client --gateway /a.env --color blue --badge /b.png"),
            Some(Ok(Cmd::Add { id: "client".into(), name: "Client".into(), gateway: Some("/a.env".into()), color: Color::Blue, badge: Some("/b.png".into()), config: None, copy_from: None }))
        );
        assert_eq!(p("add client"), Some(Ok(Cmd::Add { id: "client".into(), name: "client".into(), gateway: None, color: Color::Violet, badge: None, config: None, copy_from: None })));
        assert_eq!(p("add max --config ~/.claude-compagnie"), Some(Ok(Cmd::Add { id: "max".into(), name: "max".into(), gateway: None, color: Color::Violet, badge: None, config: Some("~/.claude-compagnie".into()), copy_from: None })));
        for bad in ["app", "cli", "remove", "app a b", "cli a -p", "add", "add a --color mauve", "add a --name", "add a --x y", "liste", "--oops"] {
            assert_eq!(p(bad), Some(Err(())), "{bad}");
        }
    }
}
