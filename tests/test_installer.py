"""Tests de la logique de dépendances de installer.sh (lot 3.4).

L'installateur n'est jamais exécuté pour de vrai : chaque test le lance dans une
copie jetable du projet, avec HOME et XDG_* factices et des shims placés en tête
de PATH (python3, dpkg-query, apt-get, sudo, nautilus, gnome-extensions) qui
simulent l'état des paquets. Les réponses interactives sont fournies via un
pseudo-terminal (module pty) ; les lancements non interactifs sont détachés de
tout terminal (setsid) pour emprunter la branche « pas de terminal ».
"""

import os
import pty
import re
import select
import shutil
import signal
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

RACINE = Path(__file__).resolve().parent.parent
VERSION = re.search(r'^VERSION = "(.+)"$', (RACINE / "app" / "cs_noyau.py").read_text(), re.M)[1]

# Lot R1 : libadwaita est indispensable (Adw.Application, Adw.AlertDialog,
# Adw.AboutDialog) — déclaré dans la liste REQUIS de installer.sh.
REQUIS = ["python3-gi", "gir1.2-gtk-4.0", "libadwaita-1-0", "gir1.2-adw-1"]
OPTIONS = [
    "gir1.2-gtk-3.0",
    "gir1.2-ayatanaappindicator3-0.1",
    "gnome-shell-extension-appindicator",
    "python3-nautilus",
    "gvfs-fuse",
]

SHIMS = {
    "python3": """#!/bin/sh
# Shim de test : simule la vérification « GTK 4 / libadwaita pour Python »
# de installer.sh (--sans-dependances). Le script -c est inspecté : chaque
# bibliothèque mentionnée est contrôlée par sa propre variable d'état
# (MIMICOPY_TEST_GTK4 pour Gtk, MIMICOPY_TEST_ADW pour Adw) — permet de
# simuler « GTK4 présent / Adw absent » (trou de couverture, revue lot R1).
if [ "$1" = "-c" ]; then
  case "$2" in
    *Gtk*) [ "${MIMICOPY_TEST_GTK4:-1}" = "1" ] || exit 1 ;;
  esac
  case "$2" in
    *Adw*) [ "${MIMICOPY_TEST_ADW:-1}" = "1" ] || exit 1 ;;
  esac
  exit 0
fi
exec /usr/bin/python3 "$@"
""",
    "dpkg-query": """#!/bin/sh
# Shim de test : paquet « installé » s'il figure dans $MIMICOPY_TEST_ETAT.
for dernier in "$@"; do :; done
if [ -n "$dernier" ] && [ -n "$MIMICOPY_TEST_ETAT" ] \\
   && grep -qxF "$dernier" "$MIMICOPY_TEST_ETAT" 2>/dev/null; then
  echo "install ok installed"
  exit 0
fi
exit 1
""",
    "apt-get": """#!/bin/sh
# Shim de test : « install » ajoute les paquets à l'état (échec si
# MIMICOPY_TEST_APT_FAIL=1), toute autre commande réussit.
commande="$1"; shift
case "$commande" in
  install)
    if [ "${MIMICOPY_TEST_APT_FAIL:-0}" = "1" ]; then
      echo "Échec simulé de apt-get install" >&2
      exit 1
    fi
    for p in "$@"; do
      case "$p" in -*) continue ;; esac
      echo "$p" >> "$MIMICOPY_TEST_ETAT"
    done
    exit 0
    ;;
  *) exit 0 ;;
esac
""",
    "sudo": """#!/bin/sh
# Shim de test : exécute la commande sans élévation de privilèges.
exec "$@"
""",
    "nautilus": "#!/bin/sh\nexit 0\n",
    "gnome-extensions": "#!/bin/sh\nexit 0\n",
}


