"""Tests de l'extension Nautilus (lot 8) : configuration partagée avec
cs_noyau (source unique de vérité) et logique des menus, sans Nautilus réel.

Deux niveaux de test :
- en processus, avec un faux « gi.repository » (tests/gi_factice.py) injecté
  avant l'import de l'extension : logique pure (specs_fichiers), config()
  validée ou en repli, construction des menus et arguments de lancement ;
- en sous-processus (tests/harness_nautilus.py), dans un interpréteur neuf
  qui simule le processus Nautilus : mécanisme réel d'import de cs_noyau
  depuis le dossier lib déduit de PROGRAMME, repli si absent ou cassé,
  absence d'effet de bord à l'import.

Ce qui n'est PAS testable sans Nautilus réel (limites documentées) :
- l'enregistrement de l'extension par Nautilus (python3-nautilus charge le
  module et instancie Mimicopy) et le rendu effectif des menus par GTK ;
- Mimicopy._coller() : lecture du presse-papiers via Gdk/Gio/GLib (import
  différé dans la méthode) — seule la partie pure _lancer_collage() est
  testée ici ;
- chemin() sur de vrais partages GVFS (smb://, mtp://…) : délègue à
  Nautilus, simulé par des objets factices.
"""

import atexit
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

# Lot 3.1 — même bac à sable que test_noyau.py : les modules importés
# ci-dessous calculent leurs chemins (PROGRAMME, CONFIG…) à l'import à
# partir de HOME/XDG_*. Quel que soit l'ordre d'import des modules de test,
# ces chemins pointent toujours vers un bac à sable, jamais le vrai HOME.
_BAC = tempfile.TemporaryDirectory(prefix="mimicopy-test-nautilus-")
atexit.register(_BAC.cleanup)
for _variable, _dossier in (("HOME", "home"), ("XDG_CONFIG_HOME", "config"),
                            ("XDG_DATA_HOME", "data"), ("XDG_RUNTIME_DIR", "runtime")):
    _chemin = os.path.join(_BAC.name, _dossier)
    os.makedirs(_chemin, exist_ok=True)
    if _variable == "XDG_RUNTIME_DIR":
        os.chmod(_chemin, 0o700)
    os.environ[_variable] = _chemin

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "app"))
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # gi_factice

import gi_factice  # noqa: E402

gi_factice.installer()  # avant l'import de l'extension (gi en tête de module)

import mimicopy_nautilus as ext  # noqa: E402

RACINE = Path(__file__).resolve().parent.parent


class _Location:
    def __init__(self, chemin):
        self._chemin = chemin

    def get_path(self):
        return self._chemin


class _Fichier:
    """Fichier Nautilus factice : seul get_location().get_path() est utilisé."""

    def __init__(self, chemin):
        self._loc = _Location(chemin)

    def get_location(self):
        return self._loc


def _instantane(racine):
    """Ensemble des chemins relatifs sous « racine » (hors __pycache__ :
    l'écriture du bytecode à l'import est le comportement standard de Python,
    déjà présent avec l'app qui importe cs_noyau)."""
    res = set()
    for base, dossiers, fichiers in os.walk(racine):
        dossiers[:] = [d for d in dossiers if d != "__pycache__"]
        for nom in dossiers + fichiers:
            res.add(os.path.relpath(os.path.join(base, nom), racine))
    return res


class TestDossierLib(unittest.TestCase):
    """Le dossier lib de cs_noyau est déduit de PROGRAMME (cohérent installer.sh)."""

    def test_deduction_depuis_programme(self):
        with mock.patch.object(ext, "PROGRAMME", "/home/x/.local/bin/mimicopy"):
            self.assertEqual(ext.dossier_lib(), "/home/x/.local/lib/mimicopy")

    def test_deduction_quel_que_soit_le_prefixe(self):
        with mock.patch.object(ext, "PROGRAMME", "/opt/mimicopy/bin/mimicopy"):
            self.assertEqual(ext.dossier_lib(), "/opt/mimicopy/lib/mimicopy")


