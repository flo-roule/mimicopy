"""Tests du lot R3 (refonte UI libadwaita) : FenetrePrincipale au format
paysage deux colonnes (maquette écrans 1-2), FenetreHistorique et
FenetrePreferences au style Adw.

Ce qui est testé SANS display (aucun widget instancié — sous GTK 4.22 la
création de widget sans display PROVOQUE UN SEGFAULT, vérifié par sonde :
tous les tests qui construisent des widgets sont donc conditionnés à
l'ouverture effective du display à l'import de gi, voir DISPLAY_OK) :
  - le CONTRÔLE de routage des commandes moteur (pause / reprendre /
    limiter / annuler / recopier les échecs) par EXÉCUTION des vraies
    méthodes de cs_app avec un self factice et une fausse tâche
    enregistreuse (pattern des lots R1/R2) ;
  - le câblage de l'application (listener de suivi des événements,
    routage file → fenêtre principale) par exécution réelle de
    Application.ajouter / _evenement / _file_changee avec doublures ;
  - des pins de source sur les contrats déclaratifs (hide_on_close, nom
    D-Bus, chrome Adw, routage des boutons du bilan, absence de commande
    moteur en direct, aucune couleur en dur dans la CSS depuis l'arbitrage
    « couleurs nommées » de la contre-revue R3).

Ce qui est testé AVEC display (skip sinon) :
  - DISPLAY_OK (display ouvert à l'import de gi, ex. session X11) :
    construction des trois fenêtres, contrats pause/limite/annuler/bilan
    par clics RÉELS sur les widgets (emit), rafraîchissement des libellés,
    liste « À suivre » et switch de pause de file, structure des colonnes
    (Adw.WrapBox + largeurs minimales), largeurs minimales (proxy du
    reflow 360 px), actions de l'historique et réglages des préférences
    (écriture effective dans la config relue par N.charger_config).
    AUCUNE fenêtre n'y est présentée (present().reserve au broadway) :
    ces tests ne montrent rien à l'écran.
  - BROADWAY_OK (backend broadway headless, gtk4-broadwayd) : fenêtres
    PRÉSENTÉES et allocations réelles — format paysage 960x560 à deux
    colonnes, reflow 360 px (largeur réelle de la fenêtre et colonnes
    empilées), présentation des dialogues de question.

Le display devant être ouvert AVANT l'import de gi (toute initialisation
tardive fait segfaulter GTK 4.22, vérifié par sonde), ce module préserve
le XDG_RUNTIME_DIR ambiant lorsque BROADWAY_DISPLAY est posé (le socket
broadway y réside) et lance les tests broadway via un environnement
préparé (voir rapport du lot).
"""

import atexit
import json
import os
import re
import sys
import tempfile
import types
import typing
import unittest
from unittest import mock

# Même bac à sable que tests/test_refonte_r1.py / r2.py : cs_noyau calcule
# ses chemins à l'import à partir de HOME/XDG_*. XDG_RUNTIME_DIR n'est
# écrasé que si aucun backend broadway n'est demandé : le socket broadway
# y réside et doit rester joignable lors de l'import de gi (le display
# s'ouvre à l'import).
_BAC = tempfile.TemporaryDirectory(prefix="mimicopy-test-refonte-r3-")
atexit.register(_BAC.cleanup)
for _variable, _dossier in (("HOME", "home"), ("XDG_CONFIG_HOME", "config"),
                            ("XDG_DATA_HOME", "data")):
    _chemin = os.path.join(_BAC.name, _dossier)
    os.makedirs(_chemin, exist_ok=True)
    os.environ[_variable] = _chemin
if not os.environ.get("BROADWAY_DISPLAY"):
    _chemin = os.path.join(_BAC.name, "runtime")
    os.makedirs(_chemin, exist_ok=True)
    os.chmod(_chemin, 0o700)
    os.environ["XDG_RUNTIME_DIR"] = _chemin


def _gi_reel():
    """Retourne le vrai module « gi » (voir tests/test_refonte_r1.py)."""
    gi = sys.modules.get("gi")
    if gi is not None and hasattr(gi, "require_version"):
        return gi
    for nom in ("gi.repository", "gi"):
        sys.modules.pop(nom, None)
    import gi as gi_reel
    return gi_reel


gi = _gi_reel()
try:
    gi.require_version("Gtk", "4.0")
    gi.require_version("Adw", "1")
    from gi.repository import Adw, Gdk, GLib, Gtk  # noqa: E402
    ADW = True
except (ImportError, ValueError):
    Adw = Gdk = GLib = Gtk = None
    ADW = False

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "app"))

if ADW:
    import cs_app  # noqa: E402
    import cs_noyau as N  # noqa: E402
    # Sous GTK 4.22, instancier un widget SANS display ouvert provoque un
    # segfault (sonde) : on conditionne tout test de widgets à l'ouverture
    # effective du display à l'import de gi. Gdk.Display.get_default() est
    # une lecture sans effet de bord (aucune nouvelle tentative
    # d'initialisation, qui elle segfaulterait).
    DISPLAY_OK = Gdk.Display.get_default() is not None
    BROADWAY_OK = DISPLAY_OK and bool(os.environ.get("BROADWAY_DISPLAY"))
else:
    DISPLAY_OK = BROADWAY_OK = False


def _reinitialiser_config():
    """Config du bac à sable remise à zéro (les tests partagent le bac)."""
    try:
        os.remove(N.CONFIG)
    except OSError:
        pass


def _enfants(w):
    c = w.get_first_child()
    while c:
        yield c
        c = c.get_next_sibling()


def _trouver(w, nom_type):
    """Premier widget du sous-arbre dont le nom de type GTK vaut nom_type."""
    pile = [w]
    while pile:
        x = pile.pop(0)
        if type(x).__name__ == nom_type:
            return x
        pile.extend(_enfants(x))
    return None


def _trouver_tous(w, nom_type):
    trouves = []
    pile = [w]
    while pile:
        x = pile.pop(0)
        if type(x).__name__ == nom_type:
            trouves.append(x)
        pile.extend(_enfants(x))
    return trouves


def _parcours(w):
    pile = [w]
    while pile:
        x = pile.pop()
        yield x
        pile.extend(_enfants(x))


