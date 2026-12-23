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
.cs-erreur { color: #c01c28; font-weight: 600; }
.cs-ok { color: #26a269; font-weight: 600; }
.cs-attente { color: #c64600; font-weight: 600; }
.cs-carte { border: 1px solid alpha(currentColor, 0.15); border-radius: 10px; padding: 12px; }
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

    def __init__(self):
        super().__init__()
        self.set_content_height(150)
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
    """Suit la file d'attente : l'opération en cours, puis les suivantes."""

    def __init__(self, app):
        super().__init__(application=app, title="Mimicopy")
        self.app = app
        self.set_default_size(620, -1)
        self.set_hide_on_close(True)
        self.tache = None
        self.nb_fichiers_vus = 0
        self.question_affichee = None

        racine = marges(Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12))
        self.set_child(racine)

        tete = Gtk.Box(spacing=12)
        mascotte = Gtk.Image.new_from_icon_name(ICONE)
        mascotte.set_pixel_size(56)
        mascotte.set_valign(Gtk.Align.START)
        tete.append(mascotte)
        texte = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2, hexpand=True)
        self.l_titre = lbl("Aucune opération en cours", "cs-titre", ellipsize=Pango.EllipsizeMode.END)
        self.l_titre.set_hexpand(True)
        # Lot D2 : badge « Simulation » sur la carte d'opération — sobre,
        # suit le thème (classe existante, aucune couleur en dur) ; le
        # libellé est lu tel quel par les lecteurs d'écran.
        self.badge_simulation = lbl("Simulation", "dim-label caption")
        self.badge_simulation.set_valign(Gtk.Align.CENTER)
        self.badge_simulation.set_tooltip_text(
            "Dry-run : aucun fichier n'est créé, modifié ou supprimé ; "
            "rien n'est enregistré dans l'historique.")
        self.badge_simulation.set_visible(False)
        ligne_titre = Gtk.Box(spacing=8)
        ligne_titre.append(self.l_titre)
        ligne_titre.append(self.badge_simulation)
        self.l_dest = lbl("", "dim-label", ellipsize=Pango.EllipsizeMode.MIDDLE)
        self.l_phase = lbl("")
        texte.append(ligne_titre)
        texte.append(self.l_dest)
        texte.append(self.l_phase)
        tete.append(texte)
        self.l_pct = lbl("", "cs-pct", xalign=1.0)
        tete.append(self.l_pct)
        racine.append(tete)

        self.courbe = Courbe()
        racine.append(self.courbe)
        self.barre = Gtk.ProgressBar()
        racine.append(self.barre)

        self.grille = Gtk.Grid(column_spacing=16, row_spacing=6)
        racine.append(self.grille)
        self.valeurs = {}
        self.lignes = {}
        for i, (cle, nom) in enumerate([
            ("fichier", "Fichier en cours"), ("ce_fichier", "Ce fichier"), ("donnees", "Données"),
            ("fichiers", "Fichiers"), ("debit", "Débit"), ("temps", "Temps"), ("erreurs", "Erreurs"),
            ("reseau", "Réseau"), ("attente", "Attente"), ("verrou", "Verrou"),
        ]):
            n = lbl(nom, "dim-label")
            v = lbl("—", "cs-valeur", ellipsize=Pango.EllipsizeMode.MIDDLE)
            v.set_hexpand(True)
            self.grille.attach(n, 0, i, 1, 1)
            self.grille.attach(v, 1, i, 1, 1)
            self.valeurs[cle] = v
            self.lignes[cle] = (n, v)

        boutons = Gtk.Box(spacing=8)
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
        racine.append(boutons)

        # bilan de l'opération terminée
        self.bilan = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        self.bilan.add_css_class("cs-carte")
        self.l_bilan = lbl("", wrap=True, selectable=True)
        self.bilan.append(self.l_bilan)
        bb = Gtk.Box(spacing=8)
        self.b_dest = Gtk.Button(label="Ouvrir la destination")
        self.b_dest.connect("clicked", lambda *_: self.tache and self.tache.dest and ouvrir(self.tache.dest))
        self.b_recopier = Gtk.Button(label="Recopier les échecs")
        self.b_recopier.connect("clicked", self.recopier_echecs)
        self.b_details = Gtk.Button(label="Détails")
        self.b_details.connect("clicked", self.details)
        for b in (self.b_dest, self.b_recopier, self.b_details):
            bb.append(b)
        self.bilan.append(bb)
        self.bilan.set_visible(False)
        racine.append(self.bilan)

        # fichiers traités
        exp = Gtk.Expander(label="Fichiers traités")
        sw = Gtk.ScrolledWindow(min_content_height=160, max_content_height=260)
        sw.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        self.lb_fichiers = Gtk.ListBox(selection_mode=Gtk.SelectionMode.NONE)
        sw.set_child(self.lb_fichiers)
        exp.set_child(sw)
        racine.append(exp)

        # file d'attente
        self.exp_file = Gtk.Expander(label="À suivre")
        bf = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        self.lb_file = Gtk.ListBox(selection_mode=Gtk.SelectionMode.NONE)
        bf.append(self.lb_file)
        lp = Gtk.Box(spacing=8)
        self.sw_pause_file = Gtk.Switch(valign=Gtk.Align.CENTER)
        self.sw_pause_file.connect("notify::active", lambda s, _p: app.file.mettre_en_pause(s.get_active()))
        lp.append(self.sw_pause_file)
        lp.append(lbl("Ne pas lancer les opérations suivantes (celle en cours continue)", wrap=True))
        bf.append(lp)
        self.exp_file.set_child(bf)
        racine.append(self.exp_file)

        GLib.timeout_add(250, self.rafraichir)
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
        self.l_titre.set_label(tache.titre)
        self.badge_simulation.set_visible(tache.simulation)
        self.l_dest.set_label(("vers " + tache.dest) if tache.dest else "")

    def ligne(self, cle, texte, visible=True):
        n, v = self.lignes[cle]
        n.set_visible(visible)
        v.set_visible(visible)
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
            r.append(lbl(os.path.basename(f["dst"]), ellipsize=Pango.EllipsizeMode.MIDDLE))
            r.get_first_child().set_hexpand(True)
            et = lbl(N.ETATS_FICHIER.get(f["etat"], f["etat"]), xalign=1.0)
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
                DialogueConflits(self, t, t.question).present()
            elif t.question["q"] == "miroir":
                DialogueMiroir(self, t, t.question).present()
            elif t.question["q"] == "backups":
                DialogueBackups(self, t, t.question).present()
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
        self.lb_file.remove_all()
        attente = self.app.file.en_attente()
        self.exp_file.set_label(f"À suivre ({len(attente)})")
        if not attente:
            self.lb_file.append(lbl("Aucune autre opération en attente.", "dim-label"))
        for t in attente:
            r = Gtk.Box(spacing=6)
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

class DialogueConflits(Gtk.Window):
    def __init__(self, parent, tache, q):
        super().__init__(title="Fichiers déjà présents", transient_for=parent, modal=True)
        self.tache = tache
        self.set_default_size(560, -1)
        b = marges(Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12))
        self.set_child(b)
        b.append(lbl(f"{q['n']} élément(s) existent déjà dans la destination.", "heading", wrap=True))
        g = Gtk.Grid(column_spacing=14, row_spacing=4)
        for c, titre in enumerate(("Nom", "Ici (source)", "Déjà dans la destination")):
            g.attach(lbl(titre, "dim-label"), c, 0, 1, 1)
        for i, e in enumerate(q.get("exemples", []), start=1):
            g.attach(lbl(e["nom"] + ("/" if e.get("dossier") else ""), ellipsize=Pango.EllipsizeMode.MIDDLE), 0, i, 1, 1)
            for c, (ta, da) in enumerate(((e["taille_src"], e["date_src"]), (e["taille_dst"], e["date_dst"])), start=1):
                txt = N.fmt_date(da) if e.get("dossier") else f"{N.fmt_taille(ta)}, {N.fmt_date(da)}"
                g.attach(lbl(txt, "cs-valeur"), c, i, 1, 1)
        b.append(g)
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
                ld = Gtk.Box(spacing=8, margin_start=28)
                ld.append(lbl("Fichiers vraiment différents :", "dim-label"))
                self.dd_diff = Gtk.DropDown.new_from_strings([x[1] for x in DIFFERENTS])
                cles = [x[0] for x in DIFFERENTS]
                if cfg.get("conflit_different") in cles:
                    self.dd_diff.set_selected(cles.index(cfg["conflit_different"]))
                ld.append(self.dd_diff)
                b.append(ld)
                cb.connect("toggled", lambda c, w=ld: w.set_sensitive(c.get_active()))
        self.retenir = Gtk.CheckButton(label="Toujours faire ce choix (modifiable dans les préférences)")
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
        bb = Gtk.Box(spacing=8, halign=Gtk.Align.END)
        an = Gtk.Button(label="Annuler l'opération")
        an.connect("clicked", self.annuler)
        ok = Gtk.Button(label="Continuer")
        ok.add_css_class("suggested-action")
        ok.connect("clicked", self.valider)
        bb.append(an)
        bb.append(ok)
        b.append(bb)
        self.set_default_widget(ok)
        self.connect("close-request", lambda *_: (self.annuler(None), False)[1])
        self.repondu = False

    def valider(self, _b):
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
        self.destroy()

    def annuler(self, _b):
        if not self.repondu:
            self.repondu = True
            self.tache.annuler()
        self.destroy()


