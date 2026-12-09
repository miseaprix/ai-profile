# Essai Windows — 2026-12-08

Claude Desktop 18.35363.2 (MSIX), Windows 11 Pro 26300, x64, sans droits administrateur. Profils vides, fausse passerelle locale, fausses clés. Le Claude de l'utilisateur est resté ouvert pendant tout l'essai.

« Lu » : trouvé dans le code de Claude, pas observé.

| Question | Constat | Conséquence |
|---|---|---|
| 1. Lancement direct de `WindowsApps\…\app\Claude.exe` | Marche avec `--user-data-dir`, sans administrateur, aussi depuis un processus extérieur à Claude. Le processus garde l'identité du paquet | Pas de copie |
| 2. Instances côte à côte | Trois instances ensemble (habituelle + deux essais), données séparées | Approche retenue |
| 2. Même profil lancé deux fois | Le second processus s'arrête seul | Pas de doublon, contrairement à macOS |
| 2. Onglet Code et `CLAUDE_CONFIG_DIR` | Session écrite dans `CLAUDE_CONFIG_DIR/projects`, **aucune trace dans `.claude`**, requêtes avec la clé du profil. Claude Code est installé à part dans chaque profil | **Isolation validée** |
| Données sous `%APPDATA%` | Redirigées vers `%LOCALAPPDATA%\Packages\Claude_…\LocalCache\Roaming`, invisibles au chemin demandé depuis une autre app | Risque de les perdre si Claude est désinstallé : préférer un dossier hors de `AppData` |
| Données hors de `AppData` | Écrites au vrai chemin | — |
| 3. Configuration passerelle | Lu : `%LOCALAPPDATA%\Claude-3p`, quel que soit `--user-data-dir` ; toutes les données du mode passerelle y vont aussi. Le manifeste exclut ce dossier de la redirection | Ne jamais y écrire : le Claude habituel passerait en mode passerelle |
| 3. Une passerelle par profil | Marche en donnant au processus son propre `LOCALAPPDATA` : configuration lue, données dans `<LOCALAPPDATA du profil>\Claude-3p`, vrai `Claude-3p` resté vide. `--user-data-dir` reste vide mais sert à reconnaître l'instance. Clé chiffrée par Claude (DPAPI) | Non documenté par Anthropic, peut changer |
| 3. Effet sur les outils de l’onglet Code | Ils voient le `LOCALAPPDATA` du profil. `env.LOCALAPPDATA` dans `settings.json` ne le change pas (vu par un hook `SessionStart`) | Caches et outils qui dépendent de `%LOCALAPPDATA%` séparés par profil : à réserver aux profils passerelle |
| 3. Clés `SOFTWARE\Policies\Claude` | Absentes sur ce PC, priorité non testée | — |
| 4. Barre des tâches | Un autre processus donne à chaque fenêtre un `AppUserModelID` et une icône (`SHGetPropertyStoreForWindow`) : **un bouton par profil, avec son icône**, séparé du Claude habituel (vu le 2026-12-09) | À reposer à chaque nouvelle fenêtre |
| 4. Zone près de l’horloge | Chaque instance ajoute sa propre icône Claude, toutes identiques | Non modifiable de l’extérieur |
| 4. Après « Continuer » | Claude se relance seul (`--restarted-by-app`) : nouvelle fenêtre, regroupée avec le Claude habituel ; options et `LOCALAPPDATA` conservés | L’app doit surveiller les nouvelles fenêtres et reposer l’icône |
| 5. Mise à jour | Non observé. Le chemin contient la version ; le paquet est commun à toutes les instances | Chercher le chemin à chaque lancement |
| 5. `disableAutoUpdates` | Respecté par les profils passerelle | — |
| 5. Redémarrage après mise à jour | Non observé. Risque : un profil rouvert sans ses variables | Surveillance |
| 5. Mise à jour en attente | Les profils d’essai affichent « Relancer pour mettre à jour » vers 18.57950.1, téléchargée par le Claude habituel, malgré `disableAutoUpdates` | Ne pas cliquer pendant l’essai : la mise à jour du paquet touche toutes les instances |
| 6. Lien `claude://` | Non testé (accord nécessaire). Chaque instance réenregistre le même `Claude.exe -- "%1"`, sans `--user-data-dir` | Arrive probablement au Claude habituel, à confirmer |
| 7. Cowork | Avec un `LOCALAPPDATA` par profil : la conversation répond (clé du profil), mais l’espace de travail échoue, `VHDX file not found` au chemin du **vrai** `%LOCALAPPDATA%Claude-3pm_bundles`. Le service Cowork ignore le `LOCALAPPDATA` du profil. Chaque profil a téléchargé 9,3 Go dans son propre `vm_bundles` | Cowork indisponible pour les profils passerelle avec cette méthode |

## Pistes lues, sans rien exécuter

- `fredless/claude-windows-multiprofile` : lancement direct, comme ici ; données sous `%APPDATA%` ; aiguillage de `claude://` par un gestionnaire à choisir dans les Paramètres. Rien sur la passerelle ni sur les groupes de la barre des tâches.
- `sypnose-cloud/claude-desktop-multi` : copie de Claude avec droits administrateur, à refaire après chaque mise à jour. Son affirmation que Windows bloque le lancement direct est fausse sur ce PC.
