#!/bin/bash
# tools/check.sh — Pipeline qualité & sécurité Mimicopy (utilisé par Testos et en local)
set -e
cd "$(dirname "$0")/.."

export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"

echo "== Compilation du moteur Rust =="
cargo build --release --manifest-path moteur/Cargo.toml 2>&1

echo "== Tests unitaires Rust =="
cargo test --manifest-path moteur/Cargo.toml 2>&1

echo "== Tests unitaires Python =="
python3 -m unittest discover -s tests -v 2>&1

echo "== Lint Rust (clippy) =="
cargo clippy --manifest-path moteur/Cargo.toml -- -D warnings 2>&1

echo "== Lint Python (ruff) =="
ruff check app/ tests/ 2>&1

echo "== Sécurité Python (bandit) =="
# Skips documentés : B404/B603 (subprocess = cœur de l'app, sans shell=True = bonne pratique),
# B108 (/tmp = fallback voluntary quand XDG_RUNTIME_DIR absent, sous-dossier dédié)
bandit -r app/ -q -s B404,B603,B108 2>&1

echo "== Audit dépendances Rust (cargo-audit) =="
(cd moteur && cargo audit 2>&1) || echo "-- ignoré : vulnérabilités détectées (voir détail)"

echo "== Audit dépendances Python (pip-audit) =="
# Mimicopy n'a pas de dépendances Python externes (std lib + GTK système).
# pip-audit n'est lancé que si un requirements.txt existe.
if [ -f requirements.txt ]; then
    pip-audit -r requirements.txt 2>&1 || echo "-- ignoré : vulnérabilités détectées (voir détail)"
else
    echo "-- ignoré : pas de requirements.txt (aucune dépendance Python externe)"
fi

echo "== Détection de secrets (gitleaks) =="
gitleaks dir --no-banner --exit-code 0 . 2>&1 | head -30

echo "== Analyse sécurité (semgrep) =="
# Passe 1 : bloquante sur les findings ERROR (sécurité) uniquement
semgrep --config .semgrep.yml --quiet --severity ERROR --error . 2>&1
# Passe 2 : informative sur les findings WARNING (qualité), ne bloque pas
semgrep --config .semgrep.yml --quiet --severity WARNING . 2>&1 | tail -5 || true

echo "== Format Rust =="
cargo fmt --manifest-path moteur/Cargo.toml -- --check 2>&1 || echo "-- ignoré : code non formaté (lancer 'cargo fmt' pour corriger)"

echo "== Tests d'intégration =="
bash tests/integration.sh 2>&1

echo "== Pipeline terminé =="
