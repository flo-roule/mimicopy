"""Tests unitaires pour le noyau Python de Mimicopy (cs_noyau.py)."""

import atexit
import json
import os
import sys
import tempfile
import unittest

# Lot 3.1 — isoler l'environnement AVANT l'import de cs_noyau : le module
# calcule CONFIG_DIR/DONNEES/HISTORIQUE/ETAT à l'import à partir de XDG_*/HOME.
# Sans ce bac à sable, les tests liraient la vraie configuration de
# l'utilisateur et toute écriture non mockée irait dans le vrai HOME.
# Ce bac à sable est commun à tout le fichier ; les classes qui écrivent
# (config, état, données) le redoublent avec leurs propres répertoires
# temporaires.
_BAC = tempfile.TemporaryDirectory(prefix="mimicopy-test-noyau-")
atexit.register(_BAC.cleanup)
for _variable, _dossier in (("HOME", "home"), ("XDG_CONFIG_HOME", "config"),
                            ("XDG_DATA_HOME", "data"), ("XDG_RUNTIME_DIR", "runtime")):
    _chemin = os.path.join(_BAC.name, _dossier)
    os.makedirs(_chemin, exist_ok=True)
    if _variable == "XDG_RUNTIME_DIR":
        os.chmod(_chemin, 0o700)
    os.environ[_variable] = _chemin

# Ajouter le dossier app au path pour importer cs_noyau
sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "app"))

from cs_noyau import DEFAUTS, NOM, VERSION  # noqa: E402


class TestConfiguration(unittest.TestCase):
    """Tests sur la configuration par défaut."""

    def test_version_definie(self):
        self.assertRegex(VERSION, r"^\d+\.\d+\.\d+$")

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


class TestFileRobustesse(unittest.TestCase):
    """Lot 2.4 — File._travailler() libère la file même si Tache.executer() lève.

    ETAT et CONFIG sont redirigés vers un répertoire temporaire : les tests
    n'écrivent rien sur le vrai système. La file travaille dans un thread :
    les attentes sont actives et bornées (pas de sleep illimité).
    """

    def setUp(self):
        import subprocess
        import threading
        import time
        from unittest import mock

        import cs_noyau

        self.N = cs_noyau
        self._subprocess = subprocess
        self._threading = threading
        self._time = time
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        for nom in ("ETAT", "CONFIG"):
            p = mock.patch.object(cs_noyau, nom, os.path.join(self._tmp.name, nom.lower()))
            p.start()
            self.addCleanup(p.stop)

    def attendre(self, condition, timeout=5.0):
        """Attente active bornée : le travail de la file se fait dans un thread."""
        fin = self._time.monotonic() + timeout
        while self._time.monotonic() < fin:
            if condition():
                return True
            self._time.sleep(0.01)
        return condition()

    def tache_simulee(self, nom):
        """Tache réelle (état, écouteurs) dont executer sera remplacé par un mock."""
        return self.N.Tache("copier", [f"/src/{nom}"], f"/dst/{nom}", titre=nom)

    def test_exception_dans_executer_libere_la_file(self):
        """Exception inattendue : tâche en « erreur », file enchaîne, _fil réinitialisé."""
        import contextlib
        import io

        depart = self._threading.Event()
        proc = self._subprocess.Popen(["sleep", "30"])  # moteur vivant au plantage
        self.addCleanup(proc.kill)

        def executer_fautif(cfg):
            t1.proc = proc
            depart.wait(timeout=5)  # t2 est déjà dans la file au moment du plantage
            raise RuntimeError("moteur parti en vrille")

        def executer_ok(cfg):
            t2._evenement({"t": "fin", "resultat": "ok"})

        t1 = self.tache_simulee("fautive")
        t1.executer = executer_fautif
        t2 = self.tache_simulee("suivante")
        t2.executer = executer_ok
        file = self.N.File()

        tampon = io.StringIO()
        with contextlib.redirect_stderr(tampon):
            file.ajouter(t1)
            file.ajouter(t2)  # rien ne démarre : le fil de t1 est encore vivant
            depart.set()

            self.assertTrue(self.attendre(lambda: t2.etat == "fini"),
                            "la file doit enchaîner malgré l'exception dans executer")
            self.assertTrue(self.attendre(lambda: file._fil is None),
                            "self._fil doit être réinitialisé")

        self.assertEqual(t1.etat, "erreur")
        self.assertIsNotNone(t1.fin)
        self.assertIn("vrille", t1.fin.get("message", ""))
        self.assertIn("vrille", tampon.getvalue(), "l'exception doit être journalisée")
        self.assertIsNone(file._fil)
        self.assertIsNotNone(proc.poll(), "le sous-processus orphelin doit être terminé")

    def test_exception_apres_fin_conserve_le_resultat(self):
        """Si l'événement « fin » était déjà traité, l'exception ne l'efface pas."""
        def executer(cfg):
            t1._evenement({"t": "fin", "resultat": "ok"})
            raise RuntimeError("après coup")

        t1 = self.tache_simulee("terminee")
        t1.executer = executer
        file = self.N.File()
        file.ajouter(t1)

        self.assertTrue(self.attendre(lambda: file._fil is None),
                        "la file doit être libérée même après une exception tardive")
        self.assertEqual(t1.etat, "fini")

    def test_changement_defaillant_ne_bloque_pas_la_file(self):
        """Retouche revue lot 2.4 : si _changement() lève dans _travailler (callback
        sur_changement défaillant, erreur non-OSError de ecrire_etat), _lancer_si_libre()
        doit quand même être appelé : la file ne reste pas bloquée. L'exception du
        callback peut se propager (le fil de travail meurt en journalisant) — ce qui
        est verrouillé ici, c'est l'enchaînement automatique."""
        import contextlib
        import io

        depart = self._threading.Event()

        def executer_premiere(cfg):
            depart.wait(timeout=5)  # t2 est dans la file quand t1 se termine
            t1._evenement({"t": "fin", "resultat": "ok"})

        def executer_seconde(cfg):
            t2._evenement({"t": "fin", "resultat": "ok"})

        def changement_qui_leve():
            # Ne lève que depuis les fils de travail : ajouter() (fil principal)
            # doit pouvoir poser les tâches pour mettre en place le scénario.
            if self._threading.current_thread() is not self._threading.main_thread():
                raise RuntimeError("callback défaillant")

        t1 = self.tache_simulee("premiere")
        t1.executer = executer_premiere
        t2 = self.tache_simulee("seconde")
        t2.executer = executer_seconde
        file = self.N.File(sur_changement=changement_qui_leve)

        with contextlib.redirect_stderr(io.StringIO()):  # traces des fils qui meurent
            file.ajouter(t1)
            file.ajouter(t2)  # rien ne démarre : le fil de t1 est encore vivant
            depart.set()

            self.assertTrue(self.attendre(lambda: t2.etat == "fini"),
                            "la tâche suivante doit démarrer malgré le callback défaillant")
            self.assertTrue(self.attendre(lambda: file._fil is None))
            self.attendre(lambda: self._threading.active_count() == 1)  # laisse les fils mourir

        self.assertEqual(t1.etat, "fini")
        self.assertEqual(t2.etat, "fini")
        self.assertIsNone(file._fil)

    def test_enchainement_nominal_deux_taches(self):
        """Comportement nominal inchangé : deux tâches qui réussissent s'enchaînent."""
        ordre = []

        def executer_de(t, nom):
            def executer(cfg):
                ordre.append(nom)
                t._evenement({"t": "fin", "resultat": "ok"})
            return executer

        t1 = self.tache_simulee("premiere")
        t1.executer = executer_de(t1, "premiere")
        t2 = self.tache_simulee("seconde")
        t2.executer = executer_de(t2, "seconde")

        changements = []
        file = self.N.File(sur_changement=lambda: changements.append(True))
        file.ajouter(t1)
        file.ajouter(t2)

        self.assertTrue(self.attendre(lambda: t2.etat == "fini" and file._fil is None))
        self.assertEqual(ordre, ["premiere", "seconde"])
        self.assertEqual(t1.etat, "fini")
        self.assertEqual(t2.etat, "fini")
        self.assertIsNone(file._fil)
        self.assertTrue(changements, "sur_changement doit être notifié")


