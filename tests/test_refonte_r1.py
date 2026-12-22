"""Tests du lot R1 (refonte UI libadwaita) : socle Adw, migration des
dialogues vers Adw.AlertDialog, À propos vers Adw.AboutDialog.

Ce qui est testé SANS display :
  - la hiérarchie de classes (Application → Adw.Application, dialogues →
    Adw.AlertDialog, À propos → Adw.AboutDialog) — l'import de cs_app ne
    crée aucun widget, il est donc possible sans serveur graphique ;
  - le CONTRACT de routage des réponses vers le moteur (Tache.repondre /
    Tache.annuler, garde anti-double-réponse « repondu ») : les gestionnaires
    de réponse sont des fonctions simples que l'on appelle avec un « self »
    factice (SimpleNamespace) et une fausse tâche qui enregistre ses appels —
    le code testé est le vrai code de cs_app, pas une copie ;
  - quelques pins de source sur les défauts sûrs déclaratifs (réponse par
    défaut / réponse de fermeture), non instanciables sans display.

Le flux GTK complet (focus initial, Échap, clics) est vérifié par smoke test
sur display réel (protocole de vérification graphique du lot), pas ici.
"""

import atexit
import os
import sys
import tempfile
import types
import unittest

# Lot 3.1 — même bac à sable que test_notes.py : cs_noyau calcule ses chemins
# à l'import à partir de HOME/XDG_* ; le bac à sable garantit qu'aucun effet
# de bord n'atteint le vrai HOME, quel que soit l'ordre d'import des modules.
# Dette de la contre-revue R3 : XDG_RUNTIME_DIR n'est écrasé que si aucun
# backend broadway n'est demandé — le socket broadway y réside et doit
# rester joignable lors de l'import de gi (le display s'ouvre à l'import,
# sonde lot R3) ; pattern des tests R3.
_BAC = tempfile.TemporaryDirectory(prefix="mimicopy-test-refonte-r1-")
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
    """Retourne le vrai module « gi ».

    tests/gi_factice.py (utilisé par test_nautilus, importé avant nous par
    unittest discover) remplace sys.modules["gi"] par un factice dépourvu de
    require_version : on retire le factice puis on ré-importe le vrai module.
    Les modules déjà importés (l'extension Nautilus factice) conservent leurs
    propres références, ils ne sont pas affectés."""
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
    from gi.repository import Adw  # noqa: E402
    ADW = True
except (ImportError, ValueError):
    Adw = None
    ADW = False

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "app"))

if ADW:
    import cs_app  # noqa: E402


class FausseTache:
    """Enregistre les appels du contrat moteur (repondre / annuler)."""

    def __init__(self):
        self.appels = []

    def repondre(self, *args):
        self.appels.append(("repondre", *args))

    def annuler(self):
        self.appels.append(("annuler",))


class FauxBouton:
    """CheckButton / DropDown factice (get_active / get_selected)."""

    def __init__(self, actif=False, selected=0):
        self._actif = actif
        self._selected = selected

    def get_active(self):
        return self._actif

    def get_selected(self):
        return self._selected


