# AI Profile

[Français](README.fr.md)

One profile per context (a client, yourself, a trial), with its own Claude, Codex and Orca. The keys, sign-ins, plugins, skills and instructions of one profile never reach another.

Personal project, not affiliated with Anthropic, OpenAI or Orca. macOS 14 or later.

<p>
  <a href="docs/images/fenetre-profils.png"><img src="docs/images/fenetre-profils.png" width="61%" align="top" alt="Main window: the Default and A profiles, with their Claude and Orca buttons and icon colours"></a>
  <a href="docs/images/menu.png"><img src="docs/images/menu.png" width="37%" align="top" alt="Menu bar panel, with the same buttons and what is left to use"></a>
</p>

The app is in English or French, following your Mac. Most screenshots here show it in French.

## Concepts

- **Profile**: an identity, such as "Acme" or "Personal". It holds API keys and configurations.
- **Configuration**: a harness (Claude or Codex), a folder of its own, and a way to sign in:
  - **subscription**: you sign in from Claude or Codex;
  - **gateway or API key**: an address, a key of the profile and, optionally, a model.
- A profile can have several configurations of the same harness: one to work with, one to try a plugin.
- A key is stored once in the profile and serves all its configurations, Claude and Codex alike.

The default profile uses your usual folders, `~/.claude` and `~/.codex`, and writes nothing there.

## Install

