#!/bin/bash
# tests/integration.sh — Tests d'intégration du moteur Rust compilé
set -e
cd "$(dirname "$0")/.."

MOTEUR="moteur/target/release/mimicopy-moteur"

if [ ! -f "$MOTEUR" ]; then
    echo "== Compilation du moteur pour les tests d'intégration =="
    cargo build --release --manifest-path moteur/Cargo.toml
fi

# Lot 3.1 — isolation du HOME : le moteur écrit par défaut son historique dans
# $XDG_DATA_HOME/mimicopy/historique (repli : $HOME/.local/share/mimicopy/
# historique). Sans isolation, chaque exécution de ce script polluait le vrai
# HOME de l'utilisateur. On bascule HOME et XDG_* vers un bac à sable jetable
# pour toutes les invocations du moteur ci-dessous. La compilation éventuelle
# ci-dessus est volontairement faite AVANT le basculement (cargo a besoin de
# son registry dans le vrai HOME).
BAC=$(mktemp -d /tmp/mimicopy-integration.XXXXXX)
export HOME="$BAC/home"
export XDG_DATA_HOME="$BAC/data"
export XDG_CONFIG_HOME="$BAC/config"
export XDG_RUNTIME_DIR="$BAC/runtime"
mkdir -p "$HOME" "$XDG_DATA_HOME" "$XDG_CONFIG_HOME" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"

echo "== Test 1 : copie simple =="
TMP=$(mktemp -d)
trap 'rm -rf "$TMP" "$BAC"' EXIT

echo "hello world" > "$TMP/source.txt"
mkdir -p "$TMP/dest"
"$MOTEUR" copier --vers "$TMP/dest" "$TMP/source.txt" > /dev/null 2>&1
if [ -f "$TMP/dest/source.txt" ]; then
    echo "  OK: fichier copié"
else
    echo "  ÉCHEC: fichier non copié"
    exit 1
fi

# Les tests 2 et 3 supposent que le système de fichiers de $TMP garde les
# attributs étendus user.* : l'empreinte de la copie y est enregistrée
# (user.mimicopy) puis relue par verifier. Sonde equivalente à celle des
# tests Rust : sans ce support, on saute ces tests au lieu d'échouer.
XATTR=0
if python3 -c 'import os,sys; f=sys.argv[1]; open(f,"w").write("x"); os.setxattr(f,"user.mimicopy",b"x"); os.remove(f)' "$TMP/.sonde-xattr" 2>/dev/null; then
    XATTR=1
fi

if [ "$XATTR" = "1" ]; then
echo "== Test 2 : vérification d'intégrité =="
if "$MOTEUR" verifier "$TMP/dest/source.txt" > /dev/null 2>&1; then
    echo "  OK: vérification passée"
else
    echo "  ÉCHEC: vérification échouée"
    exit 1
fi

echo "== Test 3 : détection de corruption =="
echo "corrupted" > "$TMP/dest/source.txt"
# Lot 2.2 : verifier renvoie désormais un code non nul quand un fichier est
# « modifie » ou « sans_empreinte » (contrat volontaire, validé par le plan).
# Sous set -e, une substitution de commande en échec interromtrait le script :
# on capture le code à part. Ce que le test vérifie (la détection de
# corruption dans la sortie) est inchangé.
RC=0
RESULT=$("$MOTEUR" verifier "$TMP/dest/source.txt" 2>&1) || RC=$?
echo "  (code de retour de verifier : $RC)"
if echo "$RESULT" | grep -q '"etat":"modifie"\|"etat":"corrompu"\|"corrompus":[1-9]\|"modifies":[1-9]'; then
    echo "  OK: corruption détectée"
else
    echo "  ÉCHEC: corruption non détectée"
    echo "$RESULT"
    exit 1
fi
else
    echo "== Tests 2 et 3 ignorés : le système de fichiers de \$TMP ne garde pas les attributs étendus user.* =="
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