@unittest.skipUnless(ADW, "libadwaita absent : dépendance indispensable depuis le lot R1")
class TestHierarchieAdw(unittest.TestCase):
    """Le socle du lot R1 : les classes migrées héritent bien des classes Adw."""

    def test_application_est_une_adw_application(self):
        self.assertTrue(issubclass(cs_app.Application, Adw.Application))

    def test_dialogues_sont_des_adw_alert_dialog(self):
        for cls in (cs_app.DialogueConflits, cs_app.DialogueMiroir,
                    cs_app.DialogueConfirmationSuppression):
            self.assertTrue(issubclass(cls, Adw.AlertDialog), cls.__name__)

    def test_a_propos_construit_un_adw_about_dialog(self):
        """AdwAboutDialog est un type FINAL (non dérivable, vérifié à
        l'import) : FenetreAPropos est une enveloppe qui le construit —
        pin de source sur la construction et le signal activate-link."""
        with open(os.path.join(os.path.dirname(__file__), "..", "app", "cs_app.py"),
                  encoding="utf-8") as f:
            source = f.read()
        debut = source.index("class FenetreAPropos")
        fin = source.find("\nclass ", debut + 1)
        bloc = source[debut:fin if fin != -1 else len(source)]
        self.assertIn("Adw.AboutDialog(", bloc)
        self.assertIn('"activate-link"', bloc)
        self.assertIn("add_link", bloc)
        # l'enveloppe expose l'interface utilisée par Application
        for methode in ("present", "focus_action_defaut"):
            self.assertTrue(hasattr(cs_app.FenetreAPropos, methode), methode)

    def test_uris_internes_sur_domaine_invalide(self):
        """Les URI interceptées par activate-link ne doivent jamais être
        résolues par un navigateur (domaine .invalid réservé, RFC 2606)."""
        for uri in (cs_app.FenetreAPropos.LIEN_NOUVEAUTES, cs_app.FenetreAPropos.LIEN_LICENCE):
            self.assertIn(".invalid", uri)


@unittest.skipUnless(ADW, "libadwaita absent : dépendance indispensable depuis le lot R1")
class TestRoutageReponsesMiroir(unittest.TestCase):
    """DialogueMiroir : le contrat avec le moteur est inchangé."""

    def _dialogue_factice(self):
        return types.SimpleNamespace(repondu=False, tache=FausseTache())

    def test_reponse_oui_routee_vers_le_moteur(self):
        d = self._dialogue_factice()
        cs_app.DialogueMiroir._sur_response(d, None, "oui")
        self.assertEqual(d.tache.appels, [("repondre", "miroir", "oui")])

    def test_reponse_non_routee_vers_le_moteur(self):
        d = self._dialogue_factice()
        cs_app.DialogueMiroir._sur_response(d, None, "non")
        self.assertEqual(d.tache.appels, [("repondre", "miroir", "non")])

    def test_garde_anti_double_reponse(self):
        d = self._dialogue_factice()
        cs_app.DialogueMiroir._sur_response(d, None, "non")
        cs_app.DialogueMiroir._sur_response(d, None, "oui")
        self.assertEqual(d.tache.appels, [("repondre", "miroir", "non")])


@unittest.skipUnless(ADW, "libadwaita absent : dépendance indispensable depuis le lot R1")
class TestRoutageReponsesConflits(unittest.TestCase):
    """DialogueConflits : « Continuer » route le choix radio, la fermeture
    annule l'opération (comme le close-request d'avant), une seule fois."""

    def _dialogue_factice(self, cle_active="intelligent", diff=0, retenir=False):
        d = types.SimpleNamespace(
            repondu=False,
            tache=FausseTache(),
            choix={"intelligent": FauxBouton(cle_active == "intelligent"),
                   "ignorer": FauxBouton(cle_active == "ignorer"),
                   "ecraser": FauxBouton(cle_active == "ecraser")},
            dd_diff=FauxBouton(selected=diff),
            retenir=FauxBouton(actif=retenir),
        )
        # _sur_response appelle self.valider() / self.annuler() : on les relie
        # aux VRAIES fonctions de cs_app, appliquées à ce self factice.
        d.valider = lambda: cs_app.DialogueConflits.valider(d)
        d.annuler = lambda: cs_app.DialogueConflits.annuler(d)
        return d

    def test_continuer_intelligent_envoie_cle_et_diff(self):
        d = self._dialogue_factice(cle_active="intelligent", diff=1)
        cs_app.DialogueConflits._sur_response(d, None, "continuer")
        # DIFFERENTS[1] = ("ignorer", ...) → « intelligent:ignorer »
        self.assertEqual(d.tache.appels, [("repondre", "conflit", "intelligent:ignorer")])

    def test_continuer_autre_cle_envoie_la_cle_seule(self):
        d = self._dialogue_factice(cle_active="ecraser")
        cs_app.DialogueConflits._sur_response(d, None, "continuer")
        self.assertEqual(d.tache.appels, [("repondre", "conflit", "ecraser")])

    def test_fermeture_annule_loperation(self):
        d = self._dialogue_factice()
        cs_app.DialogueConflits._sur_response(d, None, "annuler")
        self.assertEqual(d.tache.appels, [("annuler",)])

    def test_activation_du_defaut_envoie_annuler_jamais_conflit(self):
        """Arbitrage utilisateur (revue R1) : le bouton par défaut de
        DialogueConflits est « annuler » (pinné dans
        TestDefautsSureteDeclaration) — son activation (Entrée) doit envoyer
        (« annuler »,) à la tâche et PLUS JAMAIS (« repondre », « conflit »,
        …). Le clic sur « Continuer » reste routé séparément (tests
        ci-dessus)."""
        d = self._dialogue_factice(cle_active="ecraser")  # politique destructive
        cs_app.DialogueConflits._sur_response(d, None, "annuler")  # = défaut
        self.assertEqual(d.tache.appels, [("annuler",)])
        self.assertFalse(any(a[0] == "repondre" for a in d.tache.appels))

    def test_garde_anti_double_reponse(self):
        d = self._dialogue_factice()
        cs_app.DialogueConflits._sur_response(d, None, "annuler")
        cs_app.DialogueConflits._sur_response(d, None, "continuer")
        self.assertEqual(d.tache.appels, [("annuler",)])