class TestEcritureEtatConcurrence(unittest.TestCase):
    """Lot 9 — ecrire_etat() sérialise les écritures d'état entre fils.

    ETAT est redirigé vers un répertoire temporaire : rien n'est écrit sur le
    vrai système. Deux tests complémentaires (analyse et honnêteté sur le rouge
    dans docs/plan-lot9-etat-concurrent.md) :

    - test_section_critique_jamais_partagee_entre_fils : blanc-boîte
      déterministe. Un « open » espion injecté dans le namespace de cs_noyau
      fait un rendez-vous entre fils à l'entrée de la section critique
      (open du .tmp). Sur le code d'avant lot 9, les deux fils s'y
      retrouvent concurremment à coup sûr (rouge déterministe) ; avec le
      verrou _VERROU_ETAT, chacun y entre seul (vert).
    - test_etat_toujours_json_valide_et_sans_tmp_residuel : boîte noire,
      non-régression. Plusieurs fils écrivent des payloads volumineux et
      distincts pendant qu'un fil lecteur relit ETAT en boucle. Sur l'ancien
      code, ce test est rouge de façon NON déterministe (l'entrelacement
      dépend de l'ordonnancement) : il ne prouve pas le bug à lui seul,
      d'où le test blanc-boîte ci-dessus.
    """

    def setUp(self):
        import threading
        from unittest import mock

        import cs_noyau

        self.N = cs_noyau
        self._threading = threading
        self._mock = mock
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        p = mock.patch.object(cs_noyau, "ETAT", os.path.join(self._tmp.name, "etat.json"))
        p.start()
        self.addCleanup(p.stop)

    def file_avec_charge(self, marqueur, taille=100_000):
        """File avec une tâche en cours au titre volumineux (payload d'état)."""
        file = self.N.File()
        t = self.N.Tache("copier", ["/src/a"], "/dst", titre=marqueur * taille)
        t.etat = "en_cours"
        t.dernier = {"t": "progres", "fait": 1, "total": 2, "phase": "copie"}
        file.taches.append(t)
        return file

    def test_section_critique_jamais_partagee_entre_fils(self):
        """Blanc-boîte déterministe : deux fils ne doivent jamais se trouver
        dans la section critique (open du .tmp → os.replace) en même temps.

        cs_noyau ne définit pas « open » : injecter un global dans son
        namespace masque le builtin pour ce module seul. L'open espion fait un
        rendez-vous (barrière à 2 partis, timeout 2 s) : s'il réussit, deux
        fils étaient dans la section critique simultanément. Avant lot 9 les
        deux fils, relâchés ensemble par une barrière de départ, s'y
        retrouvent à coup sûr (rouge déterministe) ; avec _VERROU_ETAT le
        premier attend seul jusqu'au timeout (barrière cassée) et le second
        trouve la barrière déjà cassée — vert, sans falsifier l'ordonnancement.
        """
        open_reel = open  # builtin capturé avant injection
        rendez_vous = self._threading.Barrier(2)
        depart = self._threading.Barrier(2)
        entrelacements = []

        def open_espion(*args, **kwargs):
            try:
                rendez_vous.wait(timeout=2.0)
                entrelacements.append(self._threading.current_thread().name)
            except self._threading.BrokenBarrierError:
                pass  # seul dans la section critique : sérialisation effective
            return open_reel(*args, **kwargs)

        def ecrire(file):
            depart.wait(timeout=5)
            self.N.ecrire_etat(file)

        fichiers = [self.file_avec_charge("A"), self.file_avec_charge("B")]
        with self._mock.patch.object(self.N, "open", open_espion, create=True):
            fils = [self._threading.Thread(target=ecrire, args=(f,), name=f"ecrivain-{i}")
                    for i, f in enumerate(fichiers)]
            for f in fils:
                f.start()
            for f in fils:
                f.join(timeout=15)

        self.assertFalse(any(f.is_alive() for f in fils), "les fils écrivains doivent terminer")
        self.assertEqual(entrelacements, [],
                         "deux fils sont entrés dans la section critique en même temps "
                         "(écriture .tmp + os.replace non sérialisées)")

    def test_etat_toujours_json_valide_et_sans_tmp_residuel(self):
        """Boîte noire : ETAT relu en boucle par un fil lecteur pendant que
        plusieurs fils écrivent des payloads volumineux et distincts (titres
        différents, progression qui varie) — de quoi élargir la fenêtre
d'entrelacement. Exigence : ETAT toujours du JSON valide, aucun .tmp résiduel.

        Sur le code d'avant lot 9, ce test est rouge de manière non
        déterministe (cela dépend de l'ordonnancement des fils) : il ne
        constitue pas à lui seul une preuve, cf. le test blanc-boîte.
        """
        import json

        NB_ECRIVAINS = 4
        ITERATIONS = 25
        fichiers = [self.file_avec_charge(chr(ord("A") + i)) for i in range(NB_ECRIVAINS)]
        self.N.ecrire_etat(fichiers[0])  # ETAT initial valide pour le lecteur

        # Barrière de départ : 4 écrivains + 1 lecteur + le fil principal.
        depart = self._threading.Barrier(NB_ECRIVAINS + 2)
        stop = self._threading.Event()
        invalides = []
        lectures = []

        def ecrire(file):
            t = file.taches[0]
            depart.wait(timeout=10)
            for k in range(ITERATIONS):
                t.dernier["fait"] = k + 1  # payload différent à chaque écriture
                self.N.ecrire_etat(file)

        def lire():
            depart.wait(timeout=10)
            while not stop.is_set():
                try:
                    with open(self.N.ETAT, encoding="utf-8") as f:
                        json.load(f)
                    lectures.append(1)
                except FileNotFoundError:
                    pass  # ETAT pas encore publié
                except ValueError as e:
                    invalides.append(str(e))

        fils = [self._threading.Thread(target=ecrire, args=(f,), name=f"ecrivain-{i}")
                for i, f in enumerate(fichiers)]
        lecteur = self._threading.Thread(target=lire, name="lecteur")
        for f in fils:
            f.start()
        lecteur.start()
        depart.wait(timeout=10)
        for f in fils:
            f.join(timeout=60)
        stop.set()
        lecteur.join(timeout=10)

        self.assertFalse(any(f.is_alive() for f in fils), "les fils écrivains doivent terminer")
        self.assertFalse(lecteur.is_alive(), "le fil lecteur doit terminer")
        self.assertTrue(lectures, "le lecteur doit avoir relu ETAT au moins une fois")
        self.assertEqual(invalides, [],
                         "ETAT a été relu avec un JSON invalide pendant les écritures concurrentes")
        with open(self.N.ETAT, encoding="utf-8") as f:
            json.load(f)  # l'état final doit être du JSON valide
        self.assertFalse(os.path.exists(self.N.ETAT + ".tmp"), "aucun .tmp résiduel")

    def test_oserror_toujours_avalee(self):
        """Lot 9 : le verrou ne change pas la gestion d'erreur — les OSError
        restent avalées (une erreur d'écriture ne doit jamais interrompre la
        file ou l'interface)."""
        chemin_bloquant = os.path.join(self._tmp.name, "fichier")
        with open(chemin_bloquant, "w", encoding="utf-8") as f:
            f.write("x")
        # « fichier » est un fichier, pas un dossier : makedirs échoue en OSError.
        with self._mock.patch.object(self.N, "ETAT", os.path.join(chemin_bloquant, "etat.json")):
            self.N.ecrire_etat(self.N.File())  # ne doit pas lever


