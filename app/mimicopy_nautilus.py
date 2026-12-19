# Extension Nautilus de Mimicopy : actions dans le menu du clic droit.
# Nécessite le paquet python3-nautilus. Installée par installer.sh.

import json
import os
import subprocess
from urllib.parse import unquote, urlparse

from gi.repository import GObject, Nautilus

PROGRAMME = os.path.expanduser("~/.local/bin/mimicopy")
CONFIG = os.path.join(os.environ.get("XDG_CONFIG_HOME") or os.path.expanduser("~/.config"),
                      "mimicopy", "config.json")


def config():
    try:
        with open(CONFIG, encoding="utf-8") as f:
            c = json.load(f)
        return c if isinstance(c, dict) else {}
    except (OSError, ValueError):
        return {}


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

    # Nautilus 43+ : get_file_items(files) ; avant : get_file_items(window, files)
    def get_file_items(self, *args):
        ps = chemins(args[-1])
        if not ps or not os.access(PROGRAMME, os.X_OK):
            return []
        cfg = config()
        fav = [f for f in cfg.get("favoris", []) if isinstance(f, str)]
        items = [
            self._vers("copier", "Copie sécurisée vers", "Copie avec vérification par empreinte", "copier", ps, fav),
            self._vers("deplacer", "Déplacement sécurisé vers",
                       "L'original n'est supprimé qu'après vérification de la copie", "deplacer", ps, fav),
        ]
        if len(ps) == 1 and os.path.isdir(ps[0]):
            items.append(self._vers("miroir", "Synchroniser en miroir vers",
                                    "Copie, puis propose de supprimer de la destination ce qui n'existe plus ici",
                                    "copier", ps, fav, extra=("--miroir",)))
        if cfg.get("menu_verifier", True):
            items.append(self._item("verifier", "Vérifier l'intégrité",
                                    "Recalcule les empreintes enregistrées lors de la copie", "verifier", "--", *ps))
        return items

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
