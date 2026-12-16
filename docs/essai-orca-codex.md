# Codex dans l'Orca d'un profil

Essai du 16 décembre 2026 : Orca 1.4.310, Codex 0.161.0, passerelle CompagnieGPT, modèle `gpt-5.4`, dans un dossier de données Orca à part.

| Point | Résultat |
|---|---|
| Réglages écrits dans la base d'Orca fermé (SHA-256 et révision recalculées) | Orca démarre sans alerte et les garde |
| Réglages fournis par `orca-data.json` avant le premier lancement | repris par Orca, qui complète le reste |
| Codex en terminal, puis en chat, sur la passerelle | répond, sessions dans le dossier du profil |
| `agentWorkspaceTrustEnabled: false` | `~/.codex/config.toml` reste identique |
| Hooks d'Orca copiés dans le `hooks.json` du profil | Orca affiche « en cours » puis « terminé » |

Codex demande une fois d'accepter les hooks copiés. Orca refuse qu'un agent réponde à cette question : c'est à l'utilisateur de le faire.