def _source():
    with open(os.path.join(os.path.dirname(__file__), "..", "app", "cs_app.py"),
              encoding="utf-8") as f:
        return f.read()


def _bloc(source, nom_classe):
    debut = source.index(f"class {nom_classe}(")
    fin = source.find("\nclass ", debut + 1)
    return source[debut:fin if fin != -1 else len(source)]


# ------------------------------------------------------------- doublures --

class FausseTache:
    """Tâche factice enregistrant les appels du contrat moteur."""

    simulation = False

    def __init__(self, etat="en_cours", mode="copier"):
        self.appels = []
        self.etat = etat
        self.mode = mode
        self.titre = "Copie de documents"
        self.dest = "/media/usb"
        self.options = {}
        self.id = "20261222-000000-1-1"
        self.dernier = {}
        self.fin = None
        self.fichiers = []
        self.echantillons = []
        self.question = None
        self.attente_verrou = None
        self.ecouteurs = []

    def pause(self):
        self.appels.append(("pause",))

    def reprendre(self):
        self.appels.append(("reprendre",))

    def annuler(self):
        self.appels.append(("annuler",))

    def limiter(self, octets):
        self.appels.append(("limiter", octets))

    def repondre(self, *args):
        self.appels.append(("repondre", *args))


class FauxToggle:
    """ToggleButton factice (get_active / set_label)."""

    def __init__(self, actif):
        self.actif = actif
        self.label = "Pause"

    def get_active(self):
        return self.actif

    def set_label(self, texte):
        self.label = texte


class FauxFile:
    """File d'attente factice enregistrant les appels."""

    def __init__(self, attente=None, courante=None, actives=None, en_pause=False):
        self.attente = attente or []
        self._courante = courante
        self._actives = actives if actives is not None else []
        self.en_pause = en_pause
        self.ajoutees = []
        self.pauses = []
        self.deplaces = []
        self.retires = []

    def ajouter(self, t):
        self.ajoutees.append(t)

    def en_attente(self):
        return self.attente

    def courante(self):
        return self._courante

    def actives(self):
        return self._actives

    def mettre_en_pause(self, oui):
        self.pauses.append(oui)
        self.en_pause = oui

    def deplacer(self, t, delta):
        self.deplaces.append((t, delta))

    def retirer(self, t):
        self.retires.append(t)


class FauxPrincipale:
    """FenetrePrincipale factice (routage file → fenêtre)."""

    def __init__(self):
        self.tache = None
        self.suivies = []
        self.terminees = []
        self.maj_file_appels = 0

    def suivre(self, t):
        self.suivies.append(t)
        self.tache = t

    def terminer(self, t):
        self.terminees.append(t)

    def maj_file(self):
        self.maj_file_appels += 1


class FauxAlertDialog:
    """Gtk.AlertDialog factice : enregistre la construction et le rappel."""

    crees: typing.ClassVar[list] = []

    def __init__(self, message=None, detail=None, buttons=None,
                 cancel_button=None, default_button=None):
        self.args = {"message": message, "detail": detail, "buttons": buttons,
                     "cancel_button": cancel_button, "default_button": default_button}
        self.rappel = None
        FauxAlertDialog.crees.append(self)

    def choose(self, _parent, _cancellable, rappel):
        self.rappel = rappel

    def choose_finish(self, res):
        return res


# ------------------------------------------- contrats moteur (headless) --

@unittest.skipUnless(ADW, "libadwaita absent : dépendance indispensable depuis le lot R1")
class TestContratsMoteurHeadless(unittest.TestCase):
    """Routage des commandes moteur par EXÉCUTION des vraies méthodes de
    cs_app avec self factice + fausse tâche enregistreuse (aucun widget)."""

    def _principale_factice(self, tache):
        return types.SimpleNamespace(tache=tache)

    def test_pause_bascules_pause_puis_reprendre(self):
        t = FausseTache()
        p = self._principale_factice(t)
        b = FauxToggle(actif=True)
        cs_app.FenetrePrincipale.basculer_pause(p, b)
        self.assertEqual(t.appels, [("pause",)])
        self.assertEqual(b.label, "Reprendre")
        b2 = FauxToggle(actif=False)
        cs_app.FenetrePrincipale.basculer_pause(p, b2)
        self.assertEqual(t.appels, [("pause",), ("reprendre",)])
        self.assertEqual(b2.label, "Pause")

    def test_pause_sans_tache_ne_fait_rien(self):
        p = self._principale_factice(None)
        b = FauxToggle(actif=True)
        cs_app.FenetrePrincipale.basculer_pause(p, b)
        self.assertEqual(b.label, "Pause")  # pas de bascule de libellé

    def test_limite_routee_vers_le_moteur(self):
        t = FausseTache(etat="en_cours")
        p = self._principale_factice(t)
        dd = types.SimpleNamespace(get_selected=lambda: 3)
        cs_app.FenetrePrincipale.changer_limite(p, dd, None)
        self.assertEqual(t.appels, [("limiter", cs_app.LIMITES[3][1])])

    def test_limite_hors_operation_en_cours_ignoree(self):
        for etat in ("attente", "fini", "annule"):
            t = FausseTache(etat=etat)
            p = self._principale_factice(t)
            dd = types.SimpleNamespace(get_selected=lambda: 2)
            cs_app.FenetrePrincipale.changer_limite(p, dd, None)
            self.assertEqual(t.appels, [], etat)

    def test_annuler_confirme_puis_annule_seulement_si_confirme(self):
        """Clic Annuler → Gtk.AlertDialog (buttons inchangés, cancel et
        default = 0 → défaut sûr « Continuer ») ; SEULE la réponse 1
        (« Annuler l'opération ») appelle Tache.annuler()."""
        FauxAlertDialog.crees = []
        t = FausseTache(etat="en_cours")
        p = self._principale_factice(t)
        with mock.patch.object(cs_app.Gtk, "AlertDialog", FauxAlertDialog):
            cs_app.FenetrePrincipale.annuler(p, None)
        self.assertEqual(len(FauxAlertDialog.crees), 1)
        d = FauxAlertDialog.crees[0]
        self.assertEqual(d.args["buttons"], ["Continuer", "Annuler l'opération"])
        self.assertEqual(d.args["cancel_button"], 0)
        self.assertEqual(d.args["default_button"], 0)
        self.assertIn("Annuler l'opération en cours ?", d.args["message"])
        d.rappel(d, 0)  # « Continuer » : rien n'est envoyé
        self.assertEqual(t.appels, [])
        d.rappel(d, 1)  # « Annuler l'opération » : Tache.annuler (code moteur)
        self.assertEqual(t.appels, [("annuler",)])

    def test_annuler_sans_operation_en_cours_ne_fait_rien(self):
        FauxAlertDialog.crees = []
        for etat in ("attente", "fini"):
            t = FausseTache(etat=etat)
            p = self._principale_factice(t)
            with mock.patch.object(cs_app.Gtk, "AlertDialog", FauxAlertDialog):
                cs_app.FenetrePrincipale.annuler(p, None)
            self.assertEqual(t.appels, [], etat)
        self.assertEqual(FauxAlertDialog.crees, [])

    def test_recopier_echecs_route_vers_ajouter(self):
        t = FausseTache(etat="erreurs")
        t.fin = {"historique": "/chemin/hist.json"}
        ajoutees = []
        p = types.SimpleNamespace(tache=t, app=types.SimpleNamespace(ajouter=ajoutees.append))
        with mock.patch.object(N, "charger_historique", lambda _chemin: {"fichiers": []}), \
                mock.patch.object(N, "tache_recopier_echecs", lambda _h: "TACHE_RECOPIE"):
            cs_app.FenetrePrincipale.recopier_echecs(p, None)
        self.assertEqual(ajoutees, ["TACHE_RECOPIE"])

    def test_recopier_echecs_sans_historique_ne_fait_rien(self):
        ajoutees = []
        for fin in (None, {}, {"historique": None}):
            t = FausseTache(etat="erreurs")
            t.fin = fin
            p = types.SimpleNamespace(tache=t, app=types.SimpleNamespace(ajouter=ajoutees.append))
            cs_app.FenetrePrincipale.recopier_echecs(p, None)
        self.assertEqual(ajoutees, [])