class TestEnregistrerConfigConcurrence(unittest.TestCase):
    """Durcissement — enregistrer_config() écrit config.json sous _VERROU_ETAT
    (même verrou feuille que ecrire_etat, lot 9) : deux fils ne doivent jamais
    être dans la section critique (open du .tmp → os.replace) en même temps.

    CONFIG et CONFIG_DIR sont redirigés vers un répertoire temporaire : rien
    n'est écrit sur le vrai système. Deux tests complémentaires (même démarche
    que TestEcritureEtatConcurrence, lot 9) :

    - test_section_critique_jamais_partagee_entre_fils : blanc-boîte
      déterministe. Un « open » espion injecté dans le namespace de cs_noyau
      fait un rendez-vous entre fils à l'entrée de la section critique (open
      du .tmp). Sur le code SANS verrou, les deux fils, relâchés ensemble par
      une barrière de départ, s'y retrouvent concurremment à coup sûr (rouge
      déterministe) ; avec _VERROU_ETAT, chacun y entre seul (vert).
    - test_config_relu_toujours_json_valide_sans_melange : boîte noire dont
      la corruption sur code vulnérable est REPRODUCTIBLE dans la quasi-totalité
      des runs (pas garantie à 100 % — la preuve rouge DÉTERMINISTE est portée
      par le test blanc-boîte). Barrière APRÈS l'ouverture réelle (les deux
      fils ont ouvert le MÊME .tmp avant toute écriture — revue à froid : une
      barrière avant open_reel laissait des passes vacuous) + enveloppe de
      fichier retardant la première écriture du fil B jusqu'à la clôture du
      fil A : le contenu court de B recouvre alors le préfixe du contenu long
      de A. Sur le code sans verrou, config.json relue est un MÉLANGE des deux
      contenus (JSON invalide) et l'un des deux os.replace échoue (le .tmp a
      été déplacé par l'autre fil) ; après correction, la relecture est un
      JSON valide égal à l'un des contenus écrits, sans erreur ni .tmp résiduel.
    """

    def setUp(self):
        import threading
        from unittest import mock

        import cs_noyau

        self.N = cs_noyau
        self._threading = threading
        self._mock = mock
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        for nom, valeur in (("CONFIG", os.path.join(self._tmp.name, "config.json")),
                            ("CONFIG_DIR", self._tmp.name)):
            p = mock.patch.object(cs_noyau, nom, valeur)
            p.start()
            self.addCleanup(p.stop)

    def test_section_critique_jamais_partagee_entre_fils(self):
        """Blanc-boîte déterministe : deux fils ne doivent jamais se trouver
        dans la section critique (open du .tmp → os.replace) en même temps.

        Même mechanism que le test homonyme du lot 9 : l'open espion fait un
        rendez-vous (barrière à 2 partis, timeout 2 s) ; s'il réussit, deux
        fils étaient dans la section critique simultanément. Sans verrou les
        deux fils s'y retrouvent à coup sûr (rouge déterministe) ; avec
        _VERROU_ETAT le premier attend seul jusqu'au timeout (barrière cassée)
        et le second trouve la barrière déjà cassée — vert.
        """
        open_reel = open  # builtin capturé avant injection
        rendez_vous = self._threading.Barrier(2)
        depart = self._threading.Barrier(2)
        entrelacements = []

        def open_espion(*args, **kwargs):
            try:
                rendez_vous.wait(timeout=2.0)
                entrelacements.append(self._threading.current_thread().name)
            except self._threading.BrokenBarrierError:
                pass  # seul dans la section critique : sérialisation effective
            return open_reel(*args, **kwargs)

        def ecrire(cfg):
            depart.wait(timeout=5)
            try:
                self.N.enregistrer_config(cfg)
            except OSError:
                # Sans verrou, les deux os.replace se disputent le même .tmp :
                # le second échoue (FileNotFoundError) — symptôme attendu du
                # rouge, pas un bruit de fond à faire échouer le test ici.
                pass

        with self._mock.patch.object(self.N, "open", open_espion, create=True):
            fils = [self._threading.Thread(target=ecrire, args=({"marqueur": m},),
                                           name=f"ecrivain-{m}")
                    for m in ("A", "B")]
            for f in fils:
                f.start()
            for f in fils:
                f.join(timeout=15)

        self.assertFalse(any(f.is_alive() for f in fils), "les fils écrivains doivent terminer")
        self.assertEqual(entrelacements, [],
                         "deux fils sont entrés dans la section critique en même temps "
                         "(écriture .tmp + os.replace non sérialisées)")

    def test_config_relu_toujours_json_valide_sans_melange(self):
        """Boîte noire : config.json relue doit toujours être un JSON valide
        égal à l'un des contenus écrits.

        Sur le code sans verrou, la corruption est REPRODUCTIBLE dans la
        quasi-totalité des runs (elle n'est pas garantie à 100 % : seul un fil
        retardé de plus de 2 s entre la barrière de départ et l'ouverture
        laisse à l'autre le temps de terminer seul — aléa résiduel négligeable).
        L'entrelacement est forcé par construction : barrière APRÈS l'ouverture
        réelle (les deux fils ont ouvert le même .tmp avant toute écriture) +
        enveloppe retardant la 1re écriture de B jusqu'à la clôture de A → le
        contenu court de B recouvre le préfixe du contenu long de A, et
        config.json relue est un mélange illisible. La preuve rouge
        DÉTERMINISTE est portée par le test blanc-boîte ci-dessus ; celui-ci
        montre la corruption concrète (JSON mélangé) qui en résulte.
        """
        contenu_a = {"marqueur": "A", "remplissage": "A" * 3000}
        contenu_b = {"marqueur": "B"}
        open_reel = open
        rendez_vous = self._threading.Barrier(2)
        depart = self._threading.Barrier(2)
        a_ouvert = self._threading.Event()
        a_ferme = self._threading.Event()
        exceptions = []

        class FileEspion:
            """Enveloppe de fichier : retarde la 1re écriture du fil B
            jusqu'à la clôture du fil A (close = flush), qui libère l'événement."""

            def __init__(self, reel, est_b):
                self._reel = reel
                self._est_b = est_b
                self._premiere = True

            def __enter__(self):
                return self

            def __exit__(self, *exc):
                self.close()
                return False

            def write(self, s):
                if self._est_b and self._premiere:
                    self._premiere = False
                    if a_ouvert.is_set():
                        # A a ouvert : sans verrou, A écrit son contenu long
                        # puis clôture — on attend cette clôture pour recouvrir
                        # son préfixe (corruption reproductible). Avec le verrou,
                        # si B tient le verrou en premier, A n'a pas encore
                        # ouvert (bloqué sur le verrou) : ne pas attendre.
                        a_ferme.wait(timeout=5)
                return self._reel.write(s)

            def close(self):
                self._reel.close()
                if not self._est_b:
                    a_ferme.set()

        def open_espion(*args, **kwargs):
            # Barrière APRÈS l'ouverture réelle : sans verrou, les deux fils
            # ont réellement ouvert le MÊME .tmp (double troncature, deux
            # descripteurs à offset 0) AVANT que l'un ait écrit. Revue à
            # froid : une barrière AVANT open_reel ne synchronisait que
            # l'arrivée au espion — le fil A pouvait terminer tout son cycle
            # open→write→close→replace pendant que B se réveillait, puis B
            # ouvrait un .tmp neuf et écrivait proprement (passe vacuous sur
            # code vulnérable, ~15-20 % des runs observés). Avec _VERROU_ETAT,
            # le premier attend seul jusqu'au timeout et le second trouve la
            # barrière cassée.
            est_b = self._threading.current_thread().name == "ecrivain-B"
            if not est_b:
                a_ouvert.set()  # A annonce son arrivée AVANT la barrière
            reel = open_reel(*args, **kwargs)
            try:
                rendez_vous.wait(timeout=2.0)
            except self._threading.BrokenBarrierError:
                pass
            return FileEspion(reel, est_b)

        def ecrire(cfg):
            depart.wait(timeout=5)
            try:
                self.N.enregistrer_config(cfg)
            except OSError as e:
                exceptions.append(f"{self._threading.current_thread().name} : {e!r}")

        with self._mock.patch.object(self.N, "open", open_espion, create=True):
            fils = [
                self._threading.Thread(target=ecrire, args=(contenu_a,), name="ecrivain-A"),
                self._threading.Thread(target=ecrire, args=(contenu_b,), name="ecrivain-B"),
            ]
            for f in fils:
                f.start()
            for f in fils:
                f.join(timeout=15)

        self.assertFalse(any(f.is_alive() for f in fils), "les fils écrivains doivent terminer")
        with open(self.N.CONFIG, encoding="utf-8") as f:
            try:
                relu = json.load(f)
            except ValueError as e:
                self.fail("config.json relue = JSON invalide (mélange de deux "
                          f"écritures concurrentes) : {e}")
        self.assertIn(relu, (contenu_a, contenu_b),
                      "config.json relue ne correspond à aucun des contenus écrits")
        self.assertEqual(exceptions, [],
                         "aucune erreur d'écriture ne doit survenir (course au os.replace)")
        self.assertFalse(os.path.exists(self.N.CONFIG + ".tmp"), "aucun .tmp résiduel")