class DialogueMiroir(Gtk.Window):
    def __init__(self, parent, tache, q):
        super().__init__(title="Miroir : éléments en trop", transient_for=parent, modal=True)
        self.tache = tache
        self.set_default_size(620, 460)
        b = marges(Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12))
        self.set_child(b)
        b.append(lbl(f"{q['n']} élément(s) de la destination n'existent plus dans la source.", "heading", wrap=True))
        b.append(lbl("En mode miroir, ils sont supprimés de la destination. Vérifiez la liste : "
                     "cette suppression est définitive.", wrap=True))
        sw = Gtk.ScrolledWindow(vexpand=True)
        tv = Gtk.TextView(editable=False, monospace=True, cursor_visible=False)
        liste = q.get("liste", [])
        txt = "\n".join(liste)
        if q["n"] > len(liste):
            txt += f"\n… et {q['n'] - len(liste)} autre(s)"
        tv.get_buffer().set_text(txt)
        sw.set_child(tv)
        b.append(sw)
        bb = Gtk.Box(spacing=8, halign=Gtk.Align.END)
        non = Gtk.Button(label="Ne rien supprimer")
        non.add_css_class("suggested-action")
        non.connect("clicked", lambda *_: self.repondre("non"))
        oui = Gtk.Button(label=f"Supprimer {q['n']} élément(s)")
        oui.add_css_class("destructive-action")
        oui.connect("clicked", lambda *_: self.repondre("oui"))
        bb.append(non)
        bb.append(oui)
        b.append(bb)
        self.set_default_widget(non)
        self.repondu = False
        self.connect("close-request", lambda *_: (self.repondre("non"), False)[1])

    def repondre(self, r):
        if not self.repondu:
            self.repondu = True
            self.tache.repondre("miroir", r)
        self.destroy()


