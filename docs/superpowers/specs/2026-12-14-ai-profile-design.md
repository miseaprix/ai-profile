# AI Profile

## Pourquoi

Un même poste sert à plusieurs contextes : une mission en entreprise avec la clé d'API de la passerelle du client, un usage personnel sur abonnement Claude ou Codex, un essai avec une clé DeepSeek. Chaque harnais (Claude Code, Codex, Orca…) lit une seule configuration par défaut (`~/.claude`, `~/.codex`) : passer d'un contexte à l'autre mélange connexions, plugins, skills et instructions.

AI Profile donne à chaque contexte sa propre configuration de chaque harnais, et lance les harnais dessus. Il s'adresse aussi à quelqu'un qui n'a encore aucun harnais configuré.

Le contrôle est fin : un plugin installé dans un profil d'essai n'apparaît jamais dans un profil de production.

## Notions

- **Profil** : une identité (« Compagnie », « Perso »). Il regroupe ses secrets et ses configurations de harnais.
- **Secret** : une clé d'API, rangée une fois dans le profil et donnée à chaque harnais qui en a besoin. Exemple : la clé CompagnieGPT sert à la fois aux modèles Claude et GPT.
- **Configuration de harnais** : un harnais, un nom (« Claude », « Claude CompagnieGPT »), un dossier racine à lui, et une façon de se connecter :
  - abonnement : l'utilisateur se connecte dans le harnais, et la connexion reste dans le dossier racine ;
  - passerelle ou clé d'API : une adresse, un secret du profil, éventuellement un modèle.
- Un profil peut avoir plusieurs configurations du même harnais, par exemple une avec un plugin et une sans.

## Dossiers

Tout ce que les harnais d'un profil gardent est au même endroit :

```
~/.ai-profile/
  compagnie/
    claude/          première configuration Claude (CLAUDE_CONFIG_DIR)
    claude-essai/    une autre, nommée « Essai »
    codex/           première configuration Codex (CODEX_HOME)
    orca/            script Codex donné à l'Orca du profil
```

- Le profil par défaut garde `~/.claude` et `~/.codex` ; ses autres configurations vont dans `~/.ai-profile/default/`.
- Un dossier existant peut être choisi à la place. Il reste où il est, et n'est pas supprimé avec le profil. C'est le cas des profils repris de claude-profile.
- Les données de Claude Desktop et d'Orca restent dans `~/Library/Application Support`, où ces applications les rangent. Les clés sont dans `~/Library/Application Support/ai-profile/secrets/`, pour qu'une sauvegarde ou un dépôt de `~/.ai-profile` ne les contienne pas.

## Harnais pris en charge

| Harnais | Dossier racine | Passerelle ou clé |
|---|---|---|
| Claude Code | `CLAUDE_CONFIG_DIR` | `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_MODEL` |
| Claude Desktop | données séparées par profil, comme claude-profile | idem |
| Codex | `CODEX_HOME` | fournisseur dans le `config.toml` du profil (`model_provider`, `base_url`, `env_key`, `wire_api = "responses"`) ; la clé arrive par la variable nommée dans `env_key`, jamais dans le fichier |
| Orca | une instance par profil (`--user-data-dir`) | voir « Orca » |

Les autres harnais (OpenClaude, OpenCode, DeepSeek Harness…) viennent ensuite, sur le même modèle.

## Comportement

- **Lancer** une configuration ouvre le harnais avec ses variables d'environnement : dossier racine, adresse, clé. Les clés passent par l'environnement, jamais en arguments.
- **Le profil par défaut** reprend les dossiers habituels (`~/.claude`, `~/.codex`) sans rien y changer.
- **Les harnais absents** sont signalés, avec le lien d'installation officiel. Leur installation par AI Profile vient plus tard.
- **Les secrets** sont dans des fichiers privés (`0600`) sous le dossier d'AI Profile, comme les passerelles de claude-profile. Ils ne sont jamais affichés en clair.
- **Supprimer** un profil met ses dossiers à la corbeille, sauf si l'utilisateur choisit de les garder.

## Orca

Un Orca par profil, lancé avec `--user-data-dir` sur un dossier propre au profil, comme dans claude-profile.

**Claude** : Orca transmet `CLAUDE_CONFIG_DIR` et les variables de la passerelle aux `claude` de ses terminaux. Au premier lancement, il ajoute ses hooks au `settings.json` du profil, après une sauvegarde dans `settings.json.bak`. Ces hooks ne font rien hors d'Orca ; AI Profile le signale avant le premier lancement.

**Codex** : Orca ne respecte pas `CODEX_HOME`. Il lance Codex sur son propre miroir, construit à partir de `~/.codex`, connexion comprise. Pour qu'il tourne sur le dossier du profil :