class TestSpecsFichiers(unittest.TestCase):
    """Logique pure du menu fichiers (lot 8), sans Nautilus."""

    def test_rien_sans_chemin_ou_sans_programme(self):
        cfg = {"favoris": ["/tmp"], "menu_verifier": True}
        self.assertEqual(ext.specs_fichiers(cfg, None, True, False), [])
        self.assertEqual(ext.specs_fichiers(cfg, [], True, False), [])
        self.assertEqual(ext.specs_fichiers(cfg, ["/a"], False, False), [])

    def test_actions_de_base(self):
        specs = ext.specs_fichiers({}, ["/a", "/b"], True, False)
        self.assertEqual([s[1] for s in specs], ["copier", "deplacer", "verifier"])

    def test_miroir_seulement_pour_un_dossier_seul(self):
        specs = ext.specs_fichiers({}, ["/d"], True, True)
        self.assertEqual([s[1] for s in specs], ["copier", "deplacer", "miroir", "verifier"])
        miroir = next(s for s in specs if s[1] == "miroir")
        self.assertEqual(miroir[4], "copier")          # mode
        self.assertEqual(miroir[5], ("--miroir",))     # extra
        specs = ext.specs_fichiers({}, ["/d"], True, False)
        self.assertNotIn("miroir", [s[1] for s in specs])

    def test_favoris_non_chaines_filtres_meme_en_repli(self):
        # En repli (config brute) les favoris ne sont pas validés par cs_noyau.
        specs = ext.specs_fichiers({"favoris": ["/tmp", 42, None, ["/x"]]}, ["/a"], True, False)
        self.assertEqual(specs[0][6], ["/tmp"])
        self.assertEqual(specs[1][6], ["/tmp"])

    def test_menu_verifier_interrupteur(self):
        self.assertNotIn("verifier", [s[1] for s in ext.specs_fichiers(
            {"menu_verifier": False}, ["/a"], True, False)])
        self.assertIn("verifier", [s[1] for s in ext.specs_fichiers(
            {"menu_verifier": True}, ["/a"], True, False)])
        # Clé absente : défaut True (comportement d'avant le lot 8).
        self.assertIn("verifier", [s[1] for s in ext.specs_fichiers({}, ["/a"], True, False)])

    def test_args_verifier_contiennent_les_chemins(self):
        specs = ext.specs_fichiers({}, ["/a", "/b"], True, False)
        item = next(s for s in specs if s[1] == "verifier")
        self.assertEqual(item[0], "item")
        self.assertEqual(item[4], ("verifier", "--", "/a", "/b"))

    def test_spec_vers_port_mode_extra_et_favoris(self):
        specs = ext.specs_fichiers({"favoris": ["/tmp"]}, ["/a"], True, False)
        copier = specs[0]
        self.assertEqual(copier[0], "vers")
        self.assertEqual(copier[4], "copier")
        self.assertEqual(copier[5], ())
        self.assertEqual(copier[6], ["/tmp"])


class TestConfigPartagee(unittest.TestCase):
    """config() délègue à cs_noyau.charger_config (source unique, lot 8)."""

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.chemin = os.path.join(self._tmp.name, "config.json")
        import cs_noyau
        self.N = cs_noyau
        for objet, nom in ((ext, "CONFIG"), (self.N, "CONFIG")):
            p = mock.patch.object(objet, nom, self.chemin)
            p.start()
            self.addCleanup(p.stop)

    def _ecrire(self, cfg):
        with open(self.chemin, "w", encoding="utf-8") as f:
            f.write(cfg if isinstance(cfg, str) else json.dumps(cfg))

    def test_config_validee_comme_l_app(self):
        """Favoris relatifs filtrés et interrupteurs stricts, comme l'app."""
        self._ecrire({"favoris": ["/tmp", "relatif", "", 42],
                      "menu_verifier": "oui", "menu_coller": 0})
        with mock.patch.object(ext, "noyau", lambda: self.N):
            cfg = ext.config()
        self.assertEqual(cfg["favoris"], ["/tmp"])
        self.assertIs(cfg["menu_verifier"], True)   # « oui » invalide → défaut
        self.assertIs(cfg["menu_coller"], True)     # 0 invalide → défaut

    def test_interrupteur_faux_valide_respecte(self):
        self._ecrire({"menu_verifier": False, "menu_coller": False})
        with mock.patch.object(ext, "noyau", lambda: self.N):
            cfg = ext.config()
        self.assertIs(cfg["menu_verifier"], False)
        self.assertIs(cfg["menu_coller"], False)

    def test_repli_sans_noyau_lecture_brute(self):
        """Noyau absent : comportement dégradé d'avant le lot 8, sans crash."""
        self._ecrire({"favoris": ["relatif", "/tmp"], "menu_verifier": "oui"})
        with mock.patch.object(ext, "noyau", lambda: None):
            cfg = ext.config()
        self.assertEqual(cfg["favoris"], ["relatif", "/tmp"])  # non filtrés (repli)
        self.assertEqual(cfg["menu_verifier"], "oui")          # honoré (repli)

    def test_repli_si_charger_config_leve(self):
        """Une défaillance du noyau ne doit jamais crasher Nautilus."""
        self._ecrire({"menu_coller": False})
        defaut = mock.Mock()
        defaut.charger_config.side_effect = RuntimeError("boom")
        with mock.patch.object(ext, "noyau", lambda: defaut):
            self.assertEqual(ext.config(), {"menu_coller": False})

    def test_config_absente_ou_illisible_repli_vide(self):
        with mock.patch.object(ext, "noyau", lambda: None):
            self.assertEqual(ext.config(), {})
            self._ecrire("{ pas du json")
            self.assertEqual(ext.config(), {})