@unittest.skipUnless(ADW, "libadwaita absent : dépendance indispensable depuis le lot R1")
class TestCablageApplicationHeadless(unittest.TestCase):
    """Listener de suivi des événements et routage file → fenêtre
    principale inchangés (cs_noyau intouché) : exécution réelle de
    Application.ajouter / _evenement / _file_changee avec doublures."""

    def _app(self):
        _reinitialiser_config()
        app = cs_app.Application()
        app.afficher_principale = lambda *a, **k: None
        app.hold = lambda: None
        app.release = lambda: None
        app._notifier = lambda t: None
        return app

    def test_ajouter_branche_le_listener_et_la_file(self):
        app = self._app()
        app.file = FauxFile()
        t = FausseTache()
        app.ajouter(t)
        self.assertEqual(len(t.ecouteurs), 1)
        self.assertEqual(app.file.ajoutees, [t])
        self.assertTrue(app.retenue)

    def test_evenement_lance_fait_suivre_la_tache(self):
        app = self._app()
        p = FauxPrincipale()
        app.principale = p
        t = FausseTache()
        app._evenement(t, {"t": "lance"})
        self.assertEqual(p.suivies, [t])

    def test_evenement_fin_termine_et_notifie(self):
        app = self._app()
        p = FauxPrincipale()
        app.principale = p
        notifies = []
        app._notifier = notifies.append
        app.file = FauxFile(actives=[1])  # évite la branche fermer_si_succes
        t = FausseTache(etat="fini")
        app._evenement(t, {"t": "fin"})
        self.assertEqual(p.terminees, [t])
        self.assertEqual(notifies, [t])

    def test_evenement_erreur_termine_aussi(self):
        app = self._app()
        p = FauxPrincipale()
        app.principale = p
        app.file = FauxFile(actives=[1])
        t = FausseTache(etat="erreur")
        app._evenement(t, {"t": "erreur"})
        self.assertEqual(p.terminees, [t])

    def test_file_changee_met_a_jour_et_suit_la_courante(self):
        app = self._app()
        p = FauxPrincipale()
        app.principale = p
        t = FausseTache()
        app.file = FauxFile(courante=t)
        app._file_changee()
        self.assertEqual(p.maj_file_appels, 1)
        self.assertEqual(p.suivies, [t])

    def test_file_changee_libere_quand_plus_rien_n_est_actif(self):
        app = self._app()
        liberes = []
        app.release = lambda: liberes.append(1)
        app.retenue = True
        app.file = FauxFile(actives=[])
        app._file_changee()
        self.assertEqual(liberes, [1])
        self.assertFalse(app.retenue)


# ------------------------------------------------------------ pins source --

