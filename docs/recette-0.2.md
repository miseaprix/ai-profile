# Recette 0.2.0 (Windows, 9 décembre 2026)

Windows 11, Claude Desktop 18.35363.2.0 (paquet MSIX), Claude Code installé par npm.

## Vérifié

- 66 tests passent sous Windows (`cargo test`).
- Installeur NSIS `claude-profile_0.2.0_x64-setup.exe` installé pour le seul utilisateur, sans droits administrateur, dans `%LOCALAPPDATA%\claude-profile`.
- Profil passerelle « Essai Z » sur une fausse passerelle locale (fausse clé) :
  - créé en ligne de commande ;
  - raccourci « Claude Essai Z » dans le menu Démarrer, icône verte ;
  - Claude ouvert avec `--user-data-dir` sur `~\.claude-profile\essai-z\desktop` ;
  - config passerelle dans `~\.claude-profile\essai-z\local\Claude-3p` ;
  - le vrai `%LOCALAPPDATA%\Claude-3p` est resté vide.
- Bouton Terminal d'Essai Z : Claude Code lancé dans une nouvelle console, données dans `~\.claude-essai-z`.
- Profil passerelle de mission, créé depuis l'app installée comme un nouvel utilisateur :
  - question « test » posée dans l'onglet Code, réponse reçue de la vraie passerelle ;
  - session rangée dans le dossier Claude Code du profil, rien dans `~\.claude` ;
  - Claude perso (compte Max) resté ouvert à côté, sans redémarrage.
- Fenêtres du profil : identité `claude-profile.<id>` posée par la surveillance, bouton séparé dans la barre des tâches.
- Usage de la vraie passerelle affiché (budget du mois en dollars, avance ou retard).
- Après réinstallation hors du bac à sable : profils retrouvés, Réglages, Terminal et Afficher fonctionnent.
- Profil par défaut détecté « Ouvert » ; Claude Code trouvé dans le dossier npm.

## Pas vérifié

- Lancement de l'app sur un vrai Mac après le port. La compilation et les tests macOS passent sur GitHub Actions (`macos-latest`).
- Connexion d'un second compte claude.ai (lien `claude://`) : pas testée sous Windows.
- Cowork dans un profil compte.
- Mise à jour de Claude Desktop pendant qu'un profil est ouvert.
- `claude-profile cli <id>` tapé dans un terminal (voir limites).
- Suppression d'un profil vers la Corbeille depuis l'app installée.
- Désinstallation.

## Problèmes vus

- Installeur lancé depuis le terminal de Claude Desktop : l'app héritait du bac à sable de Claude, et sa liste de profils allait dans le dossier privé de Claude, invisible ailleurs. Corrigé : l'app se relance hors du bac à sable, la commande `cli` refuse avec un message.
- « Réglages » ouvrait une fenêtre vide impossible à fermer (fenêtre créée depuis une commande synchrone). Corrigé.
- Un profil fermé à la croix reste dans la zone de notification, sans fenêtre : sa suppression était bloquée. Ajouté : « Quitter ce profil ».
- Bouton de la barre des tâches avec l'icône de Claude : l'app pose maintenant l'icône du profil sur ses fenêtres. Vérifié : bouton rouge pour le profil passerelle.
- Icônes créées dans le bac à sable de Claude, absentes ailleurs : document blanc dans la barre des tâches. Corrigé : l'app recrée les icônes manquantes. Le cache d'icônes de Windows a dû être rafraîchi une fois (`ie4uinit -show`).
- Premier essai de la passerelle de mission : `ERR_NAME_NOT_RESOLVED`, puis réussite au nouvel essai. Probablement le proxy ou le VPN de l'entreprise pas encore connecté, pas l'app.
- Dans le profil passerelle, « Impossible de télécharger Claude Code » (`downloads.claude.ai` bloqué par le réseau) au même moment.
- « Relancer pour mettre à jour » s'affiche dans un profil passerelle malgré `disableAutoUpdates`.