@unittest.skipUnless(ADW, "libadwaita absent : dépendance indispensable depuis le lot R1")
class TestRoutageConfirmationSuppression(unittest.TestCase):
    """DialogueConfirmationSuppression : seule la confirmation envoie
    « supprimer » au dialogue parent ; annuler/fermeture n'envoient rien."""

    def _dialogue_factice(self):
        parent = types.SimpleNamespace(appels=[], repondre=lambda r: parent.appels.append(r))
        return types.SimpleNamespace(parent_dialogue=parent), parent

    def test_confirmation_envoie_supprimer_au_parent(self):
        d, parent = self._dialogue_factice()
        cs_app.DialogueConfirmationSuppression._sur_response(d, None, "supprimer")
        self.assertEqual(parent.appels, ["supprimer"])

    def test_annuler_n_envoie_rien(self):
        d, parent = self._dialogue_factice()
        cs_app.DialogueConfirmationSuppression._sur_response(d, None, "annuler")
        self.assertEqual(parent.appels, [])


@unittest.skipUnless(ADW, "libadwaita absent : dépendance indispensable depuis le lot R1")
class TestDefautsSureteDeclaration(unittest.TestCase):
    """Pins de source sur les défauts sûrs déclaratifs (non instanciables
    sans display) : réponse par défaut et réponse de fermeture (Échap)."""

    @classmethod
    def setUpClass(cls):
        with open(os.path.join(os.path.dirname(__file__), "..", "app", "cs_app.py"),
                  encoding="utf-8") as f:
            cls.source = f.read()

    def _bloc(self, nom_classe):
        debut = self.source.index(f"class {nom_classe}(")
        fin = self.source.find("\nclass ", debut + 1)
        return self.source[debut:fin if fin != -1 else len(self.source)]

    def test_confirmation_defaut_et_fermeture_sur_annuler(self):
        bloc = self._bloc("DialogueConfirmationSuppression")
        self.assertIn('set_default_response("annuler")', bloc)
        self.assertIn('set_close_response("annuler")', bloc)

    def test_miroir_defaut_et_fermeture_sur_ne_rien_supprimer(self):
        bloc = self._bloc("DialogueMiroir")
        self.assertIn('set_default_response("non")', bloc)
        self.assertIn('set_close_response("non")', bloc)

    def test_conflits_defaut_annuler_fermeture_annuler(self):
        """Arbitrage utilisateur validé en revue R1 : « Annuler l'opération »
        est le bouton par défaut (suggested + default-response) dans
        DialogueConflits — Entrée annule l'opération au lieu d'appliquer la
        politique radio. Fermeture/Échap = annuler (inchangé)."""
        bloc = self._bloc("DialogueConflits")
        self.assertIn('set_default_response("annuler")', bloc)
        self.assertIn('set_close_response("annuler")', bloc)
        self.assertIn('set_response_appearance("annuler", Adw.ResponseAppearance.SUGGESTED)', bloc)
        self.assertNotIn('set_default_response("continuer")', bloc)
        self.assertNotIn('set_response_appearance("continuer"', bloc)

    def test_pastille_utilise_les_couleurs_nommees_du_theme(self):
        """Aucune couleur en dur dans la pastille : uniquement des couleurs
        nommées Adwaita (suit thème clair/sombre et accent utilisateur).
        Révision revue : texte en couleur de texte par défaut (@card_fg_color,
        indépendant de l'accent → contraste robuste), identité accent portée
        par le fond teinté et le liseré."""
        self.assertIn("alpha(@accent_bg_color", self.source)
        self.assertIn("color: @card_fg_color", self.source)
        self.assertNotIn("color: @accent_color", self.source)

    def test_verification_adw_au_demarrage_avec_message_clair(self):
        self.assertIn("gi.require_version(\"Adw\", \"1\")", self.source)
        self.assertIn("sudo apt install libadwaita-1-0 gir1.2-adw-1", self.source)