@unittest.skipUnless(ADW, "libadwaita absent : dépendance indispensable depuis le lot R1")
class TestPinsSourceR3(unittest.TestCase):
    """Pins de source sur les contrats déclaratifs du lot R3."""

    @classmethod
    def setUpClass(cls):
        cls.source = _source()

    def test_hide_on_close_conserve(self):
        self.assertIn("self.set_hide_on_close(True)", _bloc(self.source, "FenetrePrincipale"))

    def test_nom_dbus_single_instance_inchange(self):
        self.assertEqual(cs_app.APP_ID, "fr.mimicopy.Mimicopy")
        self.assertIn("application_id=APP_ID", _bloc(self.source, "Application"))

    def test_chrome_adw_des_trois_fenetres(self):
        for nom in ("FenetrePrincipale", "FenetreHistorique", "FenetrePreferences"):
            self.assertIn("outiller_fenetre(", _bloc(self.source, nom), nom)

    def test_commandes_moteur_passees_par_les_methodes_de_tache(self):
        """Aucune commande moteur en direct dans les fenêtres : tout passe
        par Tache.pause/reprendre/annuler/limiter et File.* (cs_noyau
        intouché, protocole stdin inchangé)."""
        for nom in ("FenetrePrincipale", "FenetreHistorique", "FenetrePreferences"):
            self.assertNotIn(".envoyer(", _bloc(self.source, nom), nom)
        bloc = _bloc(self.source, "FenetrePrincipale")
        for appel in ("self.tache.pause()", "self.tache.reprendre()", "self.tache.annuler()",
                      "self.tache.limiter(", "app.file.mettre_en_pause(",
                      "self.app.file.deplacer(", "self.app.file.retirer("):
            self.assertIn(appel, bloc)

    def test_annuler_routage_exact_conserve(self):
        bloc = _bloc(self.source, "FenetrePrincipale")
        self.assertIn('buttons=["Continuer", "Annuler l\'opération"], cancel_button=0, default_button=0',
                      bloc)
        self.assertIn("dlg.choose_finish(res) == 1 and self.tache.annuler()", bloc)

    def test_boutons_bilan_rouges_comme_avant(self):
        bloc = _bloc(self.source, "FenetrePrincipale")
        self.assertIn("ouvrir(self.tache.dest)", bloc)
        self.assertIn("afficher_historique(self.tache and self.tache.id)", bloc)
        self.assertIn("self.recopier_echecs", bloc)

    def test_etat_vide_statuspage_et_coller(self):
        bloc = _bloc(self.source, "FenetrePrincipale")
        self.assertIn("Adw.StatusPage", bloc)
        self.assertIn("Aucune opération en cours", bloc)
        self.assertIn("Coller des fichiers", bloc)
        self.assertIn("FenetreColler(self.app).present()", bloc)

    def test_disposition_deux_colonnes(self):
        bloc = _bloc(self.source, "FenetrePrincipale")
        self.assertIn("self.colonnes = Adw.WrapBox()", bloc)
        self.assertIn("gauche.set_size_request(320, -1)", bloc)
        self.assertIn("droite.set_size_request(280, -1)", bloc)

    def test_preferences_groupes_natifs(self):
        bloc = _bloc(self.source, "FenetrePreferences")
        self.assertIn("Adw.PreferencesGroup", bloc)
        self.assertIn("Adw.ComboRow", bloc)
        self.assertIn("Adw.ActionRow", bloc)

    def test_historique_liste_encadree_et_wrapbox(self):
        bloc = _bloc(self.source, "FenetreHistorique")
        self.assertIn('"boxed-list"', bloc)
        self.assertIn("colonnes = Adw.WrapBox()", bloc)
        self.assertIn("gauche.set_size_request(300, -1)", bloc)
        self.assertIn("droite.set_size_request(320, -1)", bloc)

    def test_aucune_nouvelle_couleur_en_dur(self):
        """Depuis l'arbitrage utilisateur (contre-revue R3), la CSS ne
        contient PLUS aucune couleur en dur : les trois classes
        sémantiques utilisent les couleurs NOMMÉES natives Adwaita
        (@error_color / @success_color / @warning_color), graisse 600
        conservée, information portée par le texte (pattern R2 validé).
        Ratios avant/après mesurés par tools/mesure-contrastes-r3.py
        (rendu réel, 2 schemes x 4 accents Yaru) et journalisés dans
        docs/plan-refonte-ui.md (section « Écarts validés »)."""
        css = re.search(r'CSS\s*=\s*"""(.*?)"""', self.source, re.S).group(1)
        # hors commentaires : ceux-ci documentent des mesures (ex. les
        # couleurs Yaru #f99b11 / #109b26 citées par le lot R2, les
        # anciennes valeurs en dur rappelées par l'arbitrage R3)
        css = re.sub(r"/\*.*?\*/", "", css, flags=re.S)
        couleurs = set(re.findall(r"#[0-9a-fA-F]{6}", css))
        self.assertEqual(couleurs, set())
        for classe, nom in (("cs-erreur", "error_color"),
                            ("cs-ok", "success_color"),
                            ("cs-attente", "warning_color")):
            m = re.search(r"\." + classe + r"\s*\{([^}]*)\}", css)
            self.assertIsNotNone(m, classe)
            bloc = m.group(1)
            self.assertIn(f"color: @{nom};", bloc)
            self.assertIn("font-weight: 600", bloc)


# ----------------------------------- widgets (display ouvert à l'import) --