class TestFormatsLignes(unittest.TestCase):
    """Lot 2.5 — tache_recopier_echecs et tache_reverifier écrivent du JSON Lines.

    DONNEES est redirigé vers un répertoire temporaire : rien n'est écrit sur
    le vrai système. Les fichiers produits sont relus ligne par ligne avec
    json.loads, comme le fait le moteur Rust (--liste / --attendu).
    """

    def setUp(self):
        from unittest import mock

        import cs_noyau

        self.N = cs_noyau
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        p = mock.patch.object(cs_noyau, "DONNEES", self._tmp.name)
        p.start()
        self.addCleanup(p.stop)

    def ecrire_fichier(self, nom, contenu=b"x\n"):
        chemin = os.path.join(self._tmp.name, nom)
        os.makedirs(os.path.dirname(chemin), exist_ok=True)
        with open(chemin, "wb") as f:
            f.write(contenu)
        return chemin

    def lire_jsonl(self, chemin):
        with open(chemin, encoding="utf-8") as f:
            brut = f.read()
        return brut, [json.loads(l) for l in brut.splitlines() if l.strip()]

    def test_recopier_echecs_ecrit_du_json_lines(self):
        """Une ligne = un objet {"src": ..., "dst": ...}, échappements JSON.

        Le chemin contient tabulation, saut de ligne, guillemet et accents :
        ils doivent être échappés (\\t, \\n, \\") et les accents rester en
        clair (ensure_ascii=False).
        """
        src = self.ecrire_fichier('src/étrange\t"fichier"\n.txt')
        dst = os.path.join(self._tmp.name, "dest", "copie\tde\nfichier.txt")
        hist = {
            "type": "copie",
            "dest": os.path.join(self._tmp.name, "dest"),
            "fichiers": [
                {"etat": "echec_copie", "src": src, "dst": dst},
                {"etat": "verifie", "src": src, "dst": dst},  # ignoré
            ],
        }

        tache = self.N.tache_recopier_echecs(hist)

        self.assertIsNotNone(tache)
        self.assertEqual(tache.mode, "copier")
        self.assertEqual(tache.options["conflit"], "ecraser")
        brut, lignes = self.lire_jsonl(tache.liste)
        self.assertEqual(lignes, [{"src": src, "dst": dst}])
        self.assertIn("étrange", brut, "les accents doivent rester en clair")
        self.assertIn("\\t", brut, "la tabulation doit être échappée")
        self.assertIn("\\n", brut, "le saut de ligne doit être échappé")
        self.assertNotIn("\t", brut, "aucune tabulation brute dans le fichier")

    def test_reverifier_ecrit_du_json_lines(self):
        """Une ligne = un objet {"algo": ..., "hash": ..., "chemin": ...}."""
        dst = self.ecrire_fichier("dest/copie	de	fichier.txt")
        hist = {
            "type": "copie",
            "dest": os.path.join(self._tmp.name, "dest"),
            "algo": "b2",
            "fichiers": [
                {"etat": "verifie", "h_src": "abc123", "dst": dst},
                {"etat": "echec_copie", "h_src": "def456", "dst": dst},  # ignoré
                {"etat": "corrige", "h_src": None, "dst": dst},  # ignoré (pas de h_src)
            ],
        }

        tache = self.N.tache_reverifier(hist)

        self.assertIsNotNone(tache)
        self.assertEqual(tache.mode, "verifier")
        brut, lignes = self.lire_jsonl(tache.attendu)
        self.assertEqual(lignes, [{"algo": "b2", "hash": "abc123", "chemin": dst}])
        self.assertNotIn("\t", brut, "aucune tabulation brute dans le fichier")

    def test_sans_echec_ni_copie_rien_n_est_ecrit(self):
        """Cas limite : aucune paire applicable -> None, aucun fichier créé."""
        hist = {"type": "copie", "dest": self._tmp.name, "algo": "b2", "fichiers": []}
        self.assertIsNone(self.N.tache_recopier_echecs(hist))
        self.assertIsNone(self.N.tache_reverifier(hist))
        self.assertEqual(os.listdir(self._tmp.name), [])


class TestAttenteVerrou(unittest.TestCase):
    """Lot 4 — Tache transporte l'attente de verrou interprocessus.

    Le moteur émet « attente_verrou » (début de l'attente puis périodiquement)
    et « verrou_pris » ; la tâche mémorise l'événement pour l'affichage sobre
    de cs_app.py, et l'oublie à la prise du verrou comme à la fin.
    """

    def setUp(self):
        import cs_noyau

        self.N = cs_noyau

    def tache(self):
        return self.N.Tache("copier", ["/src/a"], "/dst")

    def test_attente_verrou_puis_verrou_pris(self):
        t = self.tache()
        self.assertIsNone(t.attente_verrou)
        t._evenement({"t": "attente_verrou", "chemin": "/dst", "debut": 1700000000})
        self.assertEqual(t.attente_verrou["chemin"], "/dst")
        self.assertEqual(t.attente_verrou["debut"], 1700000000)
        # Une réémission périodique remplace l'événement précédent.
        t._evenement({"t": "attente_verrou", "chemin": "/dst", "debut": 1700000000})
        t._evenement({"t": "verrou_pris", "chemin": "/dst"})
        self.assertIsNone(t.attente_verrou)

    def test_fin_efface_l_attente(self):
        t = self.tache()
        t._evenement({"t": "attente_verrou", "chemin": "/dst", "debut": 1700000000})
        t._evenement({"t": "fin", "resultat": "ok"})
        self.assertIsNone(t.attente_verrou)
        self.assertEqual(t.etat, "fini")

    def test_erreur_efface_l_attente(self):
        t = self.tache()
        t._evenement({"t": "attente_verrou", "chemin": "/dst", "debut": 1700000000})
        t._evenement({"t": "erreur", "message": "stop"})
        self.assertIsNone(t.attente_verrou)
        self.assertEqual(t.etat, "erreur")

    def test_annulation_pendant_l_attente(self):
        """Le moteur sort en code 2 : l'événement fin « annule » efface l'attente."""
        t = self.tache()
        t._evenement({"t": "attente_verrou", "chemin": "/dst", "debut": 1700000000})
        t._evenement({"t": "fin", "resultat": "annule"})
        self.assertIsNone(t.attente_verrou)
        self.assertEqual(t.etat, "annule")


