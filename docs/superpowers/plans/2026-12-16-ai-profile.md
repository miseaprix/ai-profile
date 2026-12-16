# AI Profile Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** une app macOS où un profil (Compagnie, Perso) regroupe ses clés et ses configurations Claude et Codex, chacune dans son dossier, et les lance en terminal, dans Claude Desktop ou dans un Orca par profil.

**Architecture:** on part du code de claude-profile. Son `Profile` (une configuration Claude) devient `Config`, avec un harnais et un profil de rattachement ; la liste reste plate, donc lancement, copies de Claude et consommation continuent de marcher par `id`. Un nouveau `Profile` léger porte le nom, les clés et les options d'Orca. Codex dans Orca passe par un script d'une ligne qui appelle `ai-profile cli <config>` : un seul chemin de lancement.

**Tech Stack:** Rust 2024, Tauri 2, JS sans framework, `toml_edit` et `sha2` (seules nouvelles dépendances directes).

**Spec:** `docs/superpowers/specs/2026-12-14-ai-profile-design.md`

## Global Constraints

- macOS 14 minimum. Windows et Linux hors périmètre.
- Harnais : Claude Code, Claude Desktop, Codex, Orca. Les absents sont signalés avec un lien, jamais installés.
- Une clé n'apparaît jamais dans un argument, un journal, une erreur, l'interface ou un fichier de harnais, sauf les réglages de passerelle de Claude Desktop, qui l'exigent. Fichiers de clé en `0600`.
- Le profil `default` utilise `~/.claude` et `~/.codex` sans rien y écrire.
- Orca est l'Orca officiel. AI Profile n'écrit que dans les réglages de l'Orca d'un profil, Orca fermé, et jamais dans l'Orca habituel (`app_support/Orca`).
- Les tests ne touchent jamais aux vrais dossiers : tout passe par `Paths`.
- Commentaires et documentation décrivent le comportement actuel, pas l'historique.
- Chaque texte d'interface existe dans `ui/i18n/fr.json` et `en.json` ; chaque code d'erreur dans `CODES` et dans les deux langues.
- Commits locaux seulement. Aucun dépôt GitHub, push ou release sans accord.
- `cargo` : `export PATH="$(dirname $(rustup which cargo)):$PATH"`. « Tests » désigne `cargo test` puis `cargo clippy --all-targets` dans `src-tauri`, sans échec ni avertissement.

## Review Focus

1. Orca ouvert sur un profil sans configuration Claude ou Codex : l'agent ne doit pas retomber en silence sur `~/.claude`, et le cas Codex doit être annoncé (tâche 6).
2. Passerelle sans `/v1/responses` : la création d'une configuration Codex échoue avec une explication, pas Codex plus tard (tâche 4).
3. `config.toml` déjà modifié par Codex ou à la main : commentaires et réglages conservés, fichier illisible laissé intact (tâche 4).
4. claude-profile encore installé : son lanceur « Claude Compagnie » n'est ni remplacé ni bloquant (tâche 7).
5. Chemin avec espace ou apostrophe dans le script Codex : il démarre quand même (tâche 6).

## Fichiers

| Fichier (`src-tauri/src/`) | Rôle |
|---|---|
| `profile.rs` | `Paths`, `Store`, `Profile`, `Config`, `Harness`, `Secret` |
| `secrets.rs` (nouveau) | lire, écrire, supprimer une clé |
| `codex.rs` (nouveau) | commande Codex, fournisseur dans `config.toml` |
| `orca.rs` (nouveau) | lancer Orca, script Codex, état du réglage, hooks |
| `launch.rs` | Claude Desktop et terminal |
| `manage.rs` | créer, modifier, supprimer profils et configurations |
| `import.rs` | reprise des profils de claude-profile |
| `fetch.rs` | recherche des programmes, modèles et test d'une passerelle |
| `gui.rs`, `cli.rs`, `ui/` | interface et ligne de commande |

---

### Task 1: Essai de la chaîne complète dans Orca

Trois points du document ne sont pas prouvés. **Cette tâche demande l'utilisateur** pour accepter les hooks dans Codex : Orca interdit à un agent de répondre à cette question. Rien n'est développé avant son résultat.

