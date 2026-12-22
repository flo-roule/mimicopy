#!/usr/bin/env python3
"""Mesure reproductible du contraste des classes sémantiques
.cs-erreur / .cs-ok / .cs-attente dans les contextes où le lot R3 les
réutilise. DEPUIS l'arbitrage utilisateur (contre-revue R3), ces classes
utilisent les couleurs NOMMÉES natives Adwaita (@error_color /
@success_color / @warning_color) au lieu des couleurs en dur
#c01c28 / #26a269 / #c64600 ; l'outil vérifie que la couleur résolue
correspond bien au nom déclaré et mesure le contraste AVANT/APRÈS (les
ratios « avant » sont journalisés dans docs/plan-refonte-ui.md) :

  - « carte »   : fond de carte (.card) — grille de statistiques de
                  FenetrePrincipale (erreurs, attente, verrou) ;
  - « liste »   : fond de rangée de liste encadrée (boxed-list) — « Fichiers
                  traités » de FenetrePrincipale, liste de FenetreHistorique ;
  - « fenetre » : fond de fenêtre — cellules du ColumnView de
                  FenetreHistorique.

Méthode (extend celle de tools/mesure-contrastes.py, validée en revue R1) :
  1. RÉSOLUTION : la couleur de texte lue sur le widget réalisé
     (label.get_color()) est vérifiée identique à la couleur déclarée
     dans la CSS de cs_app.py — pour une couleur NOMMÉE, identique au
     lookup_color(nom) du style context réel ; on mesure ce que le
     thème résout vraiment. ATTENTION : les couleurs nommées de
     libadwaita 1.9 sont définies en syntaxe relative oklab
     (oklab(from @…_bg_color min/max(l, …) a b)) et se résolvent HORS
     GAMME sRGB (composantes négatives ou > 1 lues par get_color()) ;
     le renderer clampe à l'écriture — le premier plan est donc mesuré
     sur les PIXELS RENDUS (cœur des glyphes, pixel le plus éloigné du
     fond dans les limites de l'étiquette), avec recoupement par le
     get_color() clamper ;
  2. FOND RÉEL : la fenêtre contenant les trois contextes est RENDUE en
     texture (Gsk.Renderer.render_texture) puis sauvée en PNG ; le fond de
     chaque étiquette est le pixels le plus fréquent dans les limites de son
     conteneur, en excluant les limites de l'étiquette elle-même (texte et
     anticrénelage exclus) et les pixels translucides (coins arrondis) —
     aucun modèle de composition supposé, c'est le rendu réel qui est mesuré ;
  3. WCAG : luminosité relative puis ratio (L1+0,05)/(L2+0,05).

Matrice : 2 schemes (clair / sombre forcés via Adw.StyleManager) x accents
Yaru (orange, bleu, vert, rouge — variantes correspondantes), un processus
fils par accent (le thème se recharge à l'initialisation de GTK).

SÉCURITÉ : comme tools/mesure-contrastes.py, le script REFUSE de tourner
sans MIMICOPY_MESURE_BAC_A_SABLE=1 et sans XDG_CONFIG_HOME explicite
différent de ~/.config (il écrit gtk-theme/accent-color dans le dconf).
Il nécessite un display : sous session suspendue, utiliser le backend
broadway headless (gtk4-broadwayd) dans le bac à sable :

  B=/dev/shm/mimicopy-mesure-r3
  mkdir -p $B/{home,config,data,runtime,cache} && chmod 700 $B/runtime
  XDG_RUNTIME_DIR=$B/runtime HOME=$B gtk4-broadwayd :59 &
  env -i HOME=$B/home XDG_CONFIG_HOME=$B/config XDG_DATA_HOME=$B/data \
    XDG_RUNTIME_DIR=$B/runtime XDG_CACHE_HOME=$B/cache \
    GDK_BACKEND=broadway BROADWAY_DISPLAY=:59 \
    PATH=/usr/local/bin:/usr/bin:/bin LANG=fr_FR.UTF-8 \
    MIMICOPY_MESURE_BAC_A_SABLE=1 \
    dbus-run-session -- python3 tools/mesure-contrastes-r3.py

Sortie : table accent x scheme x contexte x classe (ratio texte/fond) ;
code de sortie 1 si un ratio < 4,5:1 (WCAG AA). Depuis l'arbitrage
utilisateur, les classes utilisent les couleurs nommées natives : le
résultat fait foi pour la validation de l'arbitrage (ratios « avant »
journalisés dans docs/plan-refonte-ui.md).
"""