class TestEtatsEchec(unittest.TestCase):
    """Lot 7 — « modifie » et « sans_empreinte » comptés comme des erreurs.

    ETATS_ECHEC pilote le surlignage (liste des fichiers en cours et
    historique, cs_app.py) et le filtre « Seulement les problèmes » de
    FenetreHistorique : les deux états rejoignent l'ensemble, cohérent avec
    le lot 2.2 qui les fait échouer la vérification. Les libellés restent
    distingués (ETATS_FICHIER).
    """

    def setUp(self):
        import cs_noyau

        self.N = cs_noyau

    def test_modifie_et_sans_empreinte_comptent_comme_des_erreurs(self):
        for etat in ("modifie", "sans_empreinte"):
            self.assertIn(etat, self.N.ETATS_ECHEC)

    def test_les_etats_d_echec_existants_sont_conserves(self):
        for etat in ("echec_copie", "echec_verif", "echec_nettoyage", "corrompu", "illisible"):
            self.assertIn(etat, self.N.ETATS_ECHEC)

    def test_les_etats_nominaux_ne_sont_pas_des_erreurs(self):
        for etat in ("prevu", "copie", "verifie", "corrige", "deplace_direct", "garde"):
            self.assertNotIn(etat, self.N.ETATS_ECHEC)

    def test_chaque_etat_d_echec_a_un_libelle(self):
        """Le surlignage affiche ETATS_FICHIER[etat] : aucun état sans libellé."""
        for etat in self.N.ETATS_ECHEC:
            self.assertIn(etat, self.N.ETATS_FICHIER)

    def test_les_libelles_restent_distingués(self):
        libelles = {self.N.ETATS_FICHIER[e] for e in ("modifie", "sans_empreinte", "corrompu")}
        self.assertEqual(len(libelles), 3)

    def test_evenement_fichier_modifie_rejoint_les_echecs_de_la_tache(self):
        """Effet de bord assumé dans le noyau : Tache._evenement range tout
        état de ETATS_ECHEC dans t.echecs (liste non relue par l'UI aujourd'hui,
        mais cohérence de comptage)."""
        t = self.N.Tache("verifier", [])
        for etat in ("modifie", "sans_empreinte"):
            t._evenement({"t": "fichier", "f": {"dst": f"/d/{etat}", "etat": etat}})
        self.assertEqual({x["etat"] for x in t.echecs}, {"modifie", "sans_empreinte"})


