//! `claude-profile list | add | app | cli | remove`
use crate::error::Result;
use crate::manage::{self, GatewayInput, NewProfile};
use crate::profile::{Color, Kind, Paths, Store};
use crate::{envfile, launch, procs};
use std::ffi::OsString;
use std::path::PathBuf;

const USAGE: &str = "Usage:
  claude-profile list
  claude-profile add <id> [--name <name>] [--gateway <file.env>] [--color <color>] [--badge <image>] [--config <folder>] [--copy-from <id>]
  claude-profile app <id>
  claude-profile cli <id> [-- <claude arguments>]
  claude-profile remove <id>

Colors: orange red amber green cyan blue violet pink";

#[derive(Debug, PartialEq)]
pub enum Cmd {
    List,
    Add { id: String, name: String, gateway: Option<PathBuf>, color: Color, badge: Option<PathBuf>, config: Option<String>, copy_from: Option<String> },
    App(String),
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
    let Ok(cmd) = cmd else {
        eprintln!("{USAGE}");
        return 2;
    };
    match execute(&Paths::system(), cmd) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

fn execute(paths: &Paths, cmd: Cmd) -> Result<()> {
    match cmd {
        Cmd::Help => println!("{USAGE}"),
        Cmd::List => {
            let open = procs::list()?;
            for p in Store::load(paths)?.profiles {
                let state = match (&p.desktop_dir, procs::running(&open, &p, paths)) {
                    (None, _) => "terminal only",
                    (_, Some(_)) => "open",
                    _ => "stopped",
                };
                println!("{:<16} {:<24} {state}", p.id, p.name);
            }
        }
        Cmd::App(id) => {
            launch::desktop(paths, &id)?;
        }
        Cmd::Cli(id, args) => return Err(launch::cli(paths, &id, &args)),
        Cmd::Add { id, name, gateway, color, badge, config, copy_from } => {
            // The file is read once: the app keeps its own copy of the address and key.
            let gateway = gateway.map(|f| -> Result<GatewayInput> {
                let env = envfile::read_gateway_env(&f)?;
                Ok(GatewayInput { base_url: env.base_url, token: env.token, model: env.model, budget_usd: envfile::budget(&f) })
            });
            let gateway = gateway.transpose()?;
            let kind = if gateway.is_some() { Kind::Gateway } else { Kind::Account };
            let badge = badge.map(std::fs::read).transpose()?;
            let new = NewProfile { id: Some(id), name, kind, gateway, color, badge, copy_from, config_dir: config, isolate: false };
            println!("{}", manage::create(paths, new, &std::env::current_exe()?)?);
        }
        Cmd::Remove(id) => {
            let store = Store::load(paths)?;
            let keep_data = store.get(&id)?.imported;
            let plan = manage::plan_removal(paths, &store, &id, keep_data)?;
            for (label, dirs) in [("Delete", plan.delete), ("Move to trash", plan.trash), ("Keep", plan.keep)] {
                dirs.iter().for_each(|d| println!("{label}: {}", d.display()));
            }
            print!("Continue? [y/N] ");
            std::io::Write::flush(&mut std::io::stdout())?;
            let mut answer = String::new();
            std::io::stdin().read_line(&mut answer)?;
            if answer.trim().eq_ignore_ascii_case("y") {
                manage::remove(paths, &id, keep_data)?;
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
