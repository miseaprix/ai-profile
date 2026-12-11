// Windows: no console window when opened from the Start menu or at login.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
use claude_profile::{cli, gui};

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    // --hidden: opened at login, in the menu bar only.
    let hidden = args == ["--hidden"];
    let cmd = cli::parse(&args).filter(|_| !hidden);
    #[cfg(windows)]
    {
        use claude_profile::{profile::Paths, win};
        // Typed in a shell: write there.
        if cmd.is_some() {
            win::attach_console();
        }
        // Started from Claude Desktop's terminal: the profile list would be another, hidden one.
        if win::in_other_package(&Paths::system()) {
            if cmd.is_some() {
                eprintln!("{}", cli::error_message(&claude_profile::error::Error::new("sandboxed", "")));
                std::process::exit(1);
            }
            if win::relaunch_outside() {
                return;
            }
        }
    }
    match cmd {
        Some(cmd) => std::process::exit(cli::run(cmd)),
        None => gui::run(hidden),
    }
}
