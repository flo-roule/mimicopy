#!/bin/bash
# tests/integration.sh — Tests d'intégration du moteur Rust compilé
#
# Scénarios couverts (chacun dans son propre mktemp -d, nettoyé par le trap
# de sortie ; « OK: » / « ÉCHEC: » comme les tests historiques, exit 1 sur
# échec) :
#   1  copie simple
#   2  vérification d'intégrité (sonde xattr)
#   3  détection de corruption (sonde xattr, code de retour capturé)
#   4  copie avec empreinte BLAKE2b
#   5  copie avec empreinte SHA-256
#   6  déplacement : copie puis suppression de la source, destination
#      vérifiée (lot 3.2)
#   7  déplacement avec source modifiée PENDANT l'opération : original
#      conservé, destination identique à la source modifiée, état
#      echec_nettoyage, code de retour non nul (lot 3.2)
#   8  miroir : refus de confirmation (« miroir non ») — rien n'est
#      supprimé (lot 3.2)
#   9  miroir : confirmation (« miroir oui ») — le fichier en trop est
#      supprimé (lot 3.2)
#  10  miroir : --miroir-confirme, suppression sans question (lot 3.2)
#  11  miroir avec source incomplète (sous-dossier chmod 000) : RIEN n'est
#      supprimé de la destination ; garde-fou uid 0 (lot 3.2)
#  12  conflit « renommer » : deux sources de même nom vers la même
#      destination, deux fichiers distincts aux contenus corrects (lot 3.2)
#  13  reprise sur copie interrompue depuis « .<nom>.mimicopy-tmp »
#      (lot 3.2)
#  14  annulation : « annuler » sur stdin, code de retour 2, fichiers déjà
#      vérifiés conservés (lot 3.2)
#  15  corruption à taille ET date identiques : détectée « corrompu », code
#      non nul (lot 3.2, sonde xattr)
#
# Lot 3.2 — déterminisme sans hook : les hooks CS_TEST_* du moteur sont
# compilés sous #[cfg(debug_assertions)] et donc INERTES dans le binaire
# release utilisé ici. Les scénarios 7 et 14, qui exigeraient sinon une
# course non maîtrisée, sont rendus déterministes par synchronisation : le
# test pilote le moteur par son entrée standard (commandes « pause »,
# « reprendre », « annuler ») via un fifo et n'agit qu'après avoir OBSERVÉ
# l'état attendu dans les événements JSON du moteur (preuve « "pause":true »,
# événement « "etat":"verifie" ») ; l'option --limite garantit que
# l'opération est encore en cours à cet instant. Aucun binaire de débogage,
# aucun hook et aucune modification du moteur ne sont nécessaires.
set -e
cd "$(dirname "$0")/.."

MOTEUR="moteur/target/release/mimicopy-moteur"

if [ ! -f "$MOTEUR" ]; then
    echo "== Compilation du moteur pour les tests d'intégration =="
    cargo build --release --locked --manifest-path moteur/Cargo.toml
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

# Lot 3.2 — bacs des scénarios : chaque scénario crée son propre mktemp -d et
# l'enregistre dans BACS DÈS sa création (y compris les tests historiques 1,
# 4 et 5) ; le trap de sortie nettoie BAC et tous les bacs enregistrés. Le
# chmod -R préalable rend supprimable le dossier chmod 000 du scénario 11
# (rm -rf ne peut pas lire un dossier sans permissions). Le trap est armé
# AVANT le premier scénario (auparavant il ne couvrait que le TMP du test 1,
# créé en cours de script ; les TMP2/TMP3 des tests 4/5 n'étaient nettoyés
# que par des rm manuels, d'où des résidus en cas d'échec).
BACS=()
nettoyage() {
    set +e # le nettoyage ne doit jamais masquer le code de sortie du script
    local d
    for d in "${BACS[@]}"; do
        chmod -R u+rwX "$d" 2>/dev/null
    done
    rm -rf "$BAC" "${BACS[@]}"
    return 0
}
trap nettoyage EXIT

echo "== Test 1 : copie simple =="
TMP=$(mktemp -d)
BACS+=("$TMP")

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
# Les nouveaux tests qui dépendent des xattr (test 15) réutilisent cette
# même sonde (leur bac est créé par mktemp -d, donc sur le même système de
# fichiers que $TMP).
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
BACS+=("$TMP2")
echo "test blake2b" > "$TMP2/source.txt"
mkdir -p "$TMP2/dest"
"$MOTEUR" copier --algo b2 --vers "$TMP2/dest" "$TMP2/source.txt" > /dev/null 2>&1
if [ -f "$TMP2/dest/source.txt" ]; then
    echo "  OK: copie BLAKE2b réussie"