**Files:**
- Create: `docs/essai-orca-codex.md`

- [ ] **Step 1: Préparer**

Dans un dossier `mktemp -d` en `0700` : copie de `~/.codex/config.toml`, `work/`, `orca-data/`, `codex/config.toml` avec le fournisseur du document (`model = "gpt-5.4"`, `env_key = "AI_PROFILE_API_KEY"`), la clé CompagnieGPT dans `key` en `0600`, et le script `codex` :

```sh
#!/bin/sh
export CODEX_HOME='<T>/codex'
export AI_PROFILE_API_KEY="$(cat '<T>/key')"
exec codex "$@"
```

Lancer Orca sans aucune variable `ORCA_*`, avec `--user-data-dir=<T>/orca-data`.

- [ ] **Step 2: Réglages d'Orca**

Orca fermé, écrire `agentCmdOverrides.codex` et `agentWorkspaceTrustEnabled: false` dans sa base, avec somme et révision ; essayer aussi `orca-data.json` sur un dossier neuf.
Expected: Orca démarre sans alerte et garde les deux réglages.

- [ ] **Step 3: Chaîne complète**

Run: `ORCA_USER_DATA_PATH=<T>/orca-data orca agent launch --agent codex --surface terminal --worktree path:<T>/work --prompt "Réponds uniquement: OK"`, puis la même commande avec `--surface chat`.
Expected: réponse « OK » dans les deux modes.

- [ ] **Step 4: Réglage de confiance**

Run: `diff <T>/config.toml.avant ~/.codex/config.toml`
Expected: aucune différence.

- [ ] **Step 5: Hooks**

Copier dans `<T>/codex/hooks.json` les seuls groupes de `~/.codex/hooks.json` dont une commande contient `/.orca/agent-hooks/`. Relancer en terminal et accepter les hooks dans Codex.
Expected: Orca affiche l'état de Codex (en cours, puis terminé).

- [ ] **Step 6: Nettoyer et consigner**

Arrêter les processus lancés sur `<T>`, restaurer `~/.codex/config.toml` s'il a changé, supprimer `<T>`. Écrire les trois résultats dans `docs/essai-orca-codex.md`.

**Si le step 3 échoue : arrêter et revenir vers l'utilisateur.** Si le step 5 échoue, retirer l'option des hooks du document et des tâches 6 et 8.

---

### Task 2: Le projet, macOS seulement

**Files:**
- Create: dépôt `~/dev/perso/ai-profile` à partir de claude-profile, `docs/` actuel conservé
- Delete: `src/win.rs`, `tauri.windows.conf.json`, branches et dépendances Windows, clés i18n `*_win`, anciens `docs/` de claude-profile
- Modify: `Cargo.toml`, `tauri.conf.json`, `lib.rs`, `gui.rs`, `cli.rs`, `mac.rs`, `notify.rs`, `error.rs`, `ui/`, `.github/workflows/*`

**Interfaces:**
- Produces: crate `ai_profile`, binaire `ai-profile`, identifiant `local.ai-profile`, version `0.1.0`, `REPO = "miseaprix/ai-profile"`, `Paths::root()` = `app_support/ai-profile`, `LAUNCHER_ID = "local.ai-profile.launcher."`

- [ ] **Step 1: Cloner avec l'historique**, puis `git remote remove origin`, pour qu'aucun push ne parte vers claude-profile. Y remettre le document, le plan et l'essai.
- [ ] **Step 2: Retirer Windows.** Run: `grep -rnE "windows|_win\b|win::" src-tauri/src ui .github` ; Expected: plus aucune branche Windows.
- [ ] **Step 3: Renommer.** Run: `grep -rn "claude-profile" src-tauri ui .github` ; Expected: aucun résultat. Les dossiers `Claude-Profile-<id>` et `Orca-Profile-<id>` gardent leur nom, pour reprendre les données existantes.
- [ ] **Step 4: Le workflow de release** passe en `workflow_dispatch` seul.
- [ ] **Step 5: Tests**, puis `pnpm tauri build --bundles app` ; Expected: l'app s'ouvre à côté de claude-profile, avec sa propre liste.
- [ ] **Step 6: Commit** `AI Profile, à partir de claude-profile 0.5.0`

