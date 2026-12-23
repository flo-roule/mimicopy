"""Tests du lot R2 (refonte UI libadwaita) : DialogueBackups migré en
Adw.AlertDialog (maquette écran 3) et FenetreColler au chrome Adw.

Dette corrigée en contre-revue R3 : ce module n'instancie PLUS aucun
widget au niveau module (l'ancienne sonde « Adw.AlertDialog() »
segfaultait à l'import sans display — sous GTK 4.22, créer un widget
sans display ouvert provoque un SIGSEGV qu'aucun try/except
n'intercepte, vérifié par sonde au lot R3) et préserve le
XDG_RUNTIME_DIR ambiant lorsque BROADWAY_DISPLAY est posé (le socket
broadway y réside, pattern des tests R3). Conséquence :
« python3 -m unittest discover -s tests » termine SANS segfault en
headless, les tests de widgets étant skippés avec raison documentée.

Ce qui est testé SANS display :
  - la hiérarchie de classes (DialogueBackups → Adw.AlertDialog,
    FenetreColler → Gtk.ApplicationWindow) — l'import de cs_app ne crée
    aucun widget ;
  - des pins de source sur les choix de conception vérifiés par sonde
    broadway (pas de réponse native AlertDialog, WrapBox, hauteur
    minimale 240 px, défaut Ignorer) et sur le chrome Adw de
    FenetreColler ;
  - des pins de NON-RÉGRESSION sur l'import lui-même (aucun constructeur
    de widget Adw./Gtk. au niveau module dans les modules de tests
    refonte r1/r2/r3 — parcours AST ; préservation de XDG_RUNTIME_DIR
    sous broadway dans r1/r2/r3).

Ce qui est testé AVEC display (skip documenté sinon) — DISPLAY_OK
(display ouvert à l'import de gi, ex. session X11 ou backend broadway) :
  - le CONTRACT de routage des réponses vers le moteur, par EXÉCUTION du
    vrai code de cs_app avec une fausse tâche enregistreuse : clics réels
    sur les boutons (emit « clicked »), signal « closed » réel (Échap /
    croix / fermeture), garde anti-double-réponse, et chaîne complète
    confirmation → dialogue parent (vraies classes des deux côtés) ;
  - le clic « Supprimer » n'envoie RIEN et ouvre la confirmation
    PAR-DESSUS le dialogue (present(parent=self)) — la classe
    DialogueConfirmationSuppression est remplacée par un espion le temps
    du test (present() exigerait un display) ;
  - une mesure de la largeur minimale du contenu (proxy du reflow 360 px ;
    la mesure faisant autorité, dialogue réalisé, est faite sur backend
    broadway — voir rapport du lot).

Le flux GTK complet sur display réel (focus initial effectif, Échap
clavier, empilement visuel) est vérifié par sonde broadway headless
(gtk4-broadwayd), pas ici ; la vérification sur display réel est
suspendue par l'agent principal.
"""

import ast
import atexit
import os
import sys
import tempfile
import types
import unittest

# Même bac à sable que tests/test_refonte_r1.py : cs_noyau calcule ses
# chemins à l'import à partir de HOME/XDG_*. XDG_RUNTIME_DIR n'est écrasé
# que si aucun backend broadway n'est demandé : le socket broadway y
# réside et doit rester joignable lors de l'import de gi (le display
# s'ouvre à l'import — sonde lot R3). Dette de la contre-revue R3 :
# l'écrasement inconditionnel cassait tout discover sous broadway.
_BAC = tempfile.TemporaryDirectory(prefix="mimicopy-test-refonte-r2-")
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
    from gi.repository import Adw, Gdk, Gtk  # noqa: E402
    ADW = True
except (ImportError, ValueError):
    Adw = Gdk = Gtk = None
    ADW = False

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "app"))

if ADW:
    import cs_app  # noqa: E402
    import cs_noyau as N  # noqa: E402
    # Dette de la contre-revue R3 : instancier un widget AU NIVEAU MODULE
    # (l'ancienne sonde « Adw.AlertDialog() ») provoquait un SEGFAULT à
    # l'import sans display. Désormais aucun widget n'est instancié à
    # l'import : les tests de widgets sont conditionnés à l'ouverture
    # effective du display à l'import de gi. Gdk.Display.get_default()
    # est une lecture sans effet de bord (aucune nouvelle tentative
    # d'initialisation, qui elle segfaulterait).
    DISPLAY_OK = Gdk.Display.get_default() is not None