class DialogueBackups(Gtk.Window):
    """Lot 10 — sauvegardes orphelines `.mimicopy-backup-*` dans la destination.

    Rend impossible une action destructive ambiguë : chaque bouton indique
    combien de fichiers seront touchés (compteurs EXHAUSTIFS du moteur,
    pas la liste tronquée à 100 entrées — revue 10, F), le texte dit
    lesquels sont protégés, « Ignorer » est l'action suggérée et par défaut,
    et fermer la fenêtre (croix, Échap) équivaut à « Ignorer » — cette
    question n'annule jamais l'opération. Le clic sur « Supprimer » n'envoie
    RIEN au moteur : il ouvre un dialogue de confirmation séparé
    (DialogueConfirmationSuppression, revue 10, F). Les règles de sécurité
    sont appliquées par le moteur ; l'interface ne fait que les refléter
    (N.actions_backups).
    """

    def __init__(self, parent, tache, q):
        super().__init__(title="Sauvegardes orphelines", transient_for=parent, modal=True)
        self.tache = tache
        self.set_default_size(620, -1)
        b = marges(Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12))
        self.set_child(b)
        actions = N.actions_backups(q)
        # Libellés calculés en fonction pure (N.libelles_backups, défaut UI 3 :
        # accords en nombre « 1 sauvegarde » / « N sauvegardes »), testés sans
        # GTK dans tests/test_noyau.py.
        libelles = N.libelles_backups(actions)
        total = actions["total"]
        n_restaurer = actions["n_restaurer"]    # exhaustif (n_absentes)
        n_supprimer = actions["n_supprimer"]    # exhaustif (n_presentes)
        n_protegees = actions["n_protegees"]
        b.append(lbl(libelles["titre"], "heading", wrap=True))
        b.append(lbl("Ces fichiers restent d'une opération interrompue : ils contiennent "
                     "peut-être la seule copie d'un original.", wrap=True))
        sw = Gtk.ScrolledWindow(vexpand=True)
        # Défaut UI 1 : sans hauteur minimale, la ScrolledWindow ne recevait que
        # ~47 px à la taille par défaut et la ligne de détail de chaque entrée
        # (destination + état de sécurité) était allouée sous la coupe, jamais
        # dessinée. 240 px rend lisibles sans manipulation les 1 à 3 premières
        # entrées (même avec de grandes polices) ; au-delà la liste défile
        # (scrollbar verticale).
        sw.set_min_content_height(240)
        lb = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        for e in (q.get("liste") or []):
            if not isinstance(e, dict):
                continue
            r = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
            r.append(lbl(e.get("backup", "?"), ellipsize=Pango.EllipsizeMode.MIDDLE))
            if e.get("absente") is True:
                etat, classe = "destination absente : restaurable", "cs-attente"
            elif e.get("supprimable") is True:
                etat, classe = "destination présente (fichier) : supprimable", "dim-label"
            else:
                etat, classe = "protégée (destination non fichier ou état inconnu)", "dim-label"
            r.append(lbl(f"→ {e.get('destination', '?')} — {etat} "
                         f"({N.fmt_taille(e.get('taille'))}, {N.fmt_date(e.get('date'))})",
                         f"caption {classe}", ellipsize=Pango.EllipsizeMode.MIDDLE))
            lb.append(r)
        if total > len(q.get("liste") or []):
            lb.append(lbl(f"… et {N.pluriel(total - len(q.get('liste') or []), 'autre')}",
                          "dim-label"))
        sw.set_child(lb)
        b.append(sw)
        # Ce que chaque action fera — et ne fera pas (compteurs exhaustifs).
        if n_restaurer:
            b.append(lbl(libelles["restaurer"], "dim-label", wrap=True))
        if n_supprimer:
            b.append(lbl(libelles["supprimer"], "dim-label", wrap=True))
        if n_protegees:
            b.append(lbl(libelles["protegees"], "dim-label", wrap=True))
        bb = Gtk.Box(spacing=8, halign=Gtk.Align.END)
        ignorer = Gtk.Button(label="Ignorer")
        ignorer.add_css_class("suggested-action")
        ignorer.connect("clicked", lambda *_: self.repondre("ignorer"))
        bb.append(ignorer)
        if n_restaurer:
            restaurer = Gtk.Button(label=libelles["bouton_restaurer"])
            restaurer.connect("clicked", lambda *_: self.repondre("restaurer"))
            bb.append(restaurer)
        if n_supprimer:
            supprimer = Gtk.Button(label=libelles["bouton_supprimer"])
            supprimer.add_css_class("destructive-action")
            # Revue 10 (F) : le clic n'envoie rien — il ouvre la confirmation.
            supprimer.connect("clicked", lambda *_: self.confirmer_suppression(n_supprimer))
            bb.append(supprimer)
        b.append(bb)
        self.set_default_widget(ignorer)
        self.repondu = False
        self.connect("close-request", lambda *_: (self.repondre("ignorer"), False)[1])
        # Échap = ignorer (fermer_sur_echap détruirait sans répondre : le
        # moteur attendrait indéfiniment sa réponse).
        def touche(_c, key, _code, _state):
            if key == Gdk.KEY_Escape:
                self.repondre("ignorer")
                return True
            return False
        cle = Gtk.EventControllerKey()
        cle.connect("key-pressed", touche)
        self.add_controller(cle)

    def confirmer_suppression(self, n_supprimer):
        """Revue 10 (F) : ouvre le dialogue de confirmation séparé ; seule sa
        confirmation enverra « backups supprimer » au moteur."""
        DialogueConfirmationSuppression(self, n_supprimer).present()

    def repondre(self, r):
        if not self.repondu:
            self.repondu = True
            self.tache.repondre("backups", r)
        self.destroy()


