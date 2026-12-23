"""Tests unitaires des notes de version (lot 5) : parsing sans GTK de
CHANGELOG.md par cs_noyau.analyser_notes_version / charger_notes_version.
"""

import atexit
import os
import sys
import tempfile
import unittest

# Lot 3.1 — même bac à sable que test_noyau.py : cs_noyau calcule ses chemins
# (CONFIG_DIR, DONNEES…) à l'import à partir de HOME/XDG_*. Les tests
# ci-dessous passent des chemins explicites et ne dépendent pas de ces
# constantes, mais le bac à sable garantit qu'aucun effet de bord n'atteint
# le vrai HOME, quel que soit l'ordre d'import des modules de test.
_BAC = tempfile.TemporaryDirectory(prefix="mimicopy-test-notes-")
atexit.register(_BAC.cleanup)
for _variable, _dossier in (("HOME", "home"), ("XDG_CONFIG_HOME", "config"),
                            ("XDG_DATA_HOME", "data"), ("XDG_RUNTIME_DIR", "runtime")):
    _chemin = os.path.join(_BAC.name, _dossier)
    os.makedirs(_chemin, exist_ok=True)
    if _variable == "XDG_RUNTIME_DIR":
        os.chmod(_chemin, 0o700)
    os.environ[_variable] = _chemin

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "app"))

import cs_noyau  # noqa: E402

EXTRAIT = """# Notes de version de Mimicopy

Préambule ignoré par le parsing.

## 1.0

Première version.
- puce une
- puce deux

## 2.2

Version courante.

## 2.0

Version intermédiaire.
"""


class TestAnalyserNotes(unittest.TestCase):
    """Parsing pur (texte en entrée), sans système de fichiers."""

    def test_nominal_titres_contenus_et_puces(self):
        notes = cs_noyau.analyser_notes_version(EXTRAIT)
        self.assertEqual([n["titre"] for n in notes], ["2.2", "2.0", "1.0"])
        self.assertEqual(notes[2]["contenu"], "Première version.\n• puce une\n• puce deux")
        self.assertEqual(notes[0]["contenu"], "Version courante.")

    def test_tri_de_la_plus_recente_a_la_plus_ancienne(self):
        """L'ordre du fichier n'importe pas : le tri est numérique descendant."""
        notes = cs_noyau.analyser_notes_version(EXTRAIT)
        self.assertEqual([n["version"] for n in notes], [(2, 2), (2, 0), (1, 0)])

    def test_tri_numerique_pas_alphabetique(self):
        texte = "## 2.9\n\nneuf\n\n## 2.10\n\ndix\n"
        notes = cs_noyau.analyser_notes_version(texte)
        self.assertEqual([n["version"] for n in notes], [(2, 10), (2, 9)])

    def test_version_courante_reperee(self):
        notes = cs_noyau.analyser_notes_version(EXTRAIT, version_courante="2.0")
        self.assertEqual([n["courante"] for n in notes], [False, True, False])

    def test_version_courante_par_defaut_c_est_VERSION(self):
        notes = cs_noyau.analyser_notes_version(f"## {cs_noyau.VERSION}\n\nun\n\n## 1.0\n\ndeux\n")
        attendue = tuple(int(x) for x in cs_noyau.VERSION.split("."))
        courantes = [n for n in notes if n["courante"]]
        self.assertEqual(len(courantes), 1)
        self.assertEqual(courantes[0]["version"], attendue)

    def test_aucune_section_ne_correspond_a_la_version_courante(self):
        notes = cs_noyau.analyser_notes_version(EXTRAIT, version_courante="3.0")
        self.assertFalse(any(n["courante"] for n in notes))

    def test_titre_avec_precision(self):
        """« 2.2 (en préparation) » : le numéro est extrait en tête de titre."""
        notes = cs_noyau.analyser_notes_version("## 2.2 (en préparation)\n\nen cours\n")
        self.assertEqual(notes[0]["version"], (2, 2))
        self.assertEqual(notes[0]["titre"], "2.2 (en préparation)")

    def test_titre_sans_numero_va_en_fin_de_liste(self):
        texte = "## Notes diverses\n\ndivers\n\n## 1.0\n\nun\n"
        notes = cs_noyau.analyser_notes_version(texte)
        self.assertEqual([n["titre"] for n in notes], ["1.0", "Notes diverses"])
        self.assertIsNone(notes[1]["version"])
        self.assertFalse(notes[1]["courante"])

    def test_sans_titre_de_version_liste_vide(self):
        self.assertEqual(cs_noyau.analyser_notes_version("juste du texte\n- une puce\n"), [])
        self.assertEqual(cs_noyau.analyser_notes_version(""), [])
        self.assertEqual(cs_noyau.analyser_notes_version(None), [])

    def test_preambule_ignore(self):
        """Tout ce qui précède le premier « ## » n'appartient à aucune section."""
        notes = cs_noyau.analyser_notes_version(EXTRAIT)
        for n in notes:
            self.assertNotIn("Préambule", n["contenu"])

    def test_contenu_vide(self):
        notes = cs_noyau.analyser_notes_version("## 1.0\n\n## 2.0\n\ntexte\n")
        self.assertEqual(notes[1]["contenu"], "")
        self.assertEqual(notes[0]["contenu"], "texte")


