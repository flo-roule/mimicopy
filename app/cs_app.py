#!/usr/bin/env python3
"""Mimicopy — application GTK 4.

  mimicopy copier   [--vers DOSSIER] [--miroir] [--simulation] FICHIER...
  mimicopy deplacer [--vers DOSSIER] [--simulation] FICHIER...
  mimicopy verifier CHEMIN...
  mimicopy --file | --historique | --preferences | --coller | --a-propos
  mimicopy --nouveautes | --version

Une seule instance tourne : les lancements suivants lui transmettent leur
demande, qui rejoint la file d'attente (les opérations s'enchaînent).

--simulation (lot D2, dry-run) : aucune création, modification ou
suppression de fichier, rien dans l'historique ni dans l'état persistant ;
les actions qui auraient été faites sont affichées dans le bilan.
"""

import os
import sys
import time

import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Gdk", "4.0")
# Lot R1 — libadwaita est INDISPENSABLE (philosophie de installer.sh) : sans
# elle, message clair et sortie immédiate, plutôt qu'un crash d'import GI.
try:
    gi.require_version("Adw", "1")
    from gi.repository import Adw  # noqa: E402
except (ImportError, ValueError):
    sys.stderr.write(
        "Mimicopy nécessite libadwaita, absente de ce système.\n"
        "Installez-la puis relancez :  sudo apt install libadwaita-1-0 gir1.2-adw-1\n")
    sys.exit(1)
from gi.repository import Gdk, Gio, GLib, GObject, Gtk, Pango  # noqa: E402

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cs_noyau as N  # noqa: E402

APP_ID = "fr.mimicopy.Mimicopy"
ICONE = "mimicopy"
ORANGE = (0.925, 0.420, 0.420)  # corail de Mimicopy
BLEU = (0.290, 0.553, 0.851)    # bleu du dossier
LIMITES = [("Débit illimité", 0), ("100 Mo/s", 100e6), ("50 Mo/s", 50e6), ("20 Mo/s", 20e6),
           ("10 Mo/s", 10e6), ("5 Mo/s", 5e6), ("1 Mo/s", 1e6)]
CONFLITS = [("demander", "Demander à chaque fois"),
            ("intelligent", "Analyser chaque fichier (recommandé) : reprendre les copies interrompues, "
                            "passer les fichiers identiques, recopier les copies abîmées"),
            ("ignorer", "Garder les fichiers déjà présents"),
            ("recent", "Remplacer seulement si la source est plus récente"), ("ecraser", "Tout remplacer"),
            ("renommer", "Garder les deux (la copie devient « nom (2) »)")]
DIFFERENTS = [("renommer", "garder les deux"), ("ignorer", "garder celui de la destination"),
              ("recent", "remplacer si la source est plus récente"), ("ecraser", "remplacer")]

CSS = """
.cs-titre { font-size: 1.25em; font-weight: 700; }
.cs-pct { font-size: 2.2em; font-weight: 300; font-feature-settings: "tnum"; }
.cs-valeur { font-feature-settings: "tnum"; }
.cs-stats > flowboxchild { padding: 0; }
/* Arbitrage utilisateur (contre-revue R3) — classes sémantiques :
   couleurs NOMMÉES natives Adwaita (@error_color / @success_color /
   @warning_color, définies par libadwaita en oklab relatif au fond —
   luminosité plafonnée à 0,5 en clair, planchée à 0,85 en sombre) au
   lieu des couleurs en dur #c01c28 / #26a269 / #c64600, qui mesuraient
   sous le seuil WCAG AA en sombre (1,78:1 à 4,29:1) et pour cs-ok en
   clair (3,12:1). Graisse 600 conservée ; l'information reste portée
   par le texte (pattern R2). Ratios avant/après mesurés par
   tools/mesure-contrastes-r3.py (rendu réel, 2 schemes x 4 accents
   Yaru) — table dans docs/plan-refonte-ui.md, journal « Écarts
   validés ». Sur une libadwaita trop ancienne pour définir ces noms,
   la déclaration est ignorée par le parseur CSS : dégradé gracieux en
   couleur de texte par défaut, l'information restant portée par le
   texte. */
.cs-erreur { color: @error_color; font-weight: 600; }
.cs-ok { color: @success_color; font-weight: 600; }
.cs-attente { color: @warning_color; font-weight: 600; }
.cs-carte { border: 1px solid alpha(currentColor, 0.15); border-radius: 10px; padding: 12px; }
/* Lot R1 (révision revue) — pastille « Version installée » : couleurs
   NOMMÉES d'Adwaita uniquement (aucune couleur en dur, suit le thème
   clair/sombre et l'accent choisi). REVUE : le couple précédent
   (texte @accent_color sur fond teinté) mesurait 3,93:1 / 3,30:1 sur les
   couleurs résolues (Yaru, accent orange) — sous le seuil AA. Nouveau
   couple : texte en couleur de texte par défaut de la carte
   (@card_fg_color), INDÉPENDANT de l'accent → contraste élevé garanti
   dans les deux schemes et pour tout accent ; l'identité accent est
   portée par le fond teinté et le liseré (éléments décoratifs :
   l'information est portée par le texte, pas par la couleur).
   Ratios mesurés par tools/mesure-contrastes.py (couleurs réellement
   résolues + composition alpha + formule WCAG, méthode validée en
   reproduisant à l'identique les 3,93:1/3,30:1 de la revue sur l'ancien
   CSS) : au moins 8,6:1 partout — 2 schemes x 4 accents Yaru
   (orange 8,91/8,76, bleu 8,75/9,08, vert 8,84/8,86, rouge 8,63/9,26
   en clair/sombre). Le liseré est décoratif (l'information est portée
   par le texte) : le critère non-textuel WCAG 1.4.11 ne s'y applique
   pas. */
.cs-pastille {
  background-color: alpha(@accent_bg_color, 0.16);
  color: @card_fg_color;
  border: 1px solid @accent_bg_color;
  border-radius: 9999px;
  padding: 2px 10px;
  font-size: 0.8em;
  font-weight: 700;
}
/* Intérieur des cartes (la classe native .card d'Adwaita a padding: 0). */
.cs-carte-contenu { padding: 14px 16px; }
/* Lot R2 — DialogueBackups (maquette écran 3) : nom de sauvegarde en
   chasse fixe (l'équivalent du <code> de la maquette), et ligne de détail
   « restaurable » en GRAS (couleur de texte par défaut du thème).
   AUCUNE couleur de texte introduite : mesuré avec la méthode de
   tools/mesure-contrastes.py (couleurs nommées résolues sur widgets
   réalisés + composition alpha + formule WCAG), toute couleur sémantique
   en petit texte échoue WCAG AA sur au moins un thème réel :
   - thème libadwaita par défaut : @warning_color passe (pire 5,96:1 clair,
     6,67:1 sombre) ;
   - thème Yaru (session Ubuntu de l'utilisateur, valeurs lues dans le
     gresource du thème et résolues par lookup_color) : @warning_color =
     #f99b11 → 2,2:1 sur fond clair, @success_color = #109b26 → 3,7:1 :
     SOUS LE SEUIL AA de 4,5:1.
   L'emphase « restaurable » est donc portée par la graisse et la couleur
   de texte par défaut (contraste garanti par le thème, mesuré ≥ 8,6:1 en
   R1 pour @card_fg_color), jamais par une couleur ; l'information est
   portée par le texte (« destination absente : restaurable »). Écarts
   assumés par rapport à la maquette (qui colorait restaurable en orange
   et supprimable en vert en précisant que ses couleurs sont
   illustratives) : déclarés dans le rapport du lot R2. */
.cs-mono { font-family: monospace; }
.cs-restaurable { font-weight: 600; }
"""


def lbl(texte="", classe=None, xalign=0.0, ellipsize=None, wrap=False, selectable=False):
    l = Gtk.Label(label=texte, xalign=xalign)
    if classe:
        for c in classe.split():
            l.add_css_class(c)
    if ellipsize:
        l.set_ellipsize(ellipsize)
    if wrap:
        l.set_wrap(True)
        l.set_wrap_mode(Pango.WrapMode.WORD_CHAR)
    l.set_selectable(selectable)
    return l


def marges(w, m=18):
    w.set_margin_top(m)
    w.set_margin_bottom(m)
    w.set_margin_start(m)
    w.set_margin_end(m)
    return w


def bouton(texte, classe=None):
    """Bouton dont le libellé s'ENVELOPPE (lot R2, reflow 360 px CA-R4) :
    un Gtk.Button(label=…) rapporte la largeur TOTALE du texte comme
    largeur minimale, ce qui imposerait au dialogue une largeur minimale
    égale au bouton le plus long ; avec un label enveloppé, la largeur
    minimale est celle du mot le plus long et le texte reste entièrement
    visible (pas d'ellipse sur un libellé qui indique un compte)."""
    b = Gtk.Button()
    b.set_child(lbl(texte, xalign=0.5, wrap=True))
    if classe:
        b.add_css_class(classe)
    return b


def fermer_sur_echap(fenetre):
    """Ferme la fenêtre sur Échap (navigation clavier, fenêtres sobles)."""
    def touche(_c, key, _code, _state):
        if key == Gdk.KEY_Escape:
            fenetre.destroy()
            return True
        return False
    cle = Gtk.EventControllerKey()
    cle.connect("key-pressed", touche)
    fenetre.add_controller(cle)


def outiller_fenetre(fenetre, titre, icone=None):
    """Lot R1 — chrome au style cible de la refonte libadwaita : pose un
    Adw.HeaderBar (barre de titre, contrôles CSD natifs) et une
    Adw.ToolbarView sur `fenetre`, et renvoie la ToolbarView, dont le contenu reste
    à poser par l'appelant (vue.set_content(...)).

    Sur une fenêtre TRANSITOIRE (transient_for posé), GTK n'affiche que le
    bouton fermer natif — plus de décorations avec boutons réduire/
    agrandir, conforme à la maquette (vérifié par sonde sur la session
    réelle). Sur une fenêtre principale (non transitoire), les contrôles
    natifs complets du gestionnaire de fenêtres s'affichent.

    Lot R3 — paramètre optionnel `icone` : pose l'icône de l'application en
    début de barre (maquette écran 1, où la mascotte décorative de l'ancien
    en-tête est déplacée dans la barre de titre). Sans effet pour les
    appelants R1/R2 qui ne le passent pas."""
    vue = Adw.ToolbarView()
    barre = Adw.HeaderBar()
    barre.set_title_widget(Adw.WindowTitle(title=titre))
    if icone:
        image = Gtk.Image.new_from_icon_name(icone)
        image.set_pixel_size(24)
        barre.pack_start(image)
    # Barre de la fenêtre et non de la vue : sinon GTK ajoute la sienne au-dessus.
    fenetre.set_titlebar(barre)
    fenetre.set_child(vue)
    return vue


def ouvrir(chemin):
    try:
        Gio.AppInfo.launch_default_for_uri(Gio.File.new_for_path(chemin).get_uri(), None)
    except GLib.Error as e:
        print("mimicopy :", e.message)


def choisir_dossier(parent, titre, rappel, depart=None):
    d = Gtk.FileDialog(title=titre, modal=True)
    if depart and os.path.isdir(depart):
        d.set_initial_folder(Gio.File.new_for_path(depart))

    def fini(dialogue, res):
        try:
            f = dialogue.select_folder_finish(res)
        except GLib.Error:
            return
        p = f.get_path() if f else None
        if p:
            rappel(p)
        else:
            alerte(parent, "Ce dossier n'a pas de chemin local",
                   "Ouvrez-le d'abord dans Fichiers pour que Ubuntu le monte, puis réessayez.")

    d.select_folder(parent, None, fini)


def alerte(parent, titre, texte):
    d = Gtk.AlertDialog(message=titre, detail=texte, modal=True)
    d.show(parent)


# ------------------------------------------------------------ courbe --

class Courbe(Gtk.DrawingArea):
    """Débit en temps réel en fonction de l'avancement, comme sous Windows :
    orange pendant la copie, bleu pendant la vérification."""

    def __init__(self, hauteur=150):
        super().__init__()
        self.set_content_height(hauteur)
        self.set_hexpand(True)
        self.tache = None
        self.set_draw_func(self.dessiner)

    def dessiner(self, _zone, cr, w, h):
        fg = self.get_color()
        cr.set_line_width(1)
        cr.set_source_rgba(fg.red, fg.green, fg.blue, 0.06)
        cr.rectangle(0, 0, w, h)
        cr.fill()
        cr.set_source_rgba(fg.red, fg.green, fg.blue, 0.12)
        for i in (1, 2, 3):
            cr.move_to(w * i / 4 + 0.5, 0)
            cr.line_to(w * i / 4 + 0.5, h)
        cr.stroke()
        t = self.tache
        pts = t.echantillons if t else []
        cr.select_font_face("Sans")
        cr.set_font_size(11)
        if t and t.mode != "verifier":
            cr.set_source_rgba(fg.red, fg.green, fg.blue, 0.5)
            cr.move_to(6, h - 6)
            cr.show_text("copie")
            cr.move_to(w / 2 + 6, h - 6)
            cr.show_text("vérification")
            cr.set_dash([3, 3])
            cr.move_to(w / 2 + 0.5, 0)
            cr.line_to(w / 2 + 0.5, h)
            cr.stroke()
            cr.set_dash([])
        if len(pts) < 2:
            return
        vmax = max(p[1] for p in pts) * 1.15 or 1

        def xy(p):
            return p[0] * w, h - 4 - (h - 22) * p[1] / vmax

        # une zone par phase, couleur selon la phase
        segments = []
        for p in pts:
            coul = BLEU if p[2] == "verification" else ORANGE
            if not segments or segments[-1][0] != coul:
                segments.append((coul, [segments[-1][1][-1]] if segments else []))
            segments[-1][1].append(p)
        for coul, seg in segments:
            if len(seg) < 2:
                continue
            cr.move_to(xy(seg[0])[0], h)
            for p in seg:
                cr.line_to(*xy(p))
            cr.line_to(xy(seg[-1])[0], h)
            cr.close_path()
            cr.set_source_rgba(*coul, 0.25)
            cr.fill()
            cr.move_to(*xy(seg[0]))
            for p in seg[1:]:
                cr.line_to(*xy(p))
            cr.set_source_rgba(*coul, 0.95)
            cr.set_line_width(1.6)
            cr.stroke()
        moy = (t.dernier or {}).get("moyenne", 0)
        if moy:
            y = h - 4 - (h - 22) * moy / vmax
            cr.set_source_rgba(fg.red, fg.green, fg.blue, 0.45)
            cr.set_dash([5, 4])
            cr.set_line_width(1)
            cr.move_to(0, y)
            cr.line_to(w, y)
            cr.stroke()
            cr.set_dash([])
        cr.set_source_rgba(fg.red, fg.green, fg.blue, 0.7)
        txt = "max " + N.fmt_debit(vmax / 1.15)
        cr.move_to(w - 8 - cr.text_extents(txt).width, 14)
        cr.show_text(txt)
        if moy:
            cr.move_to(8, 14)
            cr.show_text("moyenne " + N.fmt_debit(moy))


