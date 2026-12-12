# Ouvrir un profil dans Orca

## Pourquoi

Orca (orca.dev) pilote plusieurs agents Claude Code en parallèle. On veut le lancer depuis claude-profile sur le dossier de configuration Claude Code d'un profil, comme on lance déjà Claude Desktop : un Orca par profil, côte à côte.

## Comportement

- Si `/Applications/Orca.app` existe (macOS), chaque profil a un bouton « Orca », et la commande `claude-profile orca <id>` existe.
- Le bouton n'est proposé que si Orca démarre Claude par défaut : son réglage `defaultTuiAgent` vaut `claude` ou `claude-agent-teams`, ou rien (le premier agent trouvé, donc Claude s'il est installé). On lit celui de l'Orca du profil une fois ouvert, sinon celui de l'Orca habituel, dans `profiles/local-default/profile-state.db`. Ce fichier n'est pas un format public : s'il est illisible, le bouton reste proposé. La commande `claude-profile orca <id>` marche dans tous les cas.
- Profil par défaut : ouvre l'Orca habituel, sans rien changer.
- Autre profil : démarre une instance d'Orca à part.
  - Données d'Orca dans `~/Library/Application Support/Orca-Profile-<id>` (`--user-data-dir`).
  - `CLAUDE_CONFIG_DIR` vaut le dossier de configuration du profil.
  - Profil passerelle : `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN` et `ANTHROPIC_MODEL` sont passés en variables d'environnement, jamais en arguments.
- Si l'instance du profil tourne déjà, Orca la met au premier plan : il n'accepte qu'une instance par dossier de données.
- Supprimer un profil met aussi son dossier Orca à la corbeille, ou le garde si les données du profil sont gardées.

## Approches

- **Une instance par profil** (retenue) : même modèle que Claude Desktop. Les espaces de travail et l'appli mobile se configurent une fois par profil.
- Un seul Orca, relancé sur le profil choisi : ferme les agents en cours à chaque changement.
- Les comptes Claude gérés par Orca : ils ne changent que l'authentification, pas tout le dossier de configuration.

## Comment Orca s'en sert

Orca lit `CLAUDE_CONFIG_DIR` au démarrage et la transmet aux `claude` de ses terminaux. Il traite ce dossier comme la configuration principale : au premier lancement, il ajoute ses hooks au `settings.json` du profil, après l'avoir sauvegardé dans `settings.json.bak`, et ajoute un raccourci `ctrl+alt+g` à `keybindings.json`. Hors d'un terminal Orca, ces hooks ne font rien. Orca relit aussi l'environnement du shell de connexion, qui ne doit pas redéfinir `CLAUDE_CONFIG_DIR`.

## Hors périmètre

Windows, l'état « ouvert » de l'instance Orca dans l'interface, et la fermeture d'Orca depuis claude-profile.
