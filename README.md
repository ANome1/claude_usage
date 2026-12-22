# claude_usage

Widget de bureau Windows qui montre où en est ta consommation Claude : limites de l'abonnement, tokens du jour, sessions Claude Code en cours et tâches planifiées. Écrit en Rust avec egui, même famille visuelle que [contrib-widget](https://github.com/ANome1/Github_widget).

![Le widget en style classique (à gauche) et en verre liquide (à droite)](docs/styles.png)

*Classique à gauche, verre liquide à droite. Données de démonstration.*

## Ce qu'il affiche

| Bloc | Contenu | Source | Fréquence |
|---|---|---|---|
| **5 H / 7 J** | part utilisée des limites 5 h et semaine, en 10 cases de 10 %, heure de remise à zéro ; corail à partir de 80 % | endpoint que Claude Code interroge pour `/usage` | 5 min |
| **Aujourd'hui** | tokens depuis minuit (entrée, sortie, cache), nombre de réponses | journaux `%USERPROFILE%\.claude\projects\**\*.jsonl` | 1 min |
| **Sessions** | sessions Claude Code actives depuis 2 h : projet, titre (ou tâche en cours), tokens du jour, dernière activité ; point corail si elle travaille en ce moment | mêmes journaux, plus `.claude\tasks\` | 1 min |
| **Planifié** | prochains passages des tâches planifiées locales de l'app desktop | `%APPDATA%\Claude\claude-code-sessions\**\scheduled-tasks.json` | 1 min |

Panneau translucide posé sous les fenêtres, sans bordure ni entrée dans la barre des tâches. Le panneau prend exactement la taille de son contenu. La poignée en bas à droite agrandit ou réduit tout le contenu (×0,6 à ×2,5). **Clic droit → Éléments affichés** pour choisir les blocs à montrer ; le panneau se resserre sur ceux qui restent. **Style** : verre liquide (fond flouté de ce qu'il y a derrière, par défaut) ou classique ; **Couleur** : six thèmes. Les deux reprennent ceux de contrib-widget pour que les widgets restent assortis. Clic droit ou icône de notification : afficher/masquer, rafraîchir maintenant, verrouiller la position, démarrer avec Windows, quitter.

**Disposition magnétique** (activée par défaut, réglable depuis le hub) : quand on déplace le widget, il se colle aux bords de l'écran et aux autres widgets, avec un écart de 12 px, et s'aligne sur leurs bords. Il suffit de continuer à tirer pour le décoller. Quand un widget change de taille, ses voisins collés à droite ou en dessous se décalent avec lui au lieu d'être recouverts, et reviennent quand il rapetisse.

![Les six couleurs : violet, bleu nuit, vert, rose, ambre, graphite](docs/themes.png)

*Les six couleurs (menu **Couleur**), ici avec les blocs Limites et Aujourd'hui seulement.*

### Limites connues

- L'endpoint des limites n'est pas documenté par Anthropic. S'il change, le bloc 5 H / 7 J affiche « Réponse illisible » et le reste continue.
- Les tâches planifiées **dans le cloud** ne sont pas sur le disque : seules les tâches locales de l'app desktop apparaissent.
- Le format de `scheduled-tasks.json` n'est pas documenté non plus : la lecture est volontairement permissive.

## Identifiants et vie privée

Le widget ne demande aucun jeton. À chaque rafraîchissement des limites, il relit le jeton OAuth que Claude Code range dans `%USERPROFILE%\.claude\.credentials.json`, l'envoie uniquement à `api.anthropic.com`, et ne le garde ni ailleurs sur disque, ni dans le journal, ni en mémoire entre deux appels.

Ce jeton expire au bout de quelques heures. Si Claude Code n'a pas tourné depuis, le widget le renouvelle lui-même auprès de `platform.claude.com`, avec le jeton de renouvellement du même fichier, comme le ferait Claude Code, puis réécrit `.credentials.json` (seuls le jeton, le jeton de renouvellement et l'échéance changent). Plus besoin de lancer `claude` pour voir ses limites au démarrage. Si Claude Code a renouvelé au même moment, c'est sa version qui est gardée. Si le serveur refuse le renouvellement, le widget demande de refaire `/login` dans Claude Code.

Tous les autres fichiers sont lus en lecture seule ; le widget n'écrit que ses propres réglages et son journal.

`CLAUDE_CONFIG_DIR` est respecté si tu l'as défini.

## Installer

Prérequis pour fabriquer l'installeur : Rust, Build Tools Visual Studio (outils C++), [Inno Setup 6](https://jrsoftware.org/isinfo.php).

Double-clique sur `installer\build-setup.cmd` : il compile en release et produit `dist\Claude-Usage-Setup-<version>.exe`. L'installation se fait sans droits administrateur dans `%LOCALAPPDATA%\Programs\Claude Usage`, avec une case « Démarrer avec Windows ». La version vient uniquement de `Cargo.toml`.

## Fichiers

| Emplacement | Contenu |
|---|---|
| `%APPDATA%\claude-usage\config.json` | position, échelle, blocs affichés, style, couleur, verrou |
| `%LOCALAPPDATA%\claude-usage\widget.log` | erreurs (réseau, fichiers, config), sans le jeton |

## Développer

### Projet sous OneDrive ou sur le Bureau

Si `cargo run` échoue avec `failed to create directory ...\target` et « Accès refusé (os error 5) », c'est Windows qui empêche `cargo` d'écrire dans ce dossier (le plus souvent l'« Accès contrôlé aux dossiers » de Windows Sécurité, qui protège le Bureau ; parfois OneDrive). `git` y écrit, `cargo` non. Deux solutions :

- compiler ailleurs, une fois pour toutes : `setx CARGO_TARGET_DIR C:\cargo-target`, puis rouvrir le terminal. `installer\build-setup.cmd` et l'installeur suivent cette variable ;
- ou autoriser `cargo.exe` et `rustc.exe` dans **Sécurité Windows → Protection contre les virus et menaces → Protection contre les ransomware → Autoriser une application**.

Ça évite aussi à OneDrive de synchroniser des centaines de Mo de `target\`.

### Commandes

```powershell
cargo run                               # avec tes vraies données
$env:CLAUDE_USAGE_DEMO=1; cargo run     # données factices, sans réseau ni fichiers
cargo test
cargo run --release --example screenshots   # régénère docs/styles.png et docs/themes.png (marche aussi sous Linux)
```

Les captures du README ne viennent pas d'une vraie capture d'écran : en verre liquide le widget s'exclut des captures. `examples/screenshots.rs` fait tourner le vrai code de dessin (`src/render.rs`) hors écran, sur les données de démonstration, sur un fond uni.

La logique (`src/core/`, crate `usage_core`) ne dépend ni d'egui ni de Windows : `cargo test --lib` passe sur n'importe quel système. L'UI et l'intégration Windows sont dans `src/*.rs`.

Police : [Inter](https://rsms.me/inter/) (Regular et Medium), embarquée dans l'exe, licence SIL OFL 1.1 dans `assets/fonts/Inter-LICENSE.txt`.

L'icône (`assets/icon.ico`) est générée par `python assets/gen_icon.py assets/icon.ico`.