import json
import os
import re
import struct
import subprocess
import sys
import tempfile
import zlib

SEUIL_AA = 4.5
CLASSES = ("cs-erreur", "cs-ok", "cs-attente")
CONTEXTES = ("carte", "liste", "fenetre")

# (nom affiché, gtk-theme Yaru à poser, accent-color à poser) — mêmes
# correspondances que tools/mesure-contrastes.py.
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
    m = re.search(r'CSS\s*=\s*"""(.*?)"""', source, re.S)
    if not m:
        raise RuntimeError("bloc CSS introuvable dans cs_app.py")
    return m.group(1)


def couleurs_declarees(css):
    """{classe: ("nom", nom) ou ("hex", (r, g, b))} lu dans les blocs
    .cs-* de la CSS (hors commentaires). Depuis l'arbitrage contre-revue
    R3, les classes sémantiques déclarent des couleurs NOMMÉES
    (@error_color / @success_color / @warning_color)."""
    css = re.sub(r"/\*.*?\*/", "", css, flags=re.S)
    declarees = {}
    for classe in CLASSES:
        m = re.search(r"\." + classe + r"\s*\{[^}]*?color:\s*(@[a-z_]+|#[0-9a-fA-F]{6})", css)
        if not m:
            raise RuntimeError(f"couleur de .{classe} introuvable dans la CSS")
        valeur = m.group(1)
        if valeur.startswith("@"):
            declarees[classe] = ("nom", valeur[1:])
        else:
            h = valeur.lstrip("#")
            declarees[classe] = ("hex", tuple(int(h[i:i + 2], 16) for i in (0, 2, 4)))
    return declarees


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


# ------------------------------------------------------------- PNG minimal --