@unittest.skipUnless(DISPLAY_OK, "display requis : sous GTK 4.22, instancier un widget sans display segfaulte")
class TestFenetrePrincipaleWidgets(unittest.TestCase):
    """Contrats de la fenêtre principale par clics RÉELS sur les widgets
    (emit) avec fausse tâche enregistreuse. Aucune fenêtre n'est présentée."""

    def setUp(self):
        _reinitialiser_config()
        self.app = cs_app.Application()
        self.app.afficher_principale = lambda *a, **k: None
        self.fen = cs_app.FenetrePrincipale(self.app)
        self.tache = FausseTache()

    def tearDown(self):
        self.fen.destroy()

    def test_etat_vide_initial(self):
        self.assertTrue(self.fen.vue_vide.get_visible())
        self.assertFalse(self.fen.colonnes.get_visible())
        self.assertTrue(self.fen.get_hide_on_close())
        self.assertEqual(self.fen.get_default_size(), (960, 560))
        self.assertEqual(self.fen.l_file_titre.get_label(), "À suivre (0)")

    def test_suivre_bascule_sur_les_colonnes(self):
        self.fen.suivre(self.tache)
        self.assertFalse(self.fen.vue_vide.get_visible())
        self.assertTrue(self.fen.colonnes.get_visible())
        self.assertEqual(self.fen.l_titre.get_label(), "Copie de documents")
        self.assertEqual(self.fen.l_dest.get_label(), "vers /media/usb")
        self.assertEqual(self.fen.dd_limite.get_selected(), 0)

    def test_pause_par_le_vrai_bouton(self):
        self.fen.suivre(self.tache)
        self.fen.b_pause.set_active(True)
        self.assertEqual(self.tache.appels, [("pause",)])
        self.assertEqual(self.fen.b_pause.get_label(), "Reprendre")
        self.fen.b_pause.set_active(False)
        self.assertEqual(self.tache.appels, [("pause",), ("reprendre",)])
        self.assertEqual(self.fen.b_pause.get_label(), "Pause")

    def test_limite_par_le_vrai_dropdown(self):
        self.fen.suivre(self.tache)
        self.fen.dd_limite.set_selected(2)
        self.assertEqual(self.tache.appels, [("limiter", cs_app.LIMITES[2][1])])

    def test_annuler_par_le_vrai_bouton(self):
        FauxAlertDialog.crees = []
        self.fen.suivre(self.tache)
        with mock.patch.object(cs_app.Gtk, "AlertDialog", FauxAlertDialog):
            self.fen.b_annuler.emit("clicked")
        self.assertEqual(len(FauxAlertDialog.crees), 1)
        d = FauxAlertDialog.crees[0]
        d.rappel(d, 1)
        self.assertEqual(self.tache.appels, [("annuler",)])

    def test_bilan_termine_et_boutons_rouges(self):
        self.tache.etat = "fini"
        self.tache.fin = {"resultat": "ok", "verifies": 3, "octets": 1000000,
                          "duree": 65, "historique": "/chemin/hist.json"}
        self.fen.suivre(self.tache)
        self.fen.terminer(self.tache)
        self.assertTrue(self.fen.bilan.get_visible())
        self.assertEqual(self.fen.l_pct.get_label(), "✓")
        self.assertEqual(self.fen.l_phase.get_label(), "Terminé : tout est vérifié")
        # Détails → historique de CETTE opération
        vus = []
        self.app.afficher_historique = vus.append
        self.fen.b_details.emit("clicked")
        self.assertEqual(vus, [self.tache.id])
        # Ouvrir la destination
        with mock.patch.object(cs_app, "ouvrir") as m_ouvrir:
            self.fen.b_dest.emit("clicked")
            m_ouvrir.assert_called_once_with("/media/usb")
        # Recopier les échecs → nouvelle tâche ajoutée à la file
        ajoutees = []
        self.app.ajouter = ajoutees.append
        with mock.patch.object(N, "charger_historique", lambda _c: {"fichiers": []}), \
                mock.patch.object(N, "tache_recopier_echecs", lambda _h: "TACHE_RECOPIE"):
            self.fen.b_recopier.emit("clicked")
        self.assertEqual(ajoutees, ["TACHE_RECOPIE"])

    def test_rafraichir_met_a_jour_les_libelles(self):
        self.tache.dernier = {
            "t": "progres", "total": 200, "fait": 100, "phase": "copie",
            "en_cours": [{"nom": "a.jpg", "fait": 50, "taille": 100}],
            "copie_faits": 5e8, "octets": 1e9, "fichiers_copies": 3,
            "fichiers_verifies": 1, "fichiers_total": 10, "debit": 1e7,
            "moyenne": 8e6, "ecoule": 42, "restant": 58, "erreurs": 2,
            "plan_fini": True,
        }
        self.fen.suivre(self.tache)
        self.fen.rafraichir()
        self.assertEqual(self.fen.l_pct.get_label(), "50 %")
        self.assertIn("Copie", self.fen.l_phase.get_label())
        self.assertEqual(self.fen.valeurs["erreurs"].get_label(), "2")
        self.assertIn("cs-erreur", self.fen.valeurs["erreurs"].get_css_classes())
        self.assertEqual(self.fen.valeurs["fichier"].get_label(), "a.jpg")

    def test_fichiers_traites_ajoutes_en_liste_encadree(self):
        self.tache.fichiers = [
            {"dst": "/media/usb/a.jpg", "etat": "verifie"},
            {"dst": "/media/usb/b.jpg", "etat": "echec_copie", "message": "disque plein"},
        ]
        self.fen.suivre(self.tache)
        self.fen.rafraichir()
        rangees = list(_enfants(self.fen.lb_fichiers))
        self.assertEqual(len(rangees), 2)
        # la plus récente est prepended (en tête) : b.jpg en échec
        libelles = [l for l in _parcours(rangees[0]) if isinstance(l, Gtk.Label)]
        textes = [l.get_label() for l in libelles]
        self.assertIn("b.jpg", textes)
        self.assertIn("échec de la copie", textes)
        etat = next(l for l in libelles if l.get_label() == "échec de la copie")
        self.assertIn("cs-erreur", etat.get_css_classes())
        self.assertEqual(etat.get_tooltip_text(), "disque plein")

    def test_maj_file_liste_et_switch_de_pause(self):
        t1, t2 = FausseTache(), FausseTache()
        t2.titre = "Vérification de archives"
        self.app.file = FauxFile(attente=[t1, t2], en_pause=False)
        self.fen.maj_file()
        self.assertEqual(self.fen.l_file_titre.get_label(), "À suivre (2)")
        rangees = list(_enfants(self.fen.lb_file))
        # 1 rangée permanente (switch) + 2 opérations
        self.assertEqual(len(rangees), 3)
        self.assertIs(rangees[0], self.fen.rangee_pause_row)
        # Monter / Descendre / Retirer routés vers la file
        boutons = [w for w in _parcours(rangees[1]) if isinstance(w, Gtk.Button)]
        par_icone = {b.get_icon_name(): b for b in boutons}
        par_icone["go-up-symbolic"].emit("clicked")
        par_icone["go-down-symbolic"].emit("clicked")
        par_icone["window-close-symbolic"].emit("clicked")
        self.assertEqual(self.app.file.deplaces, [(t1, -1), (t1, 1)])
        self.assertEqual(self.app.file.retires, [t1])
        # switch de pause de file → File.mettre_en_pause
        self.fen.sw_pause_file.set_active(True)
        self.assertEqual(self.app.file.pauses, [True])
        # maj_file préserve la rangée du switch et vide les autres
        self.app.file.attente = []
        self.fen.maj_file()
        rangees = list(_enfants(self.fen.lb_file))
        self.assertIs(rangees[0], self.fen.rangee_pause_row)
        self.assertEqual(self.fen.l_file_titre.get_label(), "À suivre (0)")

    def test_colonnes_wrapbox_et_largeur_minimale(self):
        """Proxy headless du paysage / reflow : les colonnes sont dans un
        Adw.WrapBox natif avec largeurs minimales (point de bascule à
        ~612 px de contenu), et la largeur MINIMALE du contenu tient dans
        360 px (CA-R4). La mesure faisant autorité (fenêtre réalisée,
        colonnes effectivement côte à côte / empilées) est faite sur
        broadway — classe TestBroadwayR3."""
        self.fen.suivre(self.tache)
        self.assertIsInstance(self.fen.colonnes, Adw.WrapBox)
        gauche = self.fen.colonnes.get_first_child()
        droite = gauche.get_next_sibling()
        self.assertEqual(gauche.get_size_request(), (320, -1))
        self.assertEqual(droite.get_size_request(), (280, -1))
        # largeur minimale du contenu complet (racine sous la ScrolledWindow)
        toolbar = self.fen.get_child()
        defilement = toolbar.get_content()
        racine = defilement.get_child()
        mini = racine.measure(Gtk.Orientation.HORIZONTAL, -1)[0]
        self.assertLessEqual(mini, 360,
                             f"largeur minimale du contenu : {mini} px")

    def test_cibles_d_action_au_moins_24px(self):
        for b in (self.fen.b_pause, self.fen.b_annuler, self.fen.b_coller,
                  self.fen.b_dest, self.fen.b_recopier, self.fen.b_details):
            mini_h = b.measure(Gtk.Orientation.VERTICAL, -1)[0]
            self.assertGreaterEqual(mini_h, 24, f"{b} : hauteur minimale {mini_h} px")