# ---------------------------------------------------- fenêtre principale --

class FenetrePrincipale(Gtk.ApplicationWindow):
    """Suit la file d'attente : l'opération en cours, puis les suivantes.

    Lot R3 — style Adw (maquette écrans 1-2), format PAYSAGE validé par
    l'utilisateur : cible ~960x560, DEUX colonnes — à gauche la carte
    « opération en cours » (titre, destination, phase, gros % tabulaire,
    barre de progression, courbe de débit, grille de statistiques, boutons
    Pause / limite de débit / Annuler) ; à droite « À suivre » (liste
    encadrée avec switch de pause de file) et « Fichiers traités » (liste
    encadrée). Les colonnes s'empilent quand la largeur manque
    (Adw.WrapBox + largeurs minimales : reflow 360 px, CA-R4). Chrome : outiller_fenetre
    (Adw.ToolbarView + Adw.HeaderBar native, pattern R1/R2). État vide :
    Adw.StatusPage « Aucune opération en cours » avec bouton suggéré
    « Coller des fichiers » (ouvre FenetreColler). Bilan de fin en carte
    (Ouvrir la destination, Recopier les échecs, Détails).

    CONTRATS STRICTEMENT PRÉSERVÉS (prouvés par exécution avec fausse tâche
    enregistreuse — tests/test_refonte_r3.py) : bouton Annuler → confirmation
    (Gtk.AlertDialog inchangé, défaut sûr « Continuer ») puis Tache.annuler()
    (commande moteur « annuler ») ; toggle Pause → Tache.pause()/reprendre() ;
    DropDown de limite → Tache.limiter() ; switch de pause de file →
    File.mettre_en_pause() ; Monter/Descendre/Retirer → File.deplacer()/
    retirer() ; boutons du bilan routés comme avant ; listener de suivi des
    événements progres inchangé (cs_noyau intouché) ; hide_on_close conservé ;
    nom D-Bus fr.mimicopy.Mimicopy inchangé (APP_ID).
    """

    def __init__(self, app):
        super().__init__(application=app, title="Mimicopy")
        self.app = app
        self.set_default_size(960, 560)
        self.set_hide_on_close(True)
        self.tache = None
        self.nb_fichiers_vus = 0
        self.question_affichee = None

        vue = outiller_fenetre(self, "Mimicopy", icone=ICONE)
        defilement = Gtk.ScrolledWindow()
        defilement.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        vue.set_content(defilement)
        racine = marges(Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12))
        defilement.set_child(racine)

        # -- état vide (maquette écran 2) --
        self.vue_vide = Adw.StatusPage(
            icon_name=ICONE,
            title="Aucune opération en cours",
            description="Copiez ou déplacez des fichiers depuis Fichiers (clic droit), "
                        "ou collez-les ici pour démarrer une copie vérifiée par empreinte.")
        self.b_coller = Gtk.Button(label="Coller des fichiers")
        self.b_coller.add_css_class("suggested-action")
        self.b_coller.set_halign(Gtk.Align.CENTER)
        self.b_coller.connect("clicked", lambda *_: FenetreColler(self.app).present())
        self.vue_vide.set_child(self.b_coller)
        racine.append(self.vue_vide)

        # -- opération en cours : deux colonnes paysage (maquette écran 1) --
        # Disposition responsive native : Adw.WrapBox passe les colonnes à
        # la ligne quand la largeur manque. Chaque colonne porte une largeur
        # minimale (set_size_request) qui fixe le point de bascule : côte à
        # côte au-delà de 320 + 280 + espacement (~612 px de contenu), empilées
        # en dessous (reflow 360 px, CA-R4 — vérifié par exécution sur
        # broadway : à 360 px la fenêtre n'est PAS élargie et les colonnes
        # s'empilent pleine largeur). hexpand/vexpand remplissent la largeur
        # et la hauteur dans les deux dispositions. NOTE : la média-query
        # « 1000 px » de la maquette HTML porte sur le viewport du navigateur ;
        # transposée à la largeur de la fenêtre elle contredirait le format
        # paysage 960 px validé (qui doit montrer les deux colonnes) — écart
        # d'interprétation signalé dans le rapport du lot R3.
        self.colonnes = Adw.WrapBox()
        self.colonnes.set_child_spacing(12)
        self.colonnes.set_line_spacing(12)
        racine.append(self.colonnes)
        gauche = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12,
                         hexpand=True, vexpand=True)
        gauche.set_size_request(320, -1)
        droite = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12,
                         hexpand=True, vexpand=True)
        droite.set_size_request(280, -1)
        self.colonnes.append(gauche)
        self.colonnes.append(droite)

        # colonne gauche : carte « opération en cours »
        carte = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        carte.add_css_class("card")
        contenu = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        contenu.add_css_class("cs-carte-contenu")
        carte.append(contenu)
        gauche.append(carte)

        tete = Gtk.Box(spacing=12)
        texte = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2, hexpand=True)
        self.l_titre = lbl("", "heading", ellipsize=Pango.EllipsizeMode.END)
        # Lot D2 : badge « Simulation » sur la carte d'opération — sobre,
        # suit le thème (classe existante, aucune couleur en dur) ; le
        # libellé est lu tel quel par les lecteurs d'écran.
        self.badge_simulation = lbl("Simulation", "dim-label caption")
        self.badge_simulation.set_valign(Gtk.Align.CENTER)
        self.badge_simulation.set_tooltip_text(
            "Dry-run : aucun fichier n'est créé, modifié ou supprimé ; "
            "rien n'est enregistré dans l'historique.")
        self.badge_simulation.set_visible(False)
        self.l_titre.set_hexpand(True)
        ligne_titre = Gtk.Box(spacing=8)
        ligne_titre.append(self.l_titre)
        ligne_titre.append(self.badge_simulation)
        self.l_dest = lbl("", "dim-label", ellipsize=Pango.EllipsizeMode.MIDDLE)
        self.l_phase = lbl("", wrap=True)
        for l in (ligne_titre, self.l_dest, self.l_phase):
            texte.append(l)
        tete.append(texte)
        self.l_pct = lbl("", "cs-pct", xalign=1.0)
        tete.append(self.l_pct)
        contenu.append(tete)

        self.barre = Gtk.ProgressBar(hexpand=True)
        contenu.append(self.barre)
        self.courbe = Courbe(hauteur=110)
        contenu.append(self.courbe)

        # Grille de statistiques. Les valeurs LONGUES (fichier en cours,
        # « ce fichier », attente, verrou) occupent toute la largeur : elles
        # ne doivent pas être ellipsées (« ne débranchez pas le support » est
        # un message de sécurité). Les valeurs courtes sont groupées par
        # paires (maquette écran 1) pour tenir dans la hauteur du paysage.
        self.grille = Gtk.Grid(column_spacing=16, row_spacing=6)
        contenu.append(self.grille)
        self.valeurs = {}
        self.lignes = {}
        pleines_largeur = {"fichier", "ce_fichier", "attente", "verrou"}
        stats = [("fichier", "Fichier en cours"), ("ce_fichier", "Ce fichier"),
                 ("donnees", "Données"), ("fichiers", "Fichiers"), ("debit", "Débit"),
                 ("temps", "Temps"), ("erreurs", "Erreurs"), ("reseau", "Réseau"),
                 ("attente", "Attente"), ("verrou", "Verrou")]
        # Les valeurs courtes vont dans un Gtk.FlowBox : deux colonnes égales
        # quand la largeur le permet, une par ligne sinon (360 px), sans ellipse.
        courtes = Gtk.FlowBox(selection_mode=Gtk.SelectionMode.NONE, homogeneous=True,
                              min_children_per_line=1, max_children_per_line=2,
                              column_spacing=16, row_spacing=6)
        courtes.add_css_class("cs-stats")
        largeur_noms = Gtk.SizeGroup(mode=Gtk.SizeGroupMode.HORIZONTAL)
        self.cellules = {}
        rangee = 0
        for cle, nom in stats:
            n = lbl(nom, "dim-label")
            n.set_yalign(0)
            largeur_noms.add_widget(n)
            v = lbl("—", "cs-valeur", wrap=True)
            v.set_hexpand(True)
            if cle in pleines_largeur:
                self.grille.attach(n, 0, rangee, 1, 1)
                self.grille.attach(v, 1, rangee, 1, 1)
                rangee += 1
            else:
                if not self.cellules:
                    self.grille.attach(courtes, 0, rangee, 2, 1)
                    rangee += 1
                cellule = Gtk.Box(spacing=16, hexpand=True)
                cellule.append(n)
                cellule.append(v)
                enfant = Gtk.FlowBoxChild(focusable=False)
                enfant.set_child(cellule)
                courtes.append(enfant)
                self.cellules[cle] = enfant
            self.valeurs[cle] = v
            self.lignes[cle] = (n, v)

        # Boutons d'action dans un Adw.WrapBox : « Annuler » est poussé à
        # droite par l'espaceur extensible tant que la largeur suffit, et
        # passe à la ligne sinon (reflow 360 px, CA-R4 — sonde broadway : à
        # 300 px de large, « Annuler » passe effectivement à la ligne).
        boutons = Adw.WrapBox()
        boutons.set_child_spacing(8)
        boutons.set_line_spacing(8)
        self.b_pause = Gtk.ToggleButton(label="Pause")
        self.b_pause.connect("toggled", self.basculer_pause)
        boutons.append(self.b_pause)
        self.dd_limite = Gtk.DropDown.new_from_strings([x[0] for x in LIMITES])
        self.dd_limite.set_tooltip_text("Limiter le débit (par exemple pour ne pas saturer le réseau)")
        self.dd_limite.connect("notify::selected", self.changer_limite)
        boutons.append(self.dd_limite)
        boutons.append(Gtk.Box(hexpand=True))
        self.b_annuler = Gtk.Button(label="Annuler")
        self.b_annuler.connect("clicked", self.annuler)
        boutons.append(self.b_annuler)
        contenu.append(boutons)

        # bilan de l'opération terminée (carte ; boutons routés comme avant)
        self.bilan = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        self.bilan.add_css_class("card")
        contenu_bilan = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        contenu_bilan.add_css_class("cs-carte-contenu")
        self.bilan.append(contenu_bilan)
        self.l_bilan = lbl("", wrap=True, selectable=True)
        contenu_bilan.append(self.l_bilan)
        bb = Adw.WrapBox()
        bb.set_child_spacing(8)
        bb.set_line_spacing(8)
        self.b_dest = bouton("Ouvrir la destination")
        self.b_dest.connect("clicked", lambda *_: self.tache and self.tache.dest and ouvrir(self.tache.dest))
        self.b_recopier = bouton("Recopier les échecs")
        self.b_recopier.connect("clicked", self.recopier_echecs)
        self.b_details = bouton("Détails")
        self.b_details.connect("clicked", self.details)
        for b in (self.b_dest, self.b_recopier, self.b_details):
            bb.append(b)
        contenu_bilan.append(bb)
        self.bilan.set_visible(False)
        gauche.append(self.bilan)

        # colonne droite : « À suivre » puis « Fichiers traités », en listes
        # encadrées (boxed-list, maquette écran 1)
        self.l_file_titre = lbl("À suivre", "heading")
        droite.append(self.l_file_titre)
        defilement_file = Gtk.ScrolledWindow(min_content_height=80, max_content_height=200)
        defilement_file.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        self.lb_file = Gtk.ListBox(selection_mode=Gtk.SelectionMode.NONE)
        self.lb_file.add_css_class("boxed-list")
        defilement_file.set_child(self.lb_file)
        droite.append(defilement_file)
        # Première rangée PERMANENTE de la liste « À suivre » : le switch de
        # pause de file (maj_file vide la liste en la préservant).
        self.rangee_pause = Gtk.Box(spacing=10)
        marges(self.rangee_pause, 10)
        self.sw_pause_file = Gtk.Switch(valign=Gtk.Align.CENTER)
        self.sw_pause_file.connect("notify::active", lambda s, _p: app.file.mettre_en_pause(s.get_active()))
        self.rangee_pause.append(self.sw_pause_file)
        self.rangee_pause.append(lbl("Ne pas lancer les opérations suivantes (celle en cours continue)", wrap=True))
        # Gtk.ListBox enveloppe chaque enfant dans un ListBoxRow : on pose la
        # rangée explicitement pour que maj_file puisse la reconnaître et la
        # préserver en vidant la liste.
        self.rangee_pause_row = Gtk.ListBoxRow()
        self.rangee_pause_row.set_child(self.rangee_pause)
        self.lb_file.append(self.rangee_pause_row)

        self.l_traites_titre = lbl("Fichiers traités", "heading")
        droite.append(self.l_traites_titre)
        defilement_traites = Gtk.ScrolledWindow(min_content_height=120, max_content_height=280)
        defilement_traites.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        self.lb_fichiers = Gtk.ListBox(selection_mode=Gtk.SelectionMode.NONE)
        self.lb_fichiers.add_css_class("boxed-list")
        defilement_traites.set_child(self.lb_fichiers)
        droite.append(defilement_traites)

        self.colonnes.set_visible(False)  # état vide au départ : StatusPage
        self._source_rafraichir = GLib.timeout_add(250, self.rafraichir)
        self.connect("destroy", lambda *_: GLib.source_remove(self._source_rafraichir))
        self.maj_file()

    # -- actions
    def basculer_pause(self, b):
        if not self.tache:
            return
        if b.get_active():
            self.tache.pause()
            b.set_label("Reprendre")
        else:
            self.tache.reprendre()
            b.set_label("Pause")

    def changer_limite(self, dd, _p):
        if self.tache and self.tache.etat == "en_cours":
            self.tache.limiter(LIMITES[dd.get_selected()][1])

    def annuler(self, _b):
        if self.tache and self.tache.etat == "en_cours":
            d = Gtk.AlertDialog(message="Annuler l'opération en cours ?",
                                detail="Les fichiers déjà copiés et vérifiés restent en place. "
                                       "En déplacement, aucun original n'est supprimé. "
                                       "Vous pourrez reprendre plus tard depuis l'historique.",
                                buttons=["Continuer", "Annuler l'opération"], cancel_button=0, default_button=0)
            d.choose(self, None, lambda dlg, res: dlg.choose_finish(res) == 1 and self.tache.annuler())

    def recopier_echecs(self, _b):
        # Lot D2 : en simulation, le champ « historique » de l'événement
        # « fin » indique le chemin que le mode RÉEL écrirait — fichier
        # INEXISTANT (note D1) : ne jamais le lire (le bouton est de toute
        # façon masqué dans terminer()).
        if (self.tache and not self.tache.simulation and self.tache.fin
                and self.tache.fin.get("historique")):
            try:
                hist = N.charger_historique(self.tache.fin["historique"])
            except (OSError, ValueError):
                return
            t = N.tache_recopier_echecs(hist)
            if t:
                self.app.ajouter(t)

    def details(self, _b):
        # Revue à froid D2 : garde dans le handler LUI-MÊME, pas seulement
        # la visibilité du bouton (défense en profondeur, comme
        # recopier_echecs) — une simulation ne laisse aucune entrée dans
        # l'historique (CA4). Comportement du mode réel strictement
        # inchangé (y compris tache None → historique sans sélection).
        if self.tache is not None and self.tache.simulation:
            return
        self.app.afficher_historique(self.tache and self.tache.id)

    # -- affichage
    def suivre(self, tache):
        self.tache = tache
        self.courbe.tache = tache
        self.nb_fichiers_vus = 0
        self.lb_fichiers.remove_all()
        self.b_pause.set_active(False)
        self.b_pause.set_label("Pause")
        lim = int(tache.options.get("limite", N.charger_config().get("limite", 0)) or 0)
        self.dd_limite.set_selected(next((i for i, x in enumerate(LIMITES) if int(x[1]) == lim), 0))
        self.bilan.set_visible(False)
        self.vue_vide.set_visible(False)
        self.colonnes.set_visible(True)
        self.l_titre.set_label(tache.titre)
        self.badge_simulation.set_visible(tache.simulation)
        self.l_dest.set_label(("vers " + tache.dest) if tache.dest else "")

    def ligne(self, cle, texte, visible=True):
        n, v = self.lignes[cle]
        n.set_visible(visible)
        v.set_visible(visible)
        if cle in self.cellules:
            self.cellules[cle].set_visible(visible)
        v.set_label(texte)

    def rafraichir(self):
        t = self.tache
        if not t:
            return True
        p = t.dernier
        en_cours = t.etat == "en_cours"
        for w in (self.b_pause, self.dd_limite, self.b_annuler):
            w.set_sensitive(en_cours)
        if p:
            total = max(p.get("total", 1), 1)
            frac = min(p.get("fait", 0) / total, 1.0)
            if en_cours:
                self.barre.set_fraction(frac)
                self.l_pct.set_label(f"{int(frac * 100)} %")
            phase = N.PHASES.get(p.get("phase"), "")
            if p.get("pause"):
                phase += " — en pause"
            if not p.get("plan_fini"):
                phase += " (inventaire en cours)"
            if en_cours:
                self.l_phase.set_label(phase)
            ec = p.get("en_cours") or []
            if ec:
                f = ec[0]
                self.ligne("fichier", f["nom"] + (f"  (+{len(ec) - 1} en parallèle)" if len(ec) > 1 else ""))
                pc = int(100 * f["fait"] / f["taille"]) if f["taille"] else 100
                self.ligne("ce_fichier", f"{pc} %  ({N.fmt_taille(f['fait'])} sur {N.fmt_taille(f['taille'])})")
            verif = p.get("phase") in ("verification", "nouvelle_copie")
            if t.mode == "verifier":
                self.ligne("donnees", f"{N.fmt_taille(p.get('verif_faits'))} vérifiés sur {N.fmt_taille(p.get('octets'))}")
            elif verif:
                self.ligne("donnees", f"{N.fmt_taille(p.get('verif_faits'))} vérifiés sur {N.fmt_taille(p.get('octets'))}")
            else:
                self.ligne("donnees", f"{N.fmt_taille(p.get('copie_faits'))} copiés sur {N.fmt_taille(p.get('octets'))}")
            self.ligne("fichiers", f"{p.get('fichiers_copies', 0)} copiés, {p.get('fichiers_verifies', 0)} vérifiés "
                                   f"sur {p.get('fichiers_total', 0)}")
            self.ligne("debit", f"{N.fmt_debit(p.get('debit'))}   (moyenne {N.fmt_debit(p.get('moyenne'))})")
            reste = f"environ {N.fmt_duree(p.get('restant'))} restantes" if p.get("restant") else "calcul…"
            self.ligne("temps", f"{N.fmt_duree(p.get('ecoule'))} écoulées, {reste}")
            e = p.get("erreurs", 0)
            self.ligne("erreurs", str(e))
            self.valeurs["erreurs"].set_css_classes(["cs-valeur", "cs-erreur"] if e else ["cs-valeur"])
            self.ligne("reseau", f"↓ {N.fmt_debit(p.get('reseau_rx'))}   ↑ {N.fmt_debit(p.get('reseau_tx'))}",
                       "reseau_rx" in p)
            att = p.get("attente", 0)
            self.ligne("attente", f"en attente de la source ou de la destination depuis {N.fmt_duree(att)} "
                                  "(connexion perdue ? le transfert reprendra seul)", att > 0)
            self.valeurs["attente"].set_css_classes(["cs-attente"])
            if p.get("phase") == "ecriture" and p.get("a_ecrire"):
                self.ligne("ce_fichier", f"reste {N.fmt_taille(p['a_ecrire'])} à écrire — ne débranchez pas le support")
        else:
            for c in self.lignes:
                self.ligne(c, "—", c not in ("reseau", "attente", "verrou"))
        # lot 4 — attente d'un verrou interprocessus : un autre processus
        # utilise ce chemin. Affichage sobre, une seule ligne.
        v = t.attente_verrou
        if v and en_cours:
            ecoule = max(0, int(time.time() - v.get("debut", time.time())))
            self.ligne("verrou", f"en attente du verrou de {v.get('chemin', '?')} "
                                  f"depuis {N.fmt_duree(ecoule)} (une autre opération utilise ce chemin)")
            self.valeurs["verrou"].set_css_classes(["cs-attente"])
        else:
            self.ligne("verrou", "—", False)
        self.courbe.queue_draw()
        # nouveaux fichiers
        nouveaux = t.fichiers[-50:] if len(t.fichiers) < self.nb_fichiers_vus else t.fichiers[self.nb_fichiers_vus:]
        self.nb_fichiers_vus = len(t.fichiers)
        for f in nouveaux[-50:]:
            r = Gtk.Box(spacing=8)
            marges(r, 8)
            r.append(lbl(os.path.basename(f["dst"]), ellipsize=Pango.EllipsizeMode.MIDDLE))
            r.get_first_child().set_hexpand(True)
            et = lbl(N.ETATS_FICHIER.get(f["etat"], f["etat"]), xalign=1.0, wrap=True)
            if f["etat"] in N.ETATS_ECHEC:
                et.add_css_class("cs-erreur")
                et.set_tooltip_text(f.get("message", ""))
            else:
                et.add_css_class("dim-label")
            r.append(et)
            self.lb_fichiers.prepend(r)
        n = 0
        enfant = self.lb_fichiers.get_first_child()
        while enfant:
            suivant = enfant.get_next_sibling()
            n += 1
            if n > 200:
                self.lb_fichiers.remove(enfant)
            enfant = suivant
        # question en attente
        if t.question and t.question is not self.question_affichee:
            self.question_affichee = t.question
            self.present()
            if t.question["q"] == "conflits":
                DialogueConflits(self, t, t.question).present(self)
            elif t.question["q"] == "miroir":
                DialogueMiroir(self, t, t.question).present(self)
            elif t.question["q"] == "backups":
                DialogueBackups(self, t, t.question).present(self)
        return True

    def terminer(self, t):
        if t is not self.tache:
            return
        f = t.fin or {}
        self.l_pct.set_label({"fini": "✓", "annule": "—"}.get(t.etat, "!"))
        self.barre.set_fraction(1.0 if t.etat == "fini" else self.barre.get_fraction())
        if t.etat == "erreur":
            texte = f.get("message", "Erreur inconnue.")
            self.l_phase.set_label("Erreur")
        elif t.simulation:
            # Lot D2 : bilan distinct — ce que le mode réel AURAIT fait,
            # rien n'a été écrit (N.resume_simulation ne lit jamais le
            # champ « historique » de « fin », fichier inexistant en
            # simulation, note D1).
            texte = N.resume_simulation(t)
            self.l_phase.set_label({
                "fini": "Simulation terminée : rien n'a été écrit",
                "annule": "Simulation annulée",
                "erreurs": "Simulation terminée avec des erreurs"}.get(t.etat, ""))
        else:
            texte = resume_fin(t)
            self.l_phase.set_label({"fini": "Terminé : tout est vérifié", "annule": "Annulé",
                                    "erreurs": "Terminé avec des erreurs"}.get(t.etat, ""))
        self.l_bilan.set_label(texte)
        # Lot D2 : pas de « Recopier les échecs » ni de « Détails » pour une
        # simulation — elle ne laisse aucune entrée dans l'historique (CA4).
        self.b_recopier.set_visible(t.etat == "erreurs" and t.mode != "verifier"
                                    and not t.simulation)
        self.b_details.set_visible(not t.simulation)
        self.b_dest.set_visible(bool(t.dest))
        self.bilan.set_visible(True)

    def maj_file(self):
        # vide la liste « À suivre » SAUF sa première rangée (switch de pause)
        enfant = self.lb_file.get_first_child()
        while enfant:
            suivant = enfant.get_next_sibling()
            if enfant is not self.rangee_pause_row:
                self.lb_file.remove(enfant)
            enfant = suivant
        attente = self.app.file.en_attente()
        self.l_file_titre.set_label(f"À suivre ({len(attente)})")
        if not attente:
            self.lb_file.append(marges(lbl("Aucune autre opération en attente.", "dim-label", wrap=True), 10))
        for t in attente:
            r = Gtk.Box(spacing=6)
            marges(r, 8)
            b = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, hexpand=True)
            lt = Gtk.Box(spacing=6)
            titre = lbl(t.titre, ellipsize=Pango.EllipsizeMode.END)
            titre.set_hexpand(True)
            lt.append(titre)
            if t.simulation:
                # Lot D2 : badge « Simulation » dans la file d'attente.
                badge = lbl("Simulation", "dim-label caption")
                badge.set_valign(Gtk.Align.CENTER)
                badge.set_tooltip_text("Dry-run : aucun fichier ne sera créé, modifié "
                                       "ou supprimé ; rien ne sera enregistré dans l'historique.")
                lt.append(badge)
            b.append(lt)
            b.append(lbl(("vers " + t.dest) if t.dest else "", "dim-label caption", ellipsize=Pango.EllipsizeMode.MIDDLE))
            r.append(b)
            for icone, aide, f in (("go-up-symbolic", "Monter", lambda _b, t=t: self.app.file.deplacer(t, -1)),
                                   ("go-down-symbolic", "Descendre", lambda _b, t=t: self.app.file.deplacer(t, 1)),
                                   ("window-close-symbolic", "Retirer de la file", lambda _b, t=t: self.app.file.retirer(t))):
                bt = Gtk.Button(icon_name=icone, tooltip_text=aide, valign=Gtk.Align.CENTER)
                bt.add_css_class("flat")
                bt.connect("clicked", f)
                r.append(bt)
            self.lb_file.append(r)
        self.sw_pause_file.set_active(self.app.file.en_pause)


