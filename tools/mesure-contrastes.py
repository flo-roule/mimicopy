#!/usr/bin/env python3
"""Mesure reproductible du contraste de la pastille « Version installée »
(.cs-pastille) — lot R1, révision suite à la revue à froid (bloquant
contraste : l'ancien couple texte @accent_color / fond teinté mesurait
3,93:1 en clair et 3,30:1 en sombre sur les couleurs réellement résolues,
sous le seuil WCAG AA de 4,5:1).

Méthode (celle de la revue — validée en reproduisant ses mesures de
l'ANCIEN CSS à l'identique : 3,93:1 clair / 3,30:1 sombre) :
  1. RÉSOLUTION : les couleurs nommées sont lues par lookup_color sur le
     style context réel d'un widget réalisé (fenêtre .card contenant un
     label .cs-pastille, comme dans FenetreNotesVersion) — aucune valeur
     en dur, on mesure ce que le thème résout vraiment ;
  2. COMPOSITION ALPHA : fond de carte (@card_bg_color, translucide en
     sombre) composé sur le fond de fenêtre (@window_bg_color), fond
     teinté de la pastille composé sur la carte, texte composé sur le
     fond teinté. Les déclarations (couleur de fond, alpha, couleur de
     texte, liseré) sont LUES dans le bloc .cs-pastille de la CSS de
     cs_app.py : le modèle de calcul ne peut pas dériver silencieusement
     par rapport à la CSS réelle ;
  3. WCAG : luminosité relative puis ratio (L1+0,05)/(L2+0,05).

Matrice : 2 schemes (clair / sombre forcés via Adw.StyleManager) ×
accents (orange, bleu, vert, rouge — variantes Yaru correspondantes).

Accents : pour chaque accent, le script écrit gtk-theme et accent-color
puis mesure dans un processus fils (un processus par accent : le thème
est rechargé à l'initialisation de GTK, pas à chaud). CORRESPONDANCE
variantes Yaru : orange → Yaru, bleu → Yaru-blue, vert → Yaru-sage,
rouge → Yaru-red. Sous Yaru, c'est libadwaita qui DÉRIVE toute la
palette accent (fond, texte clair/sombre) depuis l'accent_color défini
par le thème — mesurer la variante Yaru mesure donc la palette qu'un
utilisateur ayant choisi cet accent obtient réellement.

SÉCURITÉ : ces écritures gsettings cibleraient le dconf de
l'utilisateur si le script tournait dans son environnement réel. Le
script REFUSE de tourner sans MIMICOPY_MESURE_BAC_A_SABLE=1 et sans
XDG_CONFIG_HOME explicite différent de ~/.config. À lancer dans un bac
à sable (HOME/XDG_* jetables), sur un display (réel, Xvfb…) :

  B=/dev/shm/mimicopy-mesure
  env -i HOME=$B/home XDG_CONFIG_HOME=$B/config XDG_DATA_HOME=$B/data \
    XDG_RUNTIME_DIR=$B/runtime XDG_CACHE_HOME=$B/cache \
    DISPLAY=:0 XAUTHORITY=$XAUTH LANG=fr_FR.UTF-8 \
    PATH=/usr/local/bin:/usr/bin:/bin GDK_BACKEND=x11 \
    MIMICOPY_MESURE_BAC_A_SABLE=1 \
    dbus-run-session -- python3 tools/mesure-contrastes.py

Note de fidélité (découverte en révision du lot R1) : sur Ubuntu, la
surcharge gtk-theme='Yaru' est CONDITIONNELLE à XDG_CURRENT_DESKTOP
(section [org.gnome.desktop.interface:ubuntu] de
10_ubuntu-settings.gschema.override). Un env -i sans cette variable
résout gtk-theme='Adwaita' et mesure des couleurs qui ne sont PAS celles
de la session utilisateur. Ce script pose gtk-theme explicitement dans
le dconf du bac à sable (valeur utilisateur, prioritaire sur toute
surcharge) : la mesure ne dépend plus de XDG_CURRENT_DESKTOP. Passer
quand même XDG_CURRENT_DESKTOP=ubuntu:GNOME reproduit à l'identique
l'environnement de session.

Sortie : tableau scheme × accent (ratio texte/fond, ratio liseré/fond à
titre informatif) ; code de sortie 1 si un ratio texte < 4,5:1 (AA).
"""

import json
import os
import re
import subprocess
import sys

SEUIL_AA = 4.5

# (nom affiché, gtk-theme Yaru à poser, accent-color à poser)
ACCENTS = [
    ("orange", "Yaru", "orange"),
    ("bleu", "Yaru-blue", "blue"),
    ("vert", "Yaru-sage", "green"),
    ("rouge", "Yaru-red", "red"),
]


def chemin_cs_app():
    if os.environ.get("CS_APP"):
        return os.environ["CS_APP"]
    return os.path.join(os.path.dirname(os.path.abspath(__file__)),
                        "..", "app", "cs_app.py")