@unittest.skipUnless(DISPLAY_OK, "display requis : sous GTK 4.22, instancier un widget sans display segfaulte")
class TestFenetreHistoriqueWidgets(unittest.TestCase):
    """Actions de l'historique préservées, par exécution réelle."""

    HIST: typing.ClassVar[dict] = {
        "id": "20261222-000000-1-1", "debut": 1700000000, "duree": 65,
        "type": "copie", "sources": ["/home/u/docs"], "dest": "/media/usb",
        "algo": "b2", "strict": False, "resultat": "ok",
        "compteurs": {"octets": 1000000, "verifies": 3},
        "remarques": [],
        "fichiers": [
            {"src": "/home/u/docs/a.jpg", "dst": "/media/usb/a.jpg", "taille": 1000,
             "etat": "verifie", "h_src": "abc", "h_dst": "abc"},
            {"src": "/home/u/docs/b.jpg", "dst": "/media/usb/b.jpg", "taille": 2000,
             "etat": "echec_copie", "message": "disque plein"},
        ],
    }

    def setUp(self):
        _reinitialiser_config()
        os.makedirs(N.HISTORIQUE, exist_ok=True)
        for n in os.listdir(N.HISTORIQUE):
            os.remove(os.path.join(N.HISTORIQUE, n))
        self.app = cs_app.Application()
        self.app.afficher_principale = lambda *a, **k: None
        self.fen = cs_app.FenetreHistorique(self.app)
        self.chemin_hist = os.path.join(N.HISTORIQUE, "op-1.json")
        with open(self.chemin_hist, "w", encoding="utf-8") as f:
            json.dump(self.HIST, f)

    def tearDown(self):
        self.fen.destroy()

    def _selectionner(self):
        self.fen.charger()
        self.fen.lb.select_row(self.fen.lb.get_row_at_index(0))

    def test_charger_et_selection(self):
        self.assertEqual(len(list(_enfants(self.fen.lb))), 0)
        self._selectionner()
        self.assertEqual(len(list(_enfants(self.fen.lb))), 1)
        self.assertEqual(self.fen.l_titre.get_label(), "Copie de docs")
        self.assertEqual(self.fen.store.get_n_items(), 2)
        self.assertTrue(self.fen.boutons["ouvrir"].get_visible())
        self.assertTrue(self.fen.boutons["recopier"].get_visible())
        self.assertFalse(self.fen.boutons["reprendre"].get_visible())
        self.assertTrue(self.fen.boutons["reverifier"].get_visible())
        self.assertTrue(self.fen.actions.get_visible())

    def test_filtre_seulement_les_problemes(self):
        self._selectionner()
        self.fen.dd_filtre.set_selected(1)
        self.assertEqual(self.fen.store.get_n_items(), 1)
        self.fen.dd_filtre.set_selected(0)
        self.assertEqual(self.fen.store.get_n_items(), 2)

    def test_action_ouvrir_la_destination(self):
        self._selectionner()
        with mock.patch.object(cs_app, "ouvrir") as m_ouvrir:
            self.fen.action(None, "ouvrir")
            m_ouvrir.assert_called_once_with("/media/usb")

    def test_actions_nouvelles_taches_routees_vers_ajouter(self):
        self._selectionner()
        ajoutees = []
        self.app.ajouter = ajoutees.append
        for cle, fn_nom in (("recopier", "tache_recopier_echecs"),
                            ("reprendre", "tache_reprendre"),
                            ("reverifier", "tache_reverifier")):
            with mock.patch.object(N, fn_nom, lambda _h, c=cle: f"TACHE_{c}"):
                self.fen.action(None, cle)
        self.assertEqual(ajoutees, ["TACHE_recopier", "TACHE_reprendre", "TACHE_reverifier"])

    def test_action_sans_objet_alerte_sans_ajouter(self):
        self._selectionner()
        ajoutees = []
        self.app.ajouter = ajoutees.append
        alertes = []
        with mock.patch.object(N, "tache_reprendre", lambda _h: None), \
                mock.patch.object(cs_app, "alerte", lambda *a: alertes.append(a)):
            self.fen.action(None, "reprendre")
        self.assertEqual(ajoutees, [])
        self.assertEqual(len(alertes), 1)
        self.assertEqual(alertes[0][1], "Rien à faire")

    def test_action_export_csv(self):
        self._selectionner()
        exportes = []

        class FauxFichier:
            def get_path(self):
                return "/tmp/rapport.csv"

        class FauxFileDialog:
            derniere = None

            def __init__(self, title=None, initial_name=None):
                self.title = title
                self.initial_name = initial_name
                self.rappel = None
                FauxFileDialog.derniere = self

            def save(self, _parent, _cancellable, rappel):
                self.rappel = rappel

            def save_finish(self, _res):
                return FauxFichier()

        with mock.patch.object(cs_app.Gtk, "FileDialog", FauxFileDialog), \
                mock.patch.object(N, "exporter_csv", lambda h, p: exportes.append((h, p))):
            self.fen.action(None, "csv")
            dlg = FauxFileDialog.derniere
            self.assertEqual(dlg.initial_name, f"rapport-{self.HIST['id']}.csv")
            dlg.rappel(dlg, None)
        self.assertEqual(len(exportes), 1)
        self.assertEqual(exportes[0][1], "/tmp/rapport.csv")
        self.assertEqual(exportes[0][0]["id"], self.HIST["id"])

    def test_action_supprimer_de_l_historique(self):
        self._selectionner()
        self.fen.action(None, "supprimer")
        self.assertFalse(os.path.exists(self.chemin_hist))
        self.assertEqual(self.fen.l_titre.get_label(), "Supprimé de l'historique.")
        self.assertEqual(len(list(_enfants(self.fen.lb))), 0)
        self.assertFalse(self.fen.actions.get_visible())

    def test_colonnes_wrapbox_et_largeur_minimale(self):
        colonnes = _trouver(self.fen, "WrapBox")
        self.assertIsNotNone(colonnes)
        self.assertIsInstance(colonnes, Adw.WrapBox)
        gauche = colonnes.get_first_child()
        droite = gauche.get_next_sibling()
        self.assertEqual(gauche.get_size_request(), (300, -1))
        self.assertEqual(droite.get_size_request(), (320, -1))
        # la mesure de `colonnes` inclut ses propres marges (12 px x 2) ;
        # l'autorité reste le test broadway (fenêtre réelle non élargie)
        mini = colonnes.measure(Gtk.Orientation.HORIZONTAL, -1)[0]
        self.assertLessEqual(mini, 360, f"largeur minimale : {mini} px")
        cv = _trouver(self.fen, "ColumnView")
        self.assertIsNotNone(cv)
        mini_cv = cv.measure(Gtk.Orientation.HORIZONTAL, -1)[0]
        self.assertLessEqual(mini_cv, 360 - 24, f"ColumnView minimale : {mini_cv} px")