def resume_fin(t):
    f = t.fin or {}
    morceaux = []
    if t.mode == "verifier":
        morceaux.append(f"{f.get('verifies', 0)} fichier(s) intacts.")
        if f.get("corrompus"):
            morceaux.append(f"⚠ {f['corrompus']} fichier(s) CORROMPU(S) : leur contenu a changé sans que leur date change.")
        if f.get("modifies"):
            morceaux.append(f"{f['modifies']} fichier(s) modifié(s) normalement depuis la copie (non vérifiés).")
        if f.get("sans_empreinte"):
            morceaux.append(f"{f['sans_empreinte']} fichier(s) sans empreinte enregistrée.")
    else:
        verbe = "déplacé(s)" if t.mode == "deplacer" else "copié(s)"
        morceaux.append(f"{f.get('verifies', 0)} fichier(s) {verbe} et vérifié(s) en {N.fmt_duree(f.get('duree'))}"
                        f" ({N.fmt_taille(f.get('octets'))}).")
        if f.get("deplaces_directement"):
            morceaux.append(f"{f['deplaces_directement']} élément(s) déplacé(s) instantanément (même disque).")
        if f.get("corriges"):
            morceaux.append(f"{f['corriges']} fichier(s) recopié(s) avec succès après une vérification ratée.")
        if f.get("sautes"):
            morceaux.append(f"{f['sautes']} fichier(s) déjà présent(s) laissé(s) tel(s) quel(s).")
        if f.get("exclus"):
            morceaux.append(f"{f['exclus']} fichier(s) exclu(s) (réglages).")
        if f.get("supprimes_miroir"):
            morceaux.append(f"Miroir : {f['supprimes_miroir']} élément(s) supprimé(s) de la destination.")
        if f.get("echecs"):
            morceaux.append(f"⚠ {f['echecs']} fichier(s) en échec"
                            + (" ; leurs originaux n'ont pas été supprimés." if t.mode == "deplacer" else "."))
            for x in (f.get("liste_echecs") or [])[:5]:
                morceaux.append(f"   • {os.path.basename(x['dst'])} : {x.get('message', '')}")
    for r in (f.get("remarques") or [])[:6]:
        morceaux.append("• " + r)
    if t.etat == "annule":
        morceaux.insert(0, "Opération annulée. Vous pouvez la reprendre depuis l'historique.")
    return "\n".join(morceaux)


