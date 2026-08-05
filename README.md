# ytd

Téléchargeur YouTube en ligne de commande, écrit en Rust. Wrapper interactif
autour de yt-dlp : il te demande la langue et la qualité **seulement quand il y
a un vrai choix à faire**, affiche une barre de progression, et sait avaler un
fichier de liens pour tout télécharger d'un coup.

```
ytd https://youtu.be/dQw4w9WgXcQ
```

## Ce qu'il fait

- **Sélection de langue audio** — quand une vidéo propose plusieurs pistes
  (VO + doublages), une liste interactive apparaît, la piste originale en tête.
  Une seule piste ? Aucune question posée.
- **Sélection de qualité** — résolution, fps, codec, HDR et taille estimée.
- **Barre de progression** — vitesse, ETA, phases vidéo/audio puis fusion.
- **Mode batch** — un fichier `.txt` ou `.md` avec plusieurs liens, téléchargés
  en parallèle. Les préférences ne sont demandées qu'une fois.
- **Sous-titres** — manuels ou auto-générés, embarqués dans le mp4 ou en `.srt`.
- **Autonome** — yt-dlp est téléchargé et maintenu à jour automatiquement.
  Rien à installer (hors ffmpeg).

## Installation

Prérequis : [Rust](https://rustup.rs) et **ffmpeg** (`brew install ffmpeg`),
nécessaire pour fusionner les flux vidéo et audio séparés.

```bash
git clone https://github.com/Nexgear75/youtube-downloader.git
cd youtube-downloader
cargo install --path .
```

Le binaire `ytd` atterrit dans `~/.cargo/bin`. Au premier lancement, il
récupère tout seul le binaire officiel yt-dlp dans son cache.

## Utilisation

```bash
ytd <URL>                            # interactif
ytd <URL> -o ~/Movies                # choisir le dossier de sortie
ytd <URL> -q 1080 -l fr              # non-interactif
ytd <URL> -x                         # audio seulement (m4a)
ytd <URL> --subs                     # choisir les sous-titres dans une liste
ytd <URL> --subs fr,en               # sous-titres explicites
ytd -f liens.md -j 5                 # batch, 5 téléchargements en parallèle
```

### Options

| Flag | Effet |
|---|---|
| `-o, --output <DIR>` | dossier de sortie (défaut : config, sinon dossier courant) |
| `-f, --file <PATH>` | fichier de liens `.txt` / `.md` |
| `-q, --quality <SPEC>` | `best`, `2160`, `1080`, `720`, `worst`, `audio` |
| `-l, --lang <CODE>` | langue audio (`fr`, `en`, `es`…) |
| `--audio-quality <KBPS>` | débit audio cible |
| `--subs [LANGS]` | sous-titres ; sans valeur, sélection interactive |
| `--subs-external` | sous-titres en `.srt` séparés au lieu d'être embarqués |
| `-j, --jobs <N>` | téléchargements simultanés en batch (défaut 3) |
| `-x, --audio-only` | extraction audio m4a |
| `-y, --yes` | aucun prompt, tout par défaut |
| `--fragments <N>` | fragments parallèles par vidéo (défaut 8) |
| `--update` | force la mise à jour de yt-dlp |
| `--set-default-output <DIR>` | mémorise le dossier de sortie |
| `-v, --verbose` | diagnostic |
| `--no-color` | désactive les couleurs |

### Fichier de liens

N'importe quel `.txt` ou `.md`. Les URLs sont extraites où qu'elles soient —
markdown, listes, texte libre. Les lignes commençant par `#` ou `//` sont
ignorées, et les liens non-YouTube aussi.

```markdown
# Ma playlist

- [Une vidéo](https://youtu.be/aaaaaaaaaaa)
- <https://www.youtube.com/watch?v=bbbbbbbbbbb>
* https://youtu.be/ccccccccccc — commentaire libre

Ce lien est ignoré : https://example.com/doc
```

Un lien de playlist est développé en ses vidéos. Un échec n'interrompt pas le
lot : les URLs en erreur sont réécrites dans `<fichier>.failed.txt`, rejouable
directement avec `ytd -f <fichier>.failed.txt`.

## Configuration

Optionnelle, dans `~/Library/Application Support/dev.ytd.ytd/config.toml`
(macOS) ou `~/.config/ytd/config.toml` (Linux) :

```toml
output_dir = "~/Movies"
jobs = 4
preferred_lang = "fr"
preferred_quality = "1080"
```

`ytd --set-default-output ~/Movies` écrit la première clé pour toi.

## Notes

- **Sous-titres auto-générés** : YouTube les nomme `en-en`, `fr-en`
  (« traduit depuis l'anglais »), pas `fr`. `ytd` fait la correspondance
  automatiquement quand la piste est annoncée. Mais yt-dlp ne liste pas
  toujours les pistes auto-traduites dans ses métadonnées : si `--subs fr`
  répond « aucun sous-titre », vérifie les codes exacts avec
  `yt-dlp --list-subs <URL>` et passe-les tels quels (`--subs fr-en`).
- Un sous-titre indisponible ne fait jamais perdre la vidéo : `ytd` réessaie
  une fois sans les sous-titres et te le signale.
- **Ctrl-C** arrête proprement et tue les processus enfants. yt-dlp conserve ses
  fichiers `.part` : relancer la même commande reprend là où ça s'est arrêté.
- `YTD_YTDLP_PATH=/chemin/vers/yt-dlp` impose ton propre binaire au lieu de
  celui géré par `ytd`.
- Les codes de sortie suivent la convention : `0` succès, `1` échec, `130`
  interruption.

## Licence

MIT.