def decoder_png(octets):
    """Décode un PNG 8 bits non entrelacé RGB (type 2) ou RGBA (type 6) —
    celui produit par Gdk.Texture.save_to_png — en (largeur, hauteur, pixels)
    où pixels[y][x] = (r, g, b, a). Dépendances : stdlib uniquement."""
    if octets[:8] != b"\x89PNG\r\n\x1a\n":
        raise RuntimeError("ce n'est pas un PNG")
    pos = 8
    largeur = hauteur = type_c = None
    idat = b""
    while pos < len(octets):
        longueur = struct.unpack(">I", octets[pos:pos + 4])[0]
        type_ = octets[pos + 4:pos + 8]
        donnees = octets[pos + 8:pos + 8 + longueur]
        if type_ == b"IHDR":
            largeur, hauteur, prof, type_c, _comp, _filtre, entrelace = \
                struct.unpack(">IIBBBBB", donnees)
            if prof != 8 or entrelace != 0 or type_c not in (2, 6):
                raise RuntimeError(f"PNG non supporté (prof={prof}, type={type_c}, "
                                   f"entrelacé={entrelace})")
        elif type_ == b"IDAT":
            idat += donnees
        elif type_ == b"IEND":
            break
        pos += 12 + longueur
    canaux = 4 if type_c == 6 else 3
    brut = zlib.decompress(idat)
    stride = largeur * canaux
    pixels = []
    precedent = bytearray(stride)
    i = 0
    for _y in range(hauteur):
        filtre = brut[i]
        i += 1
        ligne = bytearray(brut[i:i + stride])
        i += stride
        if filtre == 1:    # Sub
            for x in range(canaux, stride):
                ligne[x] = (ligne[x] + ligne[x - canaux]) & 0xFF
        elif filtre == 2:  # Up
            for x in range(stride):
                ligne[x] = (ligne[x] + precedent[x]) & 0xFF
        elif filtre == 3:  # Average
            for x in range(stride):
                a = ligne[x - canaux] if x >= canaux else 0
                ligne[x] = (ligne[x] + ((a + precedent[x]) >> 1)) & 0xFF
        elif filtre == 4:  # Paeth
            for x in range(stride):
                a = ligne[x - canaux] if x >= canaux else 0
                b = precedent[x]
                c = precedent[x - canaux] if x >= canaux else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                ligne[x] = (ligne[x] + pr) & 0xFF
        elif filtre != 0:
            raise RuntimeError(f"filtre PNG inconnu : {filtre}")
        precedent = ligne
        rangee = []
        for x in range(largeur):
            o = x * canaux
            a = ligne[o + 3] if canaux == 4 else 255
            rangee.append((ligne[o], ligne[o + 1], ligne[o + 2], a))
        pixels.append(rangee)
    return largeur, hauteur, pixels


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
        declarees = couleurs_declarees(extraire_css(f.read()))
    print(f"Couleurs déclarées dans {chemin_cs_app()} : {declarees}")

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
                     f"(dconf du bac à sable inaccessible ?)")
        proc = subprocess.run(
            [sys.executable, os.path.abspath(__file__), "--sonde"],
            capture_output=True, text=True, timeout=180, env=os.environ.copy())
        ligne = [l for l in proc.stdout.splitlines() if l.startswith("{")]
        if proc.returncode != 0 or not ligne:
            print(f"== {nom} ({theme}) : ÉCHEC du processus fils "
                  f"(rc={proc.returncode})\n{proc.stdout}\n{proc.stderr}")
            echec = True
            continue
        donnees = json.loads(ligne[-1])
        if "erreur" in donnees:
            print(f"== {nom} ({theme}) : erreur du processus fils : "
                  f"{donnees['erreur']}")
            echec = True
            continue
        for scheme in ("clair", "sombre"):
            for contexte in CONTEXTES:
                for classe in CLASSES:
                    cle = f"{contexte}/{classe}"
                    r = donnees[scheme][cle]
                    ok = r["ratio"] >= SEUIL_AA
                    echec = echec or not ok
                    resultats.append((nom, scheme, cle, r, ok))
    print()
    print(f"{'accent':<8} {'scheme':<8} {'contexte/classe':<24} {'ratio':>7}  verdict")
    for nom, scheme, cle, r, ok in resultats:
        print(f"{nom:<8} {scheme:<8} {cle:<24} {r['ratio']:>6.2f}:1  "
              f"{'OK AA' if ok else 'SOUS SEUIL AA'}"
              f"   (texte rendu {r['fg']} sur fond {r['bg']})")
        if r.get("ecart_getcolor", 0) > 12:
            print(f"         ATTENTION : écart > 12 entre le texte rendu "
                  f"{r['fg']} et get_color() clampé {r['fg_getcolor']} "
                  f"— vérifier l'hypothèse de clamp du renderer")
    if echec:
        print(f"\nÉCHEC : au moins un ratio < {SEUIL_AA}:1 (WCAG AA). "
              "Cas résiduel à documenter précisément (voir journal "
              "« Écarts validés » de docs/plan-refonte-ui.md).")
        return 1
    print(f"\nOK : tous les ratios ≥ {SEUIL_AA}:1 (WCAG AA).")
    return 0


