# Cheat Claude

Montre ton écran à Claude en une touche, sur Fedora GNOME (Wayland).

| Raccourci | Action |
|---|---|
| **Alt+S** | Capture tout l'écran et l'envoie à Claude |
| **Alt+Z** | Ouvre la capture de zone native de GNOME ; la zone choisie part à Claude |
| **Alt+C** | Affiche / cache le chat |

La réponse arrive en notification GNOME (début du texte) ; un clic ouvre le chat avec la réponse
complète, où l'on peut continuer à écrire. Plusieurs captures faites à moins de 1,5 s d'écart
partent dans le même message. ↻ dans le chat commence une nouvelle conversation (et efface les captures envoyées).

## Fonctionnement
- `cheat-claude snap` : capture silencieuse via le portail XDG, déposée dans `~/.cache/cheat-claude/queue/`.
- Extension GNOME `cheat-claude@maxel` : Alt+Z ouvre l'outil de capture de GNOME et copie la zone dans la même file.
- `cheat-claude daemon` (lancé à la connexion, caché) : surveille la file, envoie à `claude -p`
  (abonnement Claude Code, pas de clé API, sans outils), affiche la réponse et notifie.
- `cheat-claude toggle` : affiche / cache le chat.
- Consigne envoyée avec les captures : modifiable dans `~/.config/cheat-claude/prompt.txt`.

## Installation
```
./install.sh
```
Puis se déconnecter / reconnecter une fois et `gnome-extensions enable cheat-claude@maxel` (pour Alt+Z).

Prérequis : Rust, Claude Code (`claude`) connecté, GTK 4 et libadwaita. Sans `gtk4-devel`, le build utilise des
faux fichiers pkg-config dans `~/.local/share/gtk4-devel-shim/` ; avec `sudo dnf install gtk4-devel` ils ne servent plus (idem libadwaita-devel).

## Licence
MIT