---

### Task 3: Profils, configurations et clés

**Files:**
- Create: `src/secrets.rs`
- Modify: `src/profile.rs`, `src/envfile.rs`, `src/launch.rs`, `src/manage.rs`, et les appels à l'ancien `Profile`

**Interfaces:**
- Produces:

```rust
pub enum Harness { Claude, Codex }            // serde lowercase
pub struct Secret { pub id: String, pub name: String }
pub struct Profile { pub id: String, pub name: String, pub secrets: Vec<Secret>, pub orca_hooks: bool }
// Config : champs de l'ancien Profile, sans env_file, plus :
//   profile: String, harness: Harness, main: bool,
//   base_url: Option<String>, secret: Option<String>, model: Option<String>
pub struct Store { version: u32 /* 2 */, pub profiles: Vec<Profile>, pub configs: Vec<Config>, pub settings: Settings }

impl Store {
    pub fn profile(&self, id: &str) -> Result<&Profile>;
    pub fn get(&self, id: &str) -> Result<&Config>;            // et get_mut
    pub fn main(&self, profile: &str, h: Harness) -> Option<&Config>;
    pub fn set_main(&mut self, id: &str) -> Result<()>;
    pub fn insert_profile(&mut self, p: Profile) -> Result<()>;
    pub fn insert(&mut self, c: Config) -> Result<()>;         // main = true si première du harnais
}
impl Config { pub fn is_default(&self) -> bool }               // id "default" ou "default-codex"
impl Paths {
    pub fn config_dir(&self, profile: &str, h: Harness, id: &str) -> PathBuf; // ~/.ai-profile/<profil>/claude, codex, claude-<nom>…
    pub fn secret(&self, profile: &str, id: &str) -> PathBuf;  // root/secrets/<profile>/<id>.key
    pub fn tools(&self, profile: &str) -> PathBuf;             // ~/.ai-profile/<profile>/orca
}
// secrets.rs
pub fn write(paths: &Paths, profile: &str, id: &str, key: &str) -> Result<()>;
pub fn read(paths: &Paths, profile: &str, id: &str) -> Result<String>;
// launch.rs
pub fn gateway_env(paths: &Paths, c: &Config) -> Result<Option<GatewayEnv>>;
```

Les noms de configuration restent uniques dans toute l'app : ils nomment les copies et lanceurs de Claude.

- [ ] **Step 1: Écrire les tests**

```rust
#[test] fn new_store_has_the_usual_folders() {
    // un profil "default", deux configs "default" et "default-codex"
    assert_eq!(s.get("default").unwrap().config_dir, p.home.join(".claude"));
    assert_eq!(s.get("default-codex").unwrap().config_dir, p.home.join(".codex"));
    assert!(s.configs.iter().all(|c| c.is_default() && c.main));
}
#[test] fn one_main_config_per_harness() {
    // compagnie : a1 et a2 Claude, a3 Codex
    s.set_main("a2").unwrap();
    assert_eq!(s.main("compagnie", Harness::Claude).unwrap().id, "a2");
    assert_eq!(s.main("compagnie", Harness::Codex).unwrap().id, "a3");
}
#[test] fn config_needs_a_known_profile_and_secret() {
    // profil inconnu -> "not_found" ; secret absent du profil -> "secret_missing"
}
#[test] fn one_key_serves_both_harnesses() {
    secrets::write(&p, "compagnie", "cle", "SECRET").unwrap();
    for id in ["compagnie", "compagnie-codex"] {
        assert_eq!(launch::gateway_env(&p, s.get(id).unwrap()).unwrap().unwrap().token, "SECRET");
    }
    // mode 0o600 ; clé vide, avec espace ou guillemet -> "gateway_token"
}
#[test] fn codex_folder_name() {
    assert_eq!(p.config_dir("compagnie", Harness::Codex, "compagnie-codex"), p.home.join(".ai-profile/compagnie/codex"));
}
```

`corrupt_file_is_kept` couvre aussi : version 1, config d'un profil absent, `..` comme id de profil ou de secret.