else
    echo "  ÉCHEC: copie BLAKE2b échouée"
    exit 1
fi

echo "== Test 5 : copie avec empreinte SHA-256 =="
TMP3=$(mktemp -d)
BACS+=("$TMP3")
echo "test sha256" > "$TMP3/source.txt"
mkdir -p "$TMP3/dest"
"$MOTEUR" copier --algo sha256 --vers "$TMP3/dest" "$TMP3/source.txt" > /dev/null 2>&1
if [ -f "$TMP3/dest/source.txt" ]; then
    echo "  OK: copie SHA-256 réussie"
else
    echo "  ÉCHEC: copie SHA-256 échouée"
    exit 1
fi

# ---------------------------------------------------------------------------
# Lot 3.2 — scénarios métier. Helpers :
# ---------------------------------------------------------------------------

ok() {
    echo "  OK: $*"
}

die() {
    echo "  ÉCHEC: $*"
    # Ne laisse pas tourner un moteur orphelin après un échec.
    if [ -n "${PID_MOTEUR:-}" ]; then
        kill "$PID_MOTEUR" 2>/dev/null || true
        wait "$PID_MOTEUR" 2>/dev/null || true
    fi
    exit 1
}

fichier_rempli() {
    # Crée un fichier de $2 octets remplis du caractère $3 (contenu
    # déterministe, sans /dev/urandom). Usage : fichier_rempli CHEMIN TAILLE C
    head -c "$2" /dev/zero | tr '\0' "$3" > "$1"
}

attendre_motif() {
    # Attend que le motif $2 (expression grep) apparaisse dans la sortie du
    # moteur en cours d'écriture ($1). Renvoie 1 si l'événement « fin » (ou
    # une erreur fatale) paraît avant le motif, ou après 30 s : un scénario
    # synchronisé n'attend jamais aveuglément et ne réussit que sur preuve
    # d'état observée.
    local fichier=$1 motif=$2 n=0
    while [ "$n" -lt 300 ]; do
        grep -q "$motif" "$fichier" 2>/dev/null && return 0
        grep -q '"t":"fin"\|"t":"erreur"' "$fichier" 2>/dev/null && return 1
        sleep 0.1
        n=$((n + 1))
    done
    return 1
}

lancer_controle() {
    # Lance le moteur avec son entrée standard sur un fifo que le test
    # contrôle (descripteur 3) et sa sortie dans $1/$2. Pose les variables
    # globales PID_MOTEUR et SORTIE_MOTEUR. Usage :
    #   lancer_controle "$T" sortie.jsonl copier --vers ... sources...
    # Le test pilote ensuite le moteur par « echo pause >&3 »,
    # « echo annuler >&3 », etc., puis terminer_controle.
    local dir=$1 sortie=$2
    shift 2
    SORTIE_MOTEUR="$dir/$sortie"
    mkfifo "$dir/commandes.fifo"
    "$MOTEUR" "$@" < "$dir/commandes.fifo" > "$SORTIE_MOTEUR" 2>&1 &
    PID_MOTEUR=$!
    # Ouverture en écriture : rendez-vous avec le moteur qui ouvre le fifo
    # en lecture au démarrage (les deux ouvertures se débloquent mutuellement).
    exec 3>"$dir/commandes.fifo"
}

terminer_controle() {
    # Ferme le fifo de commandes et attend la fin du moteur en capturant son
    # code de retour (sous set -e, un « wait » en échec interromtrait le
    # script avant qu'on puisse le vérifier). Pose la variable globale RC.
    exec 3>&-
    RC=0
    wait "$PID_MOTEUR" || RC=$?
    PID_MOTEUR=
}

preparer_miroir() {
    # Bac « miroir » : une source (dossier contenant a.txt) et une
    # destination dont le dossier miroir contient un fichier « en-trop.txt »
    # absent de la source. Usage : preparer_miroir "$T"
    mkdir -p "$1/src" "$1/dest/src"
    echo "alpha" > "$1/src/a.txt"
    echo "en trop" > "$1/dest/src/en-trop.txt"
}