class TestBackupsOrphelins(unittest.TestCase):
    """Lot 10 — sauvegardes orphelines `.mimicopy-backup-*` (v2, revue 10).

    Côté Python : la fonction de décision pure `actions_backups` (quelles
    actions l'interface propose, avec les compteurs EXHAUSTIFS du moteur pour
    les libellés — revue 10, F) et le transport de la question « backups »
    dans Tache (mécanisme question/repondre existant, réutilisé tel quel).

    Sémantique des entrées (moteur v2) : « absente » = destination absente
    (restaurable) ; « supprimable » = destination présente en fichier
    régulier (seule supprimable — revue 10, A) ; toute autre entrée
    (destination dossier/lien, état inconnu) est PROTÉGÉE, dans aucune liste.
    """

    def setUp(self):
        import cs_noyau

        self.N = cs_noyau

    def question(self, entrees, **compteurs):
        q = {"t": "question", "q": "backups", "liste": entrees}
        q.update(compteurs)
        if "n" not in q:
            q["n"] = len(entrees)
        return q

    def entree(self, destination, absente=None, supprimable=None):
        e = {"backup": f".{destination}.mimicopy-backup-1-2-3", "destination": destination}
        if absente is not None:
            e["absente"] = absente
        if supprimable is not None:
            e["supprimable"] = supprimable
        return e

    # -- fonction de décision pure ------------------------------------------

    def test_liste_mixte_separe_restaurables_et_supprimables(self):
        q = self.question([
            self.entree("a", absente=True, supprimable=False),
            self.entree("b", absente=False, supprimable=True),
        ])
        actions = self.N.actions_backups(q)
        self.assertEqual([e["destination"] for e in actions["restaurer"]], ["a"])
        self.assertEqual([e["destination"] for e in actions["supprimer"]], ["b"])
        self.assertEqual(actions["total"], 2)
        self.assertEqual(actions["n_restaurer"], 2 - 1)  # repli : len(liste)
        self.assertEqual(actions["n_supprimer"], 1)
        self.assertEqual(actions["n_protegees"], 0)

    def test_toutes_absentes_aucune_suppression_proposee(self):
        q = self.question([self.entree("a", absente=True, supprimable=False)])
        actions = self.N.actions_backups(q)
        self.assertEqual(len(actions["restaurer"]), 1)
        self.assertEqual(actions["supprimer"], [])
        self.assertEqual(actions["n_supprimer"], 0)

    def test_toutes_supprimables_aucune_restauration_proposee(self):
        q = self.question([self.entree("a", absente=False, supprimable=True)])
        actions = self.N.actions_backups(q)
        self.assertEqual(actions["restaurer"], [])
        self.assertEqual(len(actions["supprimer"]), 1)
        self.assertEqual(actions["n_restaurer"], 0)

    def test_destination_non_fichier_est_protegee(self):
        """Revue 10 (A) : destination dossier/lien → ni restaurable ni
        supprimable, comptée dans « protégées »."""
        q = self.question([
            self.entree("dos", absente=False, supprimable=False),
            self.entree("lien", absente=False, supprimable=False),
        ], n=2, n_absentes=0, n_presentes=0)
        actions = self.N.actions_backups(q)
        self.assertEqual(actions["restaurer"], [])
        self.assertEqual(actions["supprimer"], [])
        self.assertEqual(actions["n_restaurer"], 0)
        self.assertEqual(actions["n_supprimer"], 0)
        self.assertEqual(actions["n_protegees"], 2)

    def test_entree_sans_etat_exploitable_est_protegee(self):
        """Garde-fou conservé : dans le doute, une entrée n'est dans AUCUNE
        liste d'action."""
        q = self.question([
            self.entree("a"),  # sans « absente » ni « supprimable »
            self.entree("b", absente="oui", supprimable=1),
            "pas un dict",
        ])
        actions = self.N.actions_backups(q)
        self.assertEqual(actions["restaurer"], [])
        self.assertEqual(actions["supprimer"], [])

    def test_question_sans_liste_ne_leve_pas(self):
        actions = self.N.actions_backups({"t": "question", "q": "backups"})
        self.assertEqual(actions["restaurer"], [])
        self.assertEqual(actions["supprimer"], [])
        self.assertEqual(actions["total"], 0)
        self.assertEqual(actions["n_restaurer"], 0)
        self.assertEqual(actions["n_supprimer"], 0)

    def test_compteurs_exhaustifs_utilises_meme_si_liste_tronquee(self):
        """Revue 10 (F) : 150 backups, liste tronquée — les libellés des
        boutons utilisent les compteurs exhaustifs n_absentes/n_presentes."""
        q = self.question([
            self.entree("a", absente=True, supprimable=False),
            self.entree("b", absente=False, supprimable=True),
        ], n=150, n_absentes=120, n_presentes=30)
        actions = self.N.actions_backups(q)
        self.assertEqual(actions["total"], 150)
        self.assertEqual(actions["n_restaurer"], 120)
        self.assertEqual(actions["n_supprimer"], 30)
        self.assertEqual(actions["n_protegees"], 0)
        self.assertEqual(len(actions["restaurer"]), 1)  # liste tronquée
        self.assertEqual(len(actions["supprimer"]), 1)

    def test_compteurs_exhaustifs_avec_protegees(self):
        q = self.question([
            self.entree("a", absente=True, supprimable=False),
        ], n=10, n_absentes=4, n_presentes=3)
        actions = self.N.actions_backups(q)
        self.assertEqual(actions["n_protegees"], 3)

    def test_compteur_incoherent_retombe_sur_la_liste(self):
        """Compteur inférieur au nombre d'entrées correspondantes de la
        liste (ou booléen, ou négatif) : incohérent → repli sur la liste."""
        q = self.question([
            self.entree("a", absente=True, supprimable=False),
            self.entree("b", absente=True, supprimable=False),
        ], n_absentes=1)  # < 2 restaurables dans la liste : incohérent
        actions = self.N.actions_backups(q)
        self.assertEqual(actions["n_restaurer"], 2)
        q2 = self.question([self.entree("a", absente=True, supprimable=False)],
                           n_absentes=True)  # booléen : invalide
        self.assertEqual(self.N.actions_backups(q2)["n_restaurer"], 1)
        q3 = self.question([self.entree("a", absente=False, supprimable=True)],
                           n_presentes=-5)  # négatif : invalide
        self.assertEqual(self.N.actions_backups(q3)["n_supprimer"], 1)

    def test_total_incoherent_retombe_sur_la_liste(self):
        q = self.question([self.entree("a", absente=True, supprimable=False)], n=True)
        actions = self.N.actions_backups(q)
        self.assertEqual(actions["total"], 1)

    # -- transport question / repondre dans Tache ----------------------------

    def test_la_question_backups_est_transportee(self):
        t = self.N.Tache("copier", ["/src/a"], "/dst")
        self.assertIsNone(t.question)
        q = self.question([self.entree("a", absente=True, supprimable=False)])
        t._evenement(q)
        self.assertIs(t.question, q)

    def test_repondre_envoie_la_ligne_backups_au_moteur(self):
        import io

        class ProcFactice:
            def __init__(self):
                self.stdin = io.StringIO()

            def poll(self):
                return None

        t = self.N.Tache("copier", ["/src/a"], "/dst")
        t.proc = ProcFactice()
        t._evenement(self.question([]))
        t.repondre("backups", "restaurer")
        self.assertIsNone(t.question)
        self.assertEqual(t.proc.stdin.getvalue(), "backups restaurer\n")

    def test_repondre_supprimer_et_ignorer(self):
        import io

        class ProcFactice:
            def __init__(self):
                self.stdin = io.StringIO()

            def poll(self):
                return None

        for reponse in ("supprimer", "ignorer"):
            t = self.N.Tache("copier", ["/src/a"], "/dst")
            t.proc = ProcFactice()
            t.repondre("backups", reponse)
            self.assertEqual(t.proc.stdin.getvalue(), f"backups {reponse}\n")

    # -- libellés de la confirmation de suppression (revue 10b, M4) -----------

    def test_libelles_confirmation_suppression_contiennent_le_compte_exhaustif(self):
        """M4 : les libellés du dialogue de confirmation sont calculés en
        fonction pure à partir du compte EXHAUSTIF (pas la liste tronquée)."""
        for n in (1, 28, 150):
            libelles = self.N.libelles_confirmation_suppression(n)
            self.assertIn(str(n), libelles["titre"])
            self.assertIn(str(n), libelles["bouton_confirmer"])
            self.assertEqual(libelles["bouton_annuler"], "Annuler")

    def test_libelles_confirmation_suppression_forme_exacte(self):
        for n, titre, bouton in (
            (1, "Supprimer définitivement 1 sauvegarde ?", "Supprimer 1 sauvegarde"),
            (2, "Supprimer définitivement 2 sauvegardes ?", "Supprimer 2 sauvegardes"),
            (28, "Supprimer définitivement 28 sauvegardes ?", "Supprimer 28 sauvegardes"),
        ):
            libelles = self.N.libelles_confirmation_suppression(n)
            self.assertEqual(libelles["titre"], titre)
            self.assertEqual(libelles["bouton_confirmer"], bouton)
            self.assertEqual(libelles["bouton_annuler"], "Annuler")

    def test_aucun_libelle_avec_motif_parenthetique(self):
        """Défaut UI 3 : plus de « sauvegarde(s) » / « original(aux) » dans
        les libellés calculés, quel que soit le compte."""
        for n in (0, 1, 2, 28):
            for texte in self.N.libelles_confirmation_suppression(n).values():
                self.assertNotIn("(s)", texte)
                self.assertNotIn("(aux)", texte)
            q = self.question([self.entree("a", absente=True, supprimable=False),
                               self.entree("b", absente=False, supprimable=True),
                               self.entree("c")], n=n, n_absentes=n, n_presentes=n)
            for texte in self.N.libelles_backups(self.N.actions_backups(q)).values():
                self.assertNotIn("(s)", texte)
                self.assertNotIn("(aux)", texte)

    # -- accords en nombre (défaut UI 3) --------------------------------------

    def test_pluriel_compte(self):
        """« 1 sauvegarde » / « N sauvegardes » (0 → singulier, usage français)."""
        self.assertEqual(self.N.pluriel(0, "sauvegarde"), "0 sauvegarde")
        self.assertEqual(self.N.pluriel(1, "sauvegarde"), "1 sauvegarde")
        self.assertEqual(self.N.pluriel(2, "sauvegarde"), "2 sauvegardes")
        self.assertEqual(self.N.pluriel(28, "sauvegarde"), "28 sauvegardes")
        self.assertEqual(self.N.pluriel(1, "original absent", "originaux absents"),
                         "1 original absent")
        self.assertEqual(self.N.pluriel(2, "original absent", "originaux absents"),
                         "2 originaux absents")
        self.assertEqual(self.N.pluriel(3, "autre"), "3 autres")

    def test_accord_sans_compte(self):
        """Accord d'un adjectif/verbe : singulier pour 0 ou 1, pluriel sinon."""
        self.assertEqual(self.N.accord(0, "trouvée", "trouvées"), "trouvée")
        self.assertEqual(self.N.accord(1, "trouvée", "trouvées"), "trouvée")
        self.assertEqual(self.N.accord(2, "trouvée", "trouvées"), "trouvées")
        self.assertEqual(self.N.accord(1, "ne sera touchée", "ne seront touchées"),
                         "ne sera touchée")
        self.assertEqual(self.N.accord(5, "ne sera touchée", "ne seront touchées"),
                         "ne seront touchées")

    def test_libelles_backups_singulier(self):
        q = self.question([self.entree("a", absente=True, supprimable=False)])
        libelles = self.N.libelles_backups(self.N.actions_backups(q))
        self.assertEqual(libelles["titre"],
                         "1 sauvegarde orpheline .mimicopy-backup-* trouvée dans la destination.")
        self.assertIn("installe 1 sauvegarde vers sa destination", libelles["restaurer"])
        self.assertEqual(libelles["bouton_restaurer"], "Restaurer 1 original absent")
        self.assertNotIn("supprimer", libelles)
        self.assertNotIn("bouton_supprimer", libelles)
        self.assertNotIn("protegees", libelles)

    def test_libelles_backups_supprimable_seul(self):
        q = self.question([self.entree("a", absente=False, supprimable=True)])
        libelles = self.N.libelles_backups(self.N.actions_backups(q))
        self.assertIn("ne supprime que 1 sauvegarde dont la destination existe",
                      libelles["supprimer"])
        self.assertEqual(libelles["bouton_supprimer"], "Supprimer 1 sauvegarde…")
        self.assertNotIn("restaurer", libelles)
        self.assertNotIn("protegees", libelles)

    def test_libelles_backups_pluriel_et_protegee(self):
        q = self.question([
            self.entree("a", absente=True, supprimable=False),
            self.entree("b", absente=False, supprimable=True),
            self.entree("c"),  # état inconnu → protégée
        ], n=28, n_absentes=2, n_presentes=25)
        libelles = self.N.libelles_backups(self.N.actions_backups(q))
        self.assertEqual(libelles["titre"],
                         "28 sauvegardes orphelines .mimicopy-backup-* trouvées dans la destination.")
        self.assertIn("installe 2 sauvegardes vers sa destination", libelles["restaurer"])
        self.assertEqual(libelles["bouton_restaurer"], "Restaurer 2 originaux absents")
        self.assertIn("ne supprime que 25 sauvegardes dont la destination existe",
                      libelles["supprimer"])
        self.assertEqual(libelles["bouton_supprimer"], "Supprimer 25 sauvegardes…")
        self.assertEqual(libelles["protegees"],
                         "1 sauvegarde protégée (destination non fichier) "
                         "ne sera touchée par aucune action.")

    def test_libelles_backups_protegees_pluriel(self):
        q = self.question([self.entree("a"), self.entree("b")], n=2)
        libelles = self.N.libelles_backups(self.N.actions_backups(q))
        self.assertEqual(libelles["protegees"],
                         "2 sauvegardes protégées (destination non fichier) "
                         "ne seront touchées par aucune action.")
        self.assertNotIn("restaurer", libelles)
        self.assertNotIn("supprimer", libelles)