class TestChargerNotes(unittest.TestCase):
    """Chargement depuis un fichier : cas nominal et replis sans crash."""

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.chemin = os.path.join(self._tmp.name, "CHANGELOG.md")

    def ecrire(self, contenu):
        with open(self.chemin, "w", encoding="utf-8") as f:
            f.write(contenu)

    def test_fichier_absent_liste_vide_sans_crash(self):
        absent = os.path.join(self._tmp.name, "absent.md")
        self.assertEqual(cs_noyau.charger_notes_version(absent), [])

    def test_fichier_illisible_liste_vide_sans_crash(self):
        # Un dossier à la place du fichier : open() échoue (OSError), y compris
        # en root où chmod 000 serait inopérant.
        self.assertEqual(cs_noyau.charger_notes_version(self._tmp.name), [])

    def test_contenu_invalide_liste_vide(self):
        self.ecrire("ceci n'a aucun titre de version\n- juste une puce\n")
        self.assertEqual(cs_noyau.charger_notes_version(self.chemin), [])

    def test_contenu_non_utf8_liste_vide_sans_crash(self):
        with open(self.chemin, "wb") as f:
            f.write(b"## 1.0\n\xff\xfe invalide\n")
        self.assertEqual(cs_noyau.charger_notes_version(self.chemin), [])

    def test_nominal_depuis_fichier(self):
        self.ecrire(EXTRAIT)
        notes = cs_noyau.charger_notes_version(self.chemin)
        self.assertEqual([n["version"] for n in notes], [(2, 2), (2, 0), (1, 0)])

    def test_chemin_par_defaut_a_cote_du_module(self):
        self.assertEqual(cs_noyau.CHANGELOG,
                         os.path.join(cs_noyau.DOSSIER_LIB, "CHANGELOG.md"))


class TestChangelogDuProjet(unittest.TestCase):
    """Verrou : le vrai CHANGELOG.md du dépôt reste exploitable par l'app."""

    def test_changelog_est_exploitable(self):
        chemin = os.path.join(os.path.dirname(__file__), "..", "CHANGELOG.md")
        notes = cs_noyau.charger_notes_version(chemin)
        numeros = [n["version"] for n in notes]
        self.assertNotIn(None, numeros)
        for attendue in ((2, 2, 0), (2, 1, 0), (2, 0), (1, 0)):
            self.assertIn(attendue, numeros)
        self.assertEqual(numeros, sorted(numeros, reverse=True))
        courantes = [n for n in notes if n["courante"]]
        self.assertEqual(len(courantes), 1)
        self.assertEqual(courantes[0]["version"],
                         tuple(int(x) for x in cs_noyau.VERSION.split(".")))
        for n in notes:
            self.assertTrue(n["contenu"].strip(), n["titre"])


class TestChargerLicence(unittest.TestCase):
    """Revue lot 5 — chargement du texte de la licence sans GTK : nominal et
    replis sans crash (l'interface affiche un message si la chaîne est vide)."""

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.chemin = os.path.join(self._tmp.name, "LICENSE")

    def test_nominal(self):
        with open(self.chemin, "w", encoding="utf-8") as f:
            f.write("MIT License\n\nPermission is hereby granted...\n")
        self.assertEqual(cs_noyau.charger_licence(self.chemin),
                         "MIT License\n\nPermission is hereby granted...\n")

    def test_fichier_absent_chaine_vide_sans_crash(self):
        absent = os.path.join(self._tmp.name, "absent")
        self.assertEqual(cs_noyau.charger_licence(absent), "")

    def test_fichier_illisible_chaine_vide_sans_crash(self):
        # Un dossier à la place du fichier : open() échoue (OSError), y compris
        # en root où chmod 000 serait inopérant.
        self.assertEqual(cs_noyau.charger_licence(self._tmp.name), "")

    def test_contenu_non_utf8_chaine_vide_sans_crash(self):
        with open(self.chemin, "wb") as f:
            f.write(b"MIT \xff\xfe invalide\n")
        self.assertEqual(cs_noyau.charger_licence(self.chemin), "")

    def test_chemin_par_defaut_est_licence_a_cote_du_module(self):
        self.assertEqual(cs_noyau.LICENCE,
                         os.path.join(cs_noyau.DOSSIER_LIB, "LICENSE"))

    def test_licence_du_depot_est_lisible(self):
        """Verrou : le vrai LICENSE de la racine reste lisible par l'app."""
        chemin = os.path.join(os.path.dirname(__file__), "..", "LICENSE")
        texte = cs_noyau.charger_licence(chemin)
        self.assertIn("MIT", texte)
        self.assertIn("Permission is hereby granted", texte)


if __name__ == "__main__":
    unittest.main()