echo "== Test 6 : déplacement (copie puis suppression de la source) =="
T=$(mktemp -d)
BACS+=("$T")
mkdir -p "$T/dest"
fichier_rempli "$T/source.bin" 100000 D
cp "$T/source.bin" "$T/reference.bin"
# Destination préexistante + --conflit ecraser : force le chemin « copie +
# vérification + suppression de la source ». Sans cela, un déplacement sur le
# même disque emprunte le raccourci de executer() : un simple renommage, sans
# copie ni vérification.
echo "ancienne version" > "$T/dest/source.bin"
RC=0
"$MOTEUR" deplacer --conflit ecraser --vers "$T/dest" "$T/source.bin" < /dev/null > "$T/sortie.jsonl" 2>&1 || RC=$?
[ "$RC" -eq 0 ] || die "deplacer a échoué (code $RC)"
[ ! -e "$T/source.bin" ] || die "la source n'a pas été supprimée"
cmp -s "$T/dest/source.bin" "$T/reference.bin" || die "la destination diffère de la source"
grep -q '"resultat":"ok"' "$T/sortie.jsonl" || die "résultat final non « ok »"
grep -q '"verifies":1' "$T/sortie.jsonl" || die "la destination n'a pas été vérifiée par le moteur"
ok "source supprimée, destination copiée et vérifiée"

echo "== Test 7 : déplacement avec source modifiée pendant l'opération =="
T=$(mktemp -d)
BACS+=("$T")
mkdir -p "$T/dest"
fichier_rempli "$T/source.bin" 8388608 S
echo "ancienne version" > "$T/dest/source.bin"
# Déterminisme sans hook (binaire release) : la commande « pause » gèle
# l'opération ; on ne modifie la source qu'après avoir VU un événement de
# progression « "pause":true » (preuve d'état, pas un sleep aveugle), et
# --limite garantit que l'opération (8 Mio à 2 Mio/s) est encore en cours à
# cet instant. Destination préexistante + --conflit ecraser : force le chemin
# « copie » (sinon renommage direct sur le même disque, sans copie ni
# nettoyage). La pause étant posée dès le démarrage et la copie durant
# ≥ 4 s, le copieur n'a pas atteint EOF à l'instant de la modification :
# après « reprendre » il lit jusqu'au NOUVEL EOF (le « X » inclus), donc la
# destination est identique à la source modifiée — asserté par cmp ci-dessous
# (stabilité vérifiée empiriquement, voir rapport du lot 3.2).
lancer_controle "$T" sortie.jsonl deplacer --conflit ecraser --limite 2097152 --vers "$T/dest" "$T/source.bin"
echo pause >&3 || die "envoi de « pause » impossible (moteur terminé ?)"
attendre_motif "$SORTIE_MOTEUR" '"pause":true' || die "pause jamais observée (opération terminée trop tôt ?)"
printf 'X' >> "$T/source.bin" # modification PENDANT l'opération (gelée)
echo reprendre >&3 || die "envoi de « reprendre » impossible"
terminer_controle
[ "$RC" -ne 0 ] || die "code de retour nul malgré la source modifiée"
[ -f "$T/source.bin" ] || die "l'original a été supprimé"
[ "$(tail -c 1 "$T/source.bin")" = "X" ] || die "l'original conservé n'est pas le fichier modifié"
grep -q 'echec_nettoyage' "$SORTIE_MOTEUR" || die "état echec_nettoyage absent de la sortie"
grep -q 'Source modifiée pendant' "$SORTIE_MOTEUR" || die "message « source modifiée pendant » absent"
cmp -s "$T/dest/source.bin" "$T/source.bin" || die "la destination diffère de la source modifiée"
ok "original conservé, destination identique à la source modifiée, echec_nettoyage, code $RC"

echo "== Test 8 : miroir — refus de confirmation =="
T=$(mktemp -d)
BACS+=("$T")
preparer_miroir "$T"
# --conflit ecraser évite la question « conflits » (le dossier miroir existe
# déjà dans la destination) qui consommerait la réponse destinée au miroir.
RC=0
printf 'miroir non\n' | "$MOTEUR" copier --miroir --conflit ecraser --vers "$T/dest" "$T/src" > "$T/sortie.jsonl" 2>&1 || RC=$?
[ "$RC" -eq 0 ] || die "copie miroir en échec (code $RC)"
[ -f "$T/dest/src/en-trop.txt" ] || die "le fichier en trop a été supprimé malgré le refus"
[ -f "$T/dest/src/a.txt" ] || die "la copie de a.txt a échoué"
grep -q 'en trop laissé' "$T/sortie.jsonl" || die "remarque « laissé(s) » absente de la sortie"
ok "refus : rien n'est supprimé de la destination"