else:
    DISPLAY_OK = False


class FausseTache:
    """Enregistre les appels du contrat moteur (repondre / annuler)."""

    def __init__(self):
        self.appels = []

    def repondre(self, *args):
        self.appels.append(("repondre", *args))

    def annuler(self):
        self.appels.append(("annuler",))


def question_factice():
    """Événement « question » q="backups" réaliste : 1 restaurable,
    1 supprimable, 1 protégée (compteurs exhaustifs du moteur)."""
    return {
        "t": "question", "q": "backups",
        "n": 3, "n_absentes": 1, "n_presentes": 1,
        "liste": [
            {"backup": ".photo.jpg.mimicopy-backup-4242-1700000000-1",
             "destination": "/media/usb/photo.jpg", "absente": True,
             "taille": 2400000, "date": 1700000000},
            {"backup": ".note.txt.mimicopy-backup-4242-1700000000-2",
             "destination": "/media/usb/note.txt", "supprimable": True,
             "taille": 12000, "date": 1700000001},
            {"backup": ".dos.mimicopy-backup-4242-1700000000-3",
             "destination": "/media/usb/dossier", "taille": 0, "date": 1700000002},
        ],
    }


def _source():
    with open(os.path.join(os.path.dirname(__file__), "..", "app", "cs_app.py"),
              encoding="utf-8") as f:
        return f.read()


def _bloc(source, nom_classe):
    debut = source.index(f"class {nom_classe}(")
    fin = source.find("\nclass ", debut + 1)
    return source[debut:fin if fin != -1 else len(source)]


@unittest.skipUnless(ADW, "libadwaita absent : dépendance indispensable depuis le lot R1")
class TestHierarchieR2(unittest.TestCase):
    def test_dialogue_backups_est_un_adw_alert_dialog(self):
        self.assertTrue(issubclass(cs_app.DialogueBackups, Adw.AlertDialog))

    def test_fenetre_coller_reste_une_fenetre_app(self):
        # FenetreColler doit rester une Gtk.ApplicationWindow : c'est une
        # fenêtre ACTIVE qui lit le presse-papiers (pas un AdwDialog).
        self.assertTrue(issubclass(cs_app.FenetreColler, Gtk.ApplicationWindow))

    def test_coller_a_le_chrome_adw(self):
        bloc = _bloc(_source(), "FenetreColler")
        self.assertIn("outiller_fenetre(", bloc)

    def test_appel_backups_presente_avec_parent(self):
        # Adw.Dialog.present(parent) : le dialogue backups doit être
        # présenté avec la fenêtre principale comme parent (R1 fait de
        # même pour Conflits/Miroir).
        self.assertIn("DialogueBackups(self, t, t.question).present(self)", _source())


