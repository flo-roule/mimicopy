"""Version de l'application : source unique, affichage, historique, export,
installation et rubriques du changelog (docs/plan-publication.md)."""

import atexit
import csv
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

# Même bac à sable que test_noyau.py : cs_noyau calcule ses chemins à l'import.
_BAC = tempfile.TemporaryDirectory(prefix="mimicopy-test-version-")
atexit.register(_BAC.cleanup)
for _variable, _dossier in (("HOME", "home"), ("XDG_CONFIG_HOME", "config"),
                            ("XDG_DATA_HOME", "data"), ("XDG_RUNTIME_DIR", "runtime")):
    _chemin = os.path.join(_BAC.name, _dossier)
    os.makedirs(_chemin, mode=0o700, exist_ok=True)
    os.environ[_variable] = _chemin

RACINE = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(RACINE / "app"))
sys.path.insert(0, str(RACINE / "tests"))

import cs_noyau as N  # noqa: E402
from test_installer import OPTIONS, REQUIS, TestInstaller  # noqa: E402

PUBLIER = RACINE / "tools" / "publier.py"


def _dossier_temporaire(test):
    tmp = tempfile.TemporaryDirectory()
    test.addCleanup(tmp.cleanup)
    return Path(tmp.name)


class TestSourceUnique(unittest.TestCase):
    def copie(self):
        d = _dossier_temporaire(self)
        for f in (".publication.toml", "CHANGELOG.md", "app/cs_noyau.py",
                  "moteur/Cargo.toml", "moteur/Cargo.lock"):
            (d / f).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(RACINE / f, d / f)
        return d

    def controler(self, d):
        return subprocess.run([sys.executable, str(PUBLIER), "controler"], cwd=d,
                              capture_output=True, text=True)

    def test_versions_concordantes(self):
        r = self.controler(self.copie())
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(r.stdout.strip(), N.VERSION)

    def test_chaque_ecart_est_refuse(self):
        for f in ("CHANGELOG.md", "app/cs_noyau.py", "moteur/Cargo.toml", "moteur/Cargo.lock"):
            with self.subTest(f):
                d = self.copie()
                texte = (d / f).read_text(encoding="utf-8")
                self.assertIn(N.VERSION, texte)
                (d / f).write_text(texte.replace(N.VERSION, "9.9.9", 1), encoding="utf-8")
                self.assertEqual(self.controler(d).returncode, 1)

    def test_version_courante_non_repetee_ailleurs(self):
        court = re.escape(N.VERSION.rsplit(".", 1)[0])
        for f in ("README.md", "installer.sh", "app/cs_app.py", "app/cs_icone.py",
                  "app/mimicopy_nautilus.py"):
            texte = (RACINE / f).read_text(encoding="utf-8")
            self.assertIsNone(re.search(rf"[Mm]imicopy[ -]{court}\b", texte), f)


class TestVersionAffichee(unittest.TestCase):
    def setUp(self):
        self.fichier = _dossier_temporaire(self) / "version"

    def lire(self, contenu):
        self.fichier.write_text(contenu, encoding="utf-8")
        return N.version_affichee(str(self.fichier))

    def test_sources(self):
        self.assertEqual(N.version_affichee(str(self.fichier)), N.VERSION + "+sources")

    def test_publiee_et_hors_publication(self):
        for v in (N.VERSION, N.VERSION + "+468b6a8", N.VERSION + "+468b6a8.modifie",
                  N.VERSION + "+inconnu"):
            self.assertEqual(self.lire(v + "\n"), v)

    def test_contenu_invalide_ou_discordant(self):
        for contenu in ("", "n'importe quoi", "9.9.9+468b6a8", N.VERSION + "+a b", N.VERSION + "1"):
            with self.subTest(contenu):
                self.assertEqual(self.lire(contenu), N.VERSION + "+inconnu")

    def test_mise_a_jour_pendant_l_execution(self):
        """L'instance ouverte garde la version de son propre code."""
        lib = self.fichier.parent
        shutil.copy2(RACINE / "app" / "cs_noyau.py", lib)
        self.fichier.write_text(N.VERSION + "+aaaaaaa")
        code = ("import cs_noyau as N, pathlib; "
                "pathlib.Path('version').write_text(N.VERSION + '+bbbbbbb'); "
                "print(N.version_affichee())")
        r = subprocess.run([sys.executable, "-c", code], cwd=lib, capture_output=True, text=True)
        self.assertEqual(r.stdout.strip(), N.VERSION + "+aaaaaaa", r.stderr)

    def test_fichier_non_utf8(self):
        self.fichier.write_bytes(b"\xff\xfe")
        self.assertEqual(N.version_affichee(str(self.fichier)), N.VERSION + "+inconnu")