class TestRegressionOneShotCli(unittest.TestCase):
    """Révision revue lot R1 (régression) : pour les invocations CLI one-shot
    (--a-propos, --notes-version), une FenetrePrincipale cachée était créée
    comme parent et l'application continuait de tourner invisiblement après
    fermeture du dialogue — avant R1, l'app quittait. Pins de source sur le
    correctif (le comportement complet est vérifié par smoke test sur display
    réel : le processus doit se terminer à la fermeture du dialogue)."""

    @classmethod
    def setUpClass(cls):
        with open(os.path.join(os.path.dirname(__file__), "..", "app", "cs_app.py"),
                  encoding="utf-8") as f:
            cls.source = f.read()

    def _methode(self, nom):
        debut = self.source.index(f"    def {nom}(")
        fin = self.source.find("\n    def ", debut + 1)
        return self.source[debut:fin if fin != -1 else len(self.source)]

    def test_fenetre_parent_ne_cree_pas_de_principale_cachee(self):
        bloc = self._methode("_fenetre_parent")
        self.assertNotIn("afficher_principale", bloc)
        self.assertIn("return self.principale", bloc)

    def test_a_propos_one_shot_retient_l_application_jusqu_a_fermeture(self):
        bloc = self._methode("afficher_a_propos")
        self.assertIn("self.hold()", bloc)
        self.assertIn('"closed"', bloc)
        self.assertIn("self.release()", bloc)

    def test_sur_lien_ouvre_la_cible_avant_de_fermer(self):
        """En one-shot, la fermeture du dialogue À propos libère le hold :
        la fenêtre cible (Notes/Licence) doit exister AVANT, sinon
        l'application quitte avant de l'avoir affichée. Vérifié branche
        par branche (chaque lien a son propre close())."""
        bloc = self._methode("_sur_lien")
        branches = (("LIEN_NOUVEAUTES", "afficher_notes_version"),
                    ("LIEN_LICENCE", "FenetreLicence"))
        for lien, cible in branches:
            debut = bloc.index(f"if uri == self.{lien}:")
            suivants = [bloc.find(f"if uri == self.{autre}:", debut + 1)
                        for autre, _ in branches if autre != lien]
            suivants = [i for i in suivants if i != -1]
            fin = min(suivants) if suivants else len(bloc)
            segment = bloc[debut:fin]
            self.assertLess(segment.index(cible), segment.index("self.dialogue.close()"),
                            f"{cible} doit précéder self.dialogue.close() dans la branche {lien}")


if __name__ == "__main__":
    unittest.main()
