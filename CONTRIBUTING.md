# Contribuer

## Préparer son poste

Pour développer : Linux avec GTK 4, libadwaita 1.7 ou plus, Python 3.11 ou plus et Rust 1.82 ou plus
([rustup](https://rustup.rs), avec `clippy` et `rustfmt`). Sur Ubuntu 25.04 ou plus récent :

```bash
sudo apt install git pipx python3-gi gir1.2-gtk-4.0 libadwaita-1-0 gir1.2-adw-1 \
  gir1.2-gtk-3.0 gir1.2-ayatanaappindicator3-0.1 libgtk-4-bin
git clone https://github.com/flo-roule/mimicopy.git
cd mimicopy
cargo build --release --locked --manifest-path moteur/Cargo.toml
```

Lancer l'application sans l'installer, avec des réglages et un historique à part :

```bash
PATH="$PWD/moteur/target/release:$PATH" XDG_CONFIG_HOME="$PWD/moteur/target/essai/config" \
  XDG_DATA_HOME="$PWD/moteur/target/essai/data" dbus-run-session -- python3 app/cs_app.py --file
```

`dbus-run-session` évite de transmettre la demande à un Mimicopy déjà ouvert. Lancée ainsi, l'application affiche la version
`+sources` et n'a ni logo, ni nouveautés : l'installateur les place à côté du code.

## Vérifier

```bash
bash tools/check.sh
```

C'est aussi la commande de la CI. Elle s'arrête au premier échec et enchaîne : versions et changelog, message de la PR,
documentation, compilation et tests Rust, tests Python, lint, sécurité, format Rust, tests d'intégration, puis absence de
résidu dans votre dossier personnel. Fermez Mimicopy pendant ce temps, sinon ses fichiers passent pour des résidus.

Outils à installer en plus, tous obligatoires. Le dépôt ne fige pas leur version ; la dernière colonne donne celles du poste
de développement le 24/12/2026.

| Outil | Installation | Version |
|---|---|---|
| ruff | `pipx install ruff` | 0.17.8 |
| bandit | `pipx install bandit` | 1.9.4 |
| semgrep | `pipx install semgrep` | 1.190.0 |
| cargo-audit | `cargo install --locked cargo-audit` | 0.23.0 |
| gitleaks | [binaire du projet](https://github.com/gitleaks/gitleaks/releases), dans le `PATH` | 8.30.1 |

`cargo audit` a besoin du réseau. Sans `gtk4-broadwayd` (paquet `libgtk-4-bin`) ou sans
[mermaid-cli](https://github.com/mermaid-js/mermaid-cli), les tests d'interface ou les diagrammes sont sautés, et le journal
le dit.

Une partie seulement :

```bash
cargo test --locked --manifest-path moteur/Cargo.toml --test verrou
HOME="$(mktemp -d)" python3 -m unittest tests.test_noyau
bash tests/integration.sh
```

`tools/check.sh` donne un dossier personnel jetable aux tests ; lancé seul, un test Python en demande un aussi.

## Se repérer

- [Architecture](docs/architecture/README.md) : blocs, flux, où modifier quoi.
- [Ligne de commande](docs/reference/ligne-de-commande.md), [protocole](docs/reference/protocole.md) et
  [réglages](docs/reference/reglages.md) : générés depuis le code.
- `docs/plan-*.md` : plans datés des lots passés, cités dans les commentaires du code (« lot 4 », « revue 10 »). Ils ne sont
  pas tenus à jour.

Les tests Rust sont dans [moteur/tests/](moteur/tests/), un fichier par sujet. Les tests Python sont dans [tests/](tests/) ;
[integration.sh](tests/integration.sh) éprouve le moteur compilé.

## Proposer un changement

1. Une branche par sujet, une PR vers `main`.
2. Un test qui échoue sans le changement.
3. Titre de PR au format [Conventional Commits](https://www.conventionalcommits.org/fr/), en français : `fix: …`, `feat: …`.
   Titre et description deviennent le message du commit de fusion.
4. Pour `feat`, `fix`, `perf` et `revert`, au moins une ligne dans la description : `Changelog: phrase pour l'utilisateur`,
   ou `Changelog: aucun`. Une ligne vide termine la phrase. `Changelog(fix): …` la range dans une autre rubrique que celle
   du titre.
5. La documentation dans le même commit. Options, événements ou réglages modifiés :
   `python3 tools/documenter.py generer`. Ne pas modifier `docs/reference/` ni `CHANGELOG.md` à la main.

Les PR sont testées sur la machine du mainteneur par Baguette, sa CI locale, qui poste le résultat sur la PR.

## Publier une version

Sur une branche dédiée, `python3 tools/publier.py preparer` calcule le numéro, l'écrit dans les fichiers déclarés par
[.publication.toml](.publication.toml) et complète [CHANGELOG.md](CHANGELOG.md) à partir des lignes `Changelog:`. Après la
fusion, le tag `vX.Y.Z` posé sur `main` marque la version et sert de départ à la suivante.

## Reproduire le binaire du moteur

`--locked` impose les versions du [Cargo.lock](moteur/Cargo.lock) commité. Avec la **même version de Rust**, deux copies du
même commit donnent le même binaire (constaté avec rustc 1.100.1, dans trois dossiers) :

```bash
sha256sum moteur/target/release/mimicopy-moteur
```

Le moteur d'une archive de version (`bin/mimicopy-moteur`, absent de git) se compare de la même façon.

## Signaler un problème

Dans les [tickets](https://github.com/flo-roule/mimicopy/issues), avec `mimicopy --version`, le système, l'opération et le
message affiché. L'export CSV et l'historique contiennent vos noms de fichiers : relisez-les avant de les joindre.