class TestMenus(unittest.TestCase):
    """Construction des menus via le factice gi (câblage classe ↔ specs)."""

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.programme = os.path.join(self._tmp.name, "mimicopy")
        with open(self.programme, "w", encoding="utf-8") as f:
            f.write("#!/bin/sh\n")
        os.chmod(self.programme, 0o755)
        self.dossier = os.path.join(self._tmp.name, "docs")
        os.mkdir(self.dossier)
        self.fichier = os.path.join(self._tmp.name, "a.txt")
        with open(self.fichier, "w", encoding="utf-8") as f:
            f.write("x")
        p = mock.patch.object(ext, "PROGRAMME", self.programme)
        p.start()
        self.addCleanup(p.stop)

    def test_rien_si_programme_non_executable(self):
        with mock.patch.object(ext, "PROGRAMME", os.path.join(self._tmp.name, "absent")):
            provider = ext.Mimicopy()
            self.assertEqual(provider.get_file_items([_Fichier(self.fichier)]), [])
            self.assertEqual(provider.get_background_items(_Fichier(self.dossier)), [])

    def test_rien_si_pas_de_chemin_local(self):
        with mock.patch.object(ext, "config", lambda: {}):
            provider = ext.Mimicopy()
            self.assertEqual(provider.get_file_items([_Fichier(None)]), [])

    def test_menu_fichiers_nominal_et_sous_menu_favoris(self):
        cfg = {"favoris": ["/tmp"], "menu_verifier": True}
        with mock.patch.object(ext, "config", lambda: cfg):
            items = ext.Mimicopy().get_file_items([_Fichier(self.fichier)])
        self.assertEqual([i.label for i in items],
                         ["Copie sécurisée vers", "Déplacement sécurisé vers", "Vérifier l'intégrité"])
        sous = items[0].sous_menu
        self.assertIsNotNone(sous)
        self.assertEqual([s.label for s in sous.items], ["tmp", "Choisir un dossier…"])

    def test_sans_favoris_libelle_a_ellipse_sans_sous_menu(self):
        with mock.patch.object(ext, "config", lambda: {"favoris": [], "menu_verifier": True}):
            items = ext.Mimicopy().get_file_items([_Fichier(self.fichier)])
        self.assertEqual(items[0].label, "Copie sécurisée vers…")
        self.assertIsNone(items[0].sous_menu)

    def test_activation_lance_le_programme_avec_les_bons_arguments(self):
        cfg = {"favoris": ["/tmp"], "menu_verifier": True}
        appeles = []
        with mock.patch.object(ext, "config", lambda: cfg), \
                mock.patch.object(ext, "lancer", lambda *a: appeles.append(a)):
            items = ext.Mimicopy().get_file_items([_Fichier(self.fichier)])
            items[0].sous_menu.items[0].activate()  # favori /tmp
            items[0].sous_menu.items[1].activate()  # « Choisir un dossier… »
            items[2].activate()                     # vérifier
        self.assertEqual(appeles[0], ("copier", "--vers", "/tmp", "--", self.fichier))
        self.assertEqual(appeles[1], ("copier", "--", self.fichier))
        self.assertEqual(appeles[2], ("verifier", "--", self.fichier))

    def test_miroir_seulement_sur_un_dossier_seul(self):
        cfg = {"favoris": [], "menu_verifier": True}
        with mock.patch.object(ext, "config", lambda: cfg):
            labels_dossier = [i.label for i in ext.Mimicopy().get_file_items([_Fichier(self.dossier)])]
            labels_fichier = [i.label for i in ext.Mimicopy().get_file_items([_Fichier(self.fichier)])]
        self.assertIn("Synchroniser en miroir vers…", labels_dossier)
        self.assertNotIn("Synchroniser en miroir vers…", labels_fichier)
        appeles = []
        with mock.patch.object(ext, "config", lambda: cfg), \
                mock.patch.object(ext, "lancer", lambda *a: appeles.append(a)):
            items = ext.Mimicopy().get_file_items([_Fichier(self.dossier)])
            miroir = next(i for i in items if i.label.startswith("Synchroniser"))
            miroir.activate()
        self.assertEqual(appeles[0], ("copier", "--miroir", "--", self.dossier))

    def test_menu_verifier_masque_si_false(self):
        with mock.patch.object(ext, "config", lambda: {"favoris": [], "menu_verifier": False}):
            items = ext.Mimicopy().get_file_items([_Fichier(self.fichier)])
        self.assertNotIn("Vérifier l'intégrité", [i.label for i in items])

    def test_menu_fond_coller_selon_config(self):
        provider = ext.Mimicopy()
        with mock.patch.object(ext, "config", lambda: {"menu_coller": True}):
            items = provider.get_background_items(_Fichier(self.dossier))
        self.assertEqual([i.label for i in items], ["Coller avec Mimicopy"])
        with mock.patch.object(ext, "config", lambda: {"menu_coller": False}):
            self.assertEqual(provider.get_background_items(_Fichier(self.dossier)), [])

    def test_lancer_collage_partie_pure(self):
        """_lancer_collage (partie pure de _coller) : copy/cut, URI, repli."""
        appeles = []
        with mock.patch.object(ext, "lancer", lambda *a: appeles.append(a)):
            ext.Mimicopy._lancer_collage("copy\nfile:///tmp/a%20b.txt\n", "/dest")
            ext.Mimicopy._lancer_collage("cut\nfile:///tmp/a.txt\n", "/dest")
            ext.Mimicopy._lancer_collage("texte quelconque", "/dest")
        self.assertEqual(appeles[0], ("copier", "--vers", "/dest", "--", "/tmp/a b.txt"))
        self.assertEqual(appeles[1], ("deplacer", "--vers", "/dest", "--", "/tmp/a.txt"))
        self.assertEqual(appeles[2], ("--coller", "--vers", "/dest"))


