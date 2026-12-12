# claude-profile

[English](README.md)

Plusieurs Claude côte à côte sur le même ordinateur : compte perso, passerelle API, clients. Chaque profil a son icône, ses conversations et son historique Claude Code.

Projet personnel, non affilié à Anthropic. macOS 14 ou plus, ou Windows 11 avec Claude Desktop du Microsoft Store ou de claude.ai. Linux est prévu.

![claude-profile sous macOS : ton Claude habituel avec ses limites de 5 heures et de 7 jours, un profil passerelle avec son budget du mois](docs/images/macos-profiles.png)

![claude-profile sous Windows : ton Claude habituel, un profil passerelle avec son budget du mois, un profil d'essai arrêté](docs/images/windows-profiles.png)

## Installer

Télécharge le fichier de ton système sur la page [Releases](https://github.com/miseaprix/claude-profile/releases/latest). Aucun outil de compilation n'est nécessaire. Claude Desktop doit déjà être installé.

**Windows** : `claude-profile_<version>_x64-setup.exe`. Il s'installe pour toi seul, sans droits administrateur. L'installeur n'est pas signé : SmartScreen affiche « Windows a protégé votre ordinateur », clique « Informations complémentaires » puis « Exécuter quand même ». Lance-le depuis l'Explorateur de fichiers, pas depuis le terminal de Claude Desktop.

**macOS** : `claude-profile_<version>_aarch64.dmg`. Ouvre-le et glisse `claude-profile` dans `Applications`.

L'app n'est pas signée par Apple : la première fois, macOS refuse de l'ouvrir.

1. Ouvre claude-profile. macOS affiche « Élément claude-profile non ouvert » : clique **Terminé**, pas « Placer dans la corbeille ».
2. Ouvre Réglages Système → Confidentialité et sécurité, et descends tout en bas, à la section **Sécurité**. Sous « Autoriser les applications depuis », une ligne indique que claude-profile a été bloqué : clique **Ouvrir quand même**. Si la ligne n'y est pas, quitte et rouvre Réglages Système.
3. Valide avec Touch ID ou ton mot de passe, puis clique **Ouvrir**.

Le bouton reste disponible environ une heure après le refus. Passé ce délai, rouvre claude-profile pour le faire revenir. Ensuite, l'app s'ouvre normalement.

Au premier lancement, macOS demande aussi si claude-profile peut envoyer des notifications : accepte pour être prévenu d'une nouvelle version ou d'un Claude rouvert sur le mauvais profil. Réglages → Général montre l'état et aide à changer d'avis.

**Mettre à jour** : quitte claude-profile (icône de la barre des menus → Quitter claude-profile), remplace l'app par la nouvelle, puis rouvre-la. Tes profils, réglages et Claude ouverts ne bougent pas. Si l'app change de dossier (par exemple de `~/Applications` vers `Applications`), désactive puis réactive « Ouvrir claude-profile au démarrage de la session » dans Réglages → Général : sinon l'ouverture au démarrage vise l'ancien emplacement. Les raccourcis des profils se mettent à jour seuls.

Pour la compiler toi-même, voir [Développer](#développer).

## Utiliser

L'icône de la barre des menus (macOS) ou près de l'horloge (Windows) liste les profils. Chaque profil est aussi dans Spotlight ou dans le menu Démarrer, sous « Claude <Nom> ».

Un profil ouvre son propre Claude, à côté de ton Claude habituel, avec sa propre icône dans le Dock ou la barre des tâches.

Pour une passerelle API, « Nouveau profil » → « Passerelle API » demande l'adresse de la passerelle, la clé et, au choix, le budget du mois. Pour changer l'adresse ou la clé plus tard : menu « … » de la carte → « Changer l'adresse ou la clé », profil arrêté.

![Un profil passerelle dans Claude Desktop sous Windows](docs/images/windows-gateway.png)

Si [Orca](https://orca.dev) est installé (macOS) et démarre Claude par défaut, le bouton « Orca » ouvre un Orca à part pour le profil, sur son dossier de configuration Claude Code et, pour une passerelle, sur son adresse et sa clé. Au premier lancement, Orca ajoute ses hooks au `settings.json` du profil, après l'avoir sauvegardé dans `settings.json.bak`. Ils ne font rien hors d'Orca.

En ligne de commande, avec `/Applications/claude-profile.app/Contents/MacOS/claude-profile` (macOS) ou `%LOCALAPPDATA%\claude-profile\claude-profile.exe` (Windows) :

```text
claude-profile list
claude-profile add <id> [--name <nom>] [--gateway <fichier.env>] [--color <couleur>] [--badge <image>] [--config <dossier>] [--copy-from <id>]
claude-profile app <id>
claude-profile orca <id>
claude-profile cli <id> [-- arguments de claude]
claude-profile remove <id>
```

En ligne de commande, `--gateway` lit une fois un fichier `.env` qui contient `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN` et, au choix, `CLAUDE_MODEL` et `<QUELQUE_CHOSE>_BUDGET`. Il est lu, jamais exécuté, et l'app garde ensuite sa propre copie.

## Consommation

Les cartes, le panneau et, au choix, la barre des menus montrent ce qu'il reste :

![Le panneau de la barre des menus sous macOS](docs/images/macos-panel.png)

- **Comptes claude.ai** : les limites de 5 heures et de 7 jours, demandées à Claude Code (`get_usage`). Aucun token consommé, aucune session créée. Claude Code doit être connecté une fois par profil : la carte le propose.
- **Passerelles** : la dépense du mois, si la passerelle répond à `/user/daily/activity` (LiteLLM). Le budget se saisit à la création du profil ou dans les réglages.

L'app contacte seulement tes passerelles et, une fois par jour, GitHub pour chercher une nouvelle version. Les deux se désactivent dans les réglages.

## Comment ça marche

- Chaque profil a un clone de `Claude.app` (APFS, presque sans espace disque), ouvert avec son propre `--user-data-dir` et son propre `CLAUDE_CONFIG_DIR`. `Claude.app` n'est jamais modifié.
- L'icône est une icône Finder, hors de la signature d'Anthropic.
- Une copie peut se rouvrir sans ses options après une mise à jour, donc sur le profil par défaut. `claude-profile` la ferme et la rouvre correctement, s'il est lancé.
- Données : `~/Library/Application Support/claude-profile/`. L'adresse et la clé d'une passerelle sont dans `gateways/<profil>.env`, lisible par toi seul, et copiées dans la configuration de Claude Desktop du profil. La clé n'apparaît jamais dans une ligne de commande.

## Limites

- Le lien de connexion `claude://` arrive dans n'importe quel Claude ouvert : quitte les autres pour connecter un nouveau compte.
- Si une organisation impose une configuration gérée, Claude ignore celle du profil.
- Ajouter une langue : copier `ui/i18n/en.json` et traduire.

## Développer

Prérequis : Rust ≥ 1.94, Node et pnpm, plus les Visual Studio Build Tools sous Windows.

```bash
pnpm install
cargo test --manifest-path src-tauri/Cargo.toml
pnpm tauri dev
```

Fabriquer l'installeur :

```bash
pnpm tauri build --bundles dmg   # macOS : src-tauri/target/release/bundle/dmg/
pnpm tauri build                 # Windows : src-tauri/target/release/bundle/nsis/
```

## Licence

MIT, voir `LICENSE`. Polices : Space Grotesk et JetBrains Mono, licence OFL (`ui/fonts/`).