- [ ] **Step 2: Run** `cargo test` ; Expected: FAIL à la compilation.
- [ ] **Step 3: Implémenter.** Renommer d'abord l'ancien `Profile` en `Config`, puis ajouter les champs. `envfile.rs` ne garde que la lecture (`read_gateway_env`, `budget`). Nouveau code d'erreur : `secret_missing`. `env_warning` et `fix_env_permissions` disparaissent.
- [ ] **Step 4: Tests** ; Expected: PASS.
- [ ] **Step 5: Commit** `profils, configurations et clés partagées`

---

### Task 4: Codex en terminal

**Files:**
- Create: `src/codex.rs`
- Modify: `src/launch.rs`, `src/fetch.rs`, `Cargo.toml` (`toml_edit`)

**Interfaces:**
- Consumes: `Config`, `gateway_env`
- Produces:

```rust
// codex.rs
pub const KEY_VAR: &str = "AI_PROFILE_API_KEY";
pub fn command(c: &Config, env: Option<&GatewayEnv>, args: &[OsString]) -> Command;
pub fn set_provider(dir: &Path, name: &str, base_url: &str, model: Option<&str>) -> Result<()>;
// fetch.rs
pub fn find(h: Harness, home: &Path, path: &OsStr) -> Option<PathBuf>;  // remplace find_claude
pub fn models(env: &GatewayEnv) -> Result<Vec<String>>;                 // GET /v1/models, triés
pub fn check_responses(env: &GatewayEnv) -> Result<()>;
```

- [ ] **Step 1: Écrire les tests**

```rust
#[test] fn codex_command_keeps_the_key_out_of_arguments() {
    // args == ["codex", "login"] ; env == CODEX_HOME=<dossier> et AI_PROFILE_API_KEY=SECRET
    // configuration par défaut : aucune variable ajoutée
    // OPENAI_API_KEY, OPENAI_BASE_URL et CODEX_API_KEY héritées sont retirées
}
#[test] fn provider_is_written_and_the_rest_is_kept() {
    // départ : "# note\n[tui]\nx = true\n"
    set_provider(dir, "CompagnieGPT", "https://gw/", Some("gpt-5.4")).unwrap();
    // garde "# note" et [tui] ; model_provider = "ai-profile" ; model = "gpt-5.4"
    // [model_providers.ai-profile] name "CompagnieGPT", base_url "https://gw/v1",
    //   env_key "AI_PROFILE_API_KEY", wire_api "responses"
    // une adresse qui finit déjà par /v1 n'est pas doublée ; model None garde l'ancien modèle
}
#[test] fn broken_config_toml_is_left_alone() {
    // "[oops" -> erreur "codex_config_invalid", contenu identique
}
#[test] fn gateway_models_and_responses() {
    // serveur de test : liste triée ; 404 ou 405 sur /v1/responses -> "no_responses" ; 400 et 403 -> Ok
}
```

- [ ] **Step 2: Run** `cargo test codex gateway_models` ; Expected: FAIL.
- [ ] **Step 3: Implémenter.** `check_responses` envoie `{}` en POST : sans modèle, la passerelle refuse sans rien facturer. `launch::cli` et `launch::terminal` choisissent la commande selon `c.harness`. Codes d'erreur : `codex_config_invalid`, `no_responses`, `codex_not_found`.
- [ ] **Step 4: Tests** ; Expected: PASS.
- [ ] **Step 5: Commit** `Codex sur le dossier du profil, par abonnement ou passerelle`

---

### Task 5: Créer, modifier, supprimer

**Files:**
- Modify: `src/manage.rs`

**Interfaces:**
- Consumes: tâches 3 et 4
- Produces:

```rust
pub struct NewGateway { pub base_url: String, pub secret: SecretChoice, pub model: Option<String>, pub budget_usd: Option<f64> }
pub enum SecretChoice { Existing(String), New { name: String, key: String } }  // sans Debug
// NewProfile devient NewConfig : profile: String, harness: Harness, gateway: Option<NewGateway>
pub fn create_profile(paths: &Paths, name: &str) -> Result<String>;
pub fn create(paths: &Paths, n: NewConfig, exe: &Path) -> Result<String>;
pub fn set_connection(paths: &Paths, id: &str, base_url: &str, model: Option<&str>) -> Result<()>;
pub fn set_secret(paths: &Paths, profile: &str, secret: &str, key: &str) -> Result<()>;
pub fn rename_profile(paths: &Paths, id: &str, name: &str) -> Result<()>;
pub fn plan_profile_removal(paths: &Paths, s: &Store, id: &str, keep_data: bool) -> Result<Removal>;
pub fn remove_profile(paths: &Paths, id: &str, keep_data: bool) -> Result<()>;
```

Id d'une configuration : `<profil>` pour la première Claude, `<profil>-codex` pour la première Codex, sinon `<profil>-<slug du nom>`, avec le suffixe numérique actuel si le nom est pris.

- [ ] **Step 1: Écrire les tests**

```rust
#[test] fn creates_claude_and_codex_on_one_key() {
    // ids "compagnie" et "compagnie-codex", un seul fichier de clé, config.toml sans la clé,
    // pas de dossier Desktop, de copie ni de lanceur pour Codex
}
#[test] fn failed_creation_leaves_nothing() {
    // "no_responses" : ni dossier Codex, ni clé, ni entrée dans la liste
}
#[test] fn new_key_reaches_claude_desktop() {
    // set_secret met à jour la clé et les réglages de chaque Desktop qui l'utilise ;
    // l'un d'eux est ouvert -> "running", rien n'est changé
}
#[test] fn plugin_stays_in_its_config() {
    // deux Claude du même profil : un fichier dans plugins/ de l'un n'existe pas dans l'autre
}
#[test] fn removing_a_profile_takes_everything_it_owns() {
    // trash : dossiers des configs et Orca-Profile-<id> ; delete : clés et ~/.ai-profile/<id>
    // keep_data : les données passent dans keep ; "default" -> "default_protected"
    // dossier partagé avec un autre profil -> "dir_protected"
}
#[test] fn removing_the_main_config_promotes_the_next() {}
```

- [ ] **Step 2: Run** `cargo test manage` ; Expected: FAIL.
- [ ] **Step 3: Implémenter.** `copy_from` et `isolate` ne valent que pour Claude. `check_responses` s'exécute avant toute écriture.
- [ ] **Step 4: Tests** ; Expected: PASS.
- [ ] **Step 5: Commit** `création et suppression de profils à plusieurs harnais`

---

### Task 6: Un Orca par profil

**Files:**
- Create: `src/orca.rs`
- Modify: `src/launch.rs` (le code Orca en part), `src/manage.rs` (appelle `write_wrapper`)

**Interfaces:**
- Consumes: `Store::main`, `Paths::tools`, `gateway_env`, `mac::sh`
- Produces:

```rust
pub enum CodexState { Missing, Todo, Ready }   // serde lowercase
pub fn open(paths: &Paths, profile: &str) -> Result<()>;
pub fn wrapper(paths: &Paths, profile: &str) -> PathBuf;          // ~/.ai-profile/<profil>/orca/codex
pub fn write_wrapper(paths: &Paths, s: &Store, profile: &str, exe: &Path) -> Result<()>;
pub fn codex_state(paths: &Paths, s: &Store, profile: &str) -> CodexState;
pub fn set_hooks(paths: &Paths, profile: &str, on: bool) -> Result<()>;
/// Orca du profil fermé. Ok(false) : forme inconnue, rien écrit, réglage à faire à la main.
pub fn configure(paths: &Paths, profile: &str) -> Result<bool>;
```

- [ ] **Step 1: Écrire les tests**

