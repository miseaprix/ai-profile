//! Errors carry a code (translated by the UI) and a detail that never contains a key.
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Error {
    pub code: &'static str,
    pub detail: String,
}

pub type Result<T> = std::result::Result<T, Error>;

/// Every code with its English message. The UI needs an `error.<code>` string for each.
pub const CODES: &[(&str, &str)] = &[
    ("io", "File operation failed: {detail}"),
    ("store_corrupt", "The profile list cannot be read. It was left untouched: {detail}"),
    ("not_found", "Unknown profile: {detail}"),
    ("bad_id", "Invalid id (use a-z, 0-9 and -; 'default' is reserved): {detail}"),
    ("id_taken", "This id is already used: {detail}"),
    ("bad_name", "Invalid name (1 to 40 characters, no / or :): {detail}"),
    ("name_taken", "This name is already used: {detail}"),
    ("env_missing", "The .env file cannot be read: {detail}"),
    ("env_incomplete", "Missing value in the .env file: {detail}"),
    ("env_bad_url", "ANTHROPIC_BASE_URL must start with http:// or https://: {detail}"),
    ("secret_missing", "This key is not stored in the profile. Enter it again: {detail}"),
    ("gateway_url", "The address must start with https:// or http://, without spaces."),
    ("gateway_token", "The key is empty, or holds spaces or quotes."),
    ("not_gateway", "This configuration does not use a gateway: {detail}"),
    ("gateway_config_invalid", "Claude's gateway settings cannot be read. They were left untouched: {detail}"),
    ("icon_failed", "The icon cannot be created: {detail}"),
    ("claude_missing", "Claude Desktop is not installed: {detail}"),
    ("copy_failed", "Claude's copy cannot be prepared: {detail}"),
    ("launcher_exists", "Another app already has this name: {detail}"),
    ("terminal_only", "This profile only works in a terminal: {detail}"),
    ("claude_not_found", "The 'claude' command was not found in PATH{detail}"),
    ("orca_hooks_missing", "Orca has not installed its Codex hooks yet. Open your usual Orca once, then try again.{detail}"),
    ("codex_not_found", "The 'codex' command was not found in PATH{detail}"),
    ("codex_config_invalid", "This Codex file cannot be read, it was left untouched: {detail}"),
    ("no_responses", "This gateway does not offer the Responses API (/v1/responses), which Codex needs.{detail}"),
    ("no_models", "The gateway gave no list of models. Check the address and the key, or type the model's name.{detail}"),
    ("stray_stuck", "A copy of Claude opened on the wrong profile does not close. Quit it, then try again: {detail}"),
    ("open_failed", "Opening failed: {detail}"),
    ("bad_config_dir", "The configuration folder must be inside your home folder, such as ~/work/claude: {detail}"),
    ("settings_invalid", "This settings.json cannot be read, it was left untouched. Fix it, or create the profile without isolating it: {detail}"),
    ("dir_exists", "This folder already exists, choose another id: {detail}"),
    ("default_protected", "The default profile and its usual folders cannot be changed here.{detail}"),
    ("running", "Quit this app first: {detail}"),
    ("dir_protected", "This folder is protected or shared, it will not be moved to the trash: {detail}"),
    ("trash_failed", "Moving to the trash failed. The profile was kept: {detail}"),
    ("login_first", "First sign-in: the link can open in any running Claude. Quit these first, then try again: {detail}"),
    ("update_failed", "New versions cannot be checked right now: {detail}"),
];

pub fn err<T>(code: &'static str, detail: impl std::fmt::Display) -> Result<T> {
    Err(Error::new(code, detail))
}

impl Error {
    pub fn new(code: &'static str, detail: impl std::fmt::Display) -> Self {
        debug_assert!(CODES.iter().any(|(c, _)| *c == code), "undeclared error code {code}");
        Error { code, detail: detail.to_string() }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let msg = CODES.iter().find(|(c, _)| *c == self.code).map_or("{detail}", |(_, m)| m);
        f.write_str(&msg.replace("{detail}", &self.detail))
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::new("io", e)
    }
}