@unittest.skipUnless(DISPLAY_OK, "display requis : sous GTK 4.22, instancier un widget sans display segfaulte")
class TestFenetrePreferencesWidgets(unittest.TestCase):
    """Réglages préservés : chaque widget écrit sa clé, relue et VALIDÉE
    par N.charger_config (cs_noyau intouché)."""

    def setUp(self):
        _reinitialiser_config()
        self.app = cs_app.Application()
        self.fen = cs_app.FenetrePreferences(self.app)

    def tearDown(self):
        self.fen.destroy()

    def test_sept_groupes_de_preferences(self):
        groupes = [w for w in _enfants(self.fen.b) if type(w).__name__ == "PreferencesGroup"]
        self.assertEqual([g.get_title() for g in groupes],
                         ["Vérification", "Fichiers déjà présents dans la destination",
                          "Fichiers ignorés", "Performances et réseau",
                          "Destinations favorites", "Intégration", "Historique"])

    def test_interrupteur_ecrit_la_config(self):
        self.assertFalse(N.charger_config()["strict"])
        self.fen.reglages["strict"].set_active(True)
        self.assertTrue(N.charger_config()["strict"])
        self.fen.reglages["strict"].set_active(False)
        self.assertFalse(N.charger_config()["strict"])

    def test_liste_de_choix_ecrit_la_config(self):
        self.fen.reglages["algo"].set_selected(1)
        self.assertEqual(N.charger_config()["algo"], "sha256")
        self.fen.reglages["conflit"].set_selected(4)  # « ecraser »
        self.assertEqual(N.charger_config()["conflit"], "ecraser")

    def test_nombre_borne_ecrit_la_config(self):
        self.fen.reglages["essais"].set_value(5)
        self.assertEqual(N.charger_config()["essais"], 5)
        self.fen.reglages["attente_reseau"].set_value(30)  # minutes → secondes
        self.assertEqual(N.charger_config()["attente_reseau"], 1800)

    def test_limite_par_defaut_ecrit_la_config(self):
        self.fen.reglages["limite"].set_selected(2)  # « 50 Mo/s »
        self.assertEqual(N.charger_config()["limite"], 50000000)

    def test_motifs_d_exclusion_ecrivent_la_config(self):
        self.fen.reglages["exclusions"].set_text("*.tmp, .bak")
        self.assertEqual(N.charger_config()["exclusions"], ["*.tmp", ".bak"])

    def test_validation_par_charger_config_inchangee(self):
        """Une valeur hors bornes écrite dans le fichier est rejetée au profit
        du défaut par N.charger_config (référentiel cs_noyau, intouché)."""
        with open(N.CONFIG, "w", encoding="utf-8") as f:
            json.dump({"essais": 999, "algo": "md5", "strict": "oui"}, f)
        cfg = N.charger_config()
        self.assertEqual(cfg["essais"], N.DEFAUTS["essais"])
        self.assertEqual(cfg["algo"], N.DEFAUTS["algo"])
        self.assertEqual(cfg["strict"], N.DEFAUTS["strict"])

    def test_favoris_ajouter_bouger_retirer(self):
        self.fen.ajouter_favori("/tmp/alpha")
        self.fen.ajouter_favori("/tmp/beta")
        self.assertEqual(N.charger_config()["favoris"], ["/tmp/alpha", "/tmp/beta"])
        self.fen.bouger_favori("/tmp/beta", -1)
        self.assertEqual(N.charger_config()["favoris"], ["/tmp/beta", "/tmp/alpha"])
        # retrait par le vrai bouton poubelle de la rangée « /tmp/alpha »
        rangee = next(r for r in self.fen._rangees_fav
                      if type(r).__name__ == "ActionRow" and r.get_title() == "/tmp/alpha")
        poubelle = next(w for w in _parcours(rangee)
                        if isinstance(w, Gtk.Button) and w.get_icon_name() == "user-trash-symbolic")
        poubelle.emit("clicked")
        self.assertEqual(N.charger_config()["favoris"], ["/tmp/beta"])

    def test_largeur_minimale_reflow(self):
        defilement = _trouver(self.fen, "ScrolledWindow")
        contenu = defilement.get_child()
        mini = contenu.measure(Gtk.Orientation.HORIZONTAL, -1)[0]
        self.assertLessEqual(mini, 360 - 36, f"largeur minimale : {mini} px")


# ----------------------- broadway headless (fenêtres PRÉSENTÉES) ----------

