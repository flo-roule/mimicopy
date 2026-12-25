#!/usr/bin/env bash
# Installe Mimicopy dans votre compte :
#   - le moteur de copie (Rust) et l'application (Python, GTK 4 / libadwaita) ;
#   - l'icône de la barre du haut, lancée à l'ouverture de session ;
#   - les actions du clic droit dans Fichiers (Nautilus).
#
#   bash installer.sh                     installe ou met à jour
#   bash installer.sh --sans-dependances  sans proposer d'installer de paquets
#   bash installer.sh --desinstaller      supprime tout (sauf réglages et historique)
#
# À lancer avec votre compte : l'installateur demande lui-même le mot de passe
# administrateur (sudo) pour les paquets manquants, après votre accord.

set -e
OPTION="${1:-}"
case "$OPTION" in
  ""|--desinstaller|--sans-dependances) ;;
  *) echo "Option inconnue : $OPTION"; sed -n '7,9p' "$0"; exit 2 ;;
esac
ICI="$(cd "$(dirname "$0")" && pwd)"

# ------------------------------------------------------------ dépendances --
SUDO="sudo"; (( EUID == 0 )) && SUDO=""

paquet_installe() { dpkg-query -W -f='${Status}' "$1" 2>/dev/null | grep -q "install ok installed"; }

demander() {
  local r
  read -r -p "$1 " r </dev/tty || r=""
  r="${r:-$2}"
  printf '%s' "${r,,}"
}

installer_paquets() {
  echo
  echo "→ ${SUDO:+$SUDO }apt-get install -y $*"
  if $SUDO apt-get install -y "$@"; then return 0; fi
  echo
  echo "L'installation a échoué (la liste des paquets est peut-être trop ancienne)."
  case "$(demander "Mettre à jour la liste des paquets (apt update) et réessayer ? [O/n]" o)" in
    o*|y*) $SUDO apt-get update && $SUDO apt-get install -y "$@" ;;
    *) return 1 ;;
  esac
}

# Paquets recommandés (non bloquants) : remplit les tableaux globaux OPTIONS et
# OPTIONS_TXT avec les paquets absents et les fonctionnalités qu'ils apportent.
paquets_options() {
  OPTIONS=(); OPTIONS_TXT=()
  command -v dpkg-query >/dev/null 2>&1 || return 0
  paquet_installe gir1.2-gtk-3.0 \
    || { OPTIONS+=(gir1.2-gtk-3.0); OPTIONS_TXT+=("icône de la barre du haut"); }
  paquet_installe gir1.2-ayatanaappindicator3-0.1 \
    || { OPTIONS+=(gir1.2-ayatanaappindicator3-0.1); OPTIONS_TXT+=("icône de la barre du haut"); }
  # Depuis Ubuntu 26.04, gnome-shell-ubuntu-extensions fournit cette extension.
  paquet_installe gnome-shell-extension-appindicator || paquet_installe gnome-shell-ubuntu-extensions \
    || { OPTIONS+=(gnome-shell-extension-appindicator); OPTIONS_TXT+=("affichage des icônes dans la barre du haut"); }
  paquet_installe python3-nautilus \
    || { OPTIONS+=(python3-nautilus); OPTIONS_TXT+=("actions dans le clic droit de Fichiers"); }
  paquet_installe gvfs-fuse \
    || { OPTIONS+=(gvfs-fuse); OPTIONS_TXT+=("partages réseau, Freebox, téléphones (MTP) ouverts dans Fichiers"); }
}