class TestLigneDeCommande(unittest.TestCase):
    def lancer(self, moteur=None):
        lib = _dossier_temporaire(self)
        for f in ("cs_app.py", "cs_noyau.py"):
            shutil.copy2(RACINE / "app" / f, lib / f)
        (lib / "version").write_text(N.VERSION + "+468b6a8\n")
        if moteur:
            (lib / "mimicopy-moteur").write_text(moteur)
            (lib / "mimicopy-moteur").chmod(0o755)
        env = {k: v for k, v in os.environ.items()
               if k not in ("DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS")}
        env["PATH"] = "/usr/bin:/bin"
        r = subprocess.run([sys.executable, str(lib / "cs_app.py"), "--version"], env=env,
                           capture_output=True, text=True, timeout=30)
        if r.returncode and ("No module named 'gi'" in r.stderr or "Namespace" in r.stderr):
            self.skipTest("GTK 4 pour Python absent")
        self.assertEqual(r.returncode, 0, r.stderr)
        return r.stdout.strip()

    def test_version_sans_ecran(self):
        self.assertEqual(self.lancer("#!/bin/sh\necho mimicopy-moteur 7.8.9\n"),
                         f"Mimicopy {N.VERSION}+468b6a8 (moteur 7.8.9)")

    def test_moteur_absent_ou_en_echec(self):
        attendu = f"Mimicopy {N.VERSION}+468b6a8 (moteur introuvable)"
        self.assertEqual(self.lancer(), attendu)
        self.assertEqual(self.lancer("#!/bin/sh\nexit 1\n"), attendu)


class TestHistoriqueEtExport(unittest.TestCase):
    def setUp(self):
        self.fichier = {"src": "/a", "dst": "/b", "taille": 1, "etat": "verifie"}

    def exporter(self, hist):
        chemin = _dossier_temporaire(self) / "export.csv"
        N.exporter_csv(hist, str(chemin))
        with open(chemin, newline="", encoding="utf-8") as f:
            return list(csv.reader(f, delimiter=";"))

    def test_colonne_ajoutee_a_la_fin(self):
        lignes = self.exporter({"application": "2.2.0+468b6a8", "fichiers": [self.fichier]})
        self.assertEqual(lignes[0], ["source", "destination", "taille", "empreinte source",
                                     "empreinte copie", "état", "message", "version de Mimicopy"])
        self.assertEqual(lignes[1][-1], "2.2.0+468b6a8")

    def test_ancien_historique(self):
        self.assertEqual(self.exporter({"fichiers": [self.fichier]})[1][-1], "")

    def test_version_transmise_au_moteur(self):
        tache = N.Tache("copier", ["/src/a"], "/dst")
        with mock.patch.object(N.subprocess, "Popen", side_effect=OSError("stop")) as popen:
            tache.executer(N.DEFAUTS)
        env = popen.call_args.kwargs["env"]
        self.assertEqual(env["MIMICOPY_APPLICATION"], N.version_affichee())
        self.assertEqual(env["HOME"], os.environ["HOME"])

    def test_moteur_reel_enregistre_la_version(self):
        moteur = RACINE / "moteur" / "target" / "release" / "mimicopy-moteur"
        if not moteur.exists():
            self.skipTest("moteur non compilé")
        for valeur in ("2.2.0+468b6a8", None):
            with self.subTest(valeur):
                d = _dossier_temporaire(self)
                (d / "a.txt").write_text("contenu")
                (d / "dest").mkdir()
                env = {k: v for k, v in os.environ.items() if k != "MIMICOPY_APPLICATION"}
                if valeur:
                    env["MIMICOPY_APPLICATION"] = valeur
                subprocess.run([str(moteur), "copier", "--vers", str(d / "dest"), "--historique",
                                str(d / "h"), str(d / "a.txt")], env=env, check=True,
                               stdin=subprocess.DEVNULL, capture_output=True, timeout=30)
                (fichier,) = (d / "h").glob("*.json")
                doc = json.loads(fichier.read_text(encoding="utf-8"))
                self.assertEqual(doc["version"], 1)
                self.assertEqual(doc.get("application"), valeur)


class TestRubriques(unittest.TestCase):
    TEXTE = ("# Nouveautés\n\n<!-- commentaire -->\n\n## 2.3.0 (2027-01-05)\n\n"
             "### Nouveautés\n\n- Un bouton.\n- Un menu.\n\n### Corrections\n\n- Un défaut.\n\n"
             "## 2.2 (2026-12-21)\n\nTexte libre.\n")

    def test_rubriques_dates_et_puces(self):
        notes = N.analyser_notes_version(self.TEXTE, version_courante="2.3.0")
        self.assertEqual(notes[0]["titre"], "2.3.0 (05/01/2027)")
        self.assertEqual(notes[0]["rubriques"],
                         [("Nouveautés", "• Un bouton.\n• Un menu."), ("Corrections", "• Un défaut.")])
        self.assertNotIn("#", notes[0]["contenu"])
        self.assertEqual(notes[1]["rubriques"], [(None, "Texte libre.")])

    def test_version_courte_egale_version_complete(self):
        notes = N.analyser_notes_version(self.TEXTE, version_courante="2.2.0")
        self.assertEqual([n["courante"] for n in notes], [False, True])