```rust
#[test] fn orca_gets_the_main_claude_config() {
    // deux Claude : CLAUDE_CONFIG_DIR et ANTHROPIC_* viennent de la principale
    // sans config Claude : CLAUDE_CONFIG_DIR == ~/.ai-profile/<profil>/orca/claude, jamais absent
    // profil default : `open Orca.app`, sans variable
}
#[test] fn wrapper_runs_the_main_codex_config() {
    // exe = "<tmp>/l'app test/ai-profile", un script qui affiche ses arguments
    // `codex -c a=b app-server` -> "cli compagnie-codex -- -c a=b app-server"
    // set_main sur une autre config Codex change l'id ; plus de config Codex : script supprimé
}
#[test] fn codex_state_reads_orca_settings() {
    // pas de config Codex : Missing ; base absente ou autre commande : Todo ;
    // $.agentCmdOverrides.codex == chemin du script : Ready (base WAL fermée comprise)
}
#[test] fn configure_seeds_a_new_orca() {
    // dossier absent : orca-data.json == {"settings":{"agentCmdOverrides":{"codex":<script>},"agentWorkspaceTrustEnabled":false}}
}
#[test] fn configure_updates_a_closed_orca() {
    // base au schéma d'Orca : les deux réglages changent, les autres restent, accents compris ;
    // content_hash == sha256(payload) ; révision de la ligne et de profile_state_meta == ancienne + 1
    // déjà à jour : rien n'est écrit
}
#[test] fn configure_leaves_an_unknown_base_alone() {
    // somme déjà fausse, colonne absente ou domain_version != 1 -> Ok(false), octets identiques
    // Orca du profil ouvert -> Ok(false) ; profil default -> jamais touché
}
#[test] fn only_orca_hooks_are_copied() {
    // source : un groupe personnel et un groupe Orca par événement ; cible : un groupe à elle
    // on : groupe à elle + groupe Orca ; deux fois on : pas de doublon ; off : seul le sien reste
    // source absente -> "orca_hooks_missing" ; profil default -> "default_protected"
}
```

- [ ] **Step 2: Run** `cargo test orca` ; Expected: FAIL.
- [ ] **Step 3: Implémenter.** Le script tient en une ligne : `exec '<exe>' cli <config> -- "$@"`. Il est réécrit à la création, à la suppression, au changement de configuration principale et au démarrage de l'app. `orca_uses_claude` disparaît : Orca est proposé dès qu'il est installé. La lecture de sa base garde la reprise `immutable=1`. `configure` s'exécute dans `open`, avant le lancement ; l'écriture tient en une transaction `begin immediate` par `/usr/bin/sqlite3`, qui fournit aussi `sha3` mais pas `sha256` : calculer la somme en Rust avec `sha2`.
- [ ] **Step 4: Tests** ; Expected: PASS.
- [ ] **Step 5: Commit** `un Orca par profil, avec Claude et Codex`

---

### Task 7: Reprendre les profils de claude-profile

**Files:**
- Modify: `src/import.rs` (remplacé), `src/mac.rs`

**Interfaces:**
- Produces: `scan(paths: &Paths, s: &Store) -> Vec<Candidate>` avec `Candidate { id, name, gateway: bool }` ; `import(paths: &Paths, id: &str, exe: &Path) -> Result<()>`

- [ ] **Step 1: Écrire les tests**

```rust
#[test] fn imports_a_gateway_profile() {
    // source : app_support/claude-profile/profiles.json, version 1, profil "compagnie" avec son .env
    // profil "compagnie" + config Claude "compagnie" : mêmes dossiers Claude et Desktop, imported == true,
    // login_done, couleur, budget et icône repris, clé dans secrets/compagnie/
    // profiles.json et .env inchangés ; "default" et les déjà importés ne sont pas proposés
}
#[test] fn unreadable_env_imports_nothing() { /* "env_missing", liste inchangée */ }
#[test] fn launcher_of_claude_profile_is_left_in_place() {
    // "Claude Compagnie.app" d'identifiant local.claude-profile.launcher.compagnie :
    // write_launcher rend Ok et ne modifie pas le fichier ; toute autre app -> "launcher_exists"
}
```

- [ ] **Step 2: Run** `cargo test import launcher` ; Expected: FAIL.
- [ ] **Step 3: Implémenter.** Un profil importé garde ses données par défaut à la suppression.
- [ ] **Step 4: Tests** ; Expected: PASS.
- [ ] **Step 5: Commit** `import des profils de claude-profile`

---

### Task 8: Interface et ligne de commande