class DialogueConfirmationSuppression(Gtk.Window):
    """Lot 10 (revue 10, F) — confirmation séparée avant toute suppression.

    Le clic sur « Supprimer » du DialogueBackups n'envoie rien au moteur :
    seule la confirmation de CE dialogue envoie « backups supprimer ».
    Libellé avec le compte EXHAUSTIF (pas la liste tronquée). Bouton par
    défaut = Annuler (suggested-action) ; Échap/fermeture = annuler (retour
    au dialogue principal, aucune réponse envoyée — le moteur attend toujours
    sa réponse à la question « backups »).
    """

    def __init__(self, parent, n_supprimer):
        # Défaut UI 4 : « Confirmer la suppression » était tronqué (« Confirmer
        # la sup… ») dans la barre de titre à la largeur par défaut — titre
        # raccourci, la question complète reste portée par le titre du dialogue.
        super().__init__(title="Confirmation", transient_for=parent, modal=True)
        self.parent_dialogue = parent
        self.set_default_size(480, -1)
        b = marges(Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12))
        self.set_child(b)
        # Libellés calculés en fonction pure (N.libelles_confirmation_suppression,
        # revue 10b M4) — testés sans GTK dans tests/test_noyau.py.
        libelles = N.libelles_confirmation_suppression(n_supprimer)
        b.append(lbl(libelles["titre"], "heading", wrap=True))
        b.append(lbl("Cette action est IRRÉVERSIBLE. Seules les sauvegardes dont la "
                     "destination existe en fichier régulier seront supprimées ; celles dont "
                     "la destination est absente (seule copie de l'original) ou non fichier "
                     "(dossier, lien…) sont conservées par le moteur, quoi qu'il arrive.",
                     wrap=True))
        bb = Gtk.Box(spacing=8, halign=Gtk.Align.END)
        annuler = Gtk.Button(label=libelles["bouton_annuler"])
        annuler.add_css_class("suggested-action")
        annuler.connect("clicked", lambda *_: self.destroy())
        bb.append(annuler)
        confirmer = Gtk.Button(label=libelles["bouton_confirmer"])
        confirmer.add_css_class("destructive-action")
        confirmer.connect("clicked", self.confirmer)
        bb.append(confirmer)
        b.append(bb)
        self.set_default_widget(annuler)
        self.connect("close-request", lambda *_: (self.destroy(), False)[1])

        def touche(_c, key, _code, _state):
            if key == Gdk.KEY_Escape:
                self.destroy()
                return True
            return False
        cle = Gtk.EventControllerKey()
        cle.connect("key-pressed", touche)
        self.add_controller(cle)

    def confirmer(self, _b):
        # Passe par le dialogue parent : sa garde « repondu » empêche toute
        # double réponse si le dialogue principal a déjà été fermé entre-temps.
        self.parent_dialogue.repondre("supprimer")
        self.destroy()