class TestInstallation(TestInstaller):
    """Version enregistrée par l'installateur, selon l'état du dépôt."""

    def git(self, *a):
        subprocess.run(["git", "-c", "user.name=T", "-c", "user.email=t@example.org", *a],
                       cwd=self.projet, check=True, capture_output=True)

    def depot(self):
        self.git("init", "-q")
        self.git("add", "installer.sh", "app")
        self.git("commit", "-qm", "départ")
        return subprocess.run(["git", "rev-parse", "--short=7", "HEAD"], cwd=self.projet, check=True,
                              capture_output=True, text=True).stdout.strip()

    def installer(self):
        code, sortie = self._lancer(paquets=REQUIS + OPTIONS)
        self.assertEqual(code, 0, sortie)
        self.lib = self.home / ".local" / "lib" / "mimicopy"
        version = (self.lib / "version").read_text().strip()
        self.assertIn(f"Mimicopy {version} est installée.", sortie)
        return version

    def test_archive_sans_depot(self):
        self.assertEqual(self.installer(), N.VERSION)

    def test_archive_dans_un_autre_depot(self):
        subprocess.run(["git", "init", "-q", str(self.projet.parent)], check=True)
        self.assertEqual(self.installer(), N.VERSION)

    def test_commit_non_publie_puis_modifie(self):
        commit = self.depot()
        self.assertEqual(self.installer(), f"{N.VERSION}+{commit}")
        with open(self.projet / "app" / "cs_icone.py", "a") as f:
            f.write("\n")
        self.assertEqual(self.installer(), f"{N.VERSION}+{commit}.modifie")

    def test_tag(self):
        commit = self.depot()
        self.git("tag", "v0.0.1")
        self.assertEqual(self.installer(), f"{N.VERSION}+{commit}")
        self.git("tag", f"v{N.VERSION}")
        self.assertEqual(self.installer(), N.VERSION)

    def test_depot_illisible(self):
        (self.projet / ".git").write_text("gitdir: /inexistant\n")
        self.assertEqual(self.installer(), N.VERSION + "+inconnu")

    def cargo(self, version):
        """cargo factice : « compile » un moteur annonçant cette version."""
        (self.projet / "moteur").mkdir()
        cargo = self.shims / "cargo"
        cargo.write_text("#!/bin/sh\nmkdir -p target/release\n"
                         f"printf '#!/bin/sh\\necho mimicopy-moteur {version}\\n' > target/release/mimicopy-moteur\n"
                         "chmod +x target/release/mimicopy-moteur\n")
        cargo.chmod(0o755)
        (self.projet / "bin" / "mimicopy-moteur").write_text("#!/bin/sh\necho mimicopy-moteur 0.0.1\n")

    def test_moteur_d_une_autre_version_recompile(self):
        self.cargo(N.VERSION)
        self.installer()
        r = subprocess.run([str(self.lib / "mimicopy-moteur"), "--version"], capture_output=True, text=True)
        self.assertEqual(r.stdout.strip(), f"mimicopy-moteur {N.VERSION}")

    def test_moteur_compile_d_une_autre_version_refuse(self):
        self.cargo("0.0.2")
        code, sortie = self._lancer(paquets=REQUIS + OPTIONS)
        self.assertNotEqual(code, 0, sortie)
        self.assertIn("0.0.2", sortie)
        self.assertFalse(self._installe())

    def test_version_illisible_refusee(self):
        (self.projet / "app" / "cs_noyau.py").write_text("VERSION = None\n")
        code, sortie = self._lancer(paquets=REQUIS + OPTIONS)
        self.assertNotEqual(code, 0, sortie)
        self.assertFalse(self._installe())

    def test_ancien_versions_md_retire_et_desinstallation(self):
        self.installer()
        (self.lib / "versions.md").write_text("ancien")
        self.installer()
        self.assertFalse((self.lib / "versions.md").exists())
        self._lancer("--desinstaller", paquets=REQUIS + OPTIONS)
        self.assertFalse((self.lib / "version").exists())
        self.assertFalse(self.lib.exists())


# Ne pas rejouer ici les tests hérités, déjà lancés par test_installer.py.
for _nom in [n for n in dir(TestInstaller) if n.startswith("test_")]:
    setattr(TestInstallation, _nom, None)
del TestInstaller

if __name__ == "__main__":
    unittest.main()