def extraire_css(source):
    """Extrait le littéral CSS = \"\"\"...\"\"\" de cs_app.py."""
    m = re.search(r'CSS\s*=\s*"""(.*?)"""', source, re.S)
    if not m:
        raise RuntimeError("bloc CSS introuvable dans cs_app.py")
    return m.group(1)


def analyser_pastille(css):
    """Lit les déclarations du bloc .cs-pastille : couleur/alpha de fond,
    couleur de texte, couleur de liseré (optionnel)."""
    m = re.search(r"\.cs-pastille\s*\{(.*?)\}", css, re.S)
    if not m:
        raise RuntimeError("bloc .cs-pastille introuvable dans la CSS")
    bloc = m.group(1)
    modele = {}
    m = re.search(r"background-color:\s*alpha\(@([\w_]+),\s*([0-9.]+)\)", bloc)
    if m:
        modele["fond_couleur"] = m.group(1)
        modele["fond_alpha"] = float(m.group(2))
    else:
        m = re.search(r"background-color:\s*@([\w_]+)", bloc)
        if not m:
            raise RuntimeError("background-color de .cs-pastille illisible")
        modele["fond_couleur"] = m.group(1)
        modele["fond_alpha"] = 1.0
    m = re.search(r"^\s*color:\s*@([\w_]+)", bloc, re.M)
    if not m:
        raise RuntimeError("color de .cs-pastille illisible")
    modele["texte_couleur"] = m.group(1)
    m = re.search(r"border:[^;]*@([\w_]+)", bloc)
    modele["lisere_couleur"] = m.group(1) if m else None
    return modele


# ----------------------------------------------------------- calcul WCAG --

def luminosite(c):
    def f(v):
        v = v / 255
        return v / 12.92 if v <= 0.03928 else ((v + 0.055) / 1.055) ** 2.4
    r, g, b = c
    return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)


def ratio_contraste(c1, c2):
    l1, l2 = luminosite(c1), luminosite(c2)
    if l1 < l2:
        l1, l2 = l2, l1
    return (l1 + 0.05) / (l2 + 0.05)


def composer(fg, bg):
    """fg (r, g, b, a) sur bg (r, g, b) -> (r, g, b) arrondi."""
    a = fg[3]
    return tuple(round(fg[i] * a + bg[i] * (1 - a)) for i in range(3))


def analyser_rgba(s):
    """'rgb(237,91,0)' / 'rgba(0,0,6,0.8)' -> (r, g, b, a)."""
    m = re.match(r"rgba?\(([^)]+)\)", s.strip())
    if not m:
        raise RuntimeError(f"couleur CSS illisible : {s!r}")
    vals = [float(x) for x in m.group(1).split(",")]
    if len(vals) == 3:
        vals.append(1.0)
    return (vals[0], vals[1], vals[2], vals[3])


def mesurer_depuis_couleurs(couleurs, modele):
    """couleurs : {nom: 'rgb(...)'/'rgba(...)'} résolu par le fils.
    Applique le modèle de composition lu dans la CSS et retourne les
    ratios (texte, liseré)."""
    resolu = {nom: analyser_rgba(s) for nom, s in couleurs.items()}
    win_bg = resolu["window_bg_color"]
    card_bg = resolu["card_bg_color"]
    fond_carte = composer(card_bg, win_bg[:3]) if card_bg[3] < 1 else card_bg[:3]
    fond_rgba = resolu[modele["fond_couleur"]]
    fond = composer((fond_rgba[0], fond_rgba[1], fond_rgba[2],
                     modele["fond_alpha"]), fond_carte)
    texte_rgba = resolu[modele["texte_couleur"]]
    texte = composer(texte_rgba, fond) if texte_rgba[3] < 1 else texte_rgba[:3]
    ratios = {"texte": ratio_contraste(texte, fond), "fond": fond, "texte_rgb": texte}
    if modele["lisere_couleur"]:
        lisere = resolu[modele["lisere_couleur"]]
        lisere_rgb = composer(lisere, fond) if lisere[3] < 1 else lisere[:3]
        ratios["lisere"] = ratio_contraste(lisere_rgb, fond)
    return ratios


# ------------------------------------------------------------- processus --