@unittest.skipUnless(ADW and DISPLAY_OK, "display requis : sous GTK 4.22, instancier un widget sans display ouvert segfaulte (skip documenté en headless)")
class TestRoutageBackups(unittest.TestCase):
    """Contrat moteur de DialogueBackups, par exécution du vrai code."""

    def _dialogue(self):
        tache = FausseTache()
        d = cs_app.DialogueBackups(None, tache, question_factice())
        # close() sur un dialogue jamais présenté journalise un CRITICAL
        # Adwaita : on l'espionne (les tests vérifient aussi qu'il est
        # appelé). Sur display réel, close() ferme le dialogue présenté.
        d.appels_close = []
        d.close = lambda: d.appels_close.append(1)
        return d, tache

    def test_clic_ignorer_envoie_ignorer_et_ferme(self):
        d, tache = self._dialogue()
        d.b_ignorer.emit("clicked")
        self.assertEqual(tache.appels, [("repondre", "backups", "ignorer")])
        self.assertTrue(d.repondu)
        self.assertEqual(d.appels_close, [1])

    def test_clic_restaurer_envoie_restaurer(self):
        d, tache = self._dialogue()
        d.b_restaurer.emit("clicked")
        self.assertEqual(tache.appels, [("repondre", "backups", "restaurer")])

    def test_clic_supprimer_n_envoie_rien_et_ouvre_la_confirmation_par_dessus(self):
        d, tache = self._dialogue()
        crees = []

        class EspionConfirmation:
            def __init__(self, parent, n):
                self.parent = parent
                self.n = n
                self.presente_avec = None
                crees.append(self)

            def connect(self, *_args):
                pass

            def present(self, parent):
                self.presente_avec = parent

        original = cs_app.DialogueConfirmationSuppression
        cs_app.DialogueConfirmationSuppression = EspionConfirmation
        try:
            d.b_supprimer.emit("clicked")
        finally:
            cs_app.DialogueConfirmationSuppression = original
        # Rien envoyé au moteur, dialogue backups toujours ouvert…
        self.assertEqual(tache.appels, [])
        self.assertFalse(d.repondu)
        self.assertEqual(d.appels_close, [])
        # … et UNE confirmation créée, avec CE dialogue comme parent et
        # présentée PAR-DESSUS lui (present(parent=self)), avec le compte
        # EXHAUSTIF des supprimables.
        self.assertEqual(len(crees), 1)
        self.assertIs(crees[0].parent, d)
        self.assertIs(crees[0].presente_avec, d)
        self.assertEqual(crees[0].n, 1)

    def test_double_clic_supprimer_n_ouvre_qu_une_confirmation(self):
        d, _tache = self._dialogue()
        crees = []

        class EspionConfirmation:
            def __init__(self, parent, n):
                crees.append(self)

            def connect(self, *_args):
                pass

            def present(self, _parent):
                pass

        original = cs_app.DialogueConfirmationSuppression
        cs_app.DialogueConfirmationSuppression = EspionConfirmation
        try:
            d.b_supprimer.emit("clicked")
            d.b_supprimer.emit("clicked")
        finally:
            cs_app.DialogueConfirmationSuppression = original
        self.assertEqual(len(crees), 1)

    def test_garde_anti_double_reponse(self):
        d, tache = self._dialogue()
        d.b_ignorer.emit("clicked")
        d.b_restaurer.emit("clicked")
        d.repondre("supprimer")
        self.assertEqual(tache.appels, [("repondre", "backups", "ignorer")])

    def test_signal_closed_reel_envoie_ignorer_une_seule_fois(self):
        """Échap / croix / fermeture : AdwDialog émet « closed » sur tout
        chemin de fermeture (vérifié par sonde broadway) ; le gestionnaire
        connecté envoie « ignorer » — exactement une fois, même si le
        signal est émis plusieurs fois."""
        d, tache = self._dialogue()
        d.emit("closed")
        d.emit("closed")
        self.assertEqual(tache.appels, [("repondre", "backups", "ignorer")])
        self.assertTrue(d.repondu)

    def test_closed_apres_reponse_n_envoie_rien(self):
        d, tache = self._dialogue()
        d.b_restaurer.emit("clicked")
        d.emit("closed")
        self.assertEqual(tache.appels, [("repondre", "backups", "restaurer")])

    def test_defaut_est_ignorer(self):
        """Défaut = Ignorer : widget par défaut du dialogue (Entrée) ET
        focus-widget déclaré (propriété native focus-widget d'Adw.Dialog,
        set_focus dans __init__) — assertions réelles sur l'instance."""
        d, _tache = self._dialogue()
        self.assertIs(d.get_default_widget(), d.b_ignorer)
        self.assertIs(d.get_focus(), d.b_ignorer)

    def test_libelles_boutons_viennent_des_fonctions_pures(self):
        d, _tache = self._dialogue()
        libelles = N.libelles_backups(N.actions_backups(question_factice()))
        self.assertEqual(d.b_ignorer.get_child().get_label(), "Ignorer")
        self.assertEqual(d.b_restaurer.get_child().get_label(), libelles["bouton_restaurer"])
        self.assertEqual(d.b_supprimer.get_child().get_label(), libelles["bouton_supprimer"])

    def test_largeur_minimale_du_contenu_headless(self):
        """Proxy headless du reflow 360 px (CA-R4) : la largeur MINIMALE du
        contenu (extra-child) doit tenir dans 360 px moins le chrome du
        dialogue. La mesure faisant autorité (dialogue réalisé, chrome
        compris) est faite sur backend broadway — voir rapport du lot R2."""
        d, _tache = self._dialogue()
        mini, _nat, _mb, _nb = d.get_extra_child().measure(Gtk.Orientation.HORIZONTAL, -1)
        self.assertLessEqual(mini, 360 - 24,
                             f"largeur minimale du contenu : {mini} px")