echo "== Test 9 : miroir — confirmation (« miroir oui ») =="
T=$(mktemp -d)
BACS+=("$T")
preparer_miroir "$T"
RC=0
printf 'miroir oui\n' | "$MOTEUR" copier --miroir --conflit ecraser --vers "$T/dest" "$T/src" > "$T/sortie.jsonl" 2>&1 || RC=$?
[ "$RC" -eq 0 ] || die "copie miroir en échec (code $RC)"
[ ! -e "$T/dest/src/en-trop.txt" ] || die "le fichier en trop n'a pas été supprimé"
[ -f "$T/dest/src/a.txt" ] || die "la copie de a.txt a échoué"
grep -q '"supprimes_miroir":1' "$T/sortie.jsonl" || die "compteur supprimes_miroir absent de la sortie"
ok "confirmation : le fichier en trop est supprimé"

echo "== Test 10 : miroir — --miroir-confirme (sans question) =="
T=$(mktemp -d)
BACS+=("$T")
preparer_miroir "$T"
RC=0
"$MOTEUR" copier --miroir-confirme --conflit ecraser --vers "$T/dest" "$T/src" < /dev/null > "$T/sortie.jsonl" 2>&1 || RC=$?
[ "$RC" -eq 0 ] || die "copie miroir en échec (code $RC)"
[ ! -e "$T/dest/src/en-trop.txt" ] || die "le fichier en trop n'a pas été supprimé"
[ -f "$T/dest/src/a.txt" ] || die "la copie de a.txt a échoué"
grep -q '"supprimes_miroir":1' "$T/sortie.jsonl" || die "compteur supprimes_miroir absent de la sortie"
ok "--miroir-confirme : le fichier en trop est supprimé sans question"

echo "== Test 11 : miroir avec source incomplète (chmod 000) =="
if [ "$(id -u)" = "0" ]; then
    # Garde-fou (comme les tests Rust) : sous root, chmod 000 n'empêche pas
    # la lecture — le scénario n'a pas de sens.
    echo "  OK: ignoré (uid 0 : chmod 000 inopérant sous root)"
else
    T=$(mktemp -d)
    BACS+=("$T")
    mkdir -p "$T/src/secret" "$T/dest/src"
    echo "visible" > "$T/src/visible.txt"
    echo "cache" > "$T/src/secret/cache.txt"
    echo "en trop" > "$T/dest/src/en-trop.txt"
    chmod 000 "$T/src/secret"
    # --miroir-confirme : si le garde-fou « source incomplète » défaillait,
    # la suppression aurait lieu sans question — le test la détecterait.
    RC=0
    "$MOTEUR" copier --miroir-confirme --conflit ecraser --vers "$T/dest" "$T/src" < /dev/null > "$T/sortie.jsonl" 2>&1 || RC=$?
    chmod 755 "$T/src/secret" # rend le bac supprimable (le trap chmod aussi)
    [ "$RC" -ne 0 ] || die "code de retour nul malgré le dossier source illisible"
    [ -f "$T/dest/src/en-trop.txt" ] || die "un fichier a été supprimé de la destination malgré la source incomplète"
    [ -f "$T/dest/src/visible.txt" ] || die "la partie lisible de la source n'a pas été copiée"
    grep -q 'Miroir ignoré' "$T/sortie.jsonl" || die "remarque « Miroir ignoré » absente de la sortie"
    ok "source incomplète : rien n'est supprimé de la destination (code $RC)"
fi

