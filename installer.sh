#!/usr/bin/env bash
# Installe Mimicopy 2.1 dans votre compte :
#   - le moteur de copie (Rust) et l'application (Python, GTK 4) ;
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

verifier_dependances() {
  local requis=() requis_txt=() options=() options_txt=() p
  if ! command -v apt-get >/dev/null 2>&1 || ! command -v dpkg-query >/dev/null 2>&1; then
    echo "Système sans apt : installez vous-même python3-gi, GTK 4 (introspection), AppIndicator et nautilus-python."
    return 0
  fi
  for p in python3-gi gir1.2-gtk-4.0; do
    paquet_installe "$p" || { requis+=("$p"); requis_txt+=("fenêtres de l'application (GTK 4)"); }
  done
  paquet_installe gir1.2-gtk-3.0 \
    || { options+=(gir1.2-gtk-3.0); options_txt+=("icône de la barre du haut"); }
  paquet_installe gir1.2-ayatanaappindicator3-0.1 \
    || { options+=(gir1.2-ayatanaappindicator3-0.1); options_txt+=("icône de la barre du haut"); }
  paquet_installe gnome-shell-extension-appindicator \
    || { options+=(gnome-shell-extension-appindicator); options_txt+=("affichage des icônes dans la barre du haut"); }
  paquet_installe python3-nautilus \
    || { options+=(python3-nautilus); options_txt+=("actions dans le clic droit de Fichiers"); }
  paquet_installe gvfs-fuse \
    || { options+=(gvfs-fuse); options_txt+=("partages réseau, Freebox, téléphones (MTP) ouverts dans Fichiers"); }

  if (( ${#requis[@]} + ${#options[@]} == 0 )); then
    echo "Toutes les dépendances sont déjà installées."
    return 0
  fi
  echo "Paquets manquants :"
  local i
  if (( ${#requis[@]} )); then
    echo "  Indispensables :"
    for i in "${!requis[@]}"; do printf '    %-36s %s\n' "${requis[$i]}" "${requis_txt[$i]}"; done
  fi
  if (( ${#options[@]} )); then
    echo "  Recommandés :"
    for i in "${!options[@]}"; do printf '    %-36s %s\n' "${options[$i]}" "${options_txt[$i]}"; done
  fi
  echo
  if ! { : </dev/tty; } 2>/dev/null; then
    echo "Pas de terminal pour vous demander votre accord. Pour les installer :"
    echo "  sudo apt install ${requis[*]} ${options[*]}"
    (( ${#requis[@]} == 0 )) || exit 1
    return 0
  fi
  [[ -n "$SUDO" ]] && echo "L'installation passe par sudo : votre mot de passe vous sera demandé."
  local choix liste=()
  if (( ${#requis[@]} && ${#options[@]} )); then
    choix="$(demander "Installer [t]out, seulement les [i]ndispensables, ou [r]ien ? [T/i/r]" t)"
    case "$choix" in
      t*) liste=("${requis[@]}" "${options[@]}") ;;
      i*) liste=("${requis[@]}") ;;
    esac
  else
    choix="$(demander "Installer ces paquets ? [O/n]" o)"
    case "$choix" in o*|y*) liste=("${requis[@]}" "${options[@]}") ;; esac
  fi
  if (( ${#liste[@]} )); then
    installer_paquets "${liste[@]}" || echo "Les paquets n'ont pas pu être installés."
  fi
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
  rm -f -- "$LIB/cs_app.py" "$LIB/cs_noyau.py" "$LIB/cs_icone.py" "$LIB/mimicopy-moteur" "$LIB/mimicopy-logo.png"
  rm -rf -- "$LIB/__pycache__"
  rmdir -- "$LIB" 2>/dev/null || true
  retirer_anciennes
  echo "Désinstallé. Réglages ($CONFIG/mimicopy) et historique ($DONNEES/mimicopy) conservés."
  nautilus -q >/dev/null 2>&1 || true
  exit 0
fi

if [[ "$OPTION" == "--sans-dependances" ]]; then
  python3 -c 'import gi; gi.require_version("Gtk", "4.0")' 2>/dev/null \
    || { echo "GTK 4 pour Python est indispensable :  sudo apt install python3-gi gir1.2-gtk-4.0"; exit 1; }
else
  verifier_dependances
fi
echo

# ---------------------------------------------------------------- moteur --
MOTEUR="$ICI/bin/mimicopy-moteur"
if ! "$MOTEUR" --version >/dev/null 2>&1; then
  echo "Le moteur fourni ne fonctionne pas sur ce système : compilation depuis les sources…"
  if ! command -v cargo >/dev/null 2>&1; then
    echo "Rust est nécessaire pour cela : https://rustup.rs (puis relancez l'installateur)."
    exit 1
  fi
  (cd "$ICI/moteur" && cargo build --release)
  MOTEUR="$ICI/moteur/target/release/mimicopy-moteur"
fi

# ---------------------------------------------------------- installation --
mkdir -p "$LIB" "$BIN" "$APPS" "$AUTOSTART"
retirer_anciennes
install -m 755 "$MOTEUR" "$LIB/mimicopy-moteur"
install -m 644 "$ICI/app/cs_noyau.py" "$ICI/app/cs_app.py" "$ICI/app/cs_icone.py" "$LIB/"
install -m 644 "$ICI/data/mimicopy-logo.png" "$LIB/mimicopy-logo.png"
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

echo "Mimicopy 2.1 est installée."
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