## Limites connues

- Cowork ne marche pas dans un profil passerelle : Claude cherche ses fichiers de machine virtuelle dans le vrai `%LOCALAPPDATA%\Claude-3p`.
- Chaque profil passerelle a ses propres caches : Claude peut y retélécharger environ 9 Go.
- L'app ne crée pas le fichier `.env` : il faut l'écrire avant, avec `ANTHROPIC_BASE_URL` et `ANTHROPIC_AUTH_TOKEN`.
- L'exe est une app graphique : PowerShell et cmd n'attendent pas `claude-profile cli <id>`, la console est partagée. Le bouton Terminal n'a pas ce problème.
- Installeur non signé : SmartScreen demande « Exécuter quand même ».
- Icônes et nom « Claude » dans la zone de notification : ceux de Claude, identiques pour tous les profils.
- Le pourcentage d'usage s'affiche dans l'info-bulle de l'icône, pas à côté de l'icône.
- Claude Code installé ailleurs que sur le PATH, dans `~\.local\bin` ou dans le dossier npm n'est pas trouvé.

# Recette 0.2.0 (macOS, 10 décembre 2026)

App installée depuis le `.dmg` du brouillon de release, construit par GitHub Actions.

## Vérifié

- `.dmg` : app 0.2.0, signature ad hoc valide (`codesign --verify --deep --strict`). Avant la correction, la signature était incomplète et une app téléchargée aurait été vue comme endommagée.
- Avec l'attribut de quarantaine, Gatekeeper refuse l'app (`spctl` : rejected) : c'est le refus prévu, levé par « Ouvrir quand même ».
- 78 tests passent, clippy sans avertissement.
- Profils de la 0.1.1 repris sans changement ; jauges du compte et de la passerelle affichées.
- « Lancer » sur le profil passerelle : la copie s'ouvre avec son `--user-data-dir` et son `CLAUDE_CONFIG_DIR`, le Claude perso reste ouvert.
- Réglages : quatre onglets, « Actualiser » relance un relevé, « Vérifier maintenant » répond « Aucune nouvelle version ».
- Pendant un relevé, la clé n'est ni dans les lignes de commande ni dans l'environnement de `curl`. Historique en 600, aucune session Claude Code créée.

- Notifications : l'ancien système (plugin) laissait macOS ranger les notifications sans les afficher, et claude-profile n'apparaissait pas dans Réglages Système → Notifications. Remplacé sur macOS par le système actuel : question de macOS au premier lancement, ligne « Notifications » dans Réglages → Général (Autoriser, Ouvrir les Réglages Système, Essayer). Vérifié : passage de « Refusées » à « Autorisées », bannière d'essai vue, puis de nouveau avec l'app du `.dmg` reconstruit (étiquette sur `f31c41c`).

- Pourcentage dans la barre des menus (profils renommés ici de façon générique) : « Claude, 5 h » affiche 94 %, comme la carte ; « Entreprise, Mois » affiche 95 % (284,92 $ restants sur 300 $, budget lu dans le fichier `.env`) ; « Aucun » efface le texte. Le choix est gardé dans les réglages.
- Installation depuis la release téléchargée dans le navigateur : refus de macOS, « Ouvrir quand même » dans Confidentialité et sécurité, puis l'app s'ouvre. Après le passage de `~/Applications` à `/Applications`, les raccourcis des profils se mettent à jour seuls ; l'ouverture au démarrage suit après l'avoir désactivée puis réactivée.

- Bouton Terminal : ouvre Terminal (le terminal par défaut) sur `claude-profile cli <id>`. Profil passerelle : Claude Code démarre avec son `CLAUDE_CONFIG_DIR`, l'adresse et la clé de la passerelle dans l'environnement, aucune clé dans la ligne de commande. Profil habituel : Claude Code démarre sans `CLAUDE_CONFIG_DIR` ni passerelle.