class TestSimulationD2(unittest.TestCase):
    """Lot D2 (dry-run, docs/plan-dry-run.md) — côté application Python.

    CA4 : une tâche simulation n'est enregistrée NI dans l'historique (le
    moteur ne l'écrit pas en simulation — lot D1 — et l'application ne lit
    jamais le champ « historique » de l'événement « fin », qui pointe vers
    un fichier inexistant) NI dans l'état persistant (ecrire_etat, lu par
    l'icône de la barre du haut). CA5 : les questions interactives empruntent
    le même chemin qu'en réel (mécanisme question/repondre inchangé,
    dialogues de cs_app.py réutilisés tels quels).

    Tous les tests sont headless : cs_noyau n'importe pas GTK. ETAT est
    redirigé vers un répertoire temporaire (rien sur le vrai système).
    """

    def setUp(self):
        from unittest import mock

        import cs_noyau

        self.N = cs_noyau
        self._mock = mock
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        p = mock.patch.object(cs_noyau, "ETAT", os.path.join(self._tmp.name, "etat.json"))
        p.start()
        self.addCleanup(p.stop)

    def tache(self, mode="copier", options=None, **kw):
        return self.N.Tache(mode, ["/src/a"], "/dst", options or {}, **kw)

    def lire_etat(self):
        with open(self.N.ETAT, encoding="utf-8") as f:
            return json.load(f)

    # -- construction des flags moteur (Tache.arguments) --------------------

    def test_arguments_simulation_ajoute_le_flag(self):
        for mode in ("copier", "deplacer"):
            args = self.tache(mode, {"simulation": True}).arguments(self.N.DEFAUTS)
            self.assertIn("--simulation", args, mode)
            self.assertEqual(args[1], mode)
            # avant le séparateur « -- » qui précède les sources
            self.assertLess(args.index("--simulation"), args.index("--"))

    def test_arguments_simulation_conserve_les_autres_flags(self):
        args = self.tache("copier", {"simulation": True, "miroir": True}).arguments(self.N.DEFAUTS)
        self.assertIn("--simulation", args)
        self.assertIn("--miroir", args)
        self.assertIn("--vers", args)

    def test_arguments_mode_reel_sans_flag_simulation(self):
        """Non-régression : le mode réel ne change pas (aucun flag ajouté)."""
        args = self.tache("copier").arguments(self.N.DEFAUTS)
        self.assertNotIn("--simulation", args)
        for flag in ("--vers", "--conflit", "--algo", "--historique", "--id"):
            self.assertIn(flag, args)

    def test_arguments_verifier_simulation_transmis_au_moteur(self):
        """Défense en profondeur (leçon --limite) : aucune combinaison sans
        objet n'est avalée silencieusement côté application — le flag part
        au moteur, qui refuse « verifier --simulation » (code 64, message
        explicite, lot D1)."""
        t = self.N.Tache("verifier", [], attendu="/tmp/attendu.txt",
                         options={"simulation": True})
        self.assertIn("--simulation", t.arguments(self.N.DEFAUTS))

    def test_propriete_simulation(self):
        self.assertFalse(self.tache("copier").simulation)
        self.assertTrue(self.tache("copier", {"simulation": True}).simulation)
        self.assertFalse(self.tache("copier", {"simulation": False}).simulation)
        # source unique de vérité : l'option reste dans options (comme « miroir »)
        t = self.tache("copier", {"simulation": True})
        self.assertIs(t.options["simulation"], True)

    # -- événements « action » emitted en simulation (moteur D1) -------------

    def test_evenement_action_tolere_compte_et_notifie(self):
        """Avant D2, l'événement « action » tombait en fall-through SANS
        plantage et était déjà notifié aux écouteurs (appel _notifier en fin
        de _evenement) : on verrouille ce comportement + le comptage."""
        t = self.tache("copier", {"simulation": True})
        recus = []
        t.ecouteurs.append(lambda _t, ev: recus.append(ev))
        ev = {"t": "action", "action": "copier", "source": "/src/a",
              "destination": "/dst/a", "empreinte": "abc"}
        t._evenement(ev)
        self.assertEqual(t.actions_compteurs, {"copier": 1})
        self.assertIn(ev, recus, "l'événement action doit rester routé vers les écouteurs")
        self.assertIsNone(t.fin)
        self.assertIsNone(t.question)
        self.assertEqual(t.etat, "attente")

    def test_evenement_action_renommer_distingue_conflit_et_deplacement_direct(self):
        """Note D1 (a) : « renommer » couvre aussi le déplacement direct sur
        le même disque ; le renommage de conflit porte une empreinte, le
        déplacement direct non — c'est ce qui les distingue pour le rendu."""
        t = self.tache("copier", {"simulation": True})
        t._evenement({"t": "action", "action": "renommer", "source": "/s",
                      "destination": "/d", "empreinte": "h"})
        t._evenement({"t": "action", "action": "renommer", "source": "/s2",
                      "destination": "/d2", "empreinte": None})
        self.assertEqual(t.actions_compteurs, {"renommer-conflit": 1, "renommer-direct": 1})

    def test_evenement_action_type_inconnu_ne_plante_pas(self):
        """Un moteur plus récent pourrait émettre de nouveaux types : ils
        sont comptés sous leur propre clé, sans plantage."""
        t = self.tache("copier", {"simulation": True})
        t._evenement({"t": "action", "action": "futur-type", "source": None,
                      "destination": None, "empreinte": None})
        t._evenement({"t": "action"})  # sans champ « action »
        self.assertEqual(t.actions_compteurs, {"futur-type": 1, "inconnu": 1})

    def test_cle_action_simulation(self):
        self.assertEqual(self.N.cle_action_simulation({"action": "copier"}), "copier")
        self.assertEqual(self.N.cle_action_simulation({"action": "supprimer-source"}),
                         "supprimer-source")
        self.assertEqual(self.N.cle_action_simulation({"action": "renommer", "empreinte": "x"}),
                         "renommer-conflit")
        self.assertEqual(self.N.cle_action_simulation({"action": "renommer"}), "renommer-direct")
        self.assertEqual(self.N.cle_action_simulation({"action": 42}), "inconnu")
        self.assertEqual(self.N.cle_action_simulation({}), "inconnu")

    # -- résumé du bilan (fonctions pures) -----------------------------------

    def test_resume_actions_simulation_ordre_et_libelles(self):
        compteurs = {"supprimer-miroir": 2, "copier": 12, "renommer-direct": 1, "futur": 3}
        lignes = self.N.resume_actions_simulation(compteurs)
        # ordre de LIBELLES_ACTIONS_SIMULATION, pas l'ordre du dict
        self.assertEqual(lignes[0], "12 fichier(s) qui auraient été copiés")
        self.assertEqual(lignes[1],
                         "1 élément(s) qui auraient été déplacés instantanément (même disque)")
        self.assertEqual(lignes[2],
                         "2 élément(s) qui auraient été supprimés de la destination (miroir)")
        self.assertIn("futur", lignes[3])
        self.assertEqual(self.N.resume_actions_simulation({}), [])
        self.assertEqual(self.N.resume_actions_simulation({"copier": 0}), [])

    def test_resume_simulation_ne_lit_jamais_le_champ_historique(self):
        """Note D1 : en simulation, le champ « historique » de l'événement
        « fin » indique le chemin que le mode RÉEL écrirait — fichier
        INEXISTANT. Le bilan ne doit ni le lire ni l'afficher."""
        t = self.tache("copier", {"simulation": True})
        t.etat = "fini"
        t.fin = {"t": "fin", "resultat": "ok", "verifies": 3,
                 "historique": os.path.join(self._tmp.name, "inexistant.json"),
                 "remarques": ["une remarque"]}
        t.actions_compteurs = {"copier": 3}
        texte = self.N.resume_simulation(t)
        self.assertNotIn("inexistant", texte)
        self.assertIn("aucun fichier n'a été créé", texte)
        self.assertIn("3 fichier(s) qui auraient été copiés", texte)
        self.assertIn("une remarque", texte)
        self.assertFalse(os.path.exists(t.fin["historique"]))

    def test_resume_simulation_sans_action(self):
        t = self.tache("copier", {"simulation": True})
        t.etat = "fini"
        t.fin = {"t": "fin", "resultat": "ok"}
        self.assertIn("Aucune opération", self.N.resume_simulation(t))

    def test_resume_simulation_annulee(self):
        t = self.tache("deplacer", {"simulation": True})
        t.etat = "annule"
        t.fin = {"t": "fin", "resultat": "annule"}
        self.assertIn("annulée", self.N.resume_simulation(t))

    # -- CA5 : questions posées comme en réel --------------------------------

    def test_question_toujours_possee_en_simulation(self):
        """CA5 côté app : le mécanisme question/repondre est identique en
        simulation — les dialogues existants sont réutilisés tels quels."""
        import io

        class ProcFactice:
            def __init__(self):
                self.stdin = io.StringIO()

            def poll(self):
                return None

        t = self.tache("copier", {"simulation": True})
        t.proc = ProcFactice()
        q = {"t": "question", "q": "conflits", "n": 1, "exemples": []}
        t._evenement(q)
        self.assertIs(t.question, q)
        t.repondre("conflit", "ecraser")
        self.assertIsNone(t.question)
        self.assertEqual(t.proc.stdin.getvalue(), "conflit ecraser\n")

    # -- CA4 : état persistant (ecrire_etat) ---------------------------------

    def test_ecrire_etat_exclut_les_taches_simulation(self):
        """CA4 : ni la tâche en cours ni le compte « en attente » ne
        mentionnent une simulation dans etat.json."""
        file = self.N.File()
        sim = self.tache("copier", {"simulation": True}, titre="Simu")
        sim.etat = "en_cours"
        sim.dernier = {"t": "progres", "fait": 1, "total": 2, "phase": "copie"}
        reel_en_attente = self.tache("copier", titre="Réelle")
        sim_en_attente = self.tache("deplacer", {"simulation": True}, titre="Simu2")
        file.taches.extend([sim, reel_en_attente, sim_en_attente])
        self.N.ecrire_etat(file)
        etat = self.lire_etat()
        self.assertIsNone(etat["en_cours"])
        self.assertEqual(etat["attente"], 1)
        self.assertNotIn("Simu", json.dumps(etat))

    def test_ecrire_etat_mode_reel_inchange(self):
        """Non-régression : une tâche réelle est enregistrée comme avant."""
        file = self.N.File()
        t = self.tache("copier", titre="Copie réelle")
        t.etat = "en_cours"
        t.dernier = {"t": "progres", "fait": 1, "total": 4, "phase": "copie"}
        file.taches.append(t)
        self.N.ecrire_etat(file)
        etat = self.lire_etat()
        self.assertEqual(etat["en_cours"]["titre"], "Copie réelle")
        self.assertEqual(etat["en_cours"]["pct"], 25)
        self.assertEqual(etat["attente"], 0)

    def test_file_complete_ne_laisse_aucune_trace_de_simulation_dans_etat(self):
        """Bout en bout : une tâche simulation exécutée par la file (listener
        « suivi » sur progres/fin, _changement du finally de _travailler) ne
        laisse aucune trace dans etat.json, à aucun instant."""
        import time

        def executer(cfg):
            t._evenement({"t": "progres", "fait": 1, "total": 2, "phase": "copie"})
            t._evenement({"t": "action", "action": "copier", "source": "/src/a",
                          "destination": "/dst/a", "empreinte": None})
            t._evenement({"t": "fin", "resultat": "ok", "historique": "/inexistant.json"})

        t = self.tache("copier", {"simulation": True}, titre="Simu bout en bout")
        t.executer = executer
        file = self.N.File()
        file.ajouter(t)
        limite = time.monotonic() + 5
        while time.monotonic() < limite and (file._fil is not None or t.etat != "fini"):
            time.sleep(0.01)
        self.assertEqual(t.etat, "fini")
        self.assertEqual(t.actions_compteurs, {"copier": 1})
        etat = self.lire_etat()
        self.assertIsNone(etat["en_cours"])
        self.assertEqual(etat["attente"], 0)
        self.assertNotIn("Simu", json.dumps(etat))


