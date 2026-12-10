# Recette 0.3.0 (macOS, 10 décembre 2026)

App installée depuis le `.dmg` de la release GitHub.

## Vérifié

- Mise à jour depuis la 0.2.0 : profils gardés ; ouverture au démarrage et raccourcis visent `/Applications`.
- Formulaire « Nouveau profil » → « Passerelle API » : adresse, clé masquée, budget facultatif.
- Profil passerelle créé depuis le formulaire, lancé et utilisé par l'utilisateur : il fonctionne.
- L'adresse et la clé sont dans `gateways/<profil>.env`, droits 600 ; le budget saisi est dans les réglages du profil.
- La clé n'apparaît dans la ligne de commande d'aucun processus. Claude Desktop la garde chiffrée dans sa propre configuration.
- « Changer l'adresse ou la clé » sur un profil importé qui lisait son propre `.env` : il passe sur `gateways/<profil>.env` (600) avec la nouvelle adresse et la nouvelle clé, la configuration de Claude Desktop du profil suit, l'ancien `.env` n'est pas modifié.
- Suppression de ce profil : son fichier `gateways/<profil>.env`, son icône, sa copie de Claude, son raccourci et ses dossiers de données sont enlevés ; les autres profils ne bougent pas.

## Pas vérifié

- Windows : testé et validé par l'utilisateur sur son PC (mise à jour, formulaire passerelle, changement d'adresse et de clé, suppression).