def lancer_pty(argv, env, cwd, reponses, delai=120):
    """Lance argv dans un pseudo-terminal et rend (code de sortie, sortie)."""
    pid, fd = pty.fork()
    if pid == 0:  # enfant
        try:
            os.chdir(cwd)
            os.execvpe(argv[0], argv, env)
        except Exception:
            os._exit(127)
    os.set_blocking(fd, False)
    if reponses:
        try:
            os.write(fd, ("\n".join(reponses) + "\n").encode())
        except OSError:
            pass
    sortie = b""
    limite = time.monotonic() + delai
    statut = None
    while True:
        if time.monotonic() > limite:
            os.kill(pid, signal.SIGKILL)
            os.waitpid(pid, 0)
            raise AssertionError(
                "Délai dépassé. Sortie partielle :\n" + sortie.decode(errors="replace")
            )
        if statut is None:
            termine, s = os.waitpid(pid, os.WNOHANG)
            if termine:
                statut = s
        prets, _, _ = select.select([fd], [], [], 0.2)
        if prets:
            try:
                sortie += os.read(fd, 4096)
            except OSError:
                pass
        if statut is not None:
            try:
                while True:
                    sortie += os.read(fd, 4096)
            except OSError:
                pass
            os.close(fd)
            return os.waitstatus_to_exitcode(statut), sortie.decode(errors="replace")