@unittest.skipUnless(BROADWAY_OK, "backend broadway headless requis (present() et allocations réelles)")
class TestBroadwayR3(unittest.TestCase):
    """Mesures faisant autorité sur backend broadway headless : fenêtres
    présentées, allocations réelles (paysage 960x560 deux colonnes, reflow
    360 px), présentation des dialogues de question."""

    def _iterer(self, ms=500):
        boucle = GLib.MainLoop()
        GLib.timeout_add(ms, lambda: (boucle.quit(), False)[1])
        boucle.run()

    def _principale_presentée(self, largeur, avec_tache=True, hauteur=560):
        _reinitialiser_config()
        app = cs_app.Application()
        app.afficher_principale = lambda *a, **k: None
        fen = cs_app.FenetrePrincipale(app)
        fen.set_default_size(largeur, hauteur)
        tache = FausseTache()
        if avec_tache:
            fen.suivre(tache)
        fen.present()
        self._iterer()
        return app, fen, tache

    def test_paysage_960_deux_colonnes(self):
        _app, fen, _tache = self._principale_presentée(960)
        try:
            self.assertEqual(fen.get_width(), 960)
            gauche = fen.colonnes.get_first_child()
            droite = gauche.get_next_sibling()
            pos_g = gauche.translate_coordinates(fen, 0, 0)
            pos_d = droite.translate_coordinates(fen, 0, 0)
            self.assertIsNotNone(pos_g)
            self.assertIsNotNone(pos_d)
            # côte à côte : la colonne droite commence APRÈS la gauche,
            # sur la même ligne (même y)
            self.assertGreater(pos_d[0], pos_g[0] + 100)
            self.assertEqual(pos_g[1], pos_d[1])
            self.assertGreater(gauche.get_width(), 200)
            self.assertGreater(droite.get_width(), 200)
        finally:
            fen.destroy()
            self._iterer(150)

    def test_reflow_360_colonnes_empilees(self):
        _app, fen, _tache = self._principale_presentée(360)
        try:
            # autorité : la fenêtre réelle ne DOIT PAS être élargie au-delà
            # de 360 px par un contenu trop large (sinon défilement
            # horizontal ou fenêtrage forcé — CA-R4).
            self.assertLessEqual(fen.get_width(), 360,
                                 f"fenêtre élargie à {fen.get_width()} px")
            # colonnes EMPILÉES : la droite est SOUS la gauche, pleine largeur
            gauche = fen.colonnes.get_first_child()
            droite = gauche.get_next_sibling()
            pos_g = gauche.translate_coordinates(fen, 0, 0)
            pos_d = droite.translate_coordinates(fen, 0, 0)
            self.assertIsNotNone(pos_g)
            self.assertIsNotNone(pos_d)
            self.assertGreater(pos_d[1], pos_g[1] + 50)
            self.assertEqual(pos_g[0], pos_d[0])
            self.assertGreater(gauche.get_width(), 280)
        finally:
            fen.destroy()
            self._iterer(150)

    def test_une_seule_barre_de_titre(self):
        """Sans set_titlebar, GTK ajoute sa propre barre au-dessus de la nôtre."""
        _app, fen, _tache = self._principale_presentée(960)
        try:
            barres, pile = [], [fen]
            while pile:
                w = pile.pop()
                if isinstance(w, (Adw.HeaderBar, Gtk.HeaderBar)):
                    barres.append(w)
                else:
                    pile += list(_enfants(w))
            self.assertEqual(len(barres), 1, barres)
        finally:
            fen.destroy()
            self._iterer(150)

    def test_statistiques_entieres_a_360(self):
        _app, fen, _tache = self._principale_presentée(360)
        try:
            fen.rafraichir = lambda: True
            GLib.source_remove(fen._source_rafraichir)
            fen._source_rafraichir = GLib.timeout_add(60000, lambda: False)
            for cle, texte in (("donnees", "118,4 Go vérifiés sur 250,0 Go"),
                               ("fichiers", "1204 copiés, 1198 vérifiés sur 5310"),
                               ("debit", "112,5 Mo/s   (moyenne 98,2 Mo/s)"),
                               ("temps", "1 h 12 min écoulées, reste 45 min")):
                fen.ligne(cle, texte)
            self._iterer(300)
            self.assertLessEqual(fen.get_width(), 360)
            for cle in ("donnees", "fichiers", "debit", "temps"):
                self.assertFalse(fen.valeurs[cle].get_layout().is_ellipsized(), cle)
        finally:
            fen.destroy()
            self._iterer(150)

    def test_etat_vide_presenté(self):
        _app, fen, _tache = self._principale_presentée(960, avec_tache=False)
        try:
            self.assertTrue(fen.vue_vide.get_visible())
            self.assertFalse(fen.colonnes.get_visible())
            self.assertGreater(fen.vue_vide.get_height(), 100)
        finally:
            fen.destroy()
            self._iterer(150)

    def test_question_miroir_presentee(self):
        _app, fen, tache = self._principale_presentée(960)
        try:
            tache.question = {"t": "question", "q": "miroir", "n": 2,
                              "liste": ["/media/usb/x", "/media/usb/y"]}
            fen.rafraichir()
            self._iterer(300)
            self.assertIs(fen.question_affichee, tache.question)
        finally:
            fen.destroy()
            self._iterer(150)

    def test_historique_reflow_360(self):
        _reinitialiser_config()
        app = cs_app.Application()
        app.afficher_principale = lambda *a, **k: None
        fen = cs_app.FenetreHistorique(app)
        fen.set_default_size(360, 640)
        fen.present()
        self._iterer()
        try:
            self.assertLessEqual(fen.get_width(), 360,
                                 f"fenêtre élargie à {fen.get_width()} px")
        finally:
            fen.destroy()
            self._iterer(150)

    def test_preferences_reflow_360(self):
        _reinitialiser_config()
        app = cs_app.Application()
        fen = cs_app.FenetrePreferences(app)
        fen.set_default_size(360, 720)
        fen.present()
        self._iterer()
        try:
            self.assertLessEqual(fen.get_width(), 360,
                                 f"fenêtre élargie à {fen.get_width()} px")
        finally:
            fen.destroy()
            self._iterer(150)


if __name__ == "__main__":
    unittest.main()
