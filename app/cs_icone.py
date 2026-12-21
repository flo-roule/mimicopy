#!/usr/bin/env python3
"""Mimicopy — icône résidente dans la barre du haut.

Affiche l'avancement de la copie en cours et donne accès à la file
d'attente, à l'historique, au collage et aux préférences. Utilise
AppIndicator (GTK 3), affiché par l'extension « AppIndicator » d'Ubuntu.
"""

import json
import os
import shutil
import subprocess
import sys
import time

import gi

gi.require_version("Gtk", "3.0")
AI = None
for _nom in ("AyatanaAppIndicator3", "AppIndicator3"):
    try:
        gi.require_version(_nom, "0.1")
        import importlib
        AI = getattr(importlib.import_module("gi.repository"), _nom)
        break
    except (ValueError, ImportError, AttributeError):
        continue
from gi.repository import GLib, Gtk  # noqa: E402

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cs_noyau as N  # noqa: E402

PROGRAMME = os.path.expanduser("~/.local/bin/mimicopy")
if not os.access(PROGRAMME, os.X_OK):
    PROGRAMME = shutil.which("mimicopy") or PROGRAMME


def lancer(*args):
    subprocess.Popen([PROGRAMME, *args], start_new_session=True,
                     stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


class Icone:
    def __init__(self):
        if AI is None:
            print("mimicopy-icone : AppIndicator est introuvable "
                  "(paquet gir1.2-ayatanaappindicator3-0.1).", file=sys.stderr)
            sys.exit(1)
        self.ind = AI.Indicator.new("mimicopy", "mimicopy", AI.IndicatorCategory.APPLICATION_STATUS)
        self.ind.set_title("Mimicopy")
        self.ind.set_status(AI.IndicatorStatus.ACTIVE)
        self.cfg_mtime = None
        self.construire()
        GLib.timeout_add_seconds(1, self.maj)

    def item(self, menu, texte, rappel=None, sensible=True):
        it = Gtk.MenuItem(label=texte)
        if rappel:
            it.connect("activate", lambda *_: rappel())
        it.set_sensitive(sensible)
        menu.append(it)
        return it

    def construire(self):
        cfg = N.charger_config()
        m = Gtk.Menu()
        self.it_etat = self.item(m, "Aucune copie en cours", sensible=False)
        self.it_file = self.item(m, "", sensible=False)
        self.it_file.set_visible(False)
        self.item(m, "Afficher les copies en cours", lambda: lancer("--file"))
        m.append(Gtk.SeparatorMenuItem())
        if cfg.get("menu_coller", True):
            self.item(m, "Coller les éléments copiés…", lambda: lancer("--coller"))
            if cfg["favoris"]:
                sous = Gtk.Menu()
                for f in cfg["favoris"]:
                    self.item(sous, os.path.basename(f.rstrip("/")) or f, lambda f=f: lancer("--coller", "--vers", f))
                it = Gtk.MenuItem(label="Coller vers")
                it.set_submenu(sous)
                m.append(it)
            m.append(Gtk.SeparatorMenuItem())
        self.item(m, "Historique", lambda: lancer("--historique"))
        self.item(m, "Préférences", lambda: lancer("--preferences"))
        self.item(m, "Notes de version", lambda: lancer("--notes-version"))
        self.item(m, "À propos de Mimicopy", lambda: lancer("--a-propos"))
        m.append(Gtk.SeparatorMenuItem())
        self.item(m, "Masquer l'icône", Gtk.main_quit)
        m.show_all()
        self.it_file.set_visible(False)
        self.ind.set_menu(m)

    def maj(self):
        # Menu reconstruit si les favoris ou les options ont changé.
        try:
            mt = os.path.getmtime(N.CONFIG)
        except OSError:
            mt = None
        if mt != self.cfg_mtime:
            self.cfg_mtime = mt
            self.construire()
        try:
            with open(N.ETAT, encoding="utf-8") as f:
                e = json.load(f)
        except (OSError, ValueError):
            e = {}
        actif = e.get("en_cours") and time.time() - e.get("maj", 0) < 15
        if actif:
            c = e["en_cours"]
            pause = " (en pause)" if c.get("pause") else ""
            self.it_etat.set_label(f"{c['titre']} — {c['pct']} %{pause}")
            self.ind.set_label(f"{c['pct']} %", "100 %")
        else:
            self.it_etat.set_label("Aucune copie en cours")
            self.ind.set_label("", "")
        n = e.get("attente", 0) if actif else 0
        self.it_file.set_visible(bool(n))
        self.it_file.set_label(f"{n} opération(s) en attente")
        return True


def main():
    # Lot 3.1 : reprise des réglages 2.0 au démarrage, plus à l'import de
    # cs_noyau (effet de bord sur le vrai HOME, signalé par les revues).
    N.migrer()
    Icone()
    Gtk.main()


if __name__ == "__main__":
    main()
