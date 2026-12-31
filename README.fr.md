# AI Profile

[English](README.md)

Un profil par contexte (un client, toi, un essai), avec ses propres Claude, Codex et Orca. Les clés, connexions, plugins, skills et instructions d'un profil n'arrivent jamais dans un autre.

Projet personnel, non affilié à Anthropic, OpenAI ni Orca. macOS 14 ou plus.

<p>
  <a href="docs/images/fenetre-profils.png"><img src="docs/images/fenetre-profils.png" width="61%" align="top" alt="Fenêtre principale : les profils Default et A, avec leurs boutons Claude et Orca et leur couleur d’icône"></a>
  <a href="docs/images/menu.png"><img src="docs/images/menu.png" width="37%" align="top" alt="Menu de la barre des menus, avec les mêmes boutons et ce qu’il reste à consommer"></a>
</p>

## Notions

- **Profil** : une identité, par exemple « Compagnie » ou « Perso ». Il regroupe des clés d'API et des configurations.
- **Configuration** : un harnais (Claude ou Codex), un dossier à lui, et une façon de se connecter :
  - **abonnement** : tu te connectes dans Claude ou Codex ;
  - **passerelle ou clé d'API** : une adresse, une clé du profil et, au choix, un modèle.
- Un profil peut avoir plusieurs configurations du même harnais : une pour travailler, une pour essayer un plugin.
- Une clé est enregistrée une fois dans le profil et sert à toutes ses configurations, Claude comme Codex.

Le profil par défaut reprend tes dossiers habituels, `~/.claude` et `~/.codex`, sans rien y écrire.

## Installer