# ------------------------------------------------------------ dialogues --

class DialogueConflits(Adw.AlertDialog):
    """Lot R1 — migré en Adw.AlertDialog (était un Gtk.Window modal).

    Contrat préservé : même information (exemples de conflits en
    liste, style retenu en revue du lot R1), mêmes choix radio (défaut issu de
    la config), même routage vers le moteur via Tache.repondre (« conflit »)
    pour « Continuer », fermeture = « Annuler l'opération » (close-response,
    comme le close-request d'avant) — Échap suit désormais la fermeture.
    DÉFAUT CHANGÉ (arbitrage utilisateur validé en revue R1) : « Annuler
    l'opération » est le bouton par défaut (suggested + default-response) au
    lieu de « Continuer » — Entrée annule l'opération au lieu d'appliquer la
    politique radio (qui peut être « tout remplacer ») ; Annuler préserve les
    fichiers déjà vérifiés (lot 1). Le clic sur « Continuer » route toujours
    la politique radio, inchangé. Le contenu riche passe par extra-child ;
    le dialogue défile tout seul si le contenu dépasse (vérifié par sonde)."""

    def __init__(self, parent, tache, q):
        super().__init__()
        self.tache = tache
        self.repondu = False
        self.set_title("Fichiers déjà présents")
        self.set_heading("Fichiers déjà présents")
        self.set_body(f"{q['n']} élément(s) existent déjà dans la destination.")
        b = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        b.set_margin_top(6)
        self.set_extra_child(b)
        # Exemples de conflits — style liste retenu en revue du lot R1 : nom
        # sur une ligne, détail « source : … · destination : … » en dessous.
        # Une grille 3 colonnes écrasait les noms sous GTK 4 (un label ellipsé
        # rapporte une largeur naturelle minimale : la colonne se calait sur
        # l'en-tête « Nom » — défaut déjà présent avant le lot R1, visible sur
        # la capture « avant ») et ne refluait pas à 360 px. Ici : nom ellipsé
        # au milieu (colonne flexible), détail en label enveloppé (reflow
        # parfait), toutes les informations sont conservées.
        for e in q.get("exemples", []):
            ligne = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
            nom = lbl(e["nom"] + ("/" if e.get("dossier") else ""),
                      ellipsize=Pango.EllipsizeMode.MIDDLE)
            nom.set_hexpand(True)
            ligne.append(nom)
            if e.get("dossier"):
                detail = (f"source : {N.fmt_date(e['date_src'])}"
                          f" · destination : {N.fmt_date(e['date_dst'])}")
            else:
                detail = (f"source : {N.fmt_taille(e['taille_src'])}, {N.fmt_date(e['date_src'])}"
                          f" · destination : {N.fmt_taille(e['taille_dst'])}, {N.fmt_date(e['date_dst'])}")
            ligne.append(lbl(detail, "dim-label caption", wrap=True))
            b.append(ligne)
        b.append(lbl("Que faire des fichiers déjà présents ?"))
        self.choix = {}
        groupe = None
        cfg = N.charger_config()
        defaut = cfg.get("conflit")
        for cle, texte in CONFLITS[1:]:
            cb = Gtk.CheckButton()
            cb.set_child(lbl(texte, wrap=True))
            if groupe:
                cb.set_group(groupe)
            groupe = groupe or cb
            cb.set_active(cle == (defaut if defaut != "demander" else "intelligent"))
            self.choix[cle] = cb
            b.append(cb)
            if cle == "intelligent":
                # Lot R1 : libellé AU-DESSUS de la liste (plus côte à côte) pour
                # que la ligne puisse rétrécir à 360 px sans défilement horizontal.
                ld = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4, margin_start=28)
                ld.append(lbl("Fichiers vraiment différents :", "dim-label"))
                self.dd_diff = Gtk.DropDown.new_from_strings([x[1] for x in DIFFERENTS])
                cles = [x[0] for x in DIFFERENTS]
                if cfg.get("conflit_different") in cles:
                    self.dd_diff.set_selected(cles.index(cfg["conflit_different"]))
                ld.append(self.dd_diff)
                b.append(ld)
                cb.connect("toggled", lambda c, w=ld: w.set_sensitive(c.get_active()))
        self.retenir = Gtk.CheckButton()
        self.retenir.set_child(lbl("Toujours faire ce choix (modifiable dans les préférences)", wrap=True))
        if tache.simulation:
            # Lot D2 (arbitrage utilisateur, après revue à froid) : case
            # GRISÉE en simulation — le choix ne serait de toute façon pas
            # persisté (voir valider) ; l'infobulle explique pourquoi il ne
            # sera pas mémorisé. Hors simulation : strictement inchangé.
            self.retenir.set_sensitive(False)
            self.retenir.set_tooltip_text(
                "Non enregistré pendant une simulation : ce choix vaudra pour "
                "cette opération simulée seulement, pas pour les prochaines "
                "copies réelles.")
        b.append(self.retenir)
        self.add_response("annuler", "Annuler l'opération")
        self.add_response("continuer", "Continuer")
        # Arbitrage utilisateur (revue R1) : Annuler par défaut — Entrée
        # annule l'opération au lieu d'appliquer la politique radio.
        self.set_response_appearance("annuler", Adw.ResponseAppearance.SUGGESTED)
        self.set_default_response("annuler")
        self.set_close_response("annuler")
        self.connect("response", self._sur_response)

    def _sur_response(self, _dlg, reponse):
        if reponse == "continuer":
            self.valider()
        else:
            self.annuler()

    def valider(self, _b=None):
        if self.repondu:
            return
        cle = next((k for k, c in self.choix.items() if c.get_active()), "intelligent")
        diff = DIFFERENTS[self.dd_diff.get_selected()][0]
        # Lot D2 (arbitrage utilisateur, après revue à froid) : en SIMULATION,
        # le choix n'est PAS persisté dans config.json, même si la case est
        # cochée (elle est de toute façon grisée, cf. __init__ — double
        # couche). Justification : persister une politique de conflit choisie
        # pendant un dry-run changerait le comportement des futures
        # opérations RÉELLES (ex. « tout remplacer » cochée « toujours » en
        # simulation → les prochaines vraies copies écraseraient sans
        # redemander). Le choix reste actif pour la réponse envoyée au
        # moteur (session en cours). Hors simulation : inchangé.
        if self.retenir.get_active() and not self.tache.simulation:
            cfg = N.charger_config()
            cfg["conflit"] = cle
            cfg["conflit_different"] = diff
            N.enregistrer_config(cfg)
        self.repondu = True
        self.tache.repondre("conflit", f"{cle}:{diff}" if cle == "intelligent" else cle)

    def annuler(self):
        if not self.repondu:
            self.repondu = True
            self.tache.annuler()


class DialogueMiroir(Adw.AlertDialog):
    """Lot R1 — migré en Adw.AlertDialog (était un Gtk.Window modal 620x460).

    Contrat strictement préservé : même information (compte + liste des
    éléments en trop), même routage via Tache.repondre (« miroir »), « Ne rien
    supprimer » reste le bouton par défaut (suggested) et la réponse de
    fermeture (close-response = ancien close-request) ; « Supprimer … » reste
    destructif. Échap suit désormais la fermeture (= ne rien supprimer, défaut
    sûr). La liste défile dans le dialogue (son extra-child est dans la zone
    défilante native) ; le TextView passe en wrap pour satisfaire le reflow
    360 px (avant : défilement horizontal possible)."""

    def __init__(self, parent, tache, q):
        super().__init__()
        self.tache = tache
        self.repondu = False
        self.set_title("Miroir : éléments en trop")
        self.set_heading(f"{q['n']} élément(s) de la destination n'existent plus dans la source.")
        self.set_body("En mode miroir, ils sont supprimés de la destination. Vérifiez la liste : "
                      "cette suppression est définitive.")
        tv = Gtk.TextView(editable=False, monospace=True, cursor_visible=False,
                          wrap_mode=Gtk.WrapMode.WORD_CHAR)
        liste = q.get("liste", [])
        txt = "\n".join(liste)
        if q["n"] > len(liste):
            txt += f"\n… et {q['n'] - len(liste)} autre(s)"
        tv.get_buffer().set_text(txt)
        self.set_extra_child(tv)
        self.add_response("non", "Ne rien supprimer")
        self.add_response("oui", f"Supprimer {q['n']} élément(s)")
        self.set_response_appearance("non", Adw.ResponseAppearance.SUGGESTED)
        self.set_response_appearance("oui", Adw.ResponseAppearance.DESTRUCTIVE)
        self.set_default_response("non")
        self.set_close_response("non")
        self.connect("response", self._sur_response)

    def _sur_response(self, _dlg, r):
        if not self.repondu:
            self.repondu = True
            self.tache.repondre("miroir", r)