class TestMecanismeImport(unittest.TestCase):
    """Mécanisme réel d'import de cs_noyau, dans un interpréteur neuf qui
    simule le processus Nautilus (harnais en sous-processus, dossier app/
    hors sys.path : cs_noyau n'est importable que depuis le lib déduit)."""

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        r = Path(self._tmp.name)
        self.home = r / "home"
        self.config = r / "config"
        self.data = r / "data"
        self.runtime = r / "runtime"
        self.extensions = r / "extensions"
        for d in (self.home, self.config, self.data, self.extensions):
            d.mkdir(parents=True)
        self.runtime.mkdir()
        os.chmod(self.runtime, 0o700)
        # L'extension copiée dans un dossier d'extensions, comme installer.sh
        # (PAS importée depuis app/ : le mécanisme testé doit être le réel).
        shutil.copy(RACINE / "app" / "mimicopy_nautilus.py",
                    self.extensions / "mimicopy_nautilus.py")
        self.bin = self.home / ".local" / "bin"
        self.lib = self.home / ".local" / "lib" / "mimicopy"
        self.bin.mkdir(parents=True)
        self.lib.mkdir(parents=True)
        self.programme = self.bin / "mimicopy"

    def _installer_programme(self):
        self.programme.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
        self.programme.chmod(0o755)

    def _installer_noyau(self):
        shutil.copy(RACINE / "app" / "cs_noyau.py", self.lib / "cs_noyau.py")

    def _ecrire_config(self, cfg):
        d = self.config / "mimicopy"
        d.mkdir(parents=True, exist_ok=True)
        (d / "config.json").write_text(json.dumps(cfg), encoding="utf-8")

    def _lancer(self, scenario, *args):
        env = dict(os.environ)
        env.update(HOME=str(self.home), XDG_CONFIG_HOME=str(self.config),
                   XDG_DATA_HOME=str(self.data), XDG_RUNTIME_DIR=str(self.runtime),
                   MIMICOPY_TEST_EXTENSIONS=str(self.extensions))
        r = subprocess.run([sys.executable, str(RACINE / "tests" / "harness_nautilus.py"),
                            scenario, *args],
                           capture_output=True, text=True, env=env, timeout=60)
        self.assertEqual(r.returncode, 0, f"harnais en échec :\n{r.stderr}")
        return json.loads(r.stdout)

    def test_chaine_complete_config_validee(self):
        """cs_noyau présent dans le lib déduit de PROGRAMME : config() valide."""
        self._installer_programme()
        self._installer_noyau()
        self._ecrire_config({"favoris": ["/tmp", "relatif", ""], "menu_verifier": "oui"})
        cfg = self._lancer("config")
        self.assertEqual(cfg["favoris"], ["/tmp"])     # relatif filtré, comme l'app
        self.assertIs(cfg["menu_verifier"], True)       # « oui » refusé → défaut

    def test_repli_sans_noyau(self):
        """cs_noyau absent du lib : pas de crash, lecture brute (dégradé)."""
        self._installer_programme()
        self._ecrire_config({"favoris": ["relatif", "/tmp"], "menu_verifier": "oui"})
        cfg = self._lancer("config")
        self.assertEqual(cfg["favoris"], ["relatif", "/tmp"])
        self.assertEqual(cfg["menu_verifier"], "oui")

    def test_repli_si_import_du_noyau_echoue(self):
        """Un cs_noyau cassé ne fait pas crasher l'extension (Nautilus)."""
        self._installer_programme()
        (self.lib / "cs_noyau.py").write_text("raise RuntimeError('cassé')\n", encoding="utf-8")
        self._ecrire_config({"menu_coller": False})
        cfg = self._lancer("config")
        self.assertEqual(cfg, {"menu_coller": False})

    def test_menus_absents_si_programme_non_executable(self):
        """Comportement dégradé actuel conservé : aucun menu sans programme."""
        self._installer_noyau()
        dossier = self.home / "docs"
        dossier.mkdir()
        sortie = self._lancer("menus", json.dumps([str(dossier)]))
        self.assertEqual(sortie["fichiers"], [])
        self.assertEqual(sortie["fond"], [])

    def test_menus_nominaux_bout_en_bout(self):
        """Menus construits dans l'interpréteur neuf, avec le vrai cs_noyau."""
        self._installer_programme()
        self._installer_noyau()
        self._ecrire_config({"favoris": ["/tmp", "relatif"], "menu_verifier": True,
                             "menu_coller": True})
        dossier = self.home / "docs"
        dossier.mkdir()
        fichier = self.home / "a.txt"
        fichier.write_text("x", encoding="utf-8")
        sortie = self._lancer("menus", json.dumps([str(fichier)]))
        labels = [i["label"] for i in sortie["fichiers"]]
        self.assertEqual(labels, ["Copie sécurisée vers", "Déplacement sécurisé vers",
                                  "Vérifier l'intégrité"])
        # Le favori relatif a été filtré par charger_config : seul /tmp reste.
        self.assertEqual(sortie["fichiers"][0]["sous_menu"], ["tmp", "Choisir un dossier…"])
        sortie = self._lancer("menus", json.dumps([str(dossier)]))
        labels = [i["label"] for i in sortie["fichiers"]]
        self.assertIn("Synchroniser en miroir vers", labels)
        self.assertEqual([i["label"] for i in sortie["fond"]], ["Coller avec Mimicopy"])

    def test_import_du_noyau_sans_effet_de_bord(self):
        """Importer cs_noyau ne migre rien, n'écrit rien (lot 3.1) : instantané
        de toute l'arborescence factice avant/après l'appel à config()."""
        self._installer_programme()
        self._installer_noyau()
        # Dossiers 2.0 que migrer() renommerait s'il était appelé à l'import.
        (self.config / "copie-securisee").mkdir()
        (self.data / "copie-securisee").mkdir()
        avant = _instantane(self._tmp.name)
        self._lancer("config")
        apres = _instantane(self._tmp.name)
        self.assertEqual(avant, apres)
        self.assertTrue((self.config / "copie-securisee").is_dir())
        self.assertFalse((self.config / "mimicopy").exists())
        self.assertTrue((self.data / "copie-securisee").is_dir())
        self.assertFalse((self.data / "mimicopy").exists())


if __name__ == "__main__":
    unittest.main()
