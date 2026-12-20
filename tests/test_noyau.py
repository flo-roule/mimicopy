"""Tests unitaires pour le noyau Python de Mimicopy (cs_noyau.py)."""

import json
import os
import sys
import tempfile
import unittest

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
        from cs_noyau import DONNEES, HISTORIQUE
        self.assertTrue(HISTORIQUE.startswith(DONNEES))


class TestValidationConfig(unittest.TestCase):
    """Lot 2.3 — charger_config() valide le type et les bornes de chaque clé.

    Le fichier de config est injecté dans un répertoire temporaire en
    monkeypatchant cs_noyau.CONFIG.
    """

    def setUp(self):
        from unittest import mock

        import cs_noyau

        self.N = cs_noyau
        self._mock = mock
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.chemin = os.path.join(self._tmp.name, "config.json")

    def charger(self, contenu):
        """Écrit la config (dict ou JSON brut) dans le fichier temporaire et la recharge."""
        with open(self.chemin, "w", encoding="utf-8") as f:
            f.write(contenu if isinstance(contenu, str) else json.dumps(contenu))
        with self._mock.patch.object(self.N, "CONFIG", self.chemin):
            return self.N.charger_config()

    def charger_avec_stderr(self, contenu):
        """Comme charger(), en capturant ce qui est journalisé sur stderr."""
        import contextlib
        import io

        with open(self.chemin, "w", encoding="utf-8") as f:
            f.write(contenu if isinstance(contenu, str) else json.dumps(contenu))
        tampon = io.StringIO()
        with self._mock.patch.object(self.N, "CONFIG", self.chemin), \
                contextlib.redirect_stderr(tampon):
            cfg = self.N.charger_config()
        return cfg, tampon.getvalue()

    def test_config_absente_retourne_les_defauts_silencieusement(self):
        import contextlib
        import io

        absent = os.path.join(self._tmp.name, "absent.json")
        tampon = io.StringIO()
        with self._mock.patch.object(self.N, "CONFIG", absent), \
                contextlib.redirect_stderr(tampon):
            cfg = self.N.charger_config()
        self.assertEqual(cfg, DEFAUTS)
        self.assertEqual(tampon.getvalue(), "")

    def test_config_illisible_retourne_les_defauts_silencieusement(self):
        cfg, err = self.charger_avec_stderr("{ ceci n'est pas du json")
        self.assertEqual(cfg, DEFAUTS)
        self.assertEqual(err, "")

    def test_config_racine_non_dict_retourne_les_defauts(self):
        cfg, err = self.charger_avec_stderr('["pas", "un", "dict"]')
        self.assertEqual(cfg, DEFAUTS)
        self.assertEqual(err, "")

    def test_config_valide_reprise_telle_quelle(self):
        valide = {
            "algo": "sha256",
            "conflit": "ecraser",
            "conflit_different": "ignorer",
            "essais": 10,
            "strict": True,
            "fichier_empreintes": True,
            "fils": 16,
            "limite": 5000000,
            "attente_reseau": 14400,
            "exclusions": ["*.tmp", "Thumbs.db"],
            "favoris": ["/tmp", "/home/florent"],
            "notifications": False,
            "fermer_si_succes": False,
            "menu_coller": False,
            "menu_verifier": False,
            "icone_au_demarrage": False,
            "historique_jours": 3650,
        }
        cfg, err = self.charger_avec_stderr(valide)
        self.assertEqual(cfg, valide)
        self.assertEqual(err, "")

    def test_types_invalides_remplaces_par_le_defaut(self):
        cfg = self.charger({
            "essais": "deux",
            "fils": 2.5,
            "limite": "illimite",
            "attente_reseau": [600],
            "historique_jours": None,
            "algo": 2,
            "conflit": ["demander"],
            "strict": 1,
            "notifications": "oui",
            "exclusions": "Thumbs.db",
            "favoris": "/tmp",
        })
        for cle in ("essais", "fils", "limite", "attente_reseau", "historique_jours",
                    "algo", "conflit", "strict", "notifications", "exclusions", "favoris"):
            self.assertEqual(cfg[cle], DEFAUTS[cle], cle)

    def test_valeurs_hors_bornes_remplacees_par_le_defaut(self):
        for invalides in ({"essais": 11, "fils": 17, "limite": -1,
                           "attente_reseau": 14401, "historique_jours": 3651},
                          {"essais": -1, "fils": -1, "attente_reseau": -1,
                           "historique_jours": -1}):
            cfg = self.charger(invalides)
            for cle in invalides:
                self.assertEqual(cfg[cle], DEFAUTS[cle], cle)

    def test_enum_inconnu_remplace_par_le_defaut(self):
        cfg = self.charger({
            "algo": "md5",
            "conflit": "parfois",
            "conflit_different": "demander",  # valide pour conflit, pas pour conflit_different
        })
        self.assertEqual(cfg["algo"], DEFAUTS["algo"])
        self.assertEqual(cfg["conflit"], DEFAUTS["conflit"])
        self.assertEqual(cfg["conflit_different"], DEFAUTS["conflit_different"])

    def test_un_booleen_n_est_pas_un_entier(self):
        cfg = self.charger({"essais": True, "fils": False, "limite": True})
        self.assertEqual(cfg["essais"], DEFAUTS["essais"])
        self.assertEqual(cfg["fils"], DEFAUTS["fils"])
        self.assertEqual(cfg["limite"], DEFAUTS["limite"])

    def test_un_entier_n_est_pas_un_booleen(self):
        cfg = self.charger({"strict": 1, "notifications": 0, "menu_coller": 1})
        self.assertIs(cfg["strict"], DEFAUTS["strict"])
        self.assertIs(cfg["notifications"], DEFAUTS["notifications"])
        self.assertIs(cfg["menu_coller"], DEFAUTS["menu_coller"])

    def test_les_bornes_sont_incluses(self):
        cfg = self.charger({"essais": 0, "fils": 0, "limite": 0,
                            "attente_reseau": 0, "historique_jours": 0})
        self.assertEqual(cfg["essais"], 0)
        self.assertEqual(cfg["fils"], 0)
        self.assertEqual(cfg["limite"], 0)
        self.assertEqual(cfg["attente_reseau"], 0)
        self.assertEqual(cfg["historique_jours"], 0)
        cfg = self.charger({"essais": 10, "fils": 16, "attente_reseau": 14400,
                            "historique_jours": 3650, "limite": 10**12})  # sous le max u64
        self.assertEqual(cfg["essais"], 10)
        self.assertEqual(cfg["fils"], 16)
        self.assertEqual(cfg["attente_reseau"], 14400)
        self.assertEqual(cfg["historique_jours"], 3650)
        self.assertEqual(cfg["limite"], 10**12)

    def test_limite_borne_haute_max_u64(self):
        """Au-delà de max u64, le moteur Rust retombe sur 0 (illimité) : il faut bloquer avant."""
        cfg, err = self.charger_avec_stderr({"limite": 2**64})
        self.assertEqual(cfg["limite"], DEFAUTS["limite"])
        self.assertIn("limite", err)
        cfg = self.charger({"limite": 2**64 - 1})
        self.assertEqual(cfg["limite"], 2**64 - 1)

    def test_toute_cle_de_defauts_est_couverte_par_le_referentiel(self):
        """Verrou : une clé de DEFAUTS oubliée dans le référentiel serait acceptée
        les yeux fermés par _valeur_valide (son `return True` final)."""
        referentiel = (set(self.N.BORNES) | set(self.N.CHOIX)
                       | set(self.N.INTERRUPTEURS) | set(self.N.LISTES_CHAINES))
        self.assertEqual(set(DEFAUTS) - referentiel, set())

    def test_cles_valides_conservees_meme_si_d_autres_sont_invalides(self):
        cfg = self.charger({
            "essais": "deux",  # invalide -> défaut
            "algo": "sha256",
            "conflit": "renommer",
            "fils": 4,
            "strict": True,
            "favoris": ["/tmp"],
            "exclusions": ["*.tmp"],
            "historique_jours": 30,
        })
        self.assertEqual(cfg["essais"], DEFAUTS["essais"])
        self.assertEqual(cfg["algo"], "sha256")
        self.assertEqual(cfg["conflit"], "renommer")
        self.assertEqual(cfg["fils"], 4)
        self.assertIs(cfg["strict"], True)
        self.assertEqual(cfg["favoris"], ["/tmp"])
        self.assertEqual(cfg["exclusions"], ["*.tmp"])
        self.assertEqual(cfg["historique_jours"], 30)

    def test_cles_absentes_du_fichier_gardent_le_defaut(self):
        cfg = self.charger({"essais": 5})
        self.assertEqual(cfg["essais"], 5)
        self.assertEqual(cfg["algo"], DEFAUTS["algo"])
        self.assertEqual(cfg["favoris"], DEFAUTS["favoris"])

    def test_cles_inconnues_ignorees(self):
        cfg = self.charger({"cle_inconnue": 42, "essais": 5})
        self.assertNotIn("cle_inconnue", cfg)
        self.assertEqual(cfg["essais"], 5)

    def test_favoris_invalides_filters(self):
        cfg = self.charger({"favoris": ["/tmp", "", "   ", 42, None, ["/x"],
                                        "relatif/chemin", "/home"]})
        self.assertEqual(cfg["favoris"], ["/tmp", "/home"])

    def test_exclusions_invalides_filtrees(self):
        cfg = self.charger({"exclusions": ["*.tmp", 42, "", "  ", None]})
        self.assertEqual(cfg["exclusions"], ["*.tmp"])

    def test_valeur_invalide_journalisee_sur_stderr(self):
        cfg, err = self.charger_avec_stderr({"essais": "deux", "algo": "md5"})
        self.assertIn("essais", err)
        self.assertIn("algo", err)
        self.assertEqual(cfg["essais"], DEFAUTS["essais"])
        self.assertEqual(cfg["algo"], DEFAUTS["algo"])

    def test_le_fichier_config_n_est_pas_reecrit(self):
        contenu = json.dumps({"essais": "deux", "algo": "md5"}, indent=2)
        with open(self.chemin, "w", encoding="utf-8") as f:
            f.write(contenu)
        with self._mock.patch.object(self.N, "CONFIG", self.chemin):
            self.N.charger_config()
        with open(self.chemin, encoding="utf-8") as f:
            self.assertEqual(f.read(), contenu)

    def test_defauts_non_modifies_par_charger_config(self):
        """dict(DEFAUTS) est superficiel : les listes retournées doivent être des copies."""
        exclusions_avant = list(DEFAUTS["exclusions"])
        try:
            cfg = self.charger({})
            cfg["exclusions"].append("x")
            cfg["favoris"].append("/x")
            self.assertEqual(DEFAUTS["exclusions"], exclusions_avant)
            self.assertEqual(DEFAUTS["favoris"], [])
        finally:
            DEFAUTS["exclusions"][:] = exclusions_avant
            DEFAUTS["favoris"][:] = []


if __name__ == "__main__":
    unittest.main()