class DialogueBackups(Adw.AlertDialog):
    """Lot R2 — sauvegardes orphelines `.mimicopy-backup-*` dans la
    destination, migré en Adw.AlertDialog (était un Gtk.Window modal
    620 px), style maquette écran 3.

    Contrat strictement préservé : mêmes informations (compteurs
    EXHAUSTIFS du moteur pilotant les libellés, liste tronquée à 100
    entrées avec ligne de détail par entrée), même routage vers le moteur
    via Tache.repondre (« backups », restaurer/supprimer/ignorer),
    « Ignorer » action suggérée ET par défaut, fermer (croix, Échap)
    équivaut à « Ignorer » — cette question n'annule jamais l'opération —,
    et le clic sur « Supprimer » n'envoie RIEN : il ouvre
    DialogueConfirmationSuppression PAR-DESSUS ce dialogue, seule sa
    confirmation envoyant « backups supprimer » via la garde « repondu »
    de CE dialogue. Les règles de sécurité sont appliquées par le moteur ;
    l'interface ne fait que les refléter (N.actions_backups, libellés par
    les fonctions pures N.libelles_backups / N.pluriel, inchangées).

    Choix de conception (chaque point vérifié par sonde sur backend
    broadway headless, gtk4-broadwayd) :
    - PAS de réponses natives d'Adw.AlertDialog : une réponse native ferme
      automatiquement le dialogue (sonde : clic sur une réponse → signaux
      « closed » puis « response »). Or « Supprimer » doit ouvrir la
      confirmation sans fermer ce dialogue ni rien envoyer. Les trois
      actions sont donc des boutons personnalisés dans l'extra-child.
    - Rangée de boutons RESPONSIVE (CA-R4) : Adw.WrapBox (libadwaita
      1.9) passe à la ligne quand la largeur manque (sonde : à 372 px,
      « Supprimer » passe déjà à la ligne ; largeur minimale mesurée du
      dialogue : 300 px ≤ 360). L'ancien alignement à droite est conservé
      (justify = RIGHT).
    - Échap/fermeture = « Ignorer » : AdwDialog ferme nativement sur Échap
      (sonde : action window.close de la fenêtre interne) et émet « closed »
      sur TOUT chemin de fermeture (croix, Échap, close()) ; le
      gestionnaire « closed » envoie « ignorer » si aucune réponse n'a été
      donnée. La garde « repondu » garantit exactement un envoi au moteur,
      quel que soit le chemin.
    - Défaut = « Ignorer » : widget par défaut du dialogue (Entrée l'active,
      set_default_widget natif d'Adw.Dialog) ET focus initial via la
      propriété native « focus-widget » d'Adw.Dialog (set_focus, existe
      depuis libadwaita 1.5), déclarée dans __init__ : le dialogue donne le
      focus à ce widget lors de sa présentation — vérifié par exécution
      (broadway, dialogue présenté seul) : après present(),
      b_ignorer.has_focus() est vrai et get_focus() rend le bouton.
      Chaîne Tab mesurée par exécution (déplacement de focus natif,
      gtk_widget_move_focus répliqué) : Ignorer → Restaurer → Supprimer →
      rows de la liste (ListBoxRow focusables, dans l'ordre de la liste) →
      retour à Ignorer ; Maj+Tab inverse le cycle. L'en-tête du dialogue
      (gizmo natif invisible, sans bouton fermer) n'entre pas dans la chaîne.
    - Acquis fix-ui préservé sous une forme adaptée : la liste défile dans
      une ScrolledWindow à hauteur minimale de 240 px (set_min_content_height,
      bornée à 360 px pour que les explications et les boutons restent
      visibles), et la ligne de détail de chaque entrée est un label
      ENVELOPPÉ (wrap) — jamais coupée, lisible à 360 px sans défilement
      horizontal (l'ancienne version l'ellipsait sur une ligne).
    - Confirmation PAR-DESSUS ce dialogue : present(parent=self) — sonde :
      la fenêtre de la confirmation est transitoire pour la fenêtre de ce
      dialogue, modale, et prend le focus ; à sa fermeture, ce dialogue
      reste intact."""

    def __init__(self, parent, tache, q):
        super().__init__()
        self.tache = tache
        self.repondu = False
        self._confirmation = None
        self.set_title("Sauvegardes orphelines")
        actions = N.actions_backups(q)
        # Libellés calculés en fonction pure (N.libelles_backups, défaut UI 3 :
        # accords en nombre « 1 sauvegarde » / « N sauvegardes »), testés sans
        # GTK dans tests/test_noyau.py.
        libelles = N.libelles_backups(actions)
        total = actions["total"]
        n_restaurer = actions["n_restaurer"]    # exhaustif (n_absentes)
        n_supprimer = actions["n_supprimer"]    # exhaustif (n_presentes)
        n_protegees = actions["n_protegees"]
        self.set_heading(libelles["titre"])
        self.set_body("Ces fichiers restent d'une opération interrompue : ils contiennent "
                      "peut-être la seule copie d'un original.")
        b = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        self.set_extra_child(b)
        # Liste encadrée (maquette écran 3) : chaque entrée sur deux lignes,
        # nom en chasse fixe puis ligne de détail TOUJOURS visible
        # (destination + état de sécurité + taille + date).
        sw = Gtk.ScrolledWindow()
        sw.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        # Acquis fix-ui (défaut UI 1) préservé : sans hauteur minimale, la
        # zone de liste était allouée sous la coupe et la ligne de détail
        # jamais dessinée. 240 px rend lisibles sans manipulation les 1 à 3
        # premières entrées ; au-delà la liste défile (bornée à 360 px pour
        # garder explications et boutons visibles).
        sw.set_min_content_height(240)
        sw.set_max_content_height(360)
        lb = Gtk.ListBox(selection_mode=Gtk.SelectionMode.NONE)
        lb.add_css_class("boxed-list")
        for e in (q.get("liste") or []):
            if not isinstance(e, dict):
                continue
            r = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
            marges(r, 10)
            r.append(lbl(e.get("backup", "?"), "cs-mono",
                         ellipsize=Pango.EllipsizeMode.MIDDLE))
            if e.get("absente") is True:
                etat, classe = "destination absente : restaurable", "cs-restaurable"
            elif e.get("supprimable") is True:
                etat, classe = "destination présente (fichier) : supprimable", "dim-label"
            else:
                etat, classe = "protégée (destination non fichier ou état inconnu)", "dim-label"
            r.append(lbl(f"→ {e.get('destination', '?')} — {etat} "
                         f"({N.fmt_taille(e.get('taille'))}, {N.fmt_date(e.get('date'))})",
                         f"caption {classe}", wrap=True))
            lb.append(r)
        if total > len(q.get("liste") or []):
            lb.append(marges(lbl(f"… et {N.pluriel(total - len(q.get('liste') or []), 'autre')}",
                                 "dim-label"), 10))
        sw.set_child(lb)
        b.append(sw)
        # Ce que chaque action fera — et ne fera pas (compteurs exhaustifs).
        if n_restaurer:
            b.append(lbl(libelles["restaurer"], "dim-label", wrap=True))
        if n_supprimer:
            b.append(lbl(libelles["supprimer"], "dim-label", wrap=True))
        if n_protegees:
            b.append(lbl(libelles["protegees"], "dim-label", wrap=True))
        # Rangée de boutons responsive (CA-R4) : Adw.WrapBox empile les
        # boutons sur plusieurs lignes quand la largeur manque.
        wb = Adw.WrapBox()
        wb.set_justify(Gtk.Justification.RIGHT)
        wb.set_child_spacing(8)
        wb.set_line_spacing(8)
        self.b_ignorer = bouton("Ignorer", "suggested-action")
        self.b_ignorer.connect("clicked", lambda *_: self.repondre("ignorer"))
        wb.append(self.b_ignorer)
        if n_restaurer:
            self.b_restaurer = bouton(libelles["bouton_restaurer"])
            self.b_restaurer.connect("clicked", lambda *_: self.repondre("restaurer"))
            wb.append(self.b_restaurer)
        if n_supprimer:
            self.b_supprimer = bouton(libelles["bouton_supprimer"], "destructive-action")
            # Revue 10 (F) : le clic n'envoie rien — il ouvre la confirmation.
            self.b_supprimer.connect("clicked", lambda *_: self.confirmer_suppression(n_supprimer))
            wb.append(self.b_supprimer)
        b.append(wb)
        # Fermeture (croix, Échap — natifs AdwDialog) = « Ignorer » : le
        # signal « closed » couvre tous les chemins de fermeture.
        self.connect("closed", self._sur_closed)
        # Défaut = « Ignorer » : widget par défaut (Entrée) + focus initial
        # via la propriété native « focus-widget » d'Adw.Dialog (set_focus,
        # libadwaita ≥ 1.5) : déclarée ici, le dialogue focusse ce widget à
        # sa présentation (vérifié par exécution sur broadway).
        self.set_default_widget(self.b_ignorer)
        self.set_focus(self.b_ignorer)

    def _sur_closed(self, *_):
        """Échap / croix / fermeture : équivaut à « Ignorer » — rien d'autre
        n'est envoyé. Si une réponse a déjà été donnée (garde « repondu »,
        y compris via la confirmation de suppression), ne rien faire."""
        if not self.repondu:
            self.repondu = True
            self.tache.repondre("backups", "ignorer")

    def confirmer_suppression(self, n_supprimer):
        """Revue 10 (F) : ouvre le dialogue de confirmation séparé
        PAR-DESSUS ce dialogue (present(parent=self)) ; seule sa
        confirmation enverra « backups supprimer » au moteur, via la garde
        « repondu » de ce dialogue. Garde anti-double : une confirmation
        déjà ouverte n'en ouvre pas une seconde."""
        if self._confirmation is not None:
            return
        d = DialogueConfirmationSuppression(self, n_supprimer)
        self._confirmation = d
        d.connect("closed", lambda *_: setattr(self, "_confirmation", None))
        d.present(self)

    def repondre(self, r):
        if not self.repondu:
            self.repondu = True
            self.tache.repondre("backups", r)
        self.close()


class DialogueConfirmationSuppression(Adw.AlertDialog):
    """Lot 10 (revue 10, F) — confirmation séparée avant toute suppression,
    migrée en Adw.AlertDialog au lot R1 (était un Gtk.Window modal).

    Contrat strictement préservé : le clic sur « Supprimer » du
    DialogueBackups n'envoie rien au moteur ; seule la confirmation de CE
    dialogue envoie « backups supprimer » (via la garde « repondu » du
    dialogue parent). Libellés calculés par la fonction pure
    N.libelles_confirmation_suppression (inchangée). Bouton par défaut =
    Annuler (suggested) ; Échap/fermeture = annuler (close-response) : aucune
    réponse envoyée, le moteur attend toujours sa réponse à la question
    « backups ». Titre « Confirmation » (accord maquette écran 4 — et
    cohérent avec la branche fix-ui en attente de fusion)."""

    def __init__(self, parent, n_supprimer):
        super().__init__()
        self.parent_dialogue = parent
        libelles = N.libelles_confirmation_suppression(n_supprimer)
        self.set_title("Confirmation")
        self.set_heading(libelles["titre"])
        self.set_body("Cette action est IRRÉVERSIBLE. Seules les sauvegardes dont la "
                      "destination existe en fichier régulier seront supprimées ; celles dont "
                      "la destination est absente (seule copie de l'original) ou non fichier "
                      "(dossier, lien…) sont conservées par le moteur, quoi qu'il arrive.")
        self.add_response("annuler", libelles["bouton_annuler"])
        self.add_response("supprimer", libelles["bouton_confirmer"])
        self.set_response_appearance("annuler", Adw.ResponseAppearance.SUGGESTED)
        self.set_response_appearance("supprimer", Adw.ResponseAppearance.DESTRUCTIVE)
        self.set_default_response("annuler")
        self.set_close_response("annuler")
        self.connect("response", self._sur_response)

    def _sur_response(self, _dlg, reponse):
        if reponse == "supprimer":
            # Passe par le dialogue parent : sa garde « repondu » empêche toute
            # double réponse si le dialogue principal a déjà été fermé entre-temps.
            self.parent_dialogue.repondre("supprimer")
        # « annuler » (bouton, Échap, fermeture) : rien à envoyer.


# --------------------------------------------------------------- coller --

class FenetreColler(Gtk.ApplicationWindow):
    """Lit les fichiers copiés (Ctrl+C) ou coupés (Ctrl+X) dans Fichiers et les
    colle avec vérification. Le presse-papiers n'est lisible que par une
    fenêtre active : c'est pour cela que cette fenêtre s'ouvre.

    Lot R2 — chrome au style Adw coherent avec le reste de l'application
    (outiller_fenetre : Adw.ToolbarView + Adw.HeaderBar native, comme Notes
    et Licence au lot R1) ; actions et routage STRICTEMENT inchangés
    (lecture du presse-papiers au « map », radio Copier/Déplacer, destinations
    favorites, « Choisir un dossier… », lancer() → app.ajouter(N.Tache)).
    Contenu dans une ScrolledWindow sans défilement horizontal et libellés
    de favoris ellipsés (infobulle = chemin complet) pour le reflow 360 px
    (CA-R4). Échap ferme la fenêtre (cohérent avec les fenêtres du lot R1 ;
    aucune réponse moteur n'est en jeu ici)."""

    def __init__(self, app, dest=None):
        super().__init__(application=app, title="Coller avec Mimicopy")
        self.app = app
        self.dest = dest
        self.chemins = []
        self.set_default_size(520, -1)
        vue = outiller_fenetre(self, "Coller")
        sw = Gtk.ScrolledWindow()
        sw.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        vue.set_content(sw)
        b = marges(Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12))
        sw.set_child(b)
        self.l_info = lbl("Lecture du presse-papiers…", "heading", wrap=True)
        b.append(self.l_info)
        self.l_liste = lbl("", "dim-label", wrap=True)
        b.append(self.l_liste)
        bm = Gtk.Box(spacing=12)
        self.r_copier = Gtk.CheckButton(label="Copier")
        self.r_deplacer = Gtk.CheckButton(label="Déplacer", group=self.r_copier)
        self.r_copier.set_active(True)
        bm.append(self.r_copier)
        bm.append(self.r_deplacer)
        b.append(bm)
        # Lot D2 : lancer en simulation (dry-run) depuis la fenêtre de
        # collage — composant existant (CheckButton), pas de refonte UI.
        self.c_simulation = Gtk.CheckButton(
            label="Simulation : voir ce qui serait fait, sans rien écrire")
        self.c_simulation.set_tooltip_text(
            "Aucune création, modification ou suppression de fichier ; les actions qui "
            "auraient été faites sont affichées dans le bilan. Rien n'est enregistré "
            "dans l'historique.")
        b.append(self.c_simulation)
        b.append(lbl("Vers :", "dim-label"))
        self.boite_dest = Gtk.FlowBox(selection_mode=Gtk.SelectionMode.NONE, max_children_per_line=3)
        for fav in N.charger_config()["favoris"]:
            # Libellé ellipsé (infobulle = chemin complet) : un nom de
            # favori long ne doit pas imposer sa largeur (reflow 360 px).
            bt = Gtk.Button(tooltip_text=fav)
            bt.set_child(lbl(os.path.basename(fav.rstrip("/")) or fav,
                             ellipsize=Pango.EllipsizeMode.END))
            bt.connect("clicked", lambda _b, d=fav: self.lancer(d))
            self.boite_dest.append(bt)
        autre = Gtk.Button(label="Choisir un dossier…")
        autre.connect("clicked", lambda *_: choisir_dossier(self, "Coller vers…", self.lancer))
        self.boite_dest.append(autre)
        b.append(self.boite_dest)
        fermer_sur_echap(self)
        self.connect("map", lambda *_: GLib.timeout_add(150, self.lire))

    def lire(self):
        cb = Gdk.Display.get_default().get_clipboard()
        formats = cb.get_formats()
        for mime in ("x-special/gnome-copied-files", "text/uri-list"):
            if formats.contain_mime_type(mime):
                cb.read_async([mime], GLib.PRIORITY_DEFAULT, None, self._flux)
                return False
        cb.read_text_async(None, self._texte)
        return False

    def _flux(self, cb, res):
        try:
            flux, _mime = cb.read_finish(res)
        except GLib.Error:
            return self._afficher("")
        sortie = Gio.MemoryOutputStream.new_resizable()

        def fini(s, r):
            try:
                s.splice_finish(r)
                self._afficher(s.steal_as_bytes().get_data().decode("utf-8", "replace"))
            except GLib.Error:
                self._afficher("")

        sortie.splice_async(flux, Gio.OutputStreamSpliceFlags.CLOSE_SOURCE | Gio.OutputStreamSpliceFlags.CLOSE_TARGET,
                            GLib.PRIORITY_DEFAULT, None, fini)

    def _texte(self, cb, res):
        try:
            self._afficher(cb.read_text_finish(res) or "")
        except GLib.Error:
            self._afficher("")

    def _afficher(self, texte):
        mode, self.chemins = N.chemins_depuis_presse_papiers(texte)
        self.chemins = [c for c in self.chemins if os.path.lexists(c)]
        if not self.chemins:
            self.l_info.set_label("Rien à coller : copiez d'abord des fichiers dans Fichiers (Ctrl+C ou Ctrl+X).")
            self.boite_dest.set_sensitive(False)
            return
        (self.r_deplacer if mode == "deplacer" else self.r_copier).set_active(True)
        self.l_info.set_label(f"{len(self.chemins)} élément(s) {'coupé(s)' if mode == 'deplacer' else 'copié(s)'}")
        self.l_liste.set_label("\n".join(os.path.basename(c) for c in self.chemins[:6])
                               + (f"\n… et {len(self.chemins) - 6} autre(s)" if len(self.chemins) > 6 else ""))
        if self.dest:
            self.lancer(self.dest)

    def lancer(self, dest):
        if not self.chemins:
            return
        mode = "deplacer" if self.r_deplacer.get_active() else "copier"
        # Lot D2 : case « Simulation » → dry-run (option portée par la tâche,
        # comme « miroir » ; absente du dict en mode réel, inchangé).
        options = {"simulation": True} if self.c_simulation.get_active() else None
        self.app.ajouter(N.Tache(mode, self.chemins, dest, options))
        self.destroy()