For an Apple Silicon Mac: download `ai-profile_<version>_aarch64.dmg` from the [Releases](https://github.com/miseaprix/ai-profile/releases/latest) page, open it and drag `ai-profile` into `Applications`. For an Intel Mac, build the app (see "Develop").

The app is not signed by Apple: the first time, macOS refuses to open it.

1. Open ai-profile. macOS shows "“ai-profile” Not Opened": click **Done**, not "Move to Trash".
2. Open System Settings → Privacy & Security and scroll to the **Security** section at the bottom. Under "Allow applications from", a line says ai-profile was blocked: click **Open Anyway**. If the line is missing, quit and reopen System Settings.
3. Confirm with Touch ID or your password, then click **Open**.

The button stays available for about an hour after the refusal. After that, open ai-profile again to bring it back. From then on, the app opens normally.

On first launch, macOS also asks whether ai-profile may send notifications: allow it to be told about a new version or a Claude reopened on the wrong profile. Settings → General shows the current state and helps you change your mind.

**Update**: quit ai-profile (menu bar icon → Quit ai-profile), replace the app with the new one, then open it again. Your profiles, settings and open Claudes stay as they are. If the app moves to another folder (for example from `~/Applications` to `Applications`), turn "Open ai-profile at login" off and on again in Settings → General: otherwise it still starts from the old location. Profile shortcuts update themselves.

## Use

1. **New profile**, then a name.
2. Choose Claude or Codex, and how to sign in. For a gateway, the list of models is read with the address and key.
3. On the profile's card: **Claude** opens Claude Desktop (**Show Claude** when it is already open), **Orca** opens the profile's Orca, **Terminal** opens Claude Code or Codex on the configuration's folder.
4. **+** adds a configuration: another harness, or the same one with other settings.

**⋯ › View configuration** shows what each launch of the profile uses, for Claude, Orca and Codex: command, folders, variables and settings files. Keys are hidden, and nothing is started or changed.

<a href="docs/images/configuration-en.png"><img src="docs/images/configuration-en.png" width="480" align="top" alt="Configuration view of the “Work” profile: command, variables with the key hidden, folders and settings files of its Orca"></a>

The menu bar icon gives the same buttons. Each Claude is also in Spotlight, as "Claude <Name>".

Harnesses missing from your Mac are listed at the bottom of the window, with their installation page.

**Coming from claude-profile?** The "Import" button takes its profiles over. They keep their folders, and claude-profile keeps working.

## Orca

When [Orca](https://orca.dev) is installed, each profile you create has its own, with its own data. The default profile opens your usual Orca and leaves its settings alone. A profile's Orca gets the profile's **main** Claude and Codex configurations: the first one created, or the one chosen with "Use in the profile's Orca".

- **Icon**: while it runs, a profile's Orca shows its logo in the colour of the profile's Claude, in the Dock and Cmd+Tab. It is applied the next time that Orca opens, and never over an icon you chose in Orca. The name shown stays "Orca", and your usual Orca keeps its own icon.
- **Claude**: Orca adds its hooks to the configuration's `settings.json`, after saving it to `settings.json.bak`. They do nothing outside Orca.
- **Codex**: Orca always starts Codex on a folder of its own. So AI Profile sets the profile's Orca to start `~/.ai-profile/<profile>/orca/codex`, a script that opens the right configuration. This is written while Orca is closed: open a profile's Orca from AI Profile. If a version of Orca stores its settings another way, AI Profile leaves them alone and shows the command to paste.
- **Codex status**: the "Show Codex's status in Orca" option copies Orca's hooks to the profile's Codex configuration. Codex asks you once to accept them.
- Without a Codex configuration in the profile, Codex opened in this Orca uses your `~/.codex`. AI Profile tells you when it opens.

## Codex on a gateway

Codex only speaks the Responses API (`/v1/responses`): AI Profile asks the gateway before creating the configuration, and refuses if it does not offer it. An unreachable gateway or a refused key does not block the creation. The address and model are written to the configuration's `config.toml`, and the rest of the file is kept. The key is not in it: Codex gets it at launch.

## Folders

```text
~/.ai-profile/
  acme/
    claude/          first Claude configuration
    claude-trial/    another one, named "Trial"
    codex/           first Codex configuration
    orca/            Codex script for the profile's Orca
```

- The data of Claude Desktop and Orca is in `~/Library/Application Support/` (`Claude-Profile-…` and `Orca-Profile-…`).
- Keys are in `~/Library/Application Support/ai-profile/secrets/`, one file per key, readable by you only. **They are not encrypted.** Claude Desktop also needs a copy of the key in its own settings. A key never appears in a command line.
- Removing a profile moves its folders to the trash and deletes its keys. You can keep the data. A folder you chose yourself, or taken over from claude-profile, is never removed with the profile. Close the profile's Claudes and Orca first: removal is refused while they are open.

## Usage

- **Claude subscriptions**: the 5-hour and 7-day limits, asked from Claude Code. No token spent.
- **Gateways**: the month's spending, if the gateway answers `/user/daily/activity` (LiteLLM).
- **Codex subscriptions**: not shown yet.

The app only contacts your gateways and, once a day, GitHub to look for a new version. Both can be turned off in the settings.

## Settings

| General | Usage |
| --- | --- |
| <a href="docs/images/reglages-general.png"><img src="docs/images/reglages-general.png" width="400" align="top" alt="Settings, General tab: open at login, notifications, language, terminal, percentage in the menu bar"></a> | <a href="docs/images/reglages-consommation.png"><img src="docs/images/reglages-consommation.png" width="400" align="top" alt="Settings, Usage tab: reading frequency, on or off per configuration, monthly budget"></a> |
| **Updates** | **About** |
| <a href="docs/images/reglages-mises-a-jour.png"><img src="docs/images/reglages-mises-a-jour.png" width="400" align="top" alt="Settings, Updates tab: automatic check and installed version"></a> | <a href="docs/images/reglages-a-propos.png"><img src="docs/images/reglages-a-propos.png" width="400" align="top" alt="Settings, About tab: version, source code, documentation, license"></a> |

## Command line

```text
ai-profile list
ai-profile add <id> [--profile <profile>] [--harness claude|codex] [--name <name>] [--gateway <file.env>] [--model <model>] [--color <color>] [--badge <image>] [--config <folder>] [--copy-from <id>]
ai-profile app <id>
ai-profile cli <id> [-- <harness arguments>]
ai-profile orca <profile>
ai-profile remove <id>
```

The program is inside the app: `ai-profile.app/Contents/MacOS/ai-profile`. `<id>` is a configuration. Without `--profile`, `add` uses the profile of the same name and creates it if needed.

`--gateway` reads once a `.env` file that holds `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN` and, optionally, `CLAUDE_MODEL`. It is read, never run.

```bash
ai-profile add acme --gateway acme.env
ai-profile add acme-codex --profile acme --harness codex --gateway acme.env --model gpt-5.4
```

## Limits

- In an Orca terminal, `codex` typed by hand uses your `~/.codex`. Start Codex as an agent from Orca's menu, or type `~/.ai-profile/<profile>/orca/codex`.
- If you remove a profile's Codex configuration, its Orca keeps the script's command and Codex no longer starts there. Clear it in Settings › Agents › Codex › Command, or add a new Codex configuration.
- Everything a profile's Orca starts receives the key of its Claude configuration in its environment.
- Two configurations on the same key show the same spend: it is the key's.
- An Orca that is already open keeps the address and key it had when it opened.
- The `claude://` sign-in link reaches any running Claude: quit the others to sign in to a new account.
- If an organization enforces a managed configuration, Claude ignores the profile's.

## Develop

Requirements: Rust ≥ 1.94, Node and pnpm.

```bash
pnpm install
cargo test --manifest-path src-tauri/Cargo.toml
pnpm tauri dev
pnpm tauri build --bundles dmg   # src-tauri/target/release/bundle/dmg/
```

To add a language: copy `ui/i18n/en.json`, translate it, and add it to `LANGUAGES` in `src-tauri/src/cli.rs`.

## License

MIT, see `LICENSE`. Fonts: Space Grotesk and JetBrains Mono, OFL license (`ui/fonts/`).
