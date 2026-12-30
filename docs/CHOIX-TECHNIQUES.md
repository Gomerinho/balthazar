# Choix techniques

> 2026-12-28. Ce que l'application utilise, pourquoi, et ce qui doit encore changer.
> La règle : un seul outil par besoin, un langage par côté, et la machine attrape l'erreur avant l'exécution.

## Ce qu'on utilise

| Besoin | Outil | Pourquoi |
|---|---|---|
| Backend | Rust, Axum, Tokio | Typage fort, un seul binaire, erreurs de compilation précises pour un agent |
| Base | SQLite (`rusqlite`, WAL) | Un fichier, rien à administrer. Montants exacts, stockés en texte |
| Vérification du SQL | macro `db::sql!` (maison) | Prépare la requête contre le vrai schéma pendant la compilation |
| Types partagés | `make types` (maison, `backend-rs/typegen`) | Lit les structs Rust et écrit les types TypeScript : un champ renommé casse la vérification |
| Front | React, TypeScript 7, Vite | L'écosystème que les agents connaissent le mieux |
| Données du serveur | TanStack Query | Pas d'état recopié à la main |
| État local | Zustand, `useState` | Petit et lisible |
| Composants | Astryx (Meta), Tailwind pour la mise en page | Accessibilité et formulaires fournis. Encore avant la 1.0 |
| Graphiques, icônes | Recharts, Phosphor | Un seul de chaque |
| Lint et types du front | oxlint, avec types | Remplace ESLint et `tsc` en une commande |
| Format du front | oxfmt | Remplace Prettier |
| Lint du backend | rustfmt, Clippy | Outils standards |
| Types des sidecars Python | ty (Astral), à version figée dans `services/check.sh`, lancé par `uv` | Environ 2 s, contre 30 s pour pyright et 70 s pour mypy au premier essai, sans Node. Vérifie aussi les fonctions sans annotation |
| Paquets du front | Bun | Installation rapide |
| Banques à navigateur | Python, FastAPI, Playwright, Camoufox, Firefox | Seul moyen constaté de passer leur protection anti-robots |
| Livraison | `make deploy`, Podman | Vérifie, construit ce qui a changé et met en ligne sur ce PC, avec retour arrière automatique |
| Langues | i18next, français et anglais | |

## Ce qui a été retiré le 2026-12-28

| Retiré | Raison |
|---|---|
| ESLint et ses 5 paquets, Prettier, `tsc` | oxlint et oxfmt font le même travail en 3 s au lieu de 41 |
| knip (code mort) | Pas remplacé : `npx knip@6` se lance à la demande |
| 10 workflows, 12 scripts et les robots GitHub, CodeQL, Dependabot | Un seul développeur. Les mêmes contrôles tournent sur son poste |
| Releases, numéros de version, changelog, images publiées, dernier workflow GitHub | Celui qui écrit le code est le seul à s'en servir |
| Chart Helm, images arm64, image de démo | Le serveur est un PC x86-64 sous Podman |
| Mode démo, télémétrie Sentry, fenêtre des nouveautés | Un seul utilisateur |
| Allemand et espagnol | Chaque texte s'écrivait quatre fois |
| 5 connecteurs Python en double | Ces banques tournent déjà en Rust dans l'application |
| shadcn et ses 25 composants, `radix-ui`, `cva`, `input-otp`, `tw-animate-css` | 17 n'étaient plus appelés, les 7 autres sont passés à Astryx |
| `@sentry/react`, `tower`, `crc32fast`, `fancy-regex` | Plus aucun usage |
| Traducteur PostgreSQL → SQLite, verrous de ligne, `schema.tsv`, `migrations.py` | Le SQL s'écrit pour SQLite. La compilation trouve les migrations et vérifie les requêtes |
| `sqlx` et la couche qui l'imitait | `rusqlite` seul, avec une fine couche asynchrone : les requêtes gardent leur forme, vérifiée à la compilation |
| La bibliothèque `picsou` à côté du programme | Rien ne l'utilisait, et elle cachait le code mort au compilateur : plus de 110 éléments retirés |
| Connexion unique (SSO) et sa réauthentification | Tu te connectes avec un mot de passe |
| Fragments de changelog, modèles de tickets, index de documentation | Utiles à plusieurs, pas seul |

## Ce qui reste à changer, dans l'ordre

1. **Finir l'interface.** Il reste un dialogue Radix (la connexion à distance d'AMEX et Revolut), à remplacer avec
   un vrai compte sous la main.
2. **Accélérer `cargo build` en dev** : `codegen-units = 4096` pour `picsou`. À l'essai, 10 à 17 s au lieu de 19 à
   24 après une modification. Il reste à l'écrire dans `Cargo.toml`
   ([mesures](decisions/2026-12-26-fast-local-builds.md#second-update-of-2026-12-29-the-crate-is-not-split)).
3. **Mettre à jour** Camoufox 0.5, qui demande un essai
   sur BNP, Bricks et La Première Brique.

## Gardé après examen

- **TLS sortant : `ring` et les certificats du système** (`reqwest` 0.13). `ring` était déjà là, et le garder évite
  les outils de compilation d'`aws-lc` et laisse l'empreinte TLS telle quelle. `reqwest` n'embarque plus de racines :
  l'image installe `ca-certificates`, seule source pour `reqwest` comme pour `tokio-tungstenite`. Elles se mettent à
  jour en reconstruisant l'image sur une base `debian` plus récente. `main` installe le fournisseur avant tout client.
- **Python, pour les seules banques à navigateur** : « Réduire Python » est terminé. Les types sont vérifiés par
  `make check`. Il n'y a plus de sidecar sans navigateur à passer en Rust : le dernier, celui du Crédit Agricole, a été
  supprimé sans être porté, car rien dans l'application ne l'appelait. Cette banque reste disponible par Enable Banking.
- **Une seule crate pour le backend** : la découper ferait gagner quelques secondes, dans les couches hautes seulement.
  À revoir si, ce réglage fait, un `cargo build` après une modification dépasse 30 s ou Clippy 20 s.
- **React Router, Axios, react-hook-form et Zod** : à jour et sans défaut gênant. Les deux derniers servent dans peu
  de fichiers et partiront s'ils n'en gagnent pas.
- **Serveur MCP et OAuth2** : prévus pour connecter un assistant.
- **Les noms internes `picsou`** : les changer toucherait tout sans rien améliorer.