# ----------------------------------------------------------- historique --

class Ligne(GObject.Object):
    def __init__(self, f):
        super().__init__()
        self.f = f


class FenetreHistorique(Gtk.ApplicationWindow):
    """Historique des opérations : liste à gauche, détail à droite.

    Lot R3 — style Adw : chrome outiller_fenetre (ToolbarView + HeaderBar
    native), liste des opérations en liste encadrée (boxed-list), actions du
    détail dans un Adw.WrapBox (reflow 360 px, CA-R4). Disposition responsive
    native (Adw.WrapBox + largeurs minimales des deux volets) : liste et
    détail côte à côte au-delà de ~632 px de contenu, empilés en dessous —
    remplace le Gtk.Paned horizontal, dont la somme des largeurs minimales
    des deux volets rendait le reflow 360 px impossible (la poignée de
    redimensionnement est perdue : écart de forme signalé dans le rapport du
    lot). Échap ferme la fenêtre (cohérence clavier R1/R2).

    TOUTES les actions existantes sont préservées (prouvées par exécution —
    tests/test_refonte_r3.py) : actualiser, « Vérifier un dossier… », filtre
    « Tous les fichiers / Seulement les problèmes », ouvrir la destination,
    recopier les échecs, reprendre, revérifier, exporter (CSV), supprimer de
    l'historique.
    """

    def __init__(self, app):
        super().__init__(application=app, title="Historique — Mimicopy")
        self.app = app
        self.set_default_size(1000, 640)
        self.hist = None
        vue = outiller_fenetre(self, "Historique")
        colonnes = Adw.WrapBox()
        colonnes.set_child_spacing(12)
        colonnes.set_line_spacing(12)
        marges(colonnes, 12)
        vue.set_content(colonnes)

        gauche = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6, hexpand=True, vexpand=True)
        gauche.set_size_request(300, -1)
        barre = Gtk.Box(spacing=6)
        maj = Gtk.Button(icon_name="view-refresh-symbolic", tooltip_text="Actualiser")
        maj.connect("clicked", lambda *_: self.charger())
        barre.append(maj)
        verif = bouton("Vérifier un dossier…")
        verif.set_tooltip_text("Recalcule les empreintes enregistrées pour détecter une corruption")
        verif.connect("clicked", lambda *_: choisir_dossier(
            self, "Vérifier l'intégrité d'un dossier", lambda p: app.ajouter(N.Tache("verifier", [p]))))
        barre.append(verif)
        gauche.append(barre)
        defilement = Gtk.ScrolledWindow(vexpand=True)
        defilement.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        self.lb = Gtk.ListBox()
        self.lb.add_css_class("boxed-list")
        self.lb.connect("row-selected", self.selection)
        defilement.set_child(self.lb)
        gauche.append(defilement)
        colonnes.append(gauche)

        droite = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10, hexpand=True, vexpand=True)
        droite.set_size_request(320, -1)
        self.l_titre = lbl("Choisissez une opération à gauche.", "heading", wrap=True)
        self.l_resume = lbl("", wrap=True, selectable=True)
        droite.append(self.l_titre)
        droite.append(self.l_resume)
        self.actions = Adw.WrapBox()
        self.actions.set_child_spacing(8)
        self.actions.set_line_spacing(8)
        self.boutons = {}
        for cle, texte in (("ouvrir", "Ouvrir la destination"), ("recopier", "Recopier les échecs"),
                           ("reprendre", "Reprendre"), ("reverifier", "Revérifier"),
                           ("csv", "Exporter (CSV)"), ("supprimer", "Supprimer de l'historique")):
            bt = bouton(texte)
            bt.connect("clicked", self.action, cle)
            self.boutons[cle] = bt
            self.actions.append(bt)
        self.actions.set_visible(False)
        droite.append(self.actions)
        filtre = Gtk.Box(spacing=8)
        filtre.append(lbl("Afficher :", "dim-label"))
        self.dd_filtre = Gtk.DropDown.new_from_strings(["Tous les fichiers", "Seulement les problèmes"])
        self.dd_filtre.connect("notify::selected", lambda *_: self.remplir_fichiers())
        filtre.append(self.dd_filtre)
        droite.append(filtre)

        self.store = Gio.ListStore(item_type=Ligne)
        cv = Gtk.ColumnView(model=Gtk.NoSelection(model=self.store), vexpand=True)
        for titre, fn, expand in (("Fichier", lambda f: f["dst"], True),
                                  ("Taille", lambda f: N.fmt_taille(f["taille"]), False),
                                  ("État", lambda f: N.ETATS_FICHIER.get(f["etat"], f["etat"]), False),
                                  ("Empreinte", lambda f: (f.get("h_dst") or f.get("h_src") or "")[:16], False)):
            fac = Gtk.SignalListItemFactory()
            fac.connect("setup", lambda _f, it: it.set_child(lbl(ellipsize=Pango.EllipsizeMode.START)))
            fac.connect("bind", self._lier, fn)
            col = Gtk.ColumnViewColumn(title=titre, factory=fac)
            col.set_expand(expand)
            col.set_resizable(True)
            cv.append_column(col)
        defilement_fichiers = Gtk.ScrolledWindow(vexpand=True)
        defilement_fichiers.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        defilement_fichiers.set_child(cv)
        droite.append(defilement_fichiers)
        colonnes.append(droite)
        fermer_sur_echap(self)
        self.charger()

    @staticmethod
    def _lier(_fac, it, fn):
        f = it.get_item().f
        l = it.get_child()
        l.set_label(fn(f))
        l.set_tooltip_text(f.get("message") or f["src"])
        l.set_css_classes(["cs-erreur"] if f["etat"] in N.ETATS_ECHEC else [])

    def charger(self, choisir_id=None):
        self.lb.remove_all()
        self.resumes = N.lister_historique()
        for d in self.resumes:
            r = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
            marges(r, 8)
            res = d.get("resultat")
            etiquette = {"ok": "✓ réussi", "erreurs": "⚠ erreurs", "annule": "annulé",
                         "en_cours": "interrompu ou en cours"}.get(res, res)
            l1 = Gtk.Box(spacing=8)
            l1.append(lbl(N.titre_operation(d), ellipsize=Pango.EllipsizeMode.END))
            l1.get_first_child().set_hexpand(True)
            e = lbl(etiquette, xalign=1)
            e.add_css_class("cs-ok" if res == "ok" else "cs-erreur" if res == "erreurs" else "dim-label")
            l1.append(e)
            r.append(l1)
            c = d.get("compteurs", {})
            r.append(lbl(f"{N.fmt_date(d.get('debut'))} · {N.fmt_taille(c.get('octets'))} · "
                         f"{N.fmt_duree(d.get('duree'))}" + (f" · vers {d['dest']}" if d.get("type") != "verification" else ""),
                         "dim-label caption", ellipsize=Pango.EllipsizeMode.MIDDLE))
            self.lb.append(r)
        if choisir_id:
            for i, d in enumerate(self.resumes):
                if d.get("id") == choisir_id:
                    self.lb.select_row(self.lb.get_row_at_index(i))

    def selection(self, _lb, row):
        if row is None:
            return
        d = self.resumes[row.get_index()]
        try:
            self.hist = N.charger_historique(d["chemin"])
            self.hist["chemin"] = d["chemin"]
        except (OSError, ValueError) as e:
            self.l_titre.set_label("Historique illisible")
            self.l_resume.set_label(str(e))
            return
        h = self.hist
        c = h.get("compteurs", {})
        self.l_titre.set_label(N.titre_operation(h))
        lignes = [f"Le {N.fmt_date(h.get('debut'))}, durée {N.fmt_duree(h.get('duree'))}, empreinte {h.get('algo')}"
                  + (", vérification stricte" if h.get("strict") else "")]
        if h.get("type") != "verification":
            lignes.append("Vers : " + h.get("dest", ""))
        lignes.append("Sources : " + ", ".join(h.get("sources", [])[:5]) + (" …" if len(h.get("sources", [])) > 5 else ""))
        lignes.append(", ".join(f"{v} {k.replace('_', ' ')}" for k, v in c.items() if v and k != "octets"))
        if h.get("application"):
            lignes.append(f"Mimicopy {h['application']}")
        lignes += ["• " + r for r in h.get("remarques", [])[:8]]
        self.l_resume.set_label("\n".join(lignes))
        verif = h.get("type") == "verification"
        self.boutons["ouvrir"].set_visible(not verif)
        self.boutons["recopier"].set_visible(not verif and any(f["etat"] in ("echec_copie", "echec_verif") for f in h.get("fichiers", [])))
        self.boutons["reprendre"].set_visible(not verif and h.get("resultat") in ("annule", "en_cours"))
        self.boutons["reverifier"].set_visible(not verif)
        self.actions.set_visible(True)
        self.remplir_fichiers()

    def remplir_fichiers(self):
        self.store.remove_all()
        if not self.hist:
            return
        seulement = self.dd_filtre.get_selected() == 1
        # « corrige » reste visible parmi les problèmes (recopié après échec) ;
        # « modifie » est déjà couvert par ETATS_ECHEC depuis le lot 7.
        fichiers = [f for f in self.hist.get("fichiers", [])
                    if not seulement or f["etat"] in N.ETATS_ECHEC or f["etat"] == "corrige"]
        self.store.splice(0, 0, [Ligne(f) for f in fichiers])

    def action(self, _b, cle):
        h = self.hist
        if not h:
            return
        if cle == "ouvrir":
            ouvrir(h.get("dest", "/"))
        elif cle in ("recopier", "reprendre", "reverifier"):
            fn = {"recopier": N.tache_recopier_echecs, "reprendre": N.tache_reprendre,
                  "reverifier": N.tache_reverifier}[cle]
            t = fn(h)
            if t:
                self.app.ajouter(t)
            else:
                alerte(self, "Rien à faire", "Les fichiers concernés n'existent plus.")
        elif cle == "csv":
            d = Gtk.FileDialog(title="Exporter le rapport", initial_name=f"rapport-{h['id']}.csv")

            def fini(dlg, res):
                try:
                    f = dlg.save_finish(res)
                except GLib.Error:
                    return
                if f and f.get_path():
                    N.exporter_csv(h, f.get_path())

            d.save(self, None, fini)
        elif cle == "supprimer":
            try:
                os.remove(h["chemin"])
            except OSError:
                pass
            self.hist = None
            self.store.remove_all()
            self.actions.set_visible(False)
            self.l_titre.set_label("Supprimé de l'historique.")
            self.l_resume.set_label("")
            self.charger()


# ----------------------------------------------------------- préférences --

