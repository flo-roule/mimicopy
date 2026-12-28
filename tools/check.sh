#!/bin/bash
# tools/check.sh — Pipeline qualité & sécurité Mimicopy (utilisé par Baguette et en local)
set -e
cd "$(dirname "$0")/.."

export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"

# ---------------------------------------------------------------------------
# Lot 3.1 — isolation du HOME pour les étapes de test.
# Aucun test (Rust, Python, integration.sh) ne doit écrire dans le vrai HOME :
# en_isolation lance une commande avec HOME et XDG_* pointant vers un bac à
# sable jetable. CARGO_HOME et RUSTUP_HOME sont préservés (valeurs effectives
# du moment, résolues AVANT le basculement) pour que cargo/rustup gardent
# leur registry. On ne bascule pas HOME globalement : les outils installés en
# --user (bandit, semgrep…) résolvent leurs modules depuis le vrai HOME et
# casseraient. La comparaison avant/après en fin de script couvre tout le
# pipeline et garantit l'absence de résidu dans les dossiers Mimicopy.
VRAI_HOME="$HOME"
BAC=$(mktemp -d /tmp/mimicopy-check.XXXXXX)
trap 'rm -rf "$BAC"' EXIT
mkdir -p "$BAC/home" "$BAC/config" "$BAC/data" "$BAC/runtime"
chmod 700 "$BAC/runtime"

en_isolation() {
    env HOME="$BAC/home" \
        XDG_CONFIG_HOME="$BAC/config" \
        XDG_DATA_HOME="$BAC/data" \
        XDG_RUNTIME_DIR="$BAC/runtime" \
        CARGO_HOME="${CARGO_HOME:-$VRAI_HOME/.cargo}" \
        RUSTUP_HOME="${RUSTUP_HOME:-$VRAI_HOME/.rustup}" \
        "$@"
}

# Chemins complets des dossiers Mimicopy du vrai HOME — y compris les anciens
# dossiers 2.0 « copie-securisee » qu'une migration sauvage renommerait.
# Le garde-fou de fin de pipeline ne compare que les chemins NOUVEAUX (résidus
# de test) : ignorer les modifications/suppressions évite les faux positifs si
# l'application est utilisée pendant le pipeline (mtime, nouvel historique).
# Limites assumées : ETAT (XDG_RUNTIME_DIR) non surveillé, XDG_* personnalisés
# non couverts, find GNU (projet Linux/Nautilus).
chemins_home_reel() {
    local d
    for d in "$VRAI_HOME/.local/share/mimicopy" "$VRAI_HOME/.config/mimicopy" \
             "$VRAI_HOME/.local/share/copie-securisee" "$VRAI_HOME/.config/copie-securisee"; do
        [ -d "$d" ] && find "$d" 2>/dev/null
    done | sort
}
chemins_home_reel > "$BAC/home-avant.txt"
# ---------------------------------------------------------------------------

echo "== Version et changelog =="
python3 tools/publier.py controler

echo "== Message de la PR =="
# Titre et description de la PR : ils deviennent le message du commit de fusion
# (squash), d'où publier.py tire le changelog. Baguette fournit BAGUETTE_PR et
# BAGUETTE_DEPOT ; gh lit la PR sur GitHub.
if [ -n "${BAGUETTE_PR:-}" ]; then
    if ! gh pr view "$BAGUETTE_PR" --repo "$BAGUETTE_DEPOT" --json title,body \
            --jq '.title + "\n\n" + (.body // "")' > "$BAC/message-pr.txt"; then
        echo "ERREUR : PR $BAGUETTE_PR illisible avec gh (outil absent, connexion, réseau ?)" >&2
        exit 1
    fi
    python3 tools/publier.py message < "$BAC/message-pr.txt"
    echo "  OK : titre et description conformes"
else
    echo "-- ignoré : pas de PR (contrôle fait par Baguette)"
fi

echo "== Documentation =="
python3 tools/documenter.py controler
if git rev-parse -q --verify origin/main >/dev/null; then
    # Signale le code modifié sans sa documentation, sans bloquer.
    python3 tools/documenter.py impact --base origin/main
else
    echo "-- ignoré : impact (origin/main absent)"
fi
if command -v "${MMDC:-mmdc}" >/dev/null 2>&1; then
    python3 tools/documenter.py diagrammes
else
    echo "-- ignoré : diagrammes (mermaid-cli absent)"
fi

echo "== Compilation du moteur Rust =="
# --locked (lot 3.4) : Cargo.lock est versionné, le build ne doit pas le modifier
cargo build --release --locked --manifest-path moteur/Cargo.toml 2>&1

echo "== Tests unitaires Rust =="
en_isolation cargo test --locked --manifest-path moteur/Cargo.toml 2>&1

echo "== Tests unitaires Python =="
# Sans l'écran de la session : sa police et son échelle changeraient les mesures.
en_isolation env -u DISPLAY -u WAYLAND_DISPLAY python3 -m unittest discover -s tests -v 2>&1

