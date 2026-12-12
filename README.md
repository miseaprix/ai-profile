# claude-profile

[Français](README.fr.md)

Run several Claudes side by side on the same computer: personal account, API gateway, clients. Each profile has its own icon, conversations and Claude Code history.

Personal project, not affiliated with Anthropic. Requires macOS 14 or later, or Windows 11 with Claude Desktop from the Microsoft Store or claude.ai. Linux is planned.

![claude-profile on macOS: your usual Claude with its 5-hour and 7-day limits, a gateway profile with its monthly budget](docs/images/macos-profiles.png)

![claude-profile on Windows: your usual Claude, a gateway profile with its monthly budget, a stopped test profile](docs/images/windows-profiles.png)

## Install

Download the file for your system from the [Releases](https://github.com/miseaprix/claude-profile/releases/latest) page. No build tools are needed. Claude Desktop must already be installed.

**Windows**: `claude-profile_<version>_x64-setup.exe`. It installs for you only, without admin rights. The installer is not signed: SmartScreen shows "Windows protected your PC", click "More info" then "Run anyway". Run it from File Explorer, not from Claude Desktop's terminal.

**macOS**: `claude-profile_<version>_aarch64.dmg`. Open it and drag `claude-profile` into `Applications`.

The app is not signed by Apple: the first time, macOS refuses to open it.

1. Open claude-profile. macOS shows "“claude-profile” Not Opened": click **Done**, not "Move to Trash".
2. Open System Settings → Privacy & Security and scroll to the **Security** section at the bottom. Under "Allow applications from", a line says claude-profile was blocked: click **Open Anyway**. If the line is missing, quit and reopen System Settings.
3. Confirm with Touch ID or your password, then click **Open**.

The button stays available for about an hour after the refusal. After that, open claude-profile again to bring it back. From then on, the app opens normally.

On first launch, macOS also asks whether claude-profile may send notifications: allow it to be told about a new version or a Claude reopened on the wrong profile. Settings → General shows the current state and helps you change your mind.

**Update**: quit claude-profile (menu bar icon → Quit claude-profile), replace the app with the new one, then open it again. Your profiles, settings and open Claudes stay as they are. If the app moves to another folder (for example from `~/Applications` to `Applications`), turn "Open claude-profile at login" off and on again in Settings → General: otherwise it still starts from the old location. Profile shortcuts update themselves.

To build it yourself, see [Develop](#develop).

## Use

The icon in the menu bar (macOS) or near the clock (Windows) lists your profiles. Each profile is also in Spotlight or in the Start menu, as "Claude <Name>".

A profile opens its own Claude, next to your usual one, with its own icon in the Dock or the taskbar.

For an API gateway, "New profile" → "API gateway" asks for the gateway address, the key and, optionally, the monthly budget. To change the address or key later: the card's "…" menu → "Change address or key", with the profile stopped.

![A gateway profile in Claude Desktop on Windows](docs/images/windows-gateway.png)

If [Orca](https://orca.dev) is installed (macOS) and starts Claude by default, the "Orca" button opens a separate Orca for the profile, on its Claude Code configuration folder and, for a gateway, on its address and key. On first launch, Orca adds its hooks to the profile's `settings.json`, after saving it to `settings.json.bak`. They do nothing outside Orca.

From the command line, with `/Applications/claude-profile.app/Contents/MacOS/claude-profile` (macOS) or `%LOCALAPPDATA%\claude-profile\claude-profile.exe` (Windows):

```text
claude-profile list
claude-profile add <id> [--name <name>] [--gateway <file.env>] [--color <color>] [--badge <image>] [--config <folder>] [--copy-from <id>]
claude-profile app <id>
claude-profile orca <id>
claude-profile cli <id> [-- claude arguments]
claude-profile remove <id>
```

On the command line, `--gateway` reads a `.env` file once: it contains `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN` and, optionally, `CLAUDE_MODEL` and `<SOMETHING>_BUDGET`. It is read, never executed, and the app then keeps its own copy.

## Usage

Cards, the menu bar panel and, if you choose, the menu bar itself show what is left:

![The menu bar panel on macOS](docs/images/macos-panel.png)

- **claude.ai accounts**: the 5-hour and 7-day limits, asked from Claude Code (`get_usage`). No tokens are used and no session is created. Claude Code must be signed in once per profile: the card offers it.
- **Gateways**: this month's spending, for gateways that answer `/user/daily/activity` (LiteLLM). The budget is entered when the profile is created, or in the settings.

The app only contacts your gateways and, once a day, GitHub to look for a new version. Both can be turned off in the settings.

## How it works

- Each profile has a clone of `Claude.app` (APFS, almost no disk space), opened with its own `--user-data-dir` and its own `CLAUDE_CONFIG_DIR`. `Claude.app` itself is never modified.
- The icon is a Finder icon, outside Anthropic's signature.
- After an update, a copy may reopen without its options, and so on the default profile. If `claude-profile` is running, it closes the copy and reopens it correctly.
- Data lives in `~/Library/Application Support/claude-profile/`. A gateway's address and key are in `gateways/<profile>.env`, readable only by you, and copied into that profile's Claude Desktop configuration. The key never appears on a command line.

## Limitations

- The `claude://` sign-in link goes to any open Claude: quit the others before signing in to a new account.
- If an organization enforces a managed configuration, Claude ignores the profile's own.
- To add a language, copy `ui/i18n/en.json` and translate it.

## Develop

You need Rust ≥ 1.94, Node and pnpm, plus the Visual Studio Build Tools on Windows.

```bash
pnpm install
cargo test --manifest-path src-tauri/Cargo.toml
pnpm tauri dev
```

Build the installer:

```bash
pnpm tauri build --bundles dmg   # macOS: src-tauri/target/release/bundle/dmg/
pnpm tauri build                 # Windows: src-tauri/target/release/bundle/nsis/
```

The design documents in `docs/` are in French.

## License

MIT, see `LICENSE`. Fonts: Space Grotesk and JetBrains Mono, OFL license (`ui/fonts/`).
