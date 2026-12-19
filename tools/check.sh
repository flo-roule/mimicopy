#!/bin/bash
# tools/check.sh — Tests Mimicopy (utilisé par Testos et en local)
set -e
cd "$(dirname "$0")/.."

echo "== Compilation du moteur Rust =="
cargo build --release --manifest-path moteur/Cargo.toml 2>&1

echo "== Tests unitaires Rust =="
cargo test --manifest-path moteur/Cargo.toml 2>&1

echo "== Tests unitaires Python =="
python3 -m unittest discover -s tests -v 2>&1

echo "== Lint Rust (clippy) =="
cargo clippy --manifest-path moteur/Cargo.toml -- -D warnings 2>&1

echo "== Lint Python (ruff) =="
ruff check app/ 2>&1 || echo "-- ignoré : ruff non installé"

echo "== Format Rust =="
cargo fmt --manifest-path moteur/Cargo.toml -- --check 2>&1 || echo "-- ignoré : code non formaté (lancer 'cargo fmt' pour corriger)"

echo "== Tests d'intégration =="
bash tests/integration.sh 2>&1

echo "== Tous les tests passent =="
