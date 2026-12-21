# Extension Nautilus de Mimicopy : actions dans le menu du clic droit.
# Nécessite le paquet python3-nautilus. Installée par installer.sh.

import json
import os
import subprocess
import sys
from urllib.parse import unquote, urlparse

from gi.repository import GObject, Nautilus

PROGRAMME = os.path.expanduser("~/.local/bin/mimicopy")
CONFIG = os.path.join(os.environ.get("XDG_CONFIG_HOME") or os.path.expanduser("~/.config"),
                      "mimicopy", "config.json")


def dossier_lib():
    """Dossier où installer.sh installe cs_noyau.py, déduit de PROGRAMME.

    installer.sh pose le lanceur dans ~/.local/bin (BIN) et le noyau dans
    ~/.local/lib/mimicopy (LIB), sans tenir compte de XDG_DATA_HOME : le
    dossier lib est donc « lib/mimicopy » sous la racine de PROGRAMME. Le
    déduire de PROGRAMME plutôt que le recoder garde l'extension cohérente
    avec l'installateur si l'un de ces chemins change.
    """
    return os.path.join(os.path.dirname(os.path.dirname(PROGRAMME)), "lib", "mimicopy")


# Lot 8 — source unique de vérité pour la configuration : l'extension importe
# cs_noyau (installé dans le dossier lib) et réutilise charger_config(), comme
# l'app et l'icône. cs_noyau n'importe pas GTK et n'a aucun effet de bord à
# l'import (lot 3.1 : migrer() n'est appelée qu'au démarrage de l'app et de
# l'icône, jamais à l'import). _NOYAU : None = pas encore tenté, False = absent
# ou en échec (l'échec est mis en cache : installer.sh relance Nautilus après
# une installation, et cela évite de retenter un import voué à l'échec à chaque
# clic droit), module sinon.
_NOYAU = None


def noyau():
    """Importe cs_noyau depuis le dossier lib, une seule fois.

    Repli obligatoire : Nautilus ne doit jamais crasher — si le noyau est
    absent (app non installée) ou si l'import échoue, renvoie None et les
    menus se dégradent (lecture brute, cf. config()).
    """
    global _NOYAU
    if _NOYAU is None:
        lib = dossier_lib()
        sys.path.insert(0, lib)
        try:
            import cs_noyau
            _NOYAU = cs_noyau
        except Exception as e:
            # Nautilus ne doit jamais crasher, mais l'échec doit rester
            # diagnosable (revue lot 8) : sans trace, un cs_noyau cassé
            # laisserait les menus en mode non validé sans aucun indice.
            print(f"mimicopy (Nautilus) : import de cs_noyau impossible : {e!r}",
                  file=sys.stderr)
            _NOYAU = False
        finally:
            sys.path.remove(lib)
    return _NOYAU or None


def _config_brute():
    """Repli quand cs_noyau est introuvable : lecture brute de config.json,
    sans validation (comportement dégradé d'avant le lot 8)."""
    try:
        with open(CONFIG, encoding="utf-8") as f:
            c = json.load(f)
        return c if isinstance(c, dict) else {}
    except (OSError, ValueError):
        return {}


def config():
    """Configuration validée par cs_noyau.charger_config (lot 8) : mêmes
    favoris filtrés et interrupteurs stricts que l'app. Repli sur la lecture
    brute si le noyau est absent ou défaillant — Nautilus ne doit jamais
    crasher. Relue à chaque construction de menu, comme avant."""
    n = noyau()
    if n:
        try:
            return n.charger_config()
        except Exception:
            n = None  # noyau défaillant : repli sur la lecture brute
    return _config_brute()


def specs_fichiers(cfg, ps, executable, dossier):
    """Logique du menu clic droit sur des fichiers (lot 8), en fonction pure :
    testable sans Nautilus. Renvoie une liste de specs, chacune étant
      (« vers », nom, texte, aide, mode, extra, favoris) : action « … vers »
      avec sous-menu des favoris ;
      (« item », nom, texte, aide, args) : action simple.
    Liste vide si rien ne doit s'afficher (sélection sans chemin local ou
    programme non exécutable). « dossier » vaut True pour une sélection
    unique qui est un dossier (action miroir)."""
    if not ps or not executable:
        return []
    # En repli (config brute) les favoris ne sont pas validés : on filtre au
    # moins les non-chaînes. Avec cs_noyau, charger_config() a déjà filtré
    # (chaînes non vides, chemins absolus).
    fav = [f for f in cfg.get("favoris", []) if isinstance(f, str)]
    specs = [
        ("vers", "copier", "Copie sécurisée vers",
         "Copie avec vérification par empreinte", "copier", (), fav),
        ("vers", "deplacer", "Déplacement sécurisé vers",
         "L'original n'est supprimé qu'après vérification de la copie", "deplacer", (), fav),
    ]
    if dossier:
        specs.append(("vers", "miroir", "Synchroniser en miroir vers",
                      "Copie, puis propose de supprimer de la destination ce qui n'existe plus ici",
                      "copier", ("--miroir",), fav))
    if cfg.get("menu_verifier", True):
        specs.append(("item", "verifier", "Vérifier l'intégrité",
                      "Recalcule les empreintes enregistrées lors de la copie",
                      ("verifier", "--", *ps)))
    return specs