Pour un Mac Apple Silicon : télécharge `ai-profile_<version>_aarch64.dmg` sur la page [Releases](https://github.com/miseaprix/ai-profile/releases/latest), ouvre-le et glisse `ai-profile` dans `Applications`. Pour un Mac Intel, construis l'app (voir « Développer »).

L'app n'est pas signée par Apple : la première fois, macOS refuse de l'ouvrir.

1. Ouvre ai-profile. macOS affiche « Élément ai-profile non ouvert » : clique **Terminé**, pas « Placer dans la corbeille ».
2. Ouvre Réglages Système → Confidentialité et sécurité, et descends tout en bas, à la section **Sécurité**. Sous « Autoriser les applications depuis », une ligne indique que ai-profile a été bloqué : clique **Ouvrir quand même**. Si la ligne n'y est pas, quitte et rouvre Réglages Système.
3. Valide avec Touch ID ou ton mot de passe, puis clique **Ouvrir**.

Le bouton reste disponible environ une heure après le refus. Passé ce délai, rouvre ai-profile pour le faire revenir. Ensuite, l'app s'ouvre normalement.

Au premier lancement, macOS demande aussi si ai-profile peut envoyer des notifications : accepte pour être prévenu d'une nouvelle version ou d'un Claude rouvert sur le mauvais profil. Réglages → Général montre l'état et aide à changer d'avis.

**Mettre à jour** : quitte ai-profile (icône de la barre des menus → Quitter ai-profile), remplace l'app par la nouvelle, puis rouvre-la. Tes profils, réglages et Claude ouverts ne bougent pas. Si l'app change de dossier (par exemple de `~/Applications` vers `Applications`), désactive puis réactive « Ouvrir ai-profile au démarrage de la session » dans Réglages → Général : sinon l'ouverture au démarrage vise l'ancien emplacement. Les raccourcis des profils se mettent à jour seuls.

## Utiliser

1. **Nouveau profil**, puis un nom.
2. Choisis Claude ou Codex, et la façon de se connecter. Pour une passerelle, la liste des modèles est lue à partir de l'adresse et de la clé.
3. Sur la carte du profil : **Claude** ouvre Claude Desktop (**Afficher Claude** s'il est déjà ouvert), **Orca** ouvre l'Orca du profil, **Terminal** ouvre Claude Code ou Codex sur le dossier de la configuration.
4. **+** ajoute une configuration : un autre harnais, ou le même avec d'autres réglages.

**⋯ › Voir la configuration** montre ce que chaque ouverture du profil utilise, pour Claude, Orca et Codex : commande, dossiers, variables et fichiers de réglages. Les clés sont cachées, et rien n'est lancé ni modifié.

<a href="docs/images/configuration-fr.png"><img src="docs/images/configuration-fr.png" width="480" align="top" alt="Vue « Voir la configuration » du profil « Travail » : commande, variables avec la clé cachée, dossiers et fichiers de réglages de son Orca"></a>

L'icône de la barre des menus donne les mêmes boutons. Chaque Claude est aussi dans Spotlight, sous « Claude <Nom> ».

Les harnais qui manquent sur ton Mac sont signalés en bas de la fenêtre, avec leur page d'installation.

**Tu viens de claude-profile ?** Le bouton « Importer » reprend ses profils. Ils gardent leurs dossiers, et claude-profile continue de marcher.

## Orca

Si [Orca](https://orca.dev) est installé, chaque profil que tu crées a le sien, avec ses propres données. Le profil par défaut ouvre ton Orca habituel, sans en changer les réglages. L'Orca d'un profil reçoit la configuration Claude et la configuration Codex **principales** du profil : la première créée, ou celle choisie avec « Utiliser dans l'Orca du profil ».

- **Icône** : tant qu'il est ouvert, l'Orca d'un profil montre son logo dans la couleur du Claude du profil, dans le Dock et Cmd+Tab. Elle est posée à la prochaine ouverture de cet Orca, jamais à la place d'une icône que tu as choisie dans Orca. Le nom affiché reste « Orca », et ton Orca habituel garde son icône.
- **Claude** : Orca ajoute ses hooks au `settings.json` de la configuration, après l'avoir sauvegardé dans `settings.json.bak`. Ils ne font rien hors d'Orca.
- **Codex** : Orca lance toujours Codex sur un dossier à lui. AI Profile règle donc l'Orca du profil pour démarrer `~/.ai-profile/<profil>/orca/codex`, un script qui ouvre la bonne configuration. Ce réglage est écrit quand Orca est fermé : ouvre l'Orca d'un profil depuis AI Profile. Si une version d'Orca range ses réglages autrement, AI Profile n'y touche pas et affiche la commande à coller.
- **État de Codex** : l'option « Afficher l'état de Codex dans Orca » copie les hooks d'Orca dans la configuration Codex du profil. Codex te demande une fois de les accepter.
- Sans configuration Codex dans le profil, Codex ouvert dans cet Orca utilise ton `~/.codex`. AI Profile te prévient à l'ouverture.

## Codex sur une passerelle

Codex n'accepte que l'API Responses (`/v1/responses`) : AI Profile interroge la passerelle avant de créer la configuration, et refuse si elle ne la propose pas. Une passerelle injoignable ou une clé refusée ne bloque pas la création. L'adresse et le modèle sont écrits dans le `config.toml` de la configuration, le reste du fichier est gardé. La clé n'y est pas : Codex la reçoit au lancement.

## Dossiers

```text
~/.ai-profile/
  compagnie/
    claude/          première configuration Claude
    claude-essai/    une autre, nommée « Essai »
    codex/           première configuration Codex
    orca/            script Codex pour l'Orca du profil
```

- Les données de Claude Desktop et d'Orca sont dans `~/Library/Application Support/` (`Claude-Profile-…` et `Orca-Profile-…`).
- Les clés sont dans `~/Library/Application Support/ai-profile/secrets/`, un fichier par clé, lisible par toi seul. **Elles ne sont pas chiffrées.** Claude Desktop demande en plus une copie de la clé dans ses propres réglages. Une clé n'apparaît jamais dans une ligne de commande.
- Supprimer un profil met ses dossiers à la corbeille et supprime ses clés. Tu peux garder les données. Un dossier que tu as choisi toi-même, ou repris de claude-profile, n'est jamais supprimé avec le profil. Ferme d'abord les Claude et l'Orca du profil : la suppression est refusée tant qu'ils sont ouverts.

## Consommation

- **Abonnements Claude** : les limites de 5 heures et de 7 jours, demandées à Claude Code. Aucun token consommé.
- **Passerelles** : la dépense du mois, si la passerelle répond à `/user/daily/activity` (LiteLLM).
- **Abonnements Codex** : pas encore affichés.

L'app contacte seulement tes passerelles et, une fois par jour, GitHub pour chercher une nouvelle version. Les deux se désactivent dans les réglages.

## Réglages

| Général | Consommation |
| --- | --- |
| <a href="docs/images/reglages-general.png"><img src="docs/images/reglages-general.png" width="400" align="top" alt="Réglages, onglet Général : ouverture au démarrage, notifications, langue, terminal, pourcentage dans la barre des menus"></a> | <a href="docs/images/reglages-consommation.png"><img src="docs/images/reglages-consommation.png" width="400" align="top" alt="Réglages, onglet Consommation : fréquence des relevés, activation par configuration, budget du mois"></a> |
| **Mises à jour** | **À propos** |
| <a href="docs/images/reglages-mises-a-jour.png"><img src="docs/images/reglages-mises-a-jour.png" width="400" align="top" alt="Réglages, onglet Mises à jour : vérification automatique et version installée"></a> | <a href="docs/images/reglages-a-propos.png"><img src="docs/images/reglages-a-propos.png" width="400" align="top" alt="Réglages, onglet À propos : version, code source, documentation, licence"></a> |

## Ligne de commande

```text
ai-profile list
ai-profile add <id> [--profile <profil>] [--harness claude|codex] [--name <nom>] [--gateway <fichier.env>] [--model <modèle>] [--color <couleur>] [--badge <image>] [--config <dossier>] [--copy-from <id>]
ai-profile app <id>
ai-profile cli <id> [-- <arguments du harnais>]
ai-profile orca <profil>
ai-profile remove <id>
```

Le programme est dans l'app : `ai-profile.app/Contents/MacOS/ai-profile`. `<id>` désigne une configuration. Sans `--profile`, `add` utilise le profil du même nom et le crée au besoin.

`--gateway` lit une fois un fichier `.env` qui contient `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN` et, au choix, `CLAUDE_MODEL`. Il est lu, jamais exécuté.

```bash
ai-profile add compagnie --gateway compagnie.env
ai-profile add compagnie-codex --profile compagnie --harness codex --gateway compagnie.env --model gpt-5.4
```

## Limites

- Dans un terminal d'Orca, la commande `codex` tapée à la main utilise ton `~/.codex`. Ouvre Codex comme agent depuis le menu d'Orca, ou tape `~/.ai-profile/<profil>/orca/codex`.
- Si tu supprimes la configuration Codex d'un profil, son Orca garde la commande du script et Codex n'y démarre plus. Efface-la dans Réglages › Agents › Codex › Commande, ou ajoute une nouvelle configuration Codex.
- Tout ce que l'Orca d'un profil lance reçoit la clé de sa configuration Claude dans son environnement.
- Deux configurations sur la même clé affichent la même dépense : c'est celle de la clé.
- Un Orca déjà ouvert garde l'adresse et la clé qu'il avait en s'ouvrant.
- Le lien de connexion `claude://` arrive dans n'importe quel Claude ouvert : quitte les autres pour connecter un nouveau compte.
- Si une organisation impose une configuration gérée, Claude ignore celle du profil.

## Développer

Prérequis : Rust ≥ 1.94, Node et pnpm.

```bash
pnpm install
cargo test --manifest-path src-tauri/Cargo.toml
pnpm tauri dev
pnpm tauri build --bundles dmg   # src-tauri/target/release/bundle/dmg/
```

Ajouter une langue : copier `ui/i18n/en.json`, traduire, et l'ajouter à `LANGUAGES` dans `src-tauri/src/cli.rs`.

## Licence

MIT, voir `LICENSE`. Polices : Space Grotesk et JetBrains Mono, licence OFL (`ui/fonts/`).