@unittest.skipUnless(ADW and DISPLAY_OK, "display requis : sous GTK 4.22, instancier un widget sans display ouvert segfaulte (skip documenté en headless)")
class TestConfirmationSurBackups(unittest.TestCase):
    """Chaîne complète confirmation → dialogue parent, avec les VRAIES
    classes des deux côtés (seul present() est hors test, il exigerait un
    display) : seule la confirmation envoie « backups supprimer », via la
    garde du parent ; Annuler/Échap n'envoient rien."""

    def _couple(self):
        tache = FausseTache()
        d = cs_app.DialogueBackups(None, tache, question_factice())
        d.close = lambda: None
        conf = cs_app.DialogueConfirmationSuppression(d, 1)
        return d, tache, conf

    def test_confirmation_envoie_supprimer_via_la_garde_du_parent(self):
        d, tache, conf = self._couple()
        cs_app.DialogueConfirmationSuppression._sur_response(conf, None, "supprimer")
        cs_app.DialogueConfirmationSuppression._sur_response(conf, None, "supprimer")  # double activation
        self.assertEqual(tache.appels, [("repondre", "backups", "supprimer")])
        self.assertTrue(d.repondu)

    def test_annuler_n_envoie_rien(self):
        d, tache, conf = self._couple()
        cs_app.DialogueConfirmationSuppression._sur_response(conf, None, "annuler")
        self.assertEqual(tache.appels, [])
        self.assertFalse(d.repondu)

    def test_confirmation_apres_fermeture_du_parent_n_envoie_rien(self):
        """Si le dialogue backups a déjà répondu (fermé entre-temps), la
        garde du parent bloque tout nouvel envoi."""
        d, tache, conf = self._couple()
        d.repondre("ignorer")
        cs_app.DialogueConfirmationSuppression._sur_response(conf, None, "supprimer")
        self.assertEqual(tache.appels, [("repondre", "backups", "ignorer")])


@unittest.skipUnless(ADW, "libadwaita absent : dépendance indispensable depuis le lot R1")
class TestChoixConceptionR2(unittest.TestCase):
    """Pins de source sur les choix de conception du lot R2, chacun
    vérifié par sonde sur backend broadway headless (voir docstring de
    DialogueBackups et rapport du lot)."""

    @classmethod
    def setUpClass(cls):
        cls.source = _source()
        cls.bloc = _bloc(cls.source, "DialogueBackups")

    def test_pas_de_reponse_native_alert_dialog(self):
        """Sonde broadway : une réponse native FERME automatiquement
        l'AlertDialog — or « Supprimer » doit ouvrir la confirmation sans
        fermer le dialogue backups. Donc aucun add_response."""
        self.assertNotIn("add_response", self.bloc)

    def test_fermeture_par_signal_closed(self):
        self.assertIn('connect("closed"', self.bloc)

    def test_rangee_boutons_wrapbox(self):
        self.assertIn("Adw.WrapBox", self.bloc)

    def test_acquis_fix_ui_hauteur_mini_240(self):
        self.assertIn("set_min_content_height(240)", self.bloc)

    def test_defaut_ignorer_suggere_et_destructif_separe(self):
        self.assertIn('bouton("Ignorer", "suggested-action")', self.bloc)
        self.assertIn('bouton(libelles["bouton_supprimer"], "destructive-action")', self.bloc)
        self.assertIn("set_default_widget(self.b_ignorer)", self.bloc)

    def test_focus_initial_via_propriete_native(self):
        """Revue à froid : la propriété focus-widget d'Adw.Dialog existe
        (set_focus, libadwaita ≥ 1.5) — le focus initial est déclaré
        nativement dans __init__, sans retry idle_add (solution prouvée par
        exécution sur broadway : has_focus() vrai après present())."""
        self.assertIn("self.set_focus(self.b_ignorer)", self.bloc)
        self.assertNotIn("_focus_defaut", self.bloc)
        self.assertNotIn("idle_add", self.bloc)

    def test_confirmation_presentee_par_dessus(self):
        self.assertIn("d.present(self)", self.bloc)

    def test_libelles_fonctions_pures_inchangees(self):
        self.assertIn("N.actions_backups(q)", self.bloc)
        self.assertIn("N.libelles_backups(actions)", self.bloc)

    def test_aucune_couleur_de_texte_introduite(self):
        """Lot R2 : aucune couleur de texte introduite (mesure WCAG : toute
        couleur sémantique en petit texte échoue AA sous Yaru clair —
        @warning_color #f99b11 ≈ 2,2:1). L'emphase « restaurable » est
        portée par la graisse ; les nouvelles classes CSS n'ont aucune
        déclaration `color:`."""
        for classe in (".cs-mono", ".cs-restaurable"):
            debut = self.source.index(classe + " {")
            fin = self.source.index("}", debut)
            bloc = self.source[debut:fin]
            self.assertNotIn("#", bloc, f"couleur en dur dans {classe}")
            self.assertNotIn("color:", bloc, f"couleur de texte dans {classe}")
        self.assertIn(".cs-restaurable { font-weight: 600; }", self.source)

    def test_coller_routage_inchange(self):
        bloc = _bloc(self.source, "FenetreColler")
        self.assertIn("N.chemins_depuis_presse_papiers(texte)", bloc)
        self.assertIn("self.app.ajouter(N.Tache(mode, self.chemins, dest, options))", bloc)
        self.assertIn("choisir_dossier(self, \"Coller vers…\", self.lancer)", bloc)