class FenetrePreferences(Gtk.ApplicationWindow):
    """Réglages de Mimicopy.

    Lot R3 — style Adw : chrome outiller_fenetre (ToolbarView + HeaderBar
    native), réglages en Adw.PreferencesGroup / Adw.ActionRow / Adw.ComboRow
    (listes encadrées natives). Échap ferme la fenêtre (cohérence clavier
    R1/R2).

    TOUTES les actions et la validation sont préservées (prouvées par
    exécution — tests/test_refonte_r3.py) : chaque réglage écrit sa clé via
    maj() → N.enregistrer_config et la validation reste celle de
    N.charger_config (BORNES/CHOIX dans cs_noyau, intouché) ; interrupteurs
    (dont l'autostart de l'icône), nombres bornés, listes de choix, motifs
    d'exclusion, destinations favorites (ajouter / monter / descendre /
    retirer), ouverture du dossier de l'historique, À propos.
    """

    def __init__(self, app):
        super().__init__(application=app, title="Préférences — Mimicopy")
        self.app = app
        self.set_default_size(620, 720)
        self.cfg = N.charger_config()
        self.reglages = {}  # cle -> widget de réglage (tests et code)
        vue = outiller_fenetre(self, "Préférences")
        defilement = Gtk.ScrolledWindow()
        defilement.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        vue.set_content(defilement)
        self.b = marges(Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=18), 18)
        defilement.set_child(self.b)
        self.groupe = None
        c = self.cfg

        self.section("Vérification")
        self.dropdown("Empreinte", "algo", [("b2", "BLAKE2b (recommandé)"), ("sha256", "SHA-256")])
        self.interrupteur("Toujours relire depuis le disque (plus lent, plus sûr)", "strict",
                          "Activé automatiquement vers une clé USB, un disque externe ou un partage réseau.")
        self.nombre("Nouvelles copies si l'empreinte diffère", "essais", 0, 10)
        self.interrupteur("Écrire un fichier d'empreintes dans la destination", "fichier_empreintes",
                          "Pour revérifier plus tard avec b2sum -c ou sha256sum -c.")

        self.section("Fichiers déjà présents dans la destination")
        self.dropdown("Par défaut", "conflit", CONFLITS)
        self.dropdown("En mode « Analyser », fichiers vraiment différents", "conflit_different", DIFFERENTS)

        self.section("Fichiers ignorés")
        self.entree("Motifs d'exclusion", "exclusions",
                    "Noms séparés par des virgules ; * et ? sont permis (ex. *.tmp).",
                    ", ".join(c["exclusions"]),
                    lambda texte: [x.strip() for x in texte.split(",") if x.strip()])

        self.section("Performances et réseau")
        self.nombre("Fichiers en parallèle (0 = automatique)", "fils", 0, 16)
        self.dropdown("Débit maximum par défaut", "limite", [(int(v), t) for t, v in LIMITES])
        self.nombre("Attente d'une reconnexion (minutes)", "attente_reseau", 0, 240, facteur=60)

        self.section("Destinations favorites")
        self.groupe_fav = self.groupe
        self._rangees_fav = []
        self.remplir_favoris()

        self.section("Intégration")
        self.interrupteur("« Coller avec Mimicopy » dans le clic droit d'un dossier", "menu_coller",
                          "Copiez ou coupez avec Ctrl+C ou Ctrl+X dans Fichiers, puis clic droit dans un espace vide "
                          "du dossier de destination. Remplacer Ctrl+V lui-même n'est pas possible sous Ubuntu : "
                          "aucune application ne peut intercepter les raccourcis d'une autre.")
        self.interrupteur("« Vérifier l'intégrité » dans le clic droit", "menu_verifier")
        self.interrupteur("Icône dans la barre du haut à l'ouverture de session", "icone_au_demarrage",
                          rappel=self.autostart)
        self.interrupteur("Notifications de fin d'opération", "notifications")
        self.interrupteur("Masquer la fenêtre quand tout s'est bien passé", "fermer_si_succes")

        self.section("Historique")
        self.nombre("Conservation (jours, 0 = toujours)", "historique_jours", 0, 3650)
        ho = Adw.ActionRow(title="Ouvrir le dossier de l'historique", activatable=True)
        ho.add_suffix(Gtk.Image.new_from_icon_name("go-next-symbolic"))
        ho.connect("activated", lambda *_: (os.makedirs(N.HISTORIQUE, exist_ok=True), ouvrir(N.HISTORIQUE)))
        self.groupe.add(ho)
        ap = Adw.ActionRow(title="À propos de Mimicopy", activatable=True)
        ap.add_suffix(Gtk.Image.new_from_icon_name("go-next-symbolic"))
        ap.connect("activated", lambda *_: self.app.afficher_a_propos(self))
        self.groupe.add(ap)
        fermer_sur_echap(self)

    def maj(self, cle, valeur):
        self.cfg[cle] = valeur
        N.enregistrer_config(self.cfg)

    def section(self, titre):
        self.groupe = Adw.PreferencesGroup(title=titre)
        self.b.append(self.groupe)

    def ligne(self, texte, widget, aide=None):
        """Rangée Adw.ActionRow : titre (+ sous-titre d'aide), widget en suffixe."""
        r = Adw.ActionRow(title=texte)
        if aide:
            r.set_subtitle(aide)
        widget.set_valign(Gtk.Align.CENTER)
        r.add_suffix(widget)
        self.groupe.add(r)
        return r

    def interrupteur(self, texte, cle, aide=None, rappel=None):
        s = Gtk.Switch(active=bool(self.cfg[cle]))

        def change(w, _p):
            self.maj(cle, w.get_active())
            if rappel:
                rappel(w.get_active())

        s.connect("notify::active", change)
        r = self.ligne(texte, s, aide)
        r.set_activatable_widget(s)
        self.reglages[cle] = s

    def nombre(self, texte, cle, mini, maxi, facteur=1):
        s = Gtk.SpinButton.new_with_range(mini, maxi, 1)
        s.set_value(int(self.cfg[cle]) // facteur)
        s.connect("value-changed", lambda w: self.maj(cle, w.get_value_as_int() * facteur))
        self.ligne(texte, s)
        self.reglages[cle] = s

    def dropdown(self, texte, cle, options):
        """Liste de choix en Adw.ComboRow (rangée native des préférences)."""
        r = Adw.ComboRow(title=texte)
        r.set_model(Gtk.StringList.new([o[1] for o in options]))
        cles = [o[0] for o in options]
        if self.cfg[cle] in cles:
            r.set_selected(cles.index(self.cfg[cle]))
        r.connect("notify::selected", lambda w, _p: self.maj(cle, cles[w.get_selected()]))
        self.groupe.add(r)
        self.reglages[cle] = r

    def entree(self, texte, cle, aide, valeur, conversion):
        e = Gtk.Entry(text=valeur, hexpand=True)
        e.set_width_chars(24)
        e.connect("changed", lambda w: self.maj(cle, conversion(w.get_text())))
        self.ligne(texte, e, aide)
        self.reglages[cle] = e

    def remplir_favoris(self):
        for r in self._rangees_fav:
            self.groupe_fav.remove(r)
        self._rangees_fav = []
        if not self.cfg["favoris"]:
            r = Adw.ActionRow(title="Aucune destination favorite",
                              subtitle="Elles apparaîtront dans le clic droit et dans le menu de l'icône.")
            r.set_sensitive(False)
            self.groupe_fav.add(r)
            self._rangees_fav.append(r)
        for f in self.cfg["favoris"]:
            r = Adw.ActionRow(title=f)
            r.set_tooltip_text(f)
            for icone, aide, delta in (("go-up-symbolic", "Monter", -1), ("go-down-symbolic", "Descendre", 1)):
                bt = Gtk.Button(icon_name=icone, tooltip_text=aide, valign=Gtk.Align.CENTER)
                bt.add_css_class("flat")
                bt.connect("clicked", lambda _b, f=f, d=delta: self.bouger_favori(f, d))
                r.add_suffix(bt)
            sup = Gtk.Button(icon_name="user-trash-symbolic", tooltip_text="Retirer", valign=Gtk.Align.CENTER)
            sup.add_css_class("flat")
            sup.connect("clicked", lambda _b, f=f: (self.cfg["favoris"].remove(f), self.maj("favoris", self.cfg["favoris"]),
                                                    self.remplir_favoris()))
            r.add_suffix(sup)
            self.groupe_fav.add(r)
            self._rangees_fav.append(r)
        ajout = Adw.ActionRow(title="Ajouter un dossier…", activatable=True)
        ajout.add_suffix(Gtk.Image.new_from_icon_name("list-add-symbolic"))
        ajout.connect("activated", lambda *_: choisir_dossier(self, "Ajouter une destination favorite", self.ajouter_favori))
        self.groupe_fav.add(ajout)
        self._rangees_fav.append(ajout)

    def ajouter_favori(self, p):
        if p not in self.cfg["favoris"]:
            self.cfg["favoris"].append(p)
            self.maj("favoris", self.cfg["favoris"])
            self.remplir_favoris()

    def bouger_favori(self, f, d):
        l = self.cfg["favoris"]
        i = l.index(f)
        j = max(0, min(len(l) - 1, i + d))
        l[i], l[j] = l[j], l[i]
        self.maj("favoris", l)
        self.remplir_favoris()

    def autostart(self, actif):
        dossier = os.path.join(os.environ.get("XDG_CONFIG_HOME") or os.path.expanduser("~/.config"), "autostart")
        chemin = os.path.join(dossier, "mimicopy-icone.desktop")
        if actif:
            os.makedirs(dossier, exist_ok=True)
            with open(chemin, "w", encoding="utf-8") as f:
                f.write("[Desktop Entry]\nType=Application\nName=Mimicopy (icône)\n"
                        "Exec=" + os.path.expanduser("~/.local/bin/mimicopy-icone") + "\nIcon=mimicopy\nX-GNOME-Autostart-enabled=true\n"
                        "NoDisplay=true\n")
            GLib.spawn_command_line_async(os.path.expanduser("~/.local/bin/mimicopy-icone"))
        else:
            try:
                os.remove(chemin)
            except OSError:
                pass


# ------------------------------------------------------------- nouveautés --

class FenetreNotesVersion(Gtk.ApplicationWindow):
    """Évolutions version par version, de la plus récente à la plus ancienne,
    avec la version installée mise en évidence. Le contenu vient de
    CHANGELOG.md (installé à côté de cs_app.py, lu par cs_noyau) ; s'il
    est absent ou illisible, un message sobre est affiché.

    Lot R1 — style cible (maquette écran 6) : chrome Adw.ToolbarView +
    Adw.HeaderBar ; fenêtre TRANSITOIRE (GTK n'y affiche alors que le bouton
    fermer natif, vérifié par sonde) mais NON modale — la fenêtre principale
    reste utilisable pendant la consultation, comme avant. Sections en cartes
    (classe native .card d'Adwaita, rayon 12 px), pastille « Version
    installée » sur la version courante (couleurs nommées du thème, contraste
    mesuré WCAG AA). Rubriques (« Corrections »…) en sous-titres ;
    chaque ligne du contenu devient un label enveloppé (puces « • »
    conservées), ce qui suit la maquette et garantit le reflow à 360 px sans
    défilement horizontal."""

    def __init__(self, app, parent=None):
        super().__init__(application=app, title="Nouveautés — Mimicopy")
        if parent is not None:
            self.set_transient_for(parent)
        self.set_default_size(580, 640)
        vue = outiller_fenetre(self, "Nouveautés")
        sw = Gtk.ScrolledWindow()
        vue.set_content(sw)
        b = marges(Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=14), 18)
        sw.set_child(b)
        notes = N.charger_notes_version()
        if not notes:
            b.append(lbl("Les nouveautés sont indisponibles : le fichier "
                         "CHANGELOG.md est absent ou illisible.", "dim-label", wrap=True))
        for n in notes:
            carte = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
            carte.add_css_class("card")
            section = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
            section.add_css_class("cs-carte-contenu")
            carte.append(section)
            tete = Gtk.Box(spacing=10)
            tete.append(lbl(n["titre"], "heading"))
            if n["courante"]:
                pastille = lbl("Version installée", "cs-pastille")
                pastille.set_valign(Gtk.Align.CENTER)
                tete.append(pastille)
            section.append(tete)
            for rubrique, texte in n["rubriques"]:
                if rubrique:
                    section.append(lbl(rubrique, "caption-heading"))
                for ligne in texte.split("\n"):
                    if ligne.strip():
                        section.append(lbl(ligne, wrap=True, selectable=True))
            b.append(carte)
        # Clavier : Échap ferme la fenêtre (les labels sélectionnables se
        # parcourent au Tab et le défilement se fait aux flèches).
        fermer_sur_echap(self)


class FenetreLicence(Gtk.ApplicationWindow):
    """Texte complet de la licence (fichier LICENSE installé à côté de
    cs_app.py, lu par cs_noyau) ; repli sobre s'il est absent ou illisible.

    Lot R1 — même chrome que Notes de version (Adw.ToolbarView +
    Adw.HeaderBar, fenêtre transitoire non modale : bouton fermer natif
    seul), texte dans une carte .card. Échap ferme, texte sélectionnable,
    aucune couleur en dur."""

    def __init__(self, app, parent=None):
        super().__init__(application=app, title="Licence — Mimicopy")
        if parent is not None:
            self.set_transient_for(parent)
        self.set_default_size(580, 640)
        vue = outiller_fenetre(self, "Licence")
        sw = Gtk.ScrolledWindow()
        vue.set_content(sw)
        b = marges(Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12), 18)
        sw.set_child(b)
        carte = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        carte.add_css_class("card")
        contenu = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        contenu.add_css_class("cs-carte-contenu")
        carte.append(contenu)
        b.append(carte)
        texte = N.charger_licence()
        if texte:
            contenu.append(lbl(texte, wrap=True, selectable=True))
        else:
            contenu.append(lbl("Le texte de la licence est indisponible : le fichier "
                               "LICENSE est absent ou illisible.", "dim-label", wrap=True))
        fermer_sur_echap(self)


