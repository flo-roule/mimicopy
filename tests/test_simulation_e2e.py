"""Test E2E headless du mode --simulation avec le VRAI binaire moteur (lot D3).

Comble la note (c) du plan dry-run (docs/plan-dry-run.md) : un scénario
automatisé qui invoque le binaire compilé — même chemin que
tests/integration.sh : moteur/target/release/mimicopy-moteur — dans un bac à
sable HOME/XDG_* jetable, et vérifie en une passe :

  - simulation : code de retour 0, un événement JSON « action » par fichier
    (chemins exacts), événement « fin » ok, et ZÉRO effet de bord —
    instantané octet par octet de la source ET de la destination inchangé,
    aucun historique créé (le champ « historique » de « fin » pointe vers un
    fichier inexistant en simulation, note D1) ; le verrou de destination est
    bien pris, dans le runtime SANDBOXÉ (choix 4) ;
  - mode réel (mêmes arguments sans --simulation) : copie effective,
    historique écrit, et AUCUN événement « action » (garde-fou d'exécution
    du moteur, lot D1 : le flux JSON réel ne peut pas être pollué).

Robustesse sur machine de test (CI), suite à un échec « No space left on
device (os error 28) » sur le mktemp de tools/check.sh :

  - l'entrée standard du moteur est fermée (DEVNULL) : une question
    interactive inattendue reçoit EOF et le moteur doit sortir en erreur
    plutôt que de bloquer jusqu'au timeout en écrivant en boucle dans la
    sortie capturée — c'est ce qui pouvait saturer le disque du runner ;
  - le bac à sable temporaire est supprimé dans tous les cas (addCleanup
    enregistré dès sa création) : aucun résidu « mimicopy-e2e-sim-* »
    ne s'accumule dans /tmp d'une exécution à l'autre ;
  - si le disque de la machine est saturé (os error 28, ENOSPC) dès la
    création ou la préparation du bac à sable, le test est SAUTÉ avec la
    raison explicite (visible dans le journal) plutôt que de faire échouer
    toute la pipeline sur une erreur d'infrastructure.

Le test est sauté avec la raison si le binaire n'est pas compilé (hors
tools/check.sh, qui compile le moteur AVANT de lancer les tests Python).
Aucun display requis : le moteur est invoqué en sous-processus, sans GTK.
"""

import errno
import json
import os
import subprocess
import tempfile
import unittest

RACINE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MOTEUR = os.path.join(RACINE, "moteur", "target", "release", "mimicopy-moteur")


def instantane(racine):
    """{chemin relatif: contenu octets} de tous les fichiers sous racine."""
    res = {}
    for base, _dirs, fichiers in os.walk(racine):
        for nom in fichiers:
            p = os.path.join(base, nom)
            with open(p, "rb") as f:
                res[os.path.relpath(p, racine)] = f.read()
    return res


