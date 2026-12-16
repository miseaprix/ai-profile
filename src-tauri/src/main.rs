use ai_profile::{cli, gui};

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    // --hidden: opened at login, in the menu bar only.
    let hidden = args == ["--hidden"];
    let cmd = cli::parse(&args).filter(|_| !hidden);
    match cmd {
        Some(cmd) => std::process::exit(cli::run(cmd)),
        None => gui::run(hidden),
    }
}