def mode_fils():
    """Rend la fenêtre des trois contextes pour les deux schemes et imprime
    les ratios en JSON (une ligne) — la mathématique est dans le parent.

    Pattern éprouvé (celui de la suite de tests broadway, tests/
    test_refonte_r3.py TestBroadwayR3) : ApplicationWindow posée sur une
    Adw.Application NON lancée (pas de run() : son enregistrement D-Bus
    bloque sous broadway headless quand les portails de session sont
    défaillants — vérifié par sonde), present(), puis GLib.MainLoop manuel
    à délais fixes. Sous broadway headless le frame clock est « idle » :
    pas de request_paint(), on parie donc sur des délais généreux et on
    vérifie l'allocation avant de rendre.
    """
    import gi
    gi.require_version("Gtk", "4.0")
    gi.require_version("Gdk", "4.0")
    gi.require_version("Adw", "1")
    from gi.repository import Adw, Gdk, GLib, Graphene, Gsk, Gtk

    with open(chemin_cs_app(), encoding="utf-8") as f:
        source = f.read()
    css = extraire_css(source)
    declarees = couleurs_declarees(css)

    app = Adw.Application(application_id="fr.mimicopy.MesureContrasteR3")
    win = Gtk.ApplicationWindow(application=app)

    p = Gtk.CssProvider()
    p.load_from_string(css)
    Gtk.StyleContext.add_provider_for_display(
        Gdk.Display.get_default(), p,
        Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
    racine = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
    for cote in ("top", "bottom", "start", "end"):
        getattr(racine, f"set_margin_{cote}")(10)
    win.set_child(racine)

    etiquettes = {}   # (contexte, classe) -> Gtk.Label

    # contexte « carte » : .card > .cs-carte-contenu (grille de statistiques
    # de FenetrePrincipale)
    carte = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    carte.add_css_class("card")
    contenu = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
    contenu.add_css_class("cs-carte-contenu")
    for classe in CLASSES:
        l = Gtk.Label(label="123", xalign=0.0)
        l.add_css_class(classe)
        contenu.append(l)
        etiquettes[("carte", classe)] = l
    carte.append(contenu)
    racine.append(carte)

    # contexte « liste » : rangée de boxed-list (Fichiers traités, liste
    # Historique)
    lb = Gtk.ListBox(selection_mode=Gtk.SelectionMode.NONE)
    lb.add_css_class("boxed-list")
    rangee = Gtk.Box(spacing=8)
    for cote in ("top", "bottom", "start", "end"):
        getattr(rangee, f"set_margin_{cote}")(8)
    for classe in CLASSES:
        l = Gtk.Label(label="123", xalign=0.0)
        l.add_css_class(classe)
        rangee.append(l)
        etiquettes[("liste", classe)] = l
    lb.append(rangee)
    racine.append(lb)

    # contexte « fenetre » : labels directement sur le fond fenêtre
    # (cellules du ColumnView de FenetreHistorique)
    nu = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
    for cote in ("top", "bottom", "start", "end"):
        getattr(nu, f"set_margin_{cote}")(8)
    for classe in CLASSES:
        l = Gtk.Label(label="123", xalign=0.0)
        l.add_css_class(classe)
        nu.append(l)
        etiquettes[("fenetre", classe)] = l
    racine.append(nu)

    win.set_default_size(420, 420)
    win.present()

    def iterer(ms):
        boucle = GLib.MainLoop()
        GLib.timeout_add(ms, lambda: (boucle.quit(), False)[1])
        boucle.run()

    def mesurer(nom):
        w, h = win.get_width(), win.get_height()
        if w <= 0 or h <= 0:
            raise RuntimeError(f"fenêtre non allouée ({w}x{h})")
        renderer = Gsk.Renderer.new_for_surface(win.get_surface())
        paintable = Gtk.WidgetPaintable.new(win)
        snapshot = Gtk.Snapshot()
        paintable.snapshot(snapshot, w, h)
        noeud = snapshot.to_node()
        if noeud is None:
            raise RuntimeError("snapshot vide (to_node() -> None)")
        rect = Graphene.Rect()
        rect.init(0, 0, w, h)
        texture = renderer.render_texture(noeud, rect)
        renderer.unrealize()
        with tempfile.TemporaryDirectory() as d:
            chemin = os.path.join(d, "rendu.png")
            texture.save_to_png(chemin)
            with open(chemin, "rb") as f:
                _lw, _lh, pixels = decoder_png(f.read())

        mesures = {}
        ctx = win.get_style_context()
        for (contexte, classe), label in etiquettes.items():
            couleur = label.get_color()
            brut = (couleur.red, couleur.green, couleur.blue)
            # Vérification « résolu == déclaré » : pour une couleur nommée,
            # le lookup_color du style context réel (mêmes valeurs brutes,
            # y compris hors gamme — la syntaxe oklab relative de
            # libadwaita 1.9 se résout hors gamme sRGB).
            type_d, valeur_d = declarees[classe]
            if type_d == "nom":
                trouve, rgba = ctx.lookup_color(valeur_d)
                if not trouve:
                    raise RuntimeError(
                        f".{classe} : couleur nommée @{valeur_d} absente du thème")
                attendu = (rgba.red, rgba.green, rgba.blue)
            else:
                attendu = tuple(c / 255 for c in valeur_d)
            if any(abs(a - b) > 0.01 for a, b in zip(brut, attendu)):
                raise RuntimeError(
                    f".{classe} : couleur résolue {brut} != déclarée {declarees[classe]}")
            conteneur = label.get_parent()
            pos_c = conteneur.translate_coordinates(win, 0, 0)
            pos_l = label.translate_coordinates(win, 0, 0)
            if pos_c is None or pos_l is None:
                raise RuntimeError(f"{contexte}/{classe} : coordonnées introuvables")
            x0, y0 = int(pos_c[0]), int(pos_c[1])
            cw, ch = conteneur.get_width(), conteneur.get_height()
            lx, ly = int(pos_l[0]), int(pos_l[1])
            lw, lh = label.get_width(), label.get_height()
            # fond = pixel le plus fréquent dans le conteneur, hors étiquette
            # (texte + anticrénelage exclus) et hors pixels translucides
            # (coins arrondis)
            comptes = {}
            for y in range(max(y0, 0), min(y0 + ch, len(pixels)), 2):
                for x in range(max(x0, 0), min(x0 + cw, len(pixels[0])), 2):
                    if lx - 2 <= x < lx + lw + 2 and ly - 2 <= y < ly + lh + 2:
                        continue
                    r, g, b, a = pixels[y][x]
                    if a < 250:
                        continue
                    comptes[(r, g, b)] = comptes.get((r, g, b), 0) + 1
            if not comptes:
                raise RuntimeError(f"{contexte}/{classe} : aucun pixel de fond")
            bg = max(comptes, key=comptes.get)
            # Premier plan MESURÉ SUR LES PIXELS RENDUS : dans les limites
            # de l'étiquette, le pixel le plus éloigné du fond est le cœur
            # des glyphes (les pixels d'anticrénelage sont des mélanges
            # fg/fond, donc plus proches du fond). Indispensable depuis
            # l'arbitrage « couleurs nommées » : get_color() retourne des
            # composantes hors gamme (oklab relatif) que le renderer
            # clampe à l'écriture — on recoupe avec le get_color() clampé.
            fg_rendu, distance_max = None, -1
            for y in range(max(ly, 0), min(ly + lh, len(pixels))):
                for x in range(max(lx, 0), min(lx + lw, len(pixels[0]))):
                    r, g, b, a = pixels[y][x]
                    if a < 250:
                        continue
                    d = abs(r - bg[0]) + abs(g - bg[1]) + abs(b - bg[2])
                    if d > distance_max:
                        distance_max, fg_rendu = d, (r, g, b)
            if fg_rendu is None:
                raise RuntimeError(f"{contexte}/{classe} : aucun pixel de texte")
            fg_getcolor = tuple(max(0, min(255, round(c * 255))) for c in brut)
            ecart = max(abs(a - b) for a, b in zip(fg_rendu, fg_getcolor))
            mesures[f"{contexte}/{classe}"] = {
                "fg": fg_rendu, "fg_getcolor": fg_getcolor, "bg": bg,
                "ecart_getcolor": ecart,
                "ratio": round(ratio_contraste(fg_rendu, bg), 2),
            }
        return mesures

    resultats = {}
    try:
        for scheme, nom in ((Adw.ColorScheme.FORCE_LIGHT, "clair"),
                            (Adw.ColorScheme.FORCE_DARK, "sombre")):
            Adw.StyleManager.get_default().set_color_scheme(scheme)
            iterer(800)
            resultats[nom] = mesurer(nom)
    except Exception as e:
        print(json.dumps({"erreur": f"{e!r}"}))
        sys.stdout.flush()
        os._exit(1)
    print(json.dumps(resultats))
    sys.stdout.flush()
    win.destroy()


if __name__ == "__main__":
    if "--sonde" in sys.argv:
        mode_fils()
    else:
        sys.exit(mode_parent())