class TestSimulationE2E(unittest.TestCase):
    """Un seul test, trois vérifications (voir docstring du module)."""

    def setUp(self):
        if not os.access(MOTEUR, os.X_OK):
            self.skipTest(
                f"binaire moteur absent ou non exécutable ({MOTEUR}) : compiler avec "
                "« cargo build --release --locked --manifest-path moteur/Cargo.toml » "
                "(tools/check.sh le fait avant les tests Python)")
        try:
            self._tmp = tempfile.TemporaryDirectory(prefix="mimicopy-e2e-sim-")
        except OSError as e:
            if e.errno == errno.ENOSPC:
                self.skipTest(
                    "espace disque insuffisant sur la machine de test (os error 28, "
                    "ENOSPC) pour créer le bac à sable temporaire : libérer de "
                    "l'espace puis relancer la pipeline")
            raise
        self.addCleanup(self._tmp.cleanup)
        bac = self._tmp.name
        # Bac à sable HOME/XDG_* jetable, passé au processus moteur.
        self.env = dict(os.environ)
        try:
            for var, sous in (("HOME", "home"), ("XDG_CONFIG_HOME", "config"),
                              ("XDG_DATA_HOME", "data"), ("XDG_RUNTIME_DIR", "runtime")):
                chemin = os.path.join(bac, sous)
                os.makedirs(chemin, exist_ok=True)
                self.env[var] = chemin
            os.chmod(self.env["XDG_RUNTIME_DIR"], 0o700)
            self.src = os.path.join(bac, "src")
            self.dst = os.path.join(bac, "dst")
            os.makedirs(self.src)
            os.makedirs(self.dst)
            for nom, contenu in (("a.txt", b"contenu A\n"), ("b.txt", b"contenu B\n")):
                with open(os.path.join(self.src, nom), "wb") as f:
                    f.write(contenu)
        except OSError as e:
            if e.errno == errno.ENOSPC:
                self.skipTest(
                    "espace disque insuffisant sur la machine de test (os error 28, "
                    "ENOSPC) pendant la préparation du bac à sable : libérer de "
                    "l'espace puis relancer la pipeline")
            raise
        self.historique = os.path.join(bac, "historique")

    def lancer(self, *args):
        """Invoque le vrai binaire ; renvoie (résultat, événements JSON parsés).

        stdin est fermé (DEVNULL) : le moteur ne doit jamais lire l'entrée
        standard du lanceur de tests — une question interactive inattendue
        reçoit EOF et le moteur sort en erreur au lieu de bloquer jusqu'au
        timeout en polluant la sortie capturée.
        """
        try:
            r = subprocess.run([MOTEUR, *args], env=self.env,
                               stdin=subprocess.DEVNULL,
                               capture_output=True, text=True, timeout=60)
        except subprocess.TimeoutExpired:
            self.fail(
                "moteur bloqué plus de 60 s (question interactive restée sans "
                f"réponse ?) : arguments {args}")
        except OSError as e:
            if e.errno == errno.ENOSPC:
                self.skipTest(
                    "espace disque insuffisant (os error 28, ENOSPC) au lancement "
                    "du moteur : libérer de l'espace puis relancer la pipeline")
            raise
        evenements = []
        for ligne in r.stdout.splitlines():
            try:
                evenements.append(json.loads(ligne))
            except ValueError:
                pass  # ligne non JSON : ignorée (le flux d'événements est du JSON Lines)
        return r, evenements

    def test_simulation_zero_effet_de_bord_actions_emises_reel_sans_action(self):
        sources = [os.path.join(self.src, "a.txt"), os.path.join(self.src, "b.txt")]
        commun = ["copier", "--vers", self.dst, "--conflit", "ecraser",
                  "--algo", "b2", "--historique", self.historique]

        # --- simulation : zéro effet de bord + actions émises ---
        avant_src, avant_dst = instantane(self.src), instantane(self.dst)
        r, evs = self.lancer(*commun, "--id", "e2e-sim", "--simulation", "--", *sources)
        self.assertEqual(r.returncode, 0, r.stderr)
        actions = [e for e in evs if e.get("t") == "action"]
        self.assertEqual(len(actions), 2,
                         f"un événement « action » par fichier attendu : {evs}")
        for e in actions:
            self.assertEqual(e.get("action"), "copier")
            self.assertTrue(e.get("destination", "").startswith(self.dst), e)
            self.assertTrue(e.get("source", "").startswith(self.src), e)
        fins = [e for e in evs if e.get("t") == "fin"]
        self.assertEqual(len(fins), 1, evs)
        self.assertEqual(fins[0].get("resultat"), "ok")
        # Zéro effet de bord : source et destination inchangées octet par octet.
        self.assertEqual(instantane(self.src), avant_src, "source modifiée en simulation !")
        self.assertEqual(instantane(self.dst), avant_dst, "destination modifiée en simulation !")
        # Aucun historique créé : le champ « historique » de « fin » indique le
        # chemin que le mode réel écrirait — fichier inexistant (note D1).
        self.assertFalse(os.path.exists(fins[0]["historique"]))
        self.assertFalse(os.path.exists(self.historique),
                         "le dossier d'historique ne doit pas être créé en simulation")
        # Le verrou de destination est pris comme en réel (choix 4), dans le
        # runtime SANDBOXÉ — preuve que le bac à sable est effectif.
        verrous = os.path.join(self.env["XDG_RUNTIME_DIR"], "mimicopy", "verrous")
        self.assertTrue(os.path.isdir(verrous),
                        "le verrou de destination doit être pris pendant la simulation")

        # --- mode réel : mêmes arguments sans --simulation ---
        r, evs = self.lancer(*commun, "--id", "e2e-reel", "--", *sources)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual([e for e in evs if e.get("t") == "action"], [],
                         "garde-fou moteur D1 : aucun événement « action » en mode réel")
        for nom, contenu in (("a.txt", b"contenu A\n"), ("b.txt", b"contenu B\n")):
            with open(os.path.join(self.dst, nom), "rb") as f:
                self.assertEqual(f.read(), contenu, f"copie réelle de {nom}")
        self.assertTrue(os.path.exists(os.path.join(self.historique, "e2e-reel.json")),
                        "le mode réel écrit l'historique")


if __name__ == "__main__":
    unittest.main()