@unittest.skipUnless(ADW, "libadwaita absent : dépendance indispensable depuis le lot R1")
class TestNonRegressionImportHeadless(unittest.TestCase):
    """Pins de non-régression de la dette « discover headless » (contre-
    revue R3) : aucun module de tests refonte ne doit instancier de
    widget au niveau module (SIGSEGV à l'import sans display, reproduit
    par la revue y compris avec le cs_app.py de HEAD), et r1/r2/r3 doivent
    préserver XDG_RUNTIME_DIR lorsque BROADWAY_DISPLAY est posé."""

    MODULES = ("test_refonte_r1.py", "test_refonte_r2.py", "test_refonte_r3.py")

    def _source_module(self, nom):
        with open(os.path.join(os.path.dirname(__file__), nom),
                  encoding="utf-8") as f:
            return f.read()

    def test_aucun_constructeur_de_widget_au_niveau_module(self):
        """Parcours AST : aucun appel Adw.* / Gtk.* / cs_app.* dans les
        instructions exécutées à l'import (niveau module, y compris corps
        de classes ; on ne descend pas dans les fonctions/lambdas où les
        widgets sont légitimes — setUp, méthodes de test). C'est ce
        pattern (l'ancienne sonde « Adw.AlertDialog() » de r2) qui
        segfaultait. Gdk.Display.get_default() est une lecture sans effet
        de bord : volontairement NON surveillé."""
        def appels_import(noeud):
            """Appels du sous-arbre exécutés à l'import : on descend
            partout SAUF dans les corps de fonctions/lambdas."""
            if isinstance(noeud, (ast.FunctionDef, ast.AsyncFunctionDef,
                                  ast.Lambda)):
                return []
            trouves = [noeud] if isinstance(noeud, ast.Call) else []
            for enfant in ast.iter_child_nodes(noeud):
                trouves.extend(appels_import(enfant))
            return trouves

        def nom_pointille(fonc):
            parts = []
            while isinstance(fonc, ast.Attribute):
                parts.append(fonc.attr)
                fonc = fonc.value
            if isinstance(fonc, ast.Name):
                parts.append(fonc.id)
            return ".".join(reversed(parts))

        for nom in self.MODULES:
            arbre = ast.parse(self._source_module(nom))
            for appel in appels_import(arbre):
                nom_appel = nom_pointille(appel.func)
                self.assertFalse(
                    nom_appel.startswith(("Adw.", "Gtk.", "cs_app.")),
                    f"{nom} : constructeur {nom_appel}() exécuté à l'import "
                    f"(ligne {appel.lineno}) — SIGSEGV garanti sans display")

    def test_xdg_runtime_dir_preserve_sous_broadway(self):
        """r1/r2/r3 ne doivent plus écraser XDG_RUNTIME_DIR
        inconditionnellement : l'affectation doit être placée APRÈS le
        garde-fou BROADWAY_DISPLAY (pattern des tests R3) pour que le
        socket broadway reste joignable à l'import de gi."""
        for nom in self.MODULES:
            source = self._source_module(nom)
            garde = source.index('os.environ.get("BROADWAY_DISPLAY")')
            affectation = source.index('os.environ["XDG_RUNTIME_DIR"]')
            self.assertLess(garde, affectation,
                            f"{nom} : XDG_RUNTIME_DIR écrasé avant le "
                            f"garde-fou BROADWAY_DISPLAY")


if __name__ == "__main__":
    unittest.main()
