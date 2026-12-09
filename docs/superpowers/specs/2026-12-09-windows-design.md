# claude-profile pour Windows (v0.2) — design

Date : 2026-12-09 · Statut : validé le 2026-12-09 · Complète le § 5 « Desktop — Linux (v0.3) et Windows (v0.2) » de `2026-12-08-claude-profile-design.md`, d'après `docs/essai-windows.md`.

## Intention

Le même usage que sur macOS : plusieurs Claude Desktop et Claude Code côte à côte, chacun sur son compte ou sa passerelle, reconnaissables à leur icône. Le comportement macOS ne change pas.

## Ce qui est construit

**Lancer un profil Desktop**
- Le Claude installé (paquet MSIX), sans copie. Son chemin est cherché à chaque lancement (`Get-AppxPackage`, ou l'API équivalente), car il contient la version.
- Options : `--user-data-dir=<desktop_dir>` et `CLAUDE_CONFIG_DIR=<config_dir>`, environnement nettoyé comme sur macOS.
- Données du profil dans `%USERPROFILE%\.claude-profile\<id>\` : jamais sous `AppData`, où Windows les redirige dans le paquet de Claude.
- `default` : le Claude habituel, lancé par Windows comme depuis le menu Démarrer, sans option.
- Profil déjà ouvert : sa fenêtre passe au premier plan. Claude empêche lui-même deux instances sur le même dossier.

**Passerelle**
- En plus : `LOCALAPPDATA=<profil>\local`. Claude y lit `Claude-3p\configLibrary`, écrit par l'app au format actuel, avec `disableAutoUpdates`.
- Jamais d'écriture dans le vrai `%LOCALAPPDATA%\Claude-3p` : le Claude habituel passerait en mode passerelle.
- L'interface prévient : Cowork indisponible, et les outils de l'onglet Code voient ce `LOCALAPPDATA` (caches séparés).
- Méthode non documentée par Anthropic : le README le dit.

**Comptes claude.ai** : sans changer `LOCALAPPDATA`. Cowork n'est pas garanti ; la recette le vérifie.

**Icônes et barre des tâches**
- Un raccourci par profil dans le menu Démarrer (`Claude <Nom>`), avec son icône `.ico` et son `AppUserModelID` (`claude-profile.<id>`), qui lance `claude-profile app <id>`.
- L'app pose sur chaque fenêtre du profil le même `AppUserModelID`, l'icône et la commande de relance. Elle surveille les nouvelles fenêtres : Claude en rouvre une après « Continuer » ou une relance.
- L'icône Claude est lue dans le paquet installé. L'icône près de l'horloge reste celle de Claude.

**Surveillance**
- Une instance d'un profil sans son `CLAUDE_CONFIG_DIR` (ou sans son `LOCALAPPDATA` pour une passerelle) est fermée, relancée correctement, avec une notification. L'environnement est lu dans le processus.
- Après une mise à jour de Claude, l'instance relancée est contrôlée de la même façon.

**Terminal** : Windows Terminal s'il est installé, sinon PowerShell, qui exécute `claude-profile cli <id>`. La clé reste hors de la ligne de commande.

**Première connexion d'un compte** : comme sur macOS, il faut fermer les autres Claude. L'aiguillage de `claude://` est vérifié pendant la recette, avec accord.

**Consommation** : même fonctionnement. `curl.exe` de Windows et `claude.exe` cherché dans le `PATH` et les dossiers d'installation de Claude Code.

**Barre** : icône près de l'horloge ; le pourcentage s'affiche dans l'infobulle (Windows n'affiche pas de texte à côté).

**Supprimer** : dossiers du profil vers la Corbeille, raccourci supprimé.

## Non-objectifs

Copie de Claude par profil, aiguillage de `claude://`, Cowork pour les profils passerelle, installeur signé, import des anciens lanceurs macOS.

## Ce qui serait un échec

- Écrire dans `%APPDATA%\Claude`, `%LOCALAPPDATA%\Claude-3p` ou `.claude`.
- Fermer ou relancer le Claude habituel.
- Une clé dans une ligne de commande ou un journal.
- Une régression sur macOS.

## Laissé au constructeur

Découpage (`windows.rs` à côté de `mac.rs`), API Windows utilisées, intervalle de surveillance, mise en page.