class TestDialogueConflitsSimulation(unittest.TestCase):
    """Lot D2 (arbitrage utilisateur, après revue à froid) — en simulation,
    la case « Toujours faire ce choix » du dialogue de conflits ne persiste
    PAS la politique de conflit dans config.json, même cochée.

    Justification (journal de l'arbitrage, docs/plan-dry-run.md) : persister
    une politique choisie pendant un dry-run changerait le comportement des
    futures opérations RÉELLES (ex. « tout remplacer » cochée « toujours »
    en simulation → les prochaines vraies copies écraseraient sans
    redemander). Le choix reste actif pour la réponse envoyée au moteur
    (session en cours) ; hors simulation, comportement strictement inchangé.

    Les scénarios tournent en SOUS-PROCESSUS (tests/harness_dialogue_conflits.py,
    interpréteur neuf) : la découverte unittest importe tous les modules de
    test dans le MÊME processus et tests/test_nautilus.py y installe un faux
    module « gi » dans sys.modules — un import direct de cs_app y échouerait
    (« module 'gi' has no attribute 'require_version' ») et les tests seraient
    silencieusement sautés. Dans l'interpréteur neuf, le vrai GTK 4 est
    importé SANS display (aucun widget instancié : valider est appelée comme
    méthode non liée sur une doublure). Si GTK 4 est absent de la machine,
    les tests sont sautés avec la raison (code de sortie 3 du harnais).
    """

    HARNESS = os.path.join(os.path.dirname(os.path.abspath(__file__)),
                           "harness_dialogue_conflits.py")

    def _scenario(self, simulation, retenir):
        import subprocess

        r = subprocess.run([sys.executable, self.HARNESS,
                            "1" if simulation else "0", "1" if retenir else "0"],
                           capture_output=True, text=True, timeout=60)
        if r.returncode == 3:
            self.skipTest("cs_app non importable (GTK 4 requis, pas de display) : "
                          + (r.stdout.strip() or r.stderr.strip()))
        self.assertEqual(r.returncode, 0, "harnais en échec : " + r.stderr)
        return json.loads(r.stdout)

    def test_simulation_case_cochee_ne_persiste_pas(self):
        """Arbitrage utilisateur : simulation + case cochée → config.json NON
        écrit (espion sur N.enregistrer_config), mais la réponse part quand
        même au moteur (le choix vaut pour la session en cours)."""
        r = self._scenario(simulation=True, retenir=True)
        self.assertFalse(r["enregistrer_config_appele"])
        self.assertTrue(r["repondu"], "valider doit aller au bout")
        self.assertEqual(r["ligne_stdin"], "conflit ecraser\n",
                         "le choix reste actif pour la réponse envoyée au moteur")

    def test_simulation_case_decochee_ne_persiste_pas(self):
        r = self._scenario(simulation=True, retenir=False)
        self.assertFalse(r["enregistrer_config_appele"])

    def test_mode_reel_case_cochee_persiste(self):
        """Non-régression : hors simulation, case cochée → config écrite avec
        la politique choisie."""
        r = self._scenario(simulation=False, retenir=True)
        self.assertTrue(r["enregistrer_config_appele"])
        self.assertEqual(r["cfg_conflit"], "ecraser")
        self.assertEqual(r["cfg_conflit_different"], "renommer")
        self.assertEqual(r["ligne_stdin"], "conflit ecraser\n")

    def test_mode_reel_case_decochee_ne_persiste_pas(self):
        """Non-régression : hors simulation, case décochée → rien écrit."""
        r = self._scenario(simulation=False, retenir=False)
        self.assertFalse(r["enregistrer_config_appele"])


if __name__ == "__main__":
    unittest.main()