# Avertissement non bloquant listant les fonctionnalités absentes (options manquantes).
afficher_options_manquantes() {
  local i
  (( ${#OPTIONS[@]} )) || return 0
  echo
  echo "Attention : paquets recommandés absents, fonctionnalités qui ne marcheront pas :"
  for i in "${!OPTIONS[@]}"; do printf '  - %-36s %s\n' "${OPTIONS[$i]}" "${OPTIONS_TXT[$i]}"; done
  echo "Mimicopy fonctionne sans eux. Pour les ajouter : sudo apt install ${OPTIONS[*]}"
}

verifier_dependances() {
  local requis=() requis_txt=() p
  if ! command -v apt-get >/dev/null 2>&1 || ! command -v dpkg-query >/dev/null 2>&1; then
    echo "Système sans apt : installez vous-même python3-gi, GTK 4 et libadwaita (introspection), AppIndicator et nautilus-python."
    return 0
  fi
  # Lot R1 : libadwaita est indispensable (l'application est maintenant une
  # Adw.Application — Adw.AlertDialog, Adw.AboutDialog, Adw.ToolbarView).
  for p in python3-gi gir1.2-gtk-4.0 libadwaita-1-0 gir1.2-adw-1; do
    paquet_installe "$p" || { requis+=("$p"); requis_txt+=("fenêtres de l'application (GTK 4 / libadwaita)"); }
  done
  paquets_options

  if (( ${#requis[@]} + ${#OPTIONS[@]} == 0 )); then
    echo "Toutes les dépendances sont déjà installées."
    return 0
  fi
  echo "Paquets manquants :"
  local i
  if (( ${#requis[@]} )); then
    echo "  Indispensables :"
    for i in "${!requis[@]}"; do printf '    %-36s %s\n' "${requis[$i]}" "${requis_txt[$i]}"; done
  fi
  if (( ${#OPTIONS[@]} )); then
    echo "  Recommandés :"
    for i in "${!OPTIONS[@]}"; do printf '    %-36s %s\n' "${OPTIONS[$i]}" "${OPTIONS_TXT[$i]}"; done
  fi
  echo
  if { : </dev/tty; } 2>/dev/null; then
    [[ -n "$SUDO" ]] && echo "L'installation passe par sudo : votre mot de passe vous sera demandé."
    local choix liste=()
    if (( ${#requis[@]} && ${#OPTIONS[@]} )); then
      choix="$(demander "Installer [t]out, seulement les [i]ndispensables, ou [r]ien ? [T/i/r]" t)"
      case "$choix" in
        t*) liste=("${requis[@]}" "${OPTIONS[@]}") ;;
        i*) liste=("${requis[@]}") ;;
      esac
    else
      choix="$(demander "Installer ces paquets ? [O/n]" o)"
      case "$choix" in o*|y*) liste=("${requis[@]}" "${OPTIONS[@]}") ;; esac
    fi
    if (( ${#liste[@]} )); then
      installer_paquets "${liste[@]}" || echo "Les paquets n'ont pas pu être installés."
    fi
  else
    echo "Pas de terminal pour vous demander votre accord. Pour les installer :"
    echo "  sudo apt install ${requis[*]} ${OPTIONS[*]}"
  fi
  # Revérification après le choix de l'utilisateur : un paquet indispensable
  # encore absent rend l'application inutilisable → échec de l'installation ;
  # les options restent non bloquantes mais sont signalées.
  local manquants=()
  for p in "${requis[@]}"; do
    paquet_installe "$p" || manquants+=("$p")
  done
  if (( ${#manquants[@]} )); then
    echo >&2
    echo "ERREUR : paquets indispensables absents : ${manquants[*]}" >&2
    echo "Mimicopy ne peut pas fonctionner sans eux : installation interrompue." >&2
    echo "Pour les installer puis relancer :  sudo apt install ${manquants[*]}" >&2
    exit 1
  fi
  paquets_options
  afficher_options_manquantes
  return 0
}

# Lancé avec sudo : paquets en root, puis le reste dans le compte de l'utilisateur
if (( EUID == 0 )); then
  if [[ -n "${SUDO_USER:-}" && "$SUDO_USER" != "root" ]]; then
    [[ "$OPTION" == "" ]] && verifier_dependances
    echo
    echo "Installation dans le compte de $SUDO_USER…"
    suite="--sans-dependances"; [[ "$OPTION" == "--desinstaller" ]] && suite="--desinstaller"
    exec sudo -u "$SUDO_USER" -H env -u XDG_CONFIG_HOME -u XDG_DATA_HOME bash "$0" "$suite"
  fi
  echo "Lancez cet installateur avec votre compte habituel (il demandera sudo pour les paquets)."
  exit 1
fi

# --------------------------------------------------------------- chemins --
[[ -n "$HOME" && -d "$HOME" ]] || { echo "HOME introuvable"; exit 1; }
DONNEES="${XDG_DATA_HOME:-$HOME/.local/share}"
CONFIG="${XDG_CONFIG_HOME:-$HOME/.config}"
LIB="$HOME/.local/lib/mimicopy"
BIN="$HOME/.local/bin"
EXT="$DONNEES/nautilus-python/extensions"
APPS="$DONNEES/applications"
HICOLOR="$DONNEES/icons/hicolor"
TAILLES=(16 24 32 48 64 128 256 512)
AUTOSTART="$CONFIG/autostart"
DESKTOP_ID="fr.mimicopy.Mimicopy"

retirer_anciennes() {
  local s="$DONNEES/nautilus/scripts" n
  # Version 1 (scripts bash « copie-verifiee »)
  rm -f -- "$BIN/copie-verifiee" "$EXT/copie_verifiee_nautilus.py"
  for n in "Copie sécurisée vers…" "Déplacement sécurisé vers…" "Copier et vérifier" \
           "Déplacer et vérifier" "Copier vers une clé USB"; do
    rm -f -- "$s/$n"
  done
  # Version 2.0 (« Copie sécurisée »)
  local ancienne="$HOME/.local/lib/copie-securisee"
  pkill -f "$ancienne/cs_icone.py" 2>/dev/null || true
  rm -f -- "$BIN/copie-securisee" "$BIN/copie-securisee-icone" "$BIN/copie-securisee-moteur"
  rm -f -- "$EXT/copie_securisee_nautilus.py" "$APPS/fr.copiesecurisee.CopieSecurisee.desktop"
  rm -f -- "$DONNEES/icons/hicolor/scalable/apps/copie-securisee.svg" "$AUTOSTART/copie-securisee-icone.desktop"
  rm -f -- "$ancienne/cs_app.py" "$ancienne/cs_noyau.py" "$ancienne/cs_icone.py" "$ancienne/copie-securisee-moteur"
  rm -rf -- "$ancienne/__pycache__"
  rmdir -- "$ancienne" 2>/dev/null || true
  # Réglages et historique de la 2.0 : repris sous le nom Mimicopy
  for n in "$CONFIG" "$DONNEES"; do
    if [[ -d "$n/copie-securisee" && ! -e "$n/mimicopy" ]]; then mv -- "$n/copie-securisee" "$n/mimicopy"; fi
  done
}

if [[ "$OPTION" == "--desinstaller" ]]; then
  pkill -f "$LIB/cs_icone.py" 2>/dev/null || true
  rm -f -- "$BIN/mimicopy" "$BIN/mimicopy-icone" "$BIN/mimicopy-moteur"
  rm -f -- "$EXT/mimicopy_nautilus.py" "$APPS/$DESKTOP_ID.desktop"
  for t in "${TAILLES[@]}"; do rm -f -- "$HICOLOR/${t}x${t}/apps/mimicopy.png"; done
  rm -f -- "$AUTOSTART/mimicopy-icone.desktop"
  rm -f -- "$LIB/cs_app.py" "$LIB/cs_noyau.py" "$LIB/cs_icone.py" "$LIB/mimicopy-moteur" "$LIB/mimicopy-logo.png" "$LIB/CHANGELOG.md" "$LIB/versions.md" "$LIB/version" "$LIB/LICENSE"
  rm -rf -- "$LIB/__pycache__"
  rmdir -- "$LIB" 2>/dev/null || true
  retirer_anciennes
  echo "Désinstallé. Réglages ($CONFIG/mimicopy) et historique ($DONNEES/mimicopy) conservés."
  nautilus -q >/dev/null 2>&1 || true
  exit 0
fi

if [[ "$OPTION" == "--sans-dependances" ]]; then
  python3 -c 'import gi; gi.require_version("Gtk", "4.0"); gi.require_version("Adw", "1")' 2>/dev/null \
    || { echo "GTK 4 et libadwaita pour Python sont indispensables :  sudo apt install python3-gi gir1.2-gtk-4.0 libadwaita-1-0 gir1.2-adw-1"; exit 1; }
  paquets_options
  afficher_options_manquantes
else
  verifier_dependances
fi
echo

# --------------------------------------------------------------- version --
# Numéro de cs_noyau.py, suivi du commit quand le dépôt n'est pas exactement une
# version publiée (tag vX.Y.Z). Une archive sans dépôt git n'a que le numéro.
version_a_installer() {
  local v commit
  v="$(sed -n 's/^VERSION = "\([0-9.]*\)"$/\1/p' "$ICI/app/cs_noyau.py")"
  [[ "$v" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || return 1
  if [[ -e "$ICI/.git" ]]; then
    if commit="$(git -C "$ICI" rev-parse --short=7 HEAD 2>/dev/null)"; then
      if ! git -C "$ICI" diff --quiet HEAD -- 2>/dev/null; then
        v="$v+$commit.modifie"
      elif ! git -C "$ICI" tag --points-at HEAD | grep -qxF "v$v"; then
        v="$v+$commit"
      fi
    else
      v="$v+inconnu"
    fi
  fi
  printf '%s' "$v"
}
VERSION="$(version_a_installer)" \
  || { echo "ERREUR : version illisible dans app/cs_noyau.py, installation interrompue." >&2; exit 1; }

# ---------------------------------------------------------------- moteur --
# Le moteur doit avoir le numéro de l'application : un ancien binaire resté dans
# bin/ ne connaît pas toutes ses options.
MOTEUR_ATTENDU="mimicopy-moteur ${VERSION%%+*}"
MOTEUR="$ICI/bin/mimicopy-moteur"
annonce="$("$MOTEUR" --version 2>/dev/null || true)"
if [[ "$annonce" != "$MOTEUR_ATTENDU" ]]; then
  echo "Le moteur fourni est absent, inutilisable ici ou d'une autre version (${annonce:-aucune réponse}) :"
  echo "compilation depuis les sources…"
  # rustup installe cargo ici, souvent sans que le terminal le connaisse.
  CARGO_BIN="${CARGO_HOME:-$HOME/.cargo}/bin"
  if ! command -v cargo >/dev/null 2>&1 && [[ -x "$CARGO_BIN/cargo" ]]; then
    export PATH="$CARGO_BIN:$PATH"
  fi
  if ! command -v cargo >/dev/null 2>&1 && [[ "$OPTION" != "--sans-dependances" ]] \
     && command -v apt-get >/dev/null 2>&1 && { : </dev/tty; } 2>/dev/null; then
    case "$(demander "Rust manque pour compiler le moteur. L'installer (paquet cargo) ? [O/n]" o)" in
      o*|y*) installer_paquets cargo || echo "Rust n'a pas pu être installé."; hash -r ;;
    esac
  fi
  if ! command -v cargo >/dev/null 2>&1; then
    echo "Rust est nécessaire pour cela : https://rustup.rs (puis relancez l'installateur)."
    exit 1
  fi
  (cd "$ICI/moteur" && cargo build --release --locked)
  MOTEUR="$ICI/moteur/target/release/mimicopy-moteur"
  annonce="$("$MOTEUR" --version 2>/dev/null || true)"
  if [[ "$annonce" != "$MOTEUR_ATTENDU" ]]; then
    echo "ERREUR : le moteur compilé annonce « ${annonce:-rien} » au lieu de « $MOTEUR_ATTENDU »." >&2
    exit 1
  fi
fi

# ---------------------------------------------------------- installation --
mkdir -p "$LIB" "$BIN" "$APPS" "$AUTOSTART"
retirer_anciennes
install -m 755 "$MOTEUR" "$LIB/mimicopy-moteur"
install -m 644 "$ICI/app/cs_noyau.py" "$ICI/app/cs_app.py" "$ICI/app/cs_icone.py" "$LIB/"
install -m 644 "$ICI/data/mimicopy-logo.png" "$LIB/mimicopy-logo.png"
install -m 644 "$ICI/CHANGELOG.md" "$LIB/CHANGELOG.md"
rm -f -- "$LIB/versions.md"  # nom du changelog jusqu'à la 2.2
printf '%s\n' "$VERSION" > "$LIB/version"
install -m 644 "$ICI/LICENSE" "$LIB/LICENSE"
for t in "${TAILLES[@]}"; do
  mkdir -p "$HICOLOR/${t}x${t}/apps"
  install -m 644 "$ICI/data/icons/mimicopy-$t.png" "$HICOLOR/${t}x${t}/apps/mimicopy.png"
done
ln -sf "$LIB/mimicopy-moteur" "$BIN/mimicopy-moteur"

printf '#!/bin/sh\nexec python3 "%s/cs_app.py" "$@"\n' "$LIB" > "$BIN/mimicopy"
printf '#!/bin/sh\nexec python3 "%s/cs_icone.py" "$@"\n' "$LIB" > "$BIN/mimicopy-icone"
chmod 755 "$BIN/mimicopy" "$BIN/mimicopy-icone"

cat > "$APPS/$DESKTOP_ID.desktop" <<FIN
[Desktop Entry]
Type=Application
Name=Mimicopy
Comment=Copies et déplacements vérifiés par empreinte, historique
Exec=$BIN/mimicopy --file
Icon=mimicopy
Categories=Utility;FileTools;
StartupNotify=true
Actions=historique;preferences;coller;

[Desktop Action historique]
Name=Historique
Exec=$BIN/mimicopy --historique

[Desktop Action preferences]
Name=Préférences
Exec=$BIN/mimicopy --preferences

[Desktop Action coller]
Name=Coller les éléments copiés
Exec=$BIN/mimicopy --coller
FIN

ICONE_AUTO=1
if [[ -r "$CONFIG/mimicopy/config.json" ]] \
   && grep -q '"icone_au_demarrage": *false' "$CONFIG/mimicopy/config.json"; then
  ICONE_AUTO=0
fi
if (( ICONE_AUTO )); then
  cat > "$AUTOSTART/mimicopy-icone.desktop" <<FIN
[Desktop Entry]
Type=Application
Name=Mimicopy (icône)
Exec=$BIN/mimicopy-icone
Icon=mimicopy
X-GNOME-Autostart-enabled=true
NoDisplay=true
FIN
fi

if compgen -G "/usr/lib/*/nautilus/extensions-*/libnautilus-python.so" >/dev/null \
   || compgen -G "/usr/lib*/nautilus/extensions-*/libnautilus-python.so" >/dev/null; then
  mkdir -p "$EXT"
  install -m 644 "$ICI/app/mimicopy_nautilus.py" "$EXT/"
  MENU="dans le clic droit de Fichiers"
else
  MENU=""
fi

update-desktop-database "$APPS" >/dev/null 2>&1 || true
gtk-update-icon-cache -q "$HICOLOR" >/dev/null 2>&1 || true
nautilus -q >/dev/null 2>&1 || true

# Icône : redémarrée tout de suite (sans attendre la prochaine session)
pkill -f "$LIB/cs_icone.py" 2>/dev/null || true
if (( ICONE_AUTO )) && [[ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]]; then
  nohup "$BIN/mimicopy-icone" >/dev/null 2>&1 &
fi

echo "Mimicopy $VERSION est installée."
if [[ -n "$MENU" ]]; then
  echo "• Clic droit sur des fichiers : « Copie sécurisée vers », « Déplacement sécurisé vers »,"
  echo "  « Vérifier l'intégrité » ; clic droit dans un dossier : « Coller avec Mimicopy »."
else
  echo "• Pour les actions du clic droit : sudo apt install python3-nautilus, puis relancez l'installateur."
fi
echo "• Icône dans la barre du haut : historique, file d'attente, collage, préférences."
if command -v gnome-extensions >/dev/null 2>&1 \
   && ! gnome-extensions list --enabled 2>/dev/null | grep -qi appindicator; then
  echo "  (L'extension GNOME « AppIndicator » est désactivée : activez-la dans l'application Extensions"
  echo "   pour voir l'icône.)"
fi
echo "• Dans le terminal : mimicopy copier --vers DOSSIER fichiers…"