1. AI Profile écrit pour chaque profil un script `~/.ai-profile/<profil>/orca/codex` qui lance la configuration Codex principale du profil : AI Profile fixe `CODEX_HOME`, lit la clé et démarre le vrai `codex`. La clé ne passe donc pas par Orca, et une clé changée vaut dès le lancement suivant de Codex.
2. AI Profile règle l'Orca du profil pour lancer ce script (`agentCmdOverrides.codex`) et pour ne pas approuver lui-même les dossiers (`agentWorkspaceTrustEnabled: false`). Sans ce second réglage, Orca ajoute une autorisation par projet dans `~/.codex/config.toml`.
   - Orca jamais ouvert pour ce profil : les réglages sont fournis dans `orca-data.json`, qu'Orca reprend à son premier lancement.
   - Orca déjà ouvert une fois : les réglages sont écrits dans sa base `profile-state.db`, Orca fermé, avec la somme SHA-256 et la révision qu'Orca vérifie au démarrage.
3. Ce format n'est pas public. Si la base n'a pas la forme attendue, AI Profile n'y touche pas et affiche le chemin du script à coller dans Réglages › Agents › Codex › Commande. Il n'écrit jamais dans l'Orca habituel de l'utilisateur.

Avec la commande en place, Codex tourne sur le dossier du profil en terminal comme en chat. Il n'hérite de `~/.codex` ni la connexion, ni les plugins, ni les skills.

En terminal, Orca n'affiche plus l'état de Codex (en cours, en attente) : ses hooks Codex sont dans `~/.codex/hooks.json`. Une option par profil copie ces hooks dans le dossier Codex du profil ; elle est désactivée par défaut.

**Configuration principale** : l'Orca d'un profil reçoit une seule configuration par harnais, celle que le profil désigne comme principale. Les autres se lancent hors d'Orca. Sans configuration Claude, l'Orca du profil reçoit un dossier Claude vide (`~/.ai-profile/<profil>/orca/claude`), pour ne pas retomber sur `~/.claude`. Sans configuration Codex, AI Profile prévient que Codex y utiliserait `~/.codex`.

## Codex sur une passerelle

Codex n'accepte que l'API Responses d'OpenAI (`/v1/responses`). La passerelle CompagnieGPT l'expose, en réponse simple comme en streaming. Une seule clé donne accès aux modèles Claude (`/v1/messages`) et GPT (`/v1/responses`). La liste des modèles se lit sur `/v1/models` ; un modèle absent de cette liste est refusé (`403 key_model_access_denied`).

AI Profile écrit ce fournisseur dans le `config.toml` de la configuration :

```toml
model_provider = "ai-profile"
model = "gpt-5.4"

[model_providers.ai-profile]
name = "CompagnieGPT"
base_url = "<adresse de la passerelle>/v1"
env_key = "AI_PROFILE_API_KEY"
wire_api = "responses"
```

Codex ne connaît pas les caractéristiques des modèles servis par une passerelle et prévient qu'il prend des valeurs par défaut. AI Profile propose les modèles lus sur `/v1/models`.

## Rapport avec claude-profile

AI Profile reprend le code de claude-profile (Tauri, Rust) et l'étend. Il importe les profils existants de claude-profile : chaque profil devient un profil AI Profile avec une configuration Claude. claude-profile reste utilisable tant qu'AI Profile ne couvre pas tout.

Les dossiers racines restent de simples dossiers : un outil comme chezmoi peut les versionner.

## Approches écartées

- **Passer `CODEX_HOME` à Orca** : ignoré, Orca impose son miroir.
- **Comptes Codex gérés par Orca** (`orca account add`) : connexion par abonnement seulement, et plugins ou skills partagés avec `~/.codex`.
- **Faire coller le chemin du script par l'utilisateur** : gardé seulement en secours.
- **Un `codex` en tête du `PATH`** : le shell d'Orca reconstruit le `PATH`.
- **Modifier Orca** : les utilisateurs ont l'Orca officiel.

## Hors périmètre de la première version

L'installation des harnais, les harnais autres que Claude et Codex, et le trousseau macOS pour les secrets.

## Systèmes

AI Profile vise macOS, Windows et Linux, dans cet ordre. La première version est pour macOS. Les profils, les clés, les dossiers `~/.ai-profile/<profil>/` et l'interface sont communs.

- **Windows** : terminal, raccourcis, protection des clés et Claude Desktop sur le modèle de claude-profile ; script Codex propre à Windows ; Orca à essayer.
- **Linux** : Claude Code et Codex en terminal d'abord, puis Orca, à essayer. Claude Desktop seulement s'il existe une version officielle.

## Vérifications

- Lancer chaque configuration et contrôler, dans l'environnement du processus du harnais, le dossier racine et la présence de la clé, sans afficher la clé.
- Codex dans l'Orca d'un profil : il tourne sur le dossier du profil en terminal et en chat, et `~/.codex` reste inchangé.
- Deux profils avec le même harnais : un plugin ajouté dans l'un n'apparaît pas dans l'autre.