def mode_parent():
    if os.environ.get("MIMICOPY_MESURE_BAC_A_SABLE") != "1":
        sys.exit("REFUS : ce script écrit gtk-theme/accent-color dans le dconf "
                 "de l'environnement. Ne le lancer que dans un bac à sable "
                 "(HOME/XDG_* jetables) avec MIMICOPY_MESURE_BAC_A_SABLE=1.")
    config = os.environ.get("XDG_CONFIG_HOME", "")
    if not config or os.path.realpath(config) == os.path.realpath(
            os.path.expanduser("~/.config")):
        sys.exit("REFUS : XDG_CONFIG_HOME doit pointer vers un dossier jetable "
                 "différent de ~/.config.")

    with open(chemin_cs_app(), encoding="utf-8") as f:
        modele = analyser_pastille(extraire_css(f.read()))
    print(f"Modèle lu dans la CSS de {chemin_cs_app()} : {modele}")

    import gi
    gi.require_version("Gio", "2.0")
    from gi.repository import Gio
    settings = Gio.Settings.new("org.gnome.desktop.interface")

    resultats = []
    echec = False
    for nom, theme, accent in ACCENTS:
        settings.set_string("gtk-theme", theme)
        settings.set_string("accent-color", accent)
        Gio.Settings.sync()
        lu = settings.get_string("gtk-theme")
        if lu != theme:
            sys.exit(f"ERREUR : gtk-theme relu = {lu!r}, attendu {theme!r} "
                     "(dconf du bac à sable inaccessible ?)")
        proc = subprocess.run(
            [sys.executable, os.path.abspath(__file__), "--sonde"],
            capture_output=True, text=True, timeout=120, env=os.environ.copy())
        ligne = [l for l in proc.stdout.splitlines() if l.startswith("{")]
        if proc.returncode != 0 or not ligne:
            print(f"== {nom} ({theme}) : ÉCHEC du processus fils "
                  f"(rc={proc.returncode})\n{proc.stdout}\n{proc.stderr}")
            echec = True
            continue
        donnees = json.loads(ligne[-1])
        for scheme in ("clair", "sombre"):
            ratios = mesurer_depuis_couleurs(donnees[scheme], modele)
            ok = ratios["texte"] >= SEUIL_AA
            echec = echec or not ok
            resultats.append((nom, theme, scheme, ratios, ok,
                              donnees[scheme]))
    print()
    entetes = f"{'accent':<8} {'thème':<12} {'scheme':<8} {'texte/fond':>11} {'liseré/fond':>12}  verdict"
    print(entetes)
    for nom, theme, scheme, ratios, ok, couleurs in resultats:
        lisere = f"{ratios['lisere']:.2f}:1" if "lisere" in ratios else "—"
        print(f"{nom:<8} {theme:<12} {scheme:<8} {ratios['texte']:>10.2f}:1 "
              f"{lisere:>12}  {'OK AA' if ok else 'SOUS SEUIL AA'}")
        print(f"         couleurs résolues : {couleurs}")
        print(f"         texte composé {ratios['texte_rgb']} sur fond "
              f"{ratios['fond']}")
    if echec:
        print(f"\nÉCHEC : au moins un ratio texte < {SEUIL_AA}:1 (WCAG AA).")
        return 1
    print(f"\nOK : tous les ratios texte ≥ {SEUIL_AA}:1 (WCAG AA).")
    return 0


def mode_fils():
    """Résout les couleurs nommées réelles pour les deux schemes et les
    imprime en JSON (une ligne) — aucune mathématique ici."""
    import gi
    gi.require_version("Gtk", "4.0")
    gi.require_version("Adw", "1")
    from gi.repository import Adw, Gdk, GLib, Gtk

    with open(chemin_cs_app(), encoding="utf-8") as f:
        css = extraire_css(f.read())

    NOMS = ["accent_bg_color", "accent_color", "card_bg_color",
            "card_fg_color", "window_bg_color", "window_fg_color"]

    class Sonde(Adw.Application):
        def __init__(self):
            super().__init__(application_id="fr.mimicopy.MesureContraste")
            self.resultats = {}

        def do_activate(self):
            p = Gtk.CssProvider()
            p.load_from_string(css)
            Gtk.StyleContext.add_provider_for_display(
                Gdk.Display.get_default(), p,
                Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
            self.win = Gtk.ApplicationWindow(application=self)
            self.win.set_default_size(220, 120)
            carte = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
            carte.add_css_class("card")
            self.pastille = Gtk.Label(label="Version installée")
            self.pastille.add_css_class("cs-pastille")
            carte.append(self.pastille)
            self.win.set_child(carte)
            self.win.present()
            GLib.timeout_add(700, self._scheme,
                             Adw.ColorScheme.FORCE_LIGHT, "clair")

        def _scheme(self, scheme, nom):
            Adw.StyleManager.get_default().set_color_scheme(scheme)
            GLib.timeout_add(500, self._mesurer, nom)
            return False

        def _mesurer(self, nom):
            ctx = self.pastille.get_style_context()
            colours = {}
            for n in NOMS:
                ok, c = ctx.lookup_color(n)
                colours[n] = c.to_string() if ok else None
            self.resultats[nom] = colours
            if nom == "clair":
                GLib.timeout_add(50, self._scheme,
                                 Adw.ColorScheme.FORCE_DARK, "sombre")
            else:
                GLib.timeout_add(50, self._fin)
            return False

        def _fin(self):
            print(json.dumps(self.resultats))
            self.quit()
            return False

    Sonde().run([])


if __name__ == "__main__":
    if "--sonde" in sys.argv:
        mode_fils()
    else:
        sys.exit(mode_parent())