**Files:**
- Modify: `src/gui.rs`, `src/cli.rs`, `ui/window.js`, `ui/app.js`, `ui/panel.js`, `ui/index.html`, `ui/style.css`, `ui/i18n/*.json`

**Interfaces:**
- Consumes: tâches 3 à 7
- Produces: `State { profiles: Vec<ProfileView>, missing: Vec<&str>, … }`, `ProfileView { profile, configs: Vec<View>, orca: Option<CodexState>, codex_command: Option<String> }`. Commandes : `create_profile`, `rename_profile`, `remove_profile`, `profile_removal_plan`, `set_secret`, `set_connection`, `set_main`, `gateway_models`, `set_orca_hooks`, `open_install`, et les existantes par id de configuration.

- [ ] **Step 1: Tests Rust**

```rust
#[test] fn views_never_hold_a_key() { /* le JSON de ProfileView ne contient pas "SECRET" */ }
#[test] fn install_links_are_fixed() {
    // claude, claude-desktop, codex, orca -> une adresse https ; autre nom -> "not_found"
}
#[test] fn parses_add() {
    // add compagnie --gateway f.env
    // add compagnie-codex --profile compagnie --harness codex --gateway f.env --model gpt-5.4
    // sans --profile : profil du même id, créé s'il n'existe pas ; `orca` prend un id de profil
}
```

Le test existant qui compare les clés de `fr.json` et `en.json` couvre les nouveaux textes.

- [ ] **Step 2: Run** ; Expected: FAIL. **Step 3: Implémenter** commandes et CLI ; Tests ; Expected: PASS.
- [ ] **Step 4: Fenêtre.** Une section par profil : nom, bouton Orca, « Ajouter une configuration », menu (renommer, clés, Codex dans Orca, supprimer). Dedans, les cartes actuelles avec le harnais et la mention « principale » s'il y en a plusieurs. Le panneau de la barre des menus suit le même regroupement.
- [ ] **Step 5: Formulaire de configuration.** Harnais, puis abonnement ou passerelle. Passerelle : adresse, clé du profil ou nouvelle clé, modèle avec suggestions de `gateway_models` (saisie libre si la liste échoue). Nom proposé : « Compagnie », puis « Compagnie Codex ».
- [ ] **Step 6: Guide « Codex dans Orca ».** L'état (prêt, à faire, ou sans Codex) et l'option des hooks, en disant que Codex demandera une fois de les accepter. Le chemin du script avec « Copier » et les deux réglages manuels n'apparaissent que si `configure` a rendu `false`. Sans Codex : « Ce profil n'a pas de configuration Codex : Codex ouvert dans cet Orca utiliserait ton `~/.codex` ». Avant la première ouverture d'Orca, dire qu'il ajoute ses hooks au `settings.json` du profil.
- [ ] **Step 7: Vérifier dans l'app** avec un `HOME` temporaire : créer un profil, deux configurations sur une même clé, ouvrir le guide, supprimer. Expected: aucun message d'erreur, clavier utilisable dans chaque dialogue.
- [ ] **Step 8: Commit** `interface par profil, guide Codex dans Orca`

---

### Task 9: Recette et documentation

**Files:**
- Modify: `README.md`, `README.fr.md`
- Create: `docs/recette-0.1.0.md`

- [ ] **Step 1: Recette réelle, avec l'utilisateur.** Importer le profil Compagnie, y ajouter Codex sur la même clé, puis constater :
  - Claude et Codex répondent en terminal, sur le dossier du profil ;
  - dans l'Orca du profil, Claude et Codex répondent, et l'état passe à « prêt » ;
  - `~/.claude/settings.json` et `~/.codex/config.toml` sont identiques avant et après ;
  - un skill de test posé dans une configuration n'apparaît pas dans l'autre ;
  - `ps -axww -o command` ne montre jamais la clé.
- [ ] **Step 2: README** dans les deux langues : ce qu'est un profil, les harnais, Codex dans Orca, où sont les clés (fichiers privés, non chiffrés), la ligne de commande.
- [ ] **Step 3: Commit** `recette et documentation de la 0.1.0`
- [ ] **Step 4: Demander à l'utilisateur** s'il veut créer le dépôt GitHub et publier.