def lancer(*args):
    env = dict(os.environ)
    env.pop("NAUTILUS_SCRIPT_SELECTED_FILE_PATHS", None)
    subprocess.Popen([PROGRAMME, *args], env=env, start_new_session=True,
                     stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def chemin(f):
    # Les partages (smb://, sftp://, mtp://…) ont aussi un chemin local GVFS.
    loc = f.get_location()
    return loc.get_path() if loc else None


def chemins(fichiers):
    r = [chemin(f) for f in fichiers]
    return r if r and all(r) else None


class Mimicopy(GObject.GObject, Nautilus.MenuProvider):

    def _item(self, nom, texte, aide, *args):
        it = Nautilus.MenuItem(name=f"Mimicopy::{nom}", label=texte, tip=aide)
        if args:
            it.connect("activate", lambda *_: lancer(*args))
        return it

    def _vers(self, nom, texte, aide, mode, ps, favoris, extra=()):
        """Une action « … vers » : sous-menu des favoris s'il y en a."""
        if not favoris:
            return self._item(nom, texte + "…", aide, mode, *extra, "--", *ps)
        parent = self._item(nom, texte, aide)
        sous = Nautilus.Menu()
        parent.set_submenu(sous)
        for i, fav in enumerate(favoris):
            sous.append_item(self._item(f"{nom}::fav{i}", os.path.basename(fav.rstrip("/")) or fav, fav,
                                        mode, "--vers", fav, *extra, "--", *ps))
        sous.append_item(self._item(f"{nom}::choisir", "Choisir un dossier…", "", mode, *extra, "--", *ps))
        return parent

    def _rendre(self, spec, ps):
        """Traduit une spec de specs_fichiers() en MenuItem Nautilus."""
        if spec[0] == "vers":
            _, nom, texte, aide, mode, extra, fav = spec
            return self._vers(nom, texte, aide, mode, ps, fav, extra=extra)
        _, nom, texte, aide, args = spec
        return self._item(nom, texte, aide, *args)

    # Nautilus 43+ : get_file_items(files) ; avant : get_file_items(window, files)
    def get_file_items(self, *args):
        ps = chemins(args[-1])
        executable = os.access(PROGRAMME, os.X_OK)
        if not ps or not executable:
            return []
        dossier = len(ps) == 1 and os.path.isdir(ps[0])
        specs = specs_fichiers(config(), ps, executable, dossier)
        return [self._rendre(spec, ps) for spec in specs]

    def get_background_items(self, *args):
        dossier = chemin(args[-1]) if args else None
        if not dossier or not config().get("menu_coller", True) or not os.access(PROGRAMME, os.X_OK):
            return []
        it = Nautilus.MenuItem(name="Mimicopy::coller", label="Coller avec Mimicopy",
                               tip="Colle ce que vous avez copié (Ctrl+C) ou coupé (Ctrl+X), avec vérification")
        it.connect("activate", lambda *_: self._coller(dossier))
        return [it]

    def _coller(self, dossier):
        """Lit le presse-papiers dans Fichiers (fenêtre active) ; sinon, la
        fenêtre « Coller » de l'application s'en charge."""
        try:
            from gi.repository import Gdk, Gio, GLib
            cb = Gdk.Display.get_default().get_clipboard()
            mimes = [m for m in ("x-special/gnome-copied-files", "text/uri-list")
                     if cb.get_formats().contain_mime_type(m)]
            if not mimes:
                raise RuntimeError

            def lu(c, res):
                try:
                    flux, _m = c.read_finish(res)
                    sortie = Gio.MemoryOutputStream.new_resizable()
                    sortie.splice(flux, Gio.OutputStreamSpliceFlags.CLOSE_SOURCE | Gio.OutputStreamSpliceFlags.CLOSE_TARGET,
                                  None)
                    texte = sortie.steal_as_bytes().get_data().decode("utf-8", "replace")
                    self._lancer_collage(texte, dossier)
                except Exception:
                    lancer("--coller", "--vers", dossier)

            cb.read_async(mimes[:1], GLib.PRIORITY_DEFAULT, None, lu)
        except Exception:
            lancer("--coller", "--vers", dossier)

    @staticmethod
    def _lancer_collage(texte, dossier):
        lignes = [l.strip() for l in texte.replace("\r", "").split("\n") if l.strip()]
        mode = "copier"
        if lignes and lignes[0] in ("copy", "cut"):
            mode = "deplacer" if lignes.pop(0) == "cut" else "copier"
        ps = [unquote(urlparse(l).path) for l in lignes if l.startswith("file://")]
        if ps:
            lancer(mode, "--vers", dossier, "--", *ps)
        else:
            lancer("--coller", "--vers", dossier)