echo "== Tests d'interface (écran virtuel) =="
# Lancés à part : en découverte groupée, d'autres modules changent XDG_RUNTIME_DIR
# avant l'ouverture de l'écran, et ces tests seraient sautés.
if command -v gtk4-broadwayd >/dev/null 2>&1; then
    ecran=$((100 + $$ % 800))
    # Commande directe, sans en_isolation : $! doit désigner l'écran lui-même,
    # sinon l'arrêt ne touche qu'un sous-shell et l'écran reste ouvert.
    HOME="$BAC/home" XDG_RUNTIME_DIR="$BAC/runtime" gtk4-broadwayd --unixsocket "$BAC/runtime/http" ":$ecran" > "$BAC/ecran.log" 2>&1 &
    pid_ecran=$!
    trap 'kill "$pid_ecran" 2>/dev/null; rm -rf "$BAC"' EXIT
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        grep -q "Listening" "$BAC/ecran.log" && break
        sleep 0.5
    done
    en_isolation env -u DISPLAY -u WAYLAND_DISPLAY GDK_BACKEND=broadway BROADWAY_DISPLAY=":$ecran" \
        python3 -m unittest tests.test_refonte_r1 tests.test_refonte_r2 tests.test_refonte_r3 2>&1
else
    echo "-- ignoré : gtk4-broadwayd absent (paquet libgtk-4-bin)"
fi

echo "== Lint Rust (clippy) =="
cargo clippy --locked --manifest-path moteur/Cargo.toml -- -D warnings 2>&1

echo "== Lint Python (ruff) =="
ruff check app/ tests/ 2>&1

echo "== Sécurité Python (bandit) =="
# Skips documentés : B404/B603 (subprocess = cœur de l'app, sans shell=True = bonne pratique),
# B108 (/tmp = fallback voluntary quand XDG_RUNTIME_DIR absent, sous-dossier dédié)
bandit -r app/ -q -s B404,B603,B108 2>&1

echo "== Audit dépendances Rust (cargo-audit) =="
if ! (cd moteur && cargo audit 2>&1); then
    echo "ERREUR : échec de cargo audit — vulnérabilités détectées ou erreur d'exécution (outil absent, réseau ?) ; voir le détail ci-dessus" >&2
    exit 1
fi

echo "== Audit dépendances Python (pip-audit) =="
# Mimicopy n'a pas de dépendances Python externes (std lib + GTK système).
# pip-audit n'est lancé que si un requirements.txt existe.
if [ -f requirements.txt ]; then
    if ! pip-audit -r requirements.txt 2>&1; then
        echo "ERREUR : échec de pip-audit — vulnérabilités détectées ou erreur d'exécution (outil absent, réseau ?) ; voir le détail ci-dessus" >&2
        exit 1
    fi
else
    echo "-- ignoré : pas de requirements.txt (aucune dépendance Python externe)"
fi

echo "== Détection de secrets (gitleaks) =="
# Pas de pipe direct vers head : sans pipefail, le code de retour du pipe serait
# celui de head (toujours 0) et masquerait un échec de gitleaks.
if gitleaks_sortie=$(gitleaks dir --no-banner --exit-code 1 --verbose . 2>&1); then
    printf '%s\n' "$gitleaks_sortie" | head -30
else
    printf '%s\n' "$gitleaks_sortie" | head -30
    echo "ERREUR : échec de gitleaks — secrets détectés ou erreur d'exécution (outil absent ?) ; voir le détail ci-dessus (tronqué à 30 lignes)" >&2
    exit 1
fi

echo "== Analyse sécurité (semgrep) =="
# Passe 1 : bloquante sur les findings ERROR (sécurité) uniquement
semgrep --config .semgrep.yml --quiet --severity ERROR --error . 2>&1
# Passe 2 : informative sur les findings WARNING (qualité), ne bloque pas
semgrep --config .semgrep.yml --quiet --severity WARNING . 2>&1 | tail -5 || true

echo "== Format Rust =="
if ! cargo fmt --manifest-path moteur/Cargo.toml -- --check 2>&1; then
    echo "ERREUR : FORMAT REQUIS : lancer cargo fmt --manifest-path moteur/Cargo.toml puis recommencer" >&2
    exit 1
fi

echo "== Tests d'intégration =="
en_isolation bash tests/integration.sh 2>&1

echo "== Vérification : aucun résidu de test dans le vrai HOME (lot 3.1) =="
chemins_home_reel > "$BAC/home-apres.txt"
# comm -13 : chemins présents après et absents avant = résidus apparus pendant
# le pipeline (fichiers comme dossiers). Une migration sauvage copie-securisee
# -> mimicopy est détectée par les chemins nouveaux qu'elle crée.
nouveaux=$(comm -13 "$BAC/home-avant.txt" "$BAC/home-apres.txt")
if [ -n "$nouveaux" ]; then
    echo "ERREUR : de nouveaux fichiers sont apparus dans les dossiers Mimicopy du vrai HOME :" >&2
    echo "$nouveaux" >&2
    echo "— l'isolation des tests est défaillante (lot 3.1)." >&2
    echo "Si Mimicopy était utilisé pendant le pipeline, relancez sans l'utiliser." >&2
    exit 1
fi
echo "  OK : aucun nouveau fichier dans les dossiers Mimicopy du vrai HOME"

echo "== Pipeline terminé =="
