#!/bin/bash
# tests/integration.sh — Tests d'intégration du moteur Rust compilé
set -e
cd "$(dirname "$0")/.."

MOTEUR="moteur/target/release/mimicopy-moteur"

if [ ! -f "$MOTEUR" ]; then
    echo "== Compilation du moteur pour les tests d'intégration =="
    cargo build --release --manifest-path moteur/Cargo.toml
fi

echo "== Test 1 : copie simple =="
TMP=$(mktemp -d)
trap "rm -rf $TMP" EXIT

echo "hello world" > "$TMP/source.txt"
mkdir -p "$TMP/dest"
"$MOTEUR" copier --vers "$TMP/dest" "$TMP/source.txt" > /dev/null 2>&1
if [ -f "$TMP/dest/source.txt" ]; then
    echo "  OK: fichier copié"
else
    echo "  ÉCHEC: fichier non copié"
    exit 1
fi

echo "== Test 2 : vérification d'intégrité =="
if "$MOTEUR" verifier "$TMP/dest/source.txt" > /dev/null 2>&1; then
    echo "  OK: vérification passée"
else
    echo "  ÉCHEC: vérification échouée"
    exit 1
fi

echo "== Test 3 : détection de corruption =="
echo "corrupted" > "$TMP/dest/source.txt"
RESULT=$("$MOTEUR" verifier "$TMP/dest/source.txt" 2>&1)
if echo "$RESULT" | grep -q '"etat":"modifie"\|"etat":"corrompu"\|"corrompus":[1-9]\|"modifies":[1-9]'; then
    echo "  OK: corruption détectée"
else
    echo "  ÉCHEC: corruption non détectée"
    echo "$RESULT"
    exit 1
fi

echo "== Test 4 : copie avec empreinte BLAKE2b =="
TMP2=$(mktemp -d)
echo "test blake2b" > "$TMP2/source.txt"
mkdir -p "$TMP2/dest"
"$MOTEUR" copier --algo b2 --vers "$TMP2/dest" "$TMP2/source.txt" > /dev/null 2>&1
if [ -f "$TMP2/dest/source.txt" ]; then
    echo "  OK: copie BLAKE2b réussie"
else
    echo "  ÉCHEC: copie BLAKE2b échouée"
    exit 1
fi
rm -rf "$TMP2"

echo "== Test 5 : copie avec empreinte SHA-256 =="
TMP3=$(mktemp -d)
echo "test sha256" > "$TMP3/source.txt"
mkdir -p "$TMP3/dest"
"$MOTEUR" copier --algo sha256 --vers "$TMP3/dest" "$TMP3/source.txt" > /dev/null 2>&1
if [ -f "$TMP3/dest/source.txt" ]; then
    echo "  OK: copie SHA-256 réussie"
else
    echo "  ÉCHEC: copie SHA-256 échouée"
    exit 1
fi
rm -rf "$TMP3"

echo "== Tests d'intégration terminés =="