echo "== Test 12 : conflit « renommer » (deux sources de même nom) =="
T=$(mktemp -d)
BACS+=("$T")
mkdir -p "$T/a" "$T/b" "$T/dest"
echo "contenu A" > "$T/a/commun.txt"
echo "contenu B" > "$T/b/commun.txt"
RC=0
"$MOTEUR" copier --conflit renommer --vers "$T/dest" "$T/a/commun.txt" "$T/b/commun.txt" < /dev/null > "$T/sortie.jsonl" 2>&1 || RC=$?
[ "$RC" -eq 0 ] || die "copie en échec (code $RC)"
[ "$(ls -A "$T/dest" | wc -l)" -eq 2 ] || die "la destination ne contient pas exactement 2 fichiers"
TROUVE_A=0
TROUVE_B=0
for f in "$T/dest"/*; do
    cmp -s "$f" "$T/a/commun.txt" && TROUVE_A=1
    cmp -s "$f" "$T/b/commun.txt" && TROUVE_B=1
done
{ [ "$TROUVE_A" = "1" ] && [ "$TROUVE_B" = "1" ]; } || die "les deux contenus ne sont pas présents dans la destination"
ok "deux fichiers distincts (contenus A et B présents dans la destination)"

echo "== Test 13 : reprise sur copie interrompue =="
T=$(mktemp -d)
BACS+=("$T")
mkdir -p "$T/src" "$T/dest"
fichier_rempli "$T/src/gros.bin" 1000000 A
# Simule l'état après interruption : le temporaire « .<nom>.mimicopy-tmp »
# contient le DÉBUT du fichier source (les 400 000 premiers octets).
head -c 400000 "$T/src/gros.bin" > "$T/dest/.gros.bin.mimicopy-tmp"
RC=0
"$MOTEUR" copier --conflit intelligent --vers "$T/dest" "$T/src/gros.bin" < /dev/null > "$T/sortie.jsonl" 2>&1 || RC=$?
[ "$RC" -eq 0 ] || die "reprise en échec (code $RC)"
cmp -s "$T/src/gros.bin" "$T/dest/gros.bin" || die "le fichier final est incorrect"
[ ! -e "$T/dest/.gros.bin.mimicopy-tmp" ] || die "le temporaire n'a pas été consommé"
grep -q 'copie interrompue reprise à 400000 octets' "$T/sortie.jsonl" || die "la reprise depuis le temporaire n'a pas eu lieu (recopie complète ?)"
ok "reprise depuis le temporaire, fichier final vérifié"

echo "== Test 14 : annulation (pause puis « annuler ») =="
T=$(mktemp -d)
BACS+=("$T")
mkdir -p "$T/dest"
printf 'petit fichier A\n' > "$T/A.txt"
fichier_rempli "$T/B.txt" 8388608 B
cp "$T/A.txt" "$T/reference-A.txt"
# Déterminisme : --fils 1 sérialise les copies (A puis B) et --limite ralentit
# B (8 Mio à 2 Mio/s) ; on n'envoie « annuler » qu'après avoir VU la
# vérification de A (événement « "etat":"verifie" ») puis une preuve de pause
# — jamais à l'aveugle. La copie de B, non vérifiée, est nettoyée par le
# moteur (comportement observé, volontairement non asserté pour ne pas coupler
# ce test à la politique de nettoyage).
lancer_controle "$T" sortie.jsonl copier --fils 1 --limite 2097152 --vers "$T/dest" "$T/A.txt" "$T/B.txt"
attendre_motif "$SORTIE_MOTEUR" 'A\.txt.*"etat":"verifie"' || die "A n'a pas été vérifié avant la fin de l'opération"
echo pause >&3 || die "envoi de « pause » impossible (moteur terminé ?)"
attendre_motif "$SORTIE_MOTEUR" '"pause":true' || die "pause jamais observée (opération terminée trop tôt ?)"
echo annuler >&3 || die "envoi de « annuler » impossible"
terminer_controle
[ "$RC" -eq 2 ] || die "code de retour $RC au lieu de 2"
grep -q '"resultat":"annule"' "$SORTIE_MOTEUR" || die "résultat final non « annule »"
cmp -s "$T/dest/A.txt" "$T/reference-A.txt" || die "le fichier déjà vérifié n'est pas conservé intact"
ok "code 2, résultat « annule », fichier déjà vérifié conservé"

if [ "$XATTR" = "1" ]; then
echo "== Test 15 : corruption à taille et date identiques =="
T=$(mktemp -d)
BACS+=("$T")
printf 'contenu original\n' > "$T/source.txt"
mkdir -p "$T/dest"
RC=0
"$MOTEUR" copier --vers "$T/dest" "$T/source.txt" < /dev/null > /dev/null 2>&1 || RC=$?
[ "$RC" -eq 0 ] || die "copie préalable en échec (code $RC)"
MT=$(stat -c %Y "$T/dest/source.txt")
TAILLE=$(stat -c %s "$T/dest/source.txt")
# Même taille, contenu différent, puis mtime restauré à l'identique :
# seule la comparaison d'empreinte peut détecter la corruption.
printf 'CONTENU ORIGINAL\n' > "$T/dest/source.txt"
touch -d "@$MT" "$T/dest/source.txt"
[ "$(stat -c %s "$T/dest/source.txt")" = "$TAILLE" ] || die "le test lui-même a changé la taille"
[ "$(stat -c %Y "$T/dest/source.txt")" = "$MT" ] || die "le test lui-même n'a pas restauré le mtime"
RC=0
RESULT=$("$MOTEUR" verifier "$T/dest/source.txt" 2>&1) || RC=$?
if [ "$RC" -ne 0 ] && echo "$RESULT" | grep -q '"etat":"corrompu"'; then
    ok "corruption à taille/date identiques détectée « corrompu » (code $RC)"
else
    die "corruption à taille/date identiques non détectée (code $RC) : $RESULT"
fi
else
    echo "== Test 15 ignoré : le système de fichiers de \$TMP ne garde pas les attributs étendus user.* =="
fi

echo "== Tests d'intégration terminés =="