# --------------------------------------------------------------- coller --

class FenetreColler(Gtk.ApplicationWindow):
    """Lit les fichiers copiés (Ctrl+C) ou coupés (Ctrl+X) dans Fichiers et les
    colle avec vérification. Le presse-papiers n'est lisible que par une
    fenêtre active : c'est pour cela que cette fenêtre s'ouvre."""

    def __init__(self, app, dest=None):
        super().__init__(application=app, title="Coller avec Mimicopy")
        self.app = app
        self.dest = dest
        self.chemins = []
        self.set_default_size(520, -1)
        b = marges(Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12))
        self.set_child(b)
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
            bt = Gtk.Button(label=os.path.basename(fav.rstrip("/")) or fav, tooltip_text=fav)
            bt.connect("clicked", lambda _b, d=fav: self.lancer(d))
            self.boite_dest.append(bt)
        autre = Gtk.Button(label="Choisir un dossier…")
        autre.connect("clicked", lambda *_: choisir_dossier(self, "Coller vers…", self.lancer))
        self.boite_dest.append(autre)
        b.append(self.boite_dest)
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
    def __init__(self, app):
        super().__init__(application=app, title="Historique — Mimicopy")
        self.app = app
        self.set_default_size(1000, 640)
        self.hist = None
        paned = Gtk.Paned(orientation=Gtk.Orientation.HORIZONTAL, position=340)
        self.set_child(paned)

        gauche = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        barre = marges(Gtk.Box(spacing=6), 8)
        maj = Gtk.Button(icon_name="view-refresh-symbolic", tooltip_text="Actualiser")
        maj.connect("clicked", lambda *_: self.charger())
        barre.append(maj)
        verif = Gtk.Button(label="Vérifier un dossier…", tooltip_text="Recalcule les empreintes enregistrées "
                                                                      "pour détecter une corruption")
        verif.connect("clicked", lambda *_: choisir_dossier(
            self, "Vérifier l'intégrité d'un dossier", lambda p: app.ajouter(N.Tache("verifier", [p]))))
        barre.append(verif)
        gauche.append(barre)
        sw = Gtk.ScrolledWindow(vexpand=True)
        self.lb = Gtk.ListBox()
        self.lb.connect("row-selected", self.selection)
        sw.set_child(self.lb)
        gauche.append(sw)
        paned.set_start_child(gauche)

        droite = marges(Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10), 14)
        self.l_titre = lbl("Choisissez une opération à gauche.", "cs-titre", wrap=True)
        self.l_resume = lbl("", wrap=True, selectable=True)
        droite.append(self.l_titre)
        droite.append(self.l_resume)
        self.actions = Gtk.FlowBox(selection_mode=Gtk.SelectionMode.NONE, max_children_per_line=6)
        self.boutons = {}
        for cle, texte in (("ouvrir", "Ouvrir la destination"), ("recopier", "Recopier les échecs"),
                           ("reprendre", "Reprendre"), ("reverifier", "Revérifier"),
                           ("csv", "Exporter (CSV)"), ("supprimer", "Supprimer de l'historique")):
            bt = Gtk.Button(label=texte)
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
        swf = Gtk.ScrolledWindow(vexpand=True)
        swf.set_child(cv)
        droite.append(swf)
        paned.set_end_child(droite)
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
    def __init__(self, app):
        super().__init__(application=app, title="Préférences — Mimicopy")
        self.app = app
        self.set_default_size(620, 720)
        self.cfg = N.charger_config()
        sw = Gtk.ScrolledWindow()
        self.set_child(sw)
        self.b = marges(Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10), 20)
        sw.set_child(self.b)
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
        e = Gtk.Entry(text=", ".join(c["exclusions"]), hexpand=True)
        e.connect("changed", lambda w: self.maj("exclusions", [x.strip() for x in w.get_text().split(",") if x.strip()]))
        self.b.append(e)
        self.b.append(lbl("Noms séparés par des virgules ; * et ? sont permis (ex. *.tmp).", "dim-label caption", wrap=True))

        self.section("Performances et réseau")
        self.nombre("Fichiers en parallèle (0 = automatique)", "fils", 0, 16)
        self.dropdown("Débit maximum par défaut", "limite", [(int(v), t) for t, v in LIMITES])
        self.nombre("Attente d'une reconnexion (minutes)", "attente_reseau", 0, 240, facteur=60)

        self.section("Destinations favorites")
        self.lb_fav = Gtk.ListBox(selection_mode=Gtk.SelectionMode.NONE)
        self.lb_fav.add_css_class("boxed-list")
        self.b.append(self.lb_fav)
        ajout = Gtk.Button(label="Ajouter un dossier…", halign=Gtk.Align.START)
        ajout.connect("clicked", lambda *_: choisir_dossier(self, "Ajouter une destination favorite", self.ajouter_favori))
        self.b.append(ajout)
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
        ho = Gtk.Button(label="Ouvrir le dossier de l'historique", halign=Gtk.Align.START)
        ho.connect("clicked", lambda *_: (os.makedirs(N.HISTORIQUE, exist_ok=True), ouvrir(N.HISTORIQUE)))
        self.b.append(ho)
        ap = Gtk.Button(label="À propos de Mimicopy", halign=Gtk.Align.START, margin_top=16)
        ap.connect("clicked", lambda *_: self.app.afficher_a_propos(self))
        self.b.append(ap)

    def maj(self, cle, valeur):
        self.cfg[cle] = valeur
        N.enregistrer_config(self.cfg)

    def section(self, titre):
        l = lbl(titre, "heading")
        l.set_margin_top(10)
        self.b.append(l)

    def ligne(self, texte, widget, aide=None):
        r = Gtk.Box(spacing=12)
        t = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, hexpand=True)
        t.append(lbl(texte, wrap=True))
        if aide:
            t.append(lbl(aide, "dim-label caption", wrap=True))
        r.append(t)
        widget.set_valign(Gtk.Align.CENTER)
        r.append(widget)
        self.b.append(r)

    def interrupteur(self, texte, cle, aide=None, rappel=None):
        s = Gtk.Switch(active=bool(self.cfg[cle]))

        def change(w, _p):
            self.maj(cle, w.get_active())
            if rappel:
                rappel(w.get_active())

        s.connect("notify::active", change)
        self.ligne(texte, s, aide)

    def nombre(self, texte, cle, mini, maxi, facteur=1):
        s = Gtk.SpinButton.new_with_range(mini, maxi, 1)
        s.set_value(int(self.cfg[cle]) // facteur)
        s.connect("value-changed", lambda w: self.maj(cle, w.get_value_as_int() * facteur))
        self.ligne(texte, s)

    def dropdown(self, texte, cle, options):
        dd = Gtk.DropDown.new_from_strings([o[1] for o in options])
        cles = [o[0] for o in options]
        if self.cfg[cle] in cles:
            dd.set_selected(cles.index(self.cfg[cle]))
        dd.connect("notify::selected", lambda w, _p: self.maj(cle, cles[w.get_selected()]))
        self.ligne(texte, dd)

    def remplir_favoris(self):
        self.lb_fav.remove_all()
        if not self.cfg["favoris"]:
            self.lb_fav.append(marges(lbl("Aucune. Elles apparaîtront dans le clic droit et dans le menu de l'icône.",
                                          "dim-label", wrap=True), 8))
        for f in self.cfg["favoris"]:
            r = marges(Gtk.Box(spacing=8), 6)
            r.append(lbl(f, ellipsize=Pango.EllipsizeMode.MIDDLE))
            r.get_first_child().set_hexpand(True)
            for icone, aide, delta in (("go-up-symbolic", "Monter", -1), ("go-down-symbolic", "Descendre", 1)):
                bt = Gtk.Button(icon_name=icone, tooltip_text=aide)
                bt.add_css_class("flat")
                bt.connect("clicked", lambda _b, f=f, d=delta: self.bouger_favori(f, d))
                r.append(bt)
            sup = Gtk.Button(icon_name="user-trash-symbolic", tooltip_text="Retirer")
            sup.add_css_class("flat")
            sup.connect("clicked", lambda _b, f=f: (self.cfg["favoris"].remove(f), self.maj("favoris", self.cfg["favoris"]),
                                                    self.remplir_favoris()))
            r.append(sup)
            self.lb_fav.append(r)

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
    est absent ou illisible, un message sobre est affiché. Aucune couleur en
    dur : les classes CSS existantes suivent le thème clair/sombre."""

    def __init__(self, app):
        super().__init__(application=app, title="Nouveautés — Mimicopy")
        self.set_default_size(580, 640)
        sw = Gtk.ScrolledWindow()
        self.set_child(sw)
        b = marges(Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=16), 20)
        sw.set_child(b)
        notes = N.charger_notes_version()
        if not notes:
            b.append(lbl("Les nouveautés sont indisponibles : le fichier "
                         "CHANGELOG.md est absent ou illisible.", "dim-label", wrap=True))
        for n in notes:
            section = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
            if n["courante"]:
                # cadre sobre qui suit le thème (border en currentColor)
                section.add_css_class("cs-carte")
            tete = Gtk.Box(spacing=10)
            tete.append(lbl(n["titre"], "heading"))
            if n["courante"]:
                badge = lbl("Version installée", "dim-label caption")
                badge.set_valign(Gtk.Align.CENTER)
                tete.append(badge)
            section.append(tete)
            for rubrique, texte in n["rubriques"]:
                if rubrique:
                    section.append(lbl(rubrique, "caption-heading"))
                if texte:
                    section.append(lbl(texte, wrap=True, selectable=True))
            b.append(section)
        # Clavier : Échap ferme la fenêtre (les labels sélectionnables se
        # parcourent au Tab et le défilement se fait aux flèches).
        fermer_sur_echap(self)


class FenetreLicence(Gtk.ApplicationWindow):
    """Texte complet de la licence (fichier LICENSE installé à côté de
    cs_app.py, lu par cs_noyau) ; repli sobre s'il est absent ou illisible.
    Même pattern que FenetreNotesVersion : défilement, texte sélectionnable,
    Échap, aucune couleur en dur."""

    def __init__(self, app, parent=None):
        super().__init__(application=app, title="Licence — Mimicopy")
        if parent is not None:
            self.set_transient_for(parent)
        self.set_default_size(580, 640)
        sw = Gtk.ScrolledWindow()
        self.set_child(sw)
        b = marges(Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12), 20)
        sw.set_child(b)
        texte = N.charger_licence()
        if texte:
            b.append(lbl(texte, wrap=True, selectable=True))
        else:
            b.append(lbl("Le texte de la licence est indisponible : le fichier "
                         "LICENSE est absent ou illisible.", "dim-label", wrap=True))
        fermer_sur_echap(self)


class FenetreAPropos(Gtk.ApplicationWindow):
    """À propos : version installée et accès aux notes de version."""

    def __init__(self, app, parent=None):
        super().__init__(application=app, title="À propos de Mimicopy")
        if parent is not None:
            self.set_transient_for(parent)
            self.set_modal(True)
        self.set_default_size(440, -1)
        b = marges(Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12), 24)
        self.set_child(b)
        tete = Gtk.Box(spacing=14)
        image = None
        if os.path.exists(N.LOGO):
            try:
                image = Gtk.Image.new_from_file(N.LOGO)
            except GLib.Error:
                image = None
        if image is None:
            image = Gtk.Image.new_from_icon_name(ICONE)
        image.set_pixel_size(64)
        tete.append(image)
        texte = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2,
                        valign=Gtk.Align.CENTER)
        texte.append(lbl("Mimicopy", "cs-titre"))
        texte.append(lbl(f"Version {N.version_affichee()}", "dim-label", selectable=True))
        tete.append(texte)
        b.append(tete)
        b.append(lbl("Copies et déplacements vérifiés par empreinte : file d'attente, "
                     "reprise des copies interrompues, revérification et historique.",
                     wrap=True))
        b.append(lbl("Licence MIT", "dim-label caption"))
        bb = Gtk.Box(spacing=8, halign=Gtk.Align.END)
        licence = Gtk.Button(label="Licence")
        licence.connect("clicked", lambda *_: FenetreLicence(app, self).present())
        bb.append(licence)
        nouveautes = Gtk.Button(label="Voir les nouveautés")
        nouveautes.connect("clicked", lambda *_: app.afficher_notes_version())
        bb.append(nouveautes)
        fermer = Gtk.Button(label="Fermer")
        fermer.connect("clicked", lambda *_: self.destroy())
        bb.append(fermer)
        b.append(bb)
        self.set_default_widget(nouveautes)
        # Défaut UI 5 : le focus clavier initial allait au premier bouton
        # (« Licence ») alors que Entrée active le bouton par défaut. Donner le
        # focus initial au bouton par défaut pour que Entrée agisse dessus.
        self.set_focus(nouveautes)
        fermer_sur_echap(self)


# ----------------------------------------------------------- application --

class Application(Gtk.Application):
    def __init__(self):
        super().__init__(application_id=APP_ID, flags=Gio.ApplicationFlags.HANDLES_COMMAND_LINE)
        self.file = N.File(sur_changement=lambda: GLib.idle_add(self._file_changee))
        self.principale = None
        self.historique = None
        self.preferences = None
        self.notes_version = None
        self.retenue = False

    def do_startup(self):
        Gtk.Application.do_startup(self)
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

    def afficher_notes_version(self):
        if not self.notes_version:
            self.notes_version = FenetreNotesVersion(self)
            self.notes_version.connect("destroy", lambda *_: setattr(self, "notes_version", None))
        self.notes_version.present()

    def afficher_a_propos(self, parent=None):
        FenetreAPropos(self, parent).present()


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