class FenetreAPropos:
    """Lot R1 — « À propos » migré en Adw.AboutDialog (maquette écran 5 ;
    était un Gtk.ApplicationWindow modal). AdwAboutDialog est un type FINAL
    (non dérivable) : cette classe enveloppe le dialogue au lieu d'en hériter.

    Contrat préservé : nom, version (cs_noyau.version_affichee), description, licence
    MIT (portée par la ligne copyright, comme sur la maquette), développeur ;
    accès conservé à « Voir les nouveautés » (ouvre FenetreNotesVersion) et
    « Licence » (ouvre FenetreLicence) via les liens natifs du dialogue : le
    signal activate-link intercepte nos URI internes (domaine .invalid,
    réservé — jamais résolu) et renvoie True pour empêcher l'ouverture du
    navigateur. En activant un lien interne le dialogue se ferme d'abord :
    une fenêtre ouverte derrière un dialogue modal serait sinon inaccessible.

    Focus initial sur l'action par défaut « Voir les nouveautés » (acquis du
    lot fix-ui : Entrée active l'action par défaut) — les liens du
    AboutDialog sont des rangées internes (AdwLinkRow) créées à la
    présentation ; focus_action_defaut() les retrouve par leur libellé."""

    LIEN_NOUVEAUTES = "https://mimicopy.invalid/nouveautes"
    LIEN_LICENCE = "https://mimicopy.invalid/licence"
    TEXTE_NOUVEAUTES = "Voir les nouveautés"
    TEXTE_LICENCE = "Licence"

    def __init__(self, app, parent=None):
        self.app = app
        self.fenetre_parent = parent
        self.dialogue = Adw.AboutDialog(
            application_name="Mimicopy",
            application_icon=ICONE,
            version=N.version_affichee(),
            comments="Copies et déplacements vérifiés par empreinte : file d'attente, "
                     "reprise des copies interrompues, revérification et historique.",
            copyright="© 2026 flo-roule — Licence MIT",
            developer_name="flo-roule",
        )
        self.dialogue.add_link(self.TEXTE_NOUVEAUTES, self.LIEN_NOUVEAUTES)
        self.dialogue.add_link(self.TEXTE_LICENCE, self.LIEN_LICENCE)
        self.dialogue.connect("activate-link", self._sur_lien)

    def present(self, parent):
        self.dialogue.present(parent)

    def _sur_lien(self, _dlg, uri):
        # On ouvre la cible AVANT de fermer le dialogue : en one-shot CLI
        # (sans fenêtre parente) la fermeture libère le hold qui maintient
        # l'application en vie — la fenêtre cible doit exister avant.
        if uri == self.LIEN_NOUVEAUTES:
            self.app.afficher_notes_version(self.fenetre_parent)
            self.dialogue.close()
            return True
        if uri == self.LIEN_LICENCE:
            FenetreLicence(self.app, self.fenetre_parent).present()
            self.dialogue.close()
            return True
        return False  # autre URI : comportement natif (ouverture externe)

    def focus_action_defaut(self):
        """Acquis fix-ui (ne pas régresser) : donne le focus initial à
        l'action par défaut « Voir les nouveautés » pour que Entrée
        l'active. Les rangées de liens sont créées à la présentation :
        quelques nouvelles tentatives espacées suffisent."""
        def tenter(restants):
            rangee = self._rangee_lien(self.TEXTE_NOUVEAUTES)
            if rangee is not None:
                rangee.grab_focus()
                return False
            if restants > 0:
                GLib.timeout_add(60, tenter, restants - 1)
            return False
        GLib.idle_add(tenter, 20)

    def _rangee_lien(self, texte):
        """Rangée de lien interne (AdwLinkRow) portant `texte`, ou None."""
        pile = [self.dialogue]
        while pile:
            w = pile.pop()
            if type(w).__name__ == "AdwLinkRow" and self._contient_libelle(w, texte):
                return w
            c = w.get_first_child()
            while c:
                pile.append(c)
                c = c.get_next_sibling()
        return None

    @staticmethod
    def _contient_libelle(w, texte):
        pile = [w]
        while pile:
            x = pile.pop()
            get_label = getattr(x, "get_label", None)
            if get_label is not None and get_label() == texte:
                return True
            c = x.get_first_child()
            while c:
                pile.append(c)
                c = c.get_next_sibling()
        return False


# ----------------------------------------------------------- application --

class Application(Adw.Application):
    """Lot R1 — l'application passe de Gtk.Application à Adw.Application :
    adw_init() est appelé nativement au démarrage (chaînage do_startup),
    le thème Adwaita clair/sombre suit le système sans configuration."""

    def __init__(self):
        super().__init__(application_id=APP_ID, flags=Gio.ApplicationFlags.HANDLES_COMMAND_LINE)
        self.file = N.File(sur_changement=lambda: GLib.idle_add(self._file_changee))
        self.principale = None
        self.historique = None
        self.preferences = None
        self.notes_version = None
        self.retenue = False

    def do_startup(self):
        Adw.Application.do_startup(self)  # appelle adw_init() (idempotent)
        Gtk.Window.set_default_icon_name(ICONE)
        p = Gtk.CssProvider()
        try:
            p.load_from_string(CSS)
        except (AttributeError, TypeError):
            p.load_from_data(CSS.encode(), -1)
        Gtk.StyleContext.add_provider_for_display(Gdk.Display.get_default(), p, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
        for nom, f in (("file", lambda *_: self.afficher_principale()),
                       ("historique", lambda *_: self.afficher_historique()),
                       ("preferences", lambda *_: self.afficher_preferences()),
                       ("notes-version", lambda *_: self.afficher_notes_version())):
            a = Gio.SimpleAction.new(nom, None)
            a.connect("activate", f)
            self.add_action(a)
        N.nettoyer_historique(N.charger_config().get("historique_jours", 365))

    def do_activate(self):
        self.afficher_principale()

    def do_command_line(self, ligne):
        args = ligne.get_arguments()[1:]
        cwd = ligne.get_cwd() or os.getcwd()
        if not args or args[0] == "--file":
            self.afficher_principale()
            return 0
        if args[0] == "--historique":
            self.afficher_historique()
            return 0
        if args[0] == "--preferences":
            self.afficher_preferences()
            return 0
        if args[0] == "--a-propos":
            self.afficher_a_propos()
            return 0
        if args[0] in ("--nouveautes", "--notes-version"):  # second : ancien nom
            self.afficher_notes_version()
            return 0
        if args[0] == "--coller":
            dest = args[2] if len(args) > 2 and args[1] == "--vers" else None
            FenetreColler(self, dest).present()
            return 0
        mode = args[0]
        if mode not in ("copier", "deplacer", "verifier"):
            ligne.printerr_literal(f"Commande inconnue : {mode}\n")
            return 2
        dest, options, chemins = None, {}, []
        it = iter(args[1:])
        for a in it:
            if a == "--vers":
                dest = next(it, None)
            elif a == "--miroir":
                options["miroir"] = True
            elif a == "--simulation":
                # Lot D2 : dry-run (flag moteur --simulation, lot D1).
                options["simulation"] = True
            elif a == "--":
                chemins += list(it)
            else:
                chemins.append(a)
        chemins = [os.path.normpath(os.path.join(cwd, c)) for c in chemins]
        if not chemins:
            ligne.printerr_literal("Aucun fichier.\n")
            return 2
        if mode == "deplacer" and options.get("miroir"):
            ligne.printerr_literal("Le mode miroir est incompatible avec un déplacement.\n")
            return 2
        if mode == "verifier" and options.get("simulation"):
            # Lot D2 : défense en profondeur — le moteur refuse aussi
            # (code 64, message explicite) ; on refuse tôt côté app avec un
            # message clair plutôt que de faire échouer une tâche de la file.
            # Revue à froid D2 : printerr_literal, PAS printerr — PyGObject
            # n'expose pas la variante printf (varargs non introspectables) :
            # traceback + exit 0 mesurés au lieu du refus code 2. (Les sites
            # préexistants du même pattern font l'objet d'un lot fix: séparé.)
            ligne.printerr_literal("La simulation est sans objet avec verifier : "
                                   "la vérification n'écrit rien.\n")
            return 2
        if mode == "verifier":
            self.ajouter(N.Tache("verifier", chemins))
        elif dest:
            self.ajouter(N.Tache(mode, chemins, os.path.normpath(os.path.join(cwd, dest)), options))
        else:
            self.afficher_principale(presenter=False)
            titre = "Copie sécurisée vers…" if mode == "copier" else "Déplacement sécurisé vers…"
            choisir_dossier(self.principale, titre, lambda d: self.ajouter(N.Tache(mode, chemins, d, options)),
                            depart=os.path.dirname(chemins[0]))
        return 0

    # -- file d'attente
    def ajouter(self, tache):
        tache.ecouteurs.append(lambda t, ev: GLib.idle_add(self._evenement, t, ev))
        if not self.retenue:
            self.hold()
            self.retenue = True
        self.file.ajouter(tache)
        self.afficher_principale()

    def _evenement(self, t, ev):
        p = self.principale
        if ev["t"] == "lance" and p:
            p.suivre(t)
        elif ev["t"] in ("fin", "erreur"):
            if p:
                p.terminer(t)
            self._notifier(t)
            if self.historique:
                self.historique.charger()
            cfg = N.charger_config()
            if (t.etat == "fini" and cfg.get("fermer_si_succes") and p and not self.file.actives()
                    and t.mode != "verifier" and not t.simulation):
                # Lot D2 : ne pas masquer automatiquement la fenêtre après
                # une simulation — son bilan (« ce qui aurait été fait »)
                # doit rester visible.
                GLib.timeout_add_seconds(4, lambda: (not self.file.actives() and p.set_visible(False), False)[1])
        return False

    def _file_changee(self):
        if self.principale:
            self.principale.maj_file()
            c = self.file.courante()
            if c and c is not self.principale.tache:
                self.principale.suivre(c)
        if not self.file.actives() and self.retenue:
            self.release()
            self.retenue = False
        return False

    def _notifier(self, t):
        if not N.charger_config().get("notifications"):
            return
        if t.simulation:
            # Lot D2 (CA4) : libellé distinct et AUCUN bouton « Historique »
            # — une simulation n'y laisse aucune entrée.
            n = Gio.Notification.new(f"Simulation : {t.titre}")
            n.set_body((t.fin or {}).get("message", "") if t.etat == "erreur"
                       else "Aucun fichier n'a été créé, modifié ou supprimé. "
                            "Le détail est dans la fenêtre Mimicopy.")
            n.set_default_action("app.file")
            self.send_notification(f"op-{t.num}", n)
            return
        titres = {"fini": "Terminé : tout est vérifié", "erreurs": "Terminé avec des erreurs",
                  "annule": "Opération annulée", "erreur": "Échec de l'opération"}
        n = Gio.Notification.new(f"{t.titre} — {titres.get(t.etat, '')}")
        n.set_body(resume_fin(t).split("\n")[0] if t.etat != "erreur" else (t.fin or {}).get("message", ""))
        n.set_default_action("app.file")
        if t.etat != "fini":
            n.set_priority(Gio.NotificationPriority.HIGH)
            n.add_button("Historique", "app.historique")
        self.send_notification(f"op-{t.num}", n)

    # -- fenêtres
    def afficher_principale(self, presenter=True):
        if not self.principale:
            self.principale = FenetrePrincipale(self)
            c = self.file.courante() or (self.file.taches[-1] if self.file.taches else None)
            if c:
                self.principale.suivre(c)
                if c.fin:
                    self.principale.terminer(c)
        if presenter:
            self.principale.present()

    def afficher_historique(self, choisir_id=None):
        if not self.historique:
            self.historique = FenetreHistorique(self)
            self.historique.connect("destroy", lambda *_: setattr(self, "historique", None))
        self.historique.charger(choisir_id)
        self.historique.present()

    def afficher_preferences(self):
        if not self.preferences:
            self.preferences = FenetrePreferences(self)
            self.preferences.connect("destroy", lambda *_: setattr(self, "preferences", None))
        self.preferences.present()

    def _fenetre_parent(self, parent):
        """Lot R1 (révision revue) — parent des fenêtres secondaires (Notes,
        Licence, À propos) : celui passé en argument, sinon la fenêtre
        principale SI ELLE EXISTE DÉJÀ. On ne la crée plus cachée : pour une
        invocation CLI one-shot (--a-propos, --notes-version) sans instance
        ouverte, il n'y a pas de parent et la fenêtre s'ouvre seule, comme
        avant R1 — l'application quittait alors à sa fermeture (régression
        corrigée : la principale cachée faisait tourner l'app invisiblement
        après fermeture du dialogue)."""
        if parent is not None:
            return parent
        return self.principale  # None si jamais créée : pas de parent

    def afficher_notes_version(self, parent=None):
        parent = self._fenetre_parent(parent)
        if not self.notes_version:
            self.notes_version = FenetreNotesVersion(self, parent)
            self.notes_version.connect("destroy", lambda *_: setattr(self, "notes_version", None))
        self.notes_version.present()

    def afficher_a_propos(self, parent=None):
        parent = self._fenetre_parent(parent)
        dialogue = FenetreAPropos(self, parent)
        if parent is None:
            # One-shot CLI sans fenêtre parente : un AdwDialog n'enregistre
            # pas de GtkWindow auprès de l'application (vérifié par sonde :
            # sans hold, run() quitte immédiatement). On retient l'application
            # jusqu'à la fermeture du dialogue — comportement d'avant R1 :
            # l'app quittait à la fermeture de la fenêtre À propos.
            self.hold()
            dialogue.dialogue.connect("closed", lambda *_: self.release())
        dialogue.present(parent)
        dialogue.focus_action_defaut()


def main():
    # Avant toute fenêtre : ni écran, ni instance déjà ouverte (qui pourrait
    # être d'une autre version).
    if sys.argv[1:] == ["--version"]:
        print(f"Mimicopy {N.version_affichee()} (moteur {N.version_moteur() or 'introuvable'})")
        return 0
    # Lot 3.1 : reprise des réglages 2.0 au démarrage, plus à l'import de
    # cs_noyau (effet de bord sur le vrai HOME, signalé par les revues).
    N.migrer()
    return Application().run(sys.argv)


if __name__ == "__main__":
    sys.exit(main())
