"""Tests unitaires pour le noyau Python de Mimicopy (cs_noyau.py)."""

import unittest
import tempfile
import os
import json
import sys

# Ajouter le dossier app au path pour importer cs_noyau
sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "app"))

from cs_noyau import DEFAUTS, NOM, VERSION


class TestConfiguration(unittest.TestCase):
    """Tests sur la configuration par défaut."""

    def test_version_definie(self):
        self.assertEqual(VERSION, "2.1")

    def test_nom_application(self):
        self.assertEqual(NOM, "mimicopy")

    def test_defauts_algo(self):
        self.assertEqual(DEFAUTS["algo"], "b2")

    def test_defauts_conflit(self):
        self.assertEqual(DEFAUTS["conflit"], "demander")

    def test_defauts_essais(self):
        self.assertEqual(DEFAUTS["essais"], 2)

    def test_defauts_exclusions_contient_ds_store(self):
        self.assertIn(".DS_Store", DEFAUTS["exclusions"])

    def test_defauts_exclusions_contient_thumbs_db(self):
        self.assertIn("Thumbs.db", DEFAUTS["exclusions"])


class TestChemins(unittest.TestCase):
    """Tests sur les chemins de configuration."""

    def test_config_dir_contient_mimicopy(self):
        from cs_noyau import CONFIG_DIR
        self.assertIn("mimicopy", CONFIG_DIR)

    def test_historique_dans_donnees(self):
        from cs_noyau import HISTORIQUE, DONNEES
        self.assertTrue(HISTORIQUE.startswith(DONNEES))


if __name__ == "__main__":
    unittest.main()