@unittest.skipIf(os.geteuid() == 0, "tests de l'installateur inutilisables en root")
class TestInstaller(unittest.TestCase):
    def setUp(self):
        self._bac = tempfile.TemporaryDirectory(prefix="mimicopy-test-installer-")
        self.addCleanup(self._bac.cleanup)
        base = Path(self._bac.name)
        # Copie jetable du projet (sans .git, cible Rust ni __pycache__).
        self.projet = base / "projet"
        self.projet.mkdir()
        shutil.copy2(RACINE / "installer.sh", self.projet / "installer.sh")
        for dossier in ("app", "data"):
            shutil.copytree(
                RACINE / dossier,
                self.projet / dossier,
                ignore=shutil.ignore_patterns("__pycache__"),
            )
        # installer.sh installe CHANGELOG.md dans $LIB/CHANGELOG.md.
        shutil.copy2(RACINE / "CHANGELOG.md", self.projet / "CHANGELOG.md")
        # Revue lot 5 : installer.sh installe aussi LICENSE dans $LIB/LICENSE.
        shutil.copy2(RACINE / "LICENSE", self.projet / "LICENSE")
        # Moteur factice : annonce la version attendue pour éviter toute compilation.
        (self.projet / "bin").mkdir()
        moteur = self.projet / "bin" / "mimicopy-moteur"
        moteur.write_text(f"#!/bin/sh\necho mimicopy-moteur {VERSION}\n")
        moteur.chmod(0o755)
        # Shims simulant les paquets et les outils système.
        self.shims = base / "shims"
        self.shims.mkdir()
        for nom, contenu in SHIMS.items():
            chemin = self.shims / nom
            chemin.write_text(contenu)
            chemin.chmod(0o755)
        # HOME factice.
        self.home = base / "home"
        self.config = base / "config"
        self.donnees = base / "donnees"
        for dossier in (self.home, self.config, self.donnees):
            dossier.mkdir()
        self.etat = base / "paquets-installes"
        self.etat.write_text("")

    def _env(self, paquets=(), gtk4=True, adw=True, apt_echec=False):
        env = dict(os.environ)
        for variable in ("DISPLAY", "WAYLAND_DISPLAY", "SUDO_USER"):
            env.pop(variable, None)
        env["PATH"] = str(self.shims) + os.pathsep + env["PATH"]
        env["HOME"] = str(self.home)
        env["XDG_CONFIG_HOME"] = str(self.config)
        env["XDG_DATA_HOME"] = str(self.donnees)
        env["MIMICOPY_TEST_ETAT"] = str(self.etat)
        env["MIMICOPY_TEST_GTK4"] = "1" if gtk4 else "0"
        env["MIMICOPY_TEST_ADW"] = "1" if adw else "0"
        env["MIMICOPY_TEST_APT_FAIL"] = "1" if apt_echec else "0"
        self.etat.write_text("".join(f"{p}\n" for p in paquets))
        return env

    def _lancer(self, *args, interactif=False, reponses=(), **options_env):
        env = self._env(**options_env)
        argv = ["bash", "installer.sh", *args]
        if interactif:
            return lancer_pty(argv, env, self.projet, list(reponses))
        resultat = subprocess.run(
            argv,
            cwd=self.projet,
            env=env,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=120,
            start_new_session=True,
        )
        return resultat.returncode, resultat.stdout + resultat.stderr

    def _installe(self):
        return (self.home / ".local" / "lib" / "mimicopy").is_dir()

    def test_syntaxe_bash(self):
        resultat = subprocess.run(
            ["bash", "-n", str(RACINE / "installer.sh")], capture_output=True, text=True
        )
        self.assertEqual(resultat.returncode, 0, resultat.stderr)

    def test_build_verrouille_et_lock_versionne(self):
        script = (RACINE / "installer.sh").read_text()
        self.assertIn("cargo build --release --locked", script)
        self.assertNotIn("Cargo.lock", (RACINE / ".gitignore").read_text())
        self.assertTrue((RACINE / "moteur" / "Cargo.lock").is_file())

    def test_tout_deja_installe(self):
        code, sortie = self._lancer(paquets=REQUIS + OPTIONS)
        self.assertEqual(code, 0, sortie)
        self.assertIn("Toutes les dépendances sont déjà installées.", sortie)
        self.assertIn(f"Mimicopy {VERSION} est installée.", sortie)
        self.assertTrue(self._installe())

    def test_refus_rien_avec_requis_manquants(self):
        code, sortie = self._lancer(interactif=True, reponses=["r"])
        self.assertNotEqual(code, 0, sortie)
        self.assertIn("ERREUR", sortie)
        for paquet in REQUIS:
            self.assertIn(paquet, sortie)
        self.assertNotIn(f"Mimicopy {VERSION} est installée.", sortie)
        self.assertFalse(self._installe())

    def test_indispensables_seulement_echec_installation(self):
        code, sortie = self._lancer(interactif=True, reponses=["i", "n"], apt_echec=True)
        self.assertNotEqual(code, 0, sortie)
        self.assertIn("ERREUR", sortie)
        for paquet in REQUIS:
            self.assertIn(paquet, sortie)
        self.assertFalse(self._installe())

    def test_refus_quand_seuls_les_requis_manquent(self):
        code, sortie = self._lancer(interactif=True, reponses=["n"], paquets=OPTIONS)
        self.assertNotEqual(code, 0, sortie)
        self.assertIn("ERREUR", sortie)
        for paquet in REQUIS:
            self.assertIn(paquet, sortie)
        self.assertFalse(self._installe())

    def test_sans_terminal_requis_manquants(self):
        code, sortie = self._lancer()
        self.assertNotEqual(code, 0, sortie)
        self.assertIn("Pas de terminal", sortie)
        self.assertIn("ERREUR", sortie)
        for paquet in REQUIS:
            self.assertIn(paquet, sortie)
        self.assertFalse(self._installe())

    def test_indispensables_installes_options_signalees(self):
        code, sortie = self._lancer(interactif=True, reponses=["i"])
        self.assertEqual(code, 0, sortie)
        self.assertIn("Attention", sortie)
        self.assertIn("icône de la barre du haut", sortie)
        self.assertIn("clic droit", sortie)
        self.assertIn("partages réseau", sortie)
        self.assertIn(f"Mimicopy {VERSION} est installée.", sortie)
        self.assertTrue(self._installe())
        etat = self.etat.read_text()
        for paquet in REQUIS:
            self.assertIn(paquet, etat)

    def test_sans_dependances_avertit_sur_les_options(self):
        code, sortie = self._lancer("--sans-dependances", paquets=REQUIS)
        self.assertEqual(code, 0, sortie)
        self.assertIn("Attention", sortie)
        self.assertIn("icône de la barre du haut", sortie)
        self.assertIn("clic droit", sortie)
        self.assertIn("partages réseau", sortie)
        self.assertIn(f"Mimicopy {VERSION} est installée.", sortie)
        self.assertTrue(self._installe())

    def test_sans_dependances_gtk4_absent(self):
        # Lot R1 : le contrôle --sans-dependances couvre désormais GTK 4 ET
        # libadwaita (message et code de sortie mis à jour en conséquence).
        code, sortie = self._lancer("--sans-dependances", paquets=REQUIS, gtk4=False)
        self.assertEqual(code, 1, sortie)
        self.assertIn("GTK 4 et libadwaita pour Python sont indispensables", sortie)
        self.assertFalse(self._installe())

    def test_sans_dependances_adw_absent(self):
        """Revue lot R1 (trou de couverture) : « GTK 4 présent / Adw absent »
        doit échouer aussi — libadwaita est indispensable depuis R1."""
        code, sortie = self._lancer("--sans-dependances", paquets=REQUIS, adw=False)
        self.assertEqual(code, 1, sortie)
        self.assertIn("GTK 4 et libadwaita pour Python sont indispensables", sortie)
        self.assertFalse(self._installe())

    def test_notes_de_version_installees_puis_retirees(self):
        """CHANGELOG.md est installé dans $LIB (lu par cs_noyau.CHANGELOG, à
        côté de cs_app.py) et retiré à la désinstallation."""
        code, sortie = self._lancer(paquets=REQUIS + OPTIONS)
        self.assertEqual(code, 0, sortie)
        lib = self.home / ".local" / "lib" / "mimicopy"
        self.assertTrue((lib / "CHANGELOG.md").is_file())
        code, sortie = self._lancer("--desinstaller", paquets=REQUIS + OPTIONS)
        self.assertEqual(code, 0, sortie)
        self.assertFalse((lib / "CHANGELOG.md").exists())

    def test_licence_installee_puis_retiree(self):
        """Revue lot 5 : le texte complet de la licence (LICENSE de la racine,
        lu par cs_noyau.LICENCE) est installé dans $LIB/LICENSE et retiré à la
        désinstallation — l'ancien Gtk.AboutDialog donnait accès à ce texte."""
        code, sortie = self._lancer(paquets=REQUIS + OPTIONS)
        self.assertEqual(code, 0, sortie)
        lib = self.home / ".local" / "lib" / "mimicopy"
        self.assertTrue((lib / "LICENSE").is_file())
        code, sortie = self._lancer("--desinstaller", paquets=REQUIS + OPTIONS)
        self.assertEqual(code, 0, sortie)
        self.assertFalse((lib / "LICENSE").exists())

    def test_extension_fournie_par_ubuntu(self):
        """Ubuntu 26.04 : gnome-shell-extension-appindicator n'existe plus, son contenu
        est dans gnome-shell-ubuntu-extensions. Il ne doit plus être réclamé."""
        extension = "gnome-shell-extension-appindicator"
        paquets = [p for p in REQUIS + OPTIONS if p != extension]
        code, sortie = self._lancer(paquets=[*paquets, "gnome-shell-ubuntu-extensions"])
        self.assertEqual(code, 0, sortie)
        self.assertNotIn(extension, sortie)
        self.assertIn("Toutes les dépendances sont déjà installées.", sortie)

    def _lancer_sans_moteur_fourni(self, dossier_cargo=None):
        """Installe depuis les sources, sans cargo dans le PATH. dossier_cargo : où poser
        un cargo factice qui « compile » un moteur annonçant la bonne version."""
        shutil.rmtree(self.projet / "bin")
        (self.projet / "moteur").mkdir()
        env = self._env(paquets=REQUIS + OPTIONS)
        env.pop("CARGO_HOME", None)
        env["PATH"] = os.pathsep.join(
            d for d in env["PATH"].split(os.pathsep) if not (Path(d) / "cargo").exists()
        )
        if dossier_cargo is not None:
            if dossier_cargo != self.home / ".cargo":
                env["CARGO_HOME"] = str(dossier_cargo)
            cargo = dossier_cargo / "bin" / "cargo"
            cargo.parent.mkdir(parents=True)
            cargo.write_text(
                "#!/bin/sh\nmkdir -p target/release\n"
                f"printf '#!/bin/sh\\necho mimicopy-moteur {VERSION}\\n'"
                " > target/release/mimicopy-moteur\nchmod 755 target/release/mimicopy-moteur\n"
            )
            cargo.chmod(0o755)
        resultat = subprocess.run(
            ["bash", "installer.sh"],
            cwd=self.projet,
            env=env,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=120,
            start_new_session=True,
        )
        return resultat.returncode, resultat.stdout + resultat.stderr

    def test_rust_installe_hors_du_path(self):
        """rustup installe cargo dans ~/.cargo/bin, absent du PATH tant que le terminal
        n'a pas été rouvert ou configuré : l'installateur le trouve quand même."""
        code, sortie = self._lancer_sans_moteur_fourni(self.home / ".cargo")
        self.assertEqual(code, 0, sortie)
        self.assertIn(f"Mimicopy {VERSION} est installée.", sortie)
        self.assertTrue(self._installe())

    def test_rust_dans_cargo_home(self):
        code, sortie = self._lancer_sans_moteur_fourni(self.home / "rust")
        self.assertEqual(code, 0, sortie)
        self.assertTrue(self._installe())

    def _sans_rust(self, reponses, apt_echec=False):
        """Sans moteur fourni ni Rust ; le paquet cargo, une fois installé, apporte un cargo factice."""
        shutil.rmtree(self.projet / "bin")
        (self.projet / "moteur").mkdir()
        apt = self.shims / "apt-get"
        cargo = (
            "#!/bin/sh\nmkdir -p target/release\n"
            f"printf '#!/bin/sh\\necho mimicopy-moteur {VERSION}\\n' > target/release/mimicopy-moteur\n"
            "chmod 755 target/release/mimicopy-moteur\n"
        )
        (self.shims / "cargo.modele").write_text(cargo)
        apt.write_text(
            apt.read_text().replace(
                '      echo "$p" >> "$MIMICOPY_TEST_ETAT"\n',
                '      echo "$p" >> "$MIMICOPY_TEST_ETAT"\n'
                f'      [ "$p" = cargo ] && install -m 755 "{self.shims}/cargo.modele" "{self.shims}/cargo"\n',
            )
        )
        env = self._env(paquets=REQUIS + OPTIONS, apt_echec=apt_echec)
        env.pop("CARGO_HOME", None)
        env["PATH"] = os.pathsep.join(
            d for d in env["PATH"].split(os.pathsep) if not (Path(d) / "cargo").exists()
        )
        return lancer_pty(["bash", "installer.sh"], env, self.projet, list(reponses))

    def test_rust_installe_apres_accord(self):
        code, sortie = self._sans_rust([""])
        self.assertEqual(code, 0, sortie)
        self.assertIn("cargo", self.etat.read_text())
        self.assertTrue(self._installe())

    def test_rust_refuse(self):
        code, sortie = self._sans_rust(["n"])
        self.assertEqual(code, 1, sortie)
        self.assertIn("Rust est nécessaire", sortie)
        self.assertNotIn("cargo", self.etat.read_text())
        self.assertFalse(self._installe())

    def test_rust_impossible_a_installer(self):
        code, sortie = self._sans_rust(["", "n"], apt_echec=True)
        self.assertEqual(code, 1, sortie)
        self.assertIn("Rust est nécessaire", sortie)
        self.assertFalse(self._installe())

    def test_rust_absent(self):
        code, sortie = self._lancer_sans_moteur_fourni()
        self.assertEqual(code, 1, sortie)
        self.assertIn("Rust est nécessaire", sortie)
        self.assertFalse(self._installe())


if __name__ == "__main__":
    unittest.main()
