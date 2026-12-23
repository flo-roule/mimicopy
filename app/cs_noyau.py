"""Mimicopy — noyau sans interface graphique.

Réglages, file d'attente séquentielle, pilotage du moteur Rust (événements
JSON sur sa sortie, commandes sur son entrée), historique et formatage.
Ce module n'importe pas GTK : il est testable seul.
"""

import json
import os
import re
import shutil
import subprocess
import sys
import threading
import time
from urllib.parse import unquote, urlparse

NOM = "mimicopy"
DOSSIER_LIB = os.path.dirname(os.path.abspath(__file__))
CONFIG_DIR = os.path.join(os.environ.get("XDG_CONFIG_HOME") or os.path.expanduser("~/.config"), NOM)
CONFIG = os.path.join(CONFIG_DIR, "config.json")
DONNEES = os.path.join(os.environ.get("XDG_DATA_HOME") or os.path.expanduser("~/.local/share"), NOM)
HISTORIQUE = os.path.join(DONNEES, "historique")
ETAT = os.path.join(os.environ.get("XDG_RUNTIME_DIR") or "/tmp", NOM, "etat.json")
LOGO = os.path.join(DOSSIER_LIB, "mimicopy-logo.png")
CHANGELOG = os.path.join(DOSSIER_LIB, "CHANGELOG.md")
LICENCE = os.path.join(DOSSIER_LIB, "LICENSE")
VERSION = "2.3.0"


def migrer():
    """Reprend les réglages et l'historique de la version 2.0 (« copie-securisee »).

    Lot 3.1 : appelée au démarrage de l'application (cs_app.main) et de
    l'icône (cs_icone.main), n'est plus appelée à l'import du module. Auparavant appelée en
    tête de module, elle renommait le vrai ~/.config/copie-securisee (et
    ~/.local/share/copie-securisee) dès qu'un processus importait cs_noyau —
    y compris les tests (effet de bord signalé par deux revues). L'installateur
    (installer.sh, retirer_anciennes) effectue déjà cette reprise à
    l'installation ; cet appel est un filet de sécurité pour les mises à jour
    sans réinstallation.
    """
    for nouveau in (CONFIG_DIR, DONNEES):
        ancien = os.path.join(os.path.dirname(nouveau), "copie-securisee")
        if os.path.isdir(ancien) and not os.path.exists(nouveau):
            try:
                os.rename(ancien, nouveau)
            except OSError:
                pass

DEFAUTS = {
    "algo": "b2",
    "conflit": "demander",
    "conflit_different": "renommer",
    "essais": 2,
    "strict": False,
    "fichier_empreintes": False,
    "fils": 0,
    "limite": 0,
    "attente_reseau": 600,
    "exclusions": ["Thumbs.db", "desktop.ini", ".DS_Store", ".Trash-*", ".directory"],
    "favoris": [],
    "notifications": True,
    "fermer_si_succes": True,
    "menu_coller": True,
    "menu_verifier": True,
    "icone_au_demarrage": True,
    "historique_jours": 365,
}

# Référentiel de validation (lot 2.3) : les bornes sont celles de FenetrePreferences
# dans cs_app.py, sauf la borne haute de limite = max u64 (parse::<u64>() du moteur
# Rust, qui retombe sur 0 = illimité au-delà). attente_reseau est stocké en secondes
# (0-240 min dans les préférences).
BORNES = {
    "essais": (0, 10),
    "fils": (0, 16),
    "limite": (0, 2**64 - 1),  # max u64, cohérence avec le type Rust du moteur
    "attente_reseau": (0, 14400),
    "historique_jours": (0, 3650),
}
CHOIX = {
    "algo": ("b2", "sha256"),
    "conflit": ("demander", "intelligent", "ignorer", "recent", "ecraser", "renommer"),
    "conflit_different": ("renommer", "ignorer", "recent", "ecraser"),
}
INTERRUPTEURS = ("strict", "fichier_empreintes", "notifications", "fermer_si_succes",
                 "menu_coller", "menu_verifier", "icone_au_demarrage")
LISTES_CHAINES = ("exclusions", "favoris")


def moteur():
    """Chemin du moteur Rust : à côté de ce fichier, sinon dans le PATH."""
    local = os.path.join(DOSSIER_LIB, "mimicopy-moteur")
    if os.access(local, os.X_OK):
        return local
    return shutil.which("mimicopy-moteur") or local


def _lire_version(chemin):
    """Version à montrer : « 2.2.0 » publiée, « 2.2.0+468b6a8 » entre deux versions.

    Lue dans le fichier « version » écrit par installer.sh. Sans ce fichier,
    l'application est lancée depuis les sources (« +sources ») ; s'il est
    illisible ou ne correspond pas à VERSION : « +inconnu ».
    """
    try:
        with open(chemin, encoding="utf-8") as f:
            texte = f.read().strip()
    except FileNotFoundError:
        return VERSION + "+sources"
    except (OSError, UnicodeError):
        return VERSION + "+inconnu"
    if re.fullmatch(re.escape(VERSION) + r"(\+[0-9a-z]+(\.modifie)?)?", texte):
        return texte
    return VERSION + "+inconnu"


# Lue une seule fois : une mise à jour pendant l'exécution ne doit pas faire
# annoncer la nouvelle version par l'ancien code.
_VERSION_INSTALLEE = _lire_version(os.path.join(DOSSIER_LIB, "version"))


def version_affichee(chemin=None):
    """Version de l'application en cours d'exécution (voir _lire_version)."""
    return _VERSION_INSTALLEE if chemin is None else _lire_version(chemin)


def version_moteur():
    """Numéro annoncé par le moteur, ou None s'il est absent ou en échec."""
    try:
        r = subprocess.run([moteur(), "--version"], capture_output=True, text=True, timeout=10)
    except (OSError, subprocess.SubprocessError):
        return None
    mots = r.stdout.split()
    return mots[-1] if r.returncode == 0 and mots else None


# ----------------------------------------------------------------- réglages --

def _valeur_valide(cle, v):
    """Type et bornes attendus pour la clé (référentiel : préférences, cs_app.py)."""
    if cle in INTERRUPTEURS:
        return isinstance(v, bool)
    if cle in BORNES:
        # bool est une sous-classe de int : un booléen n'est pas un entier valide
        if isinstance(v, bool) or not isinstance(v, int):
            return False
        mini, maxi = BORNES[cle]
        return mini <= v and (maxi is None or v <= maxi)
    if cle in CHOIX:
        return isinstance(v, str) and v in CHOIX[cle]
    if cle in LISTES_CHAINES:
        return isinstance(v, list)
    return True


def charger_config():
    """Lit config.json, fusionne avec DEFAUTS en validant chaque clé.

    Une valeur invalide (type, bornes, énumération) est remplacée par le défaut
    et signalée sur stderr, sans crash ni réécriture du fichier. Config absente
    ou illisible : défauts, silencieusement (comportement inchangé).
    """
    cfg = dict(DEFAUTS)
    try:
        with open(CONFIG, encoding="utf-8") as f:
            lu = json.load(f)
        if isinstance(lu, dict):
            for cle, v in lu.items():
                if cle not in DEFAUTS:
                    continue
                if _valeur_valide(cle, v):
                    cfg[cle] = v
                else:
                    print(f"mimicopy : config : {cle} = {v!r} invalide, défaut conservé",
                          file=sys.stderr)
    except (OSError, ValueError):
        pass
    # Éléments de listes : filtrés dans des listes neuves, sans jamais muter
    # DEFAUTS (dict(DEFAUTS) est superficiel). Favoris : chaînes non vides et
    # chemins absolus — un favori relatif serait résolu contre le répertoire
    # courant, imprévisible selon le processus (app, icône, extension Fichiers).
    cfg["exclusions"] = [x for x in cfg["exclusions"] if isinstance(x, str) and x.strip()]
    cfg["favoris"] = [x for x in cfg["favoris"]
                      if isinstance(x, str) and x.strip() and os.path.isabs(x)]
    return cfg


def enregistrer_config(cfg):
    # Même motif .tmp + os.replace que ecrire_etat. Durcissement (suite du
    # lot 9) : le corps est sérialisé par _VERROU_ETAT (défini plus bas,
    # près de ecrire_etat) — sans lui, deux fils écriraient dans le MÊME
    # CONFIG + ".tmp" (double troncature, écritures mélangées) et os.replace
    # publierait un JSON corrompu. Analyse deadlock (lecture de tous les
    # chemins d'appel) : les seuls appelants sont du fil UI (cs_app.py,
    # dialogues/préférences, callbacks GTK) et ne tiennent aucun verrou ;
    # ecrire_etat n'appelle jamais enregistrer_config (pas de réentrance) ;
    # et pendant _VERROU_ETAT, ni ecrire_etat (courante()/en_attente() lisent
    # sans File.verrou) ni ce corps (makedirs/open/replace) ne prennent
    # d'autre verrou : _VERROU_ETAT reste une FEUILLE dans l'ordre des
    # verrous, aucun deadlock possible. Les OSError ne sont pas avalées ici
    # (contrairement à ecrire_etat) : comportement inchangé.
    with _VERROU_ETAT:
        os.makedirs(CONFIG_DIR, exist_ok=True)
        tmp = CONFIG + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(cfg, f, ensure_ascii=False, indent=2)
        os.replace(tmp, CONFIG)


# ---------------------------------------------------------------- formatage --

def fmt_taille(o):
    o = int(o or 0)
    if o < 1000:
        return f"{o} o"
    for unite in ("Ko", "Mo", "Go", "To"):
        o /= 1000
        if o < 1000 or unite == "To":
            return f"{o:.1f} {unite}".replace(".", ",")
    return f"{o} o"


def fmt_debit(o):
    return fmt_taille(o) + "/s"


def fmt_duree(s):
    s = int(s or 0)
    if s >= 3600:
        return f"{s // 3600} h {s % 3600 // 60:02d} min"
    if s >= 60:
        return f"{s // 60} min {s % 60:02d} s"
    return f"{s} s"


def fmt_date(t):
    return time.strftime("%d/%m/%Y %H:%M", time.localtime(t)) if t else "—"


# --------------------------------------------------------- notes de version --

_TITRE_NOTE = re.compile(r"^##\s+(.+?)\s*$")
_RUBRIQUE_NOTE = re.compile(r"^###\s+(.+?)\s*$")
_DATE_NOTE = re.compile(r"\((\d{4})-(\d{2})-(\d{2})\)$")
_NUM_VERSION = re.compile(r"^(\d+(?:\.\d+)*)")


def _tuple_version(texte):
    """Tuple d'entiers du numéro en tête de texte (« 2.1 » → (2, 1)), ou None."""
    m = _NUM_VERSION.match(texte or "")
    return tuple(int(x) for x in m.group(1).split(".")) if m else None


def _sans_zeros(version):
    """(2, 2, 0) et (2, 2) désignent la même version."""
    version = list(version or ())
    while version and version[-1] == 0:
        version.pop()
    return version


def _rubriques(lignes):
    """Découpe une section en couples (titre de rubrique ou None, texte)."""
    blocs = [(None, [])]
    for ligne in lignes:
        m = _RUBRIQUE_NOTE.match(ligne)
        if m:
            blocs.append((m.group(1), []))
        else:
            blocs[-1][1].append("• " + ligne[2:] if ligne.startswith("- ") else ligne)
    textes = [(titre, "\n".join(l).strip("\n")) for titre, l in blocs]
    return [(titre, texte) for titre, texte in textes if titre or texte]


def analyser_notes_version(texte, version_courante=None):
    """Analyse les notes de version (sous-ensemble markdown sobre, sans GTK).

    Format (CHANGELOG.md, généré par tools/publier.py) : une section par version,
    introduite par une ligne « ## <titre> » dont le titre commence par le
    numéro de version (ex. « ## 2.2.0 (2026-12-21) », date affichée au
    format français) ; le contenu suit en paragraphes, listes à puces (« - »
    est affiché « • ») et rubriques (« ### Corrections »).
    Tout ce qui précède le premier titre de version est ignoré.

    Retourne une liste de dicts {"titre", "version", "contenu", "rubriques",
    "courante"}
    triée de la plus récente à la plus ancienne (tri numérique, pas
    alphabétique : 2.10 avant 2.9). « version » est le tuple d'entiers du
    numéro (None si le titre n'en a pas, ces sections vont en fin de liste) ;
    « rubriques » découpe le contenu en couples (titre ou None, texte) ;
    « courante » vaut True pour la section dont le numéro égale
    version_courante (VERSION par défaut). Texte vide ou sans titre de
    version : liste vide.
    """
    if version_courante is None:
        version_courante = VERSION
    courante = _sans_zeros(_tuple_version(version_courante))
    sections = []
    for ligne in (texte or "").splitlines():
        m = _TITRE_NOTE.match(ligne)
        if m:
            sections.append({"titre": m.group(1), "lignes": []})
        elif sections:
            sections[-1]["lignes"].append(ligne)
    notes = []
    for s in sections:
        version = _tuple_version(s["titre"])
        rubriques = _rubriques(s["lignes"])
        notes.append({
            "titre": _DATE_NOTE.sub(r"(\3/\2/\1)", s["titre"]),
            "version": version,
            "contenu": "\n\n".join("\n".join(x for x in r if x) for r in rubriques),
            "rubriques": rubriques,
            "courante": version is not None and _sans_zeros(version) == courante,
        })
    # Tri stable : à numéro égal, l'ordre du fichier est conservé.
    notes.sort(key=lambda n: n["version"] or (-1,), reverse=True)
    return notes


def charger_notes_version(chemin=None):
    """Lit le fichier de notes de version et l'analyse (voir analyser_notes_version).

    Fichier absent, illisible ou sans titre de version exploitable : liste
    vide, sans exception (repli sobre ; l'interface affiche un message).
    """
    if chemin is None:
        chemin = CHANGELOG
    try:
        with open(chemin, encoding="utf-8") as f:
            texte = f.read()
    except (OSError, UnicodeError):
        return []
    return analyser_notes_version(texte)


def charger_licence(chemin=None):
    """Texte complet de la licence (fichier LICENSE installé à côté de cs_app.py).

    Fichier absent ou illisible : chaîne vide, sans exception (repli sobre ;
    l'interface affiche un message). Le texte n'est pas embarqué dans le code :
    il suit le fichier LICENSE de la racine du dépôt, installé par installer.sh.
    """
    if chemin is None:
        chemin = LICENCE
    try:
        with open(chemin, encoding="utf-8") as f:
            return f.read()
    except (OSError, UnicodeError):
        return ""


PHASES = {
    "preparation": "Préparation",
    "copie": "Copie",
    "ecriture": "Écriture sur le disque",
    "verification": "Vérification",
    "nouvelle_copie": "Nouvelle copie des fichiers en échec",
    "nettoyage": "Suppression des originaux vérifiés",
    "miroir": "Miroir",
}

ETATS_FICHIER = {
    "prevu": "en attente",
    "copie": "copié",
    "verifie": "vérifié",
    "corrige": "vérifié après nouvelle copie",
    "deplace_direct": "déplacé (même disque)",
    "echec_copie": "échec de la copie",
    "echec_verif": "empreinte différente",
    "echec_nettoyage": "original conservé, suppression impossible",
    "corrompu": "CORROMPU",
    "illisible": "illisible",
    "modifie": "modifié depuis la copie",
    "sans_empreinte": "sans empreinte enregistrée",
    "garde": "différent, laissé tel quel",
}

# Lot 7 : « modifie » et « sans_empreinte » rejoignent les erreurs (choix
# validé) — cohérent avec le lot 2.2 qui les fait échouer la vérification.
# Pilote le surlignage (cs_app.py) et le filtre « Seulement les problèmes » ;
# les libellés restent distingués dans ETATS_FICHIER.
ETATS_ECHEC = {"echec_copie", "echec_verif", "echec_nettoyage", "corrompu", "illisible",
               "modifie", "sans_empreinte"}


# -------------------------------------------------------- presse-papiers --

def chemins_depuis_presse_papiers(texte):
    """Analyse le contenu copié par Fichiers (x-special/gnome-copied-files
    ou text/uri-list). Renvoie (mode, chemins) avec mode copier|deplacer."""
    lignes = [l.strip() for l in (texte or "").replace("\r", "").split("\n") if l.strip()]
    mode = "copier"
    if lignes and lignes[0] in ("copy", "cut"):
        mode = "deplacer" if lignes.pop(0) == "cut" else "copier"
    chemins = []
    for l in lignes:
        if l.startswith("#"):
            continue
        u = urlparse(l)
        if u.scheme == "file":
            chemins.append(unquote(u.path))
        elif l.startswith("/"):
            chemins.append(l)
    return mode, chemins


# -------------------------------------------------------------- historique --

def lister_historique():
    """Résumés des opérations passées, de la plus récente à la plus ancienne.
    Ne charge pas la liste des fichiers (elle peut être très longue)."""
    resumes = []
    try:
        noms = [n for n in os.listdir(HISTORIQUE) if n.endswith(".json")]
    except OSError:
        return []
    for n in noms:
        p = os.path.join(HISTORIQUE, n)
        try:
            with open(p, encoding="utf-8") as f:
                debut = f.read(65536)
            i = debut.find('"fichiers":')
            if i < 0:
                d = json.loads(debut) if len(debut) < 65536 else json.load(open(p, encoding="utf-8"))
            else:
                d = json.loads(debut[:i].rstrip().rstrip(",") + "}")
            d["chemin"] = p
            resumes.append(d)
        except (OSError, ValueError):
            continue
    resumes.sort(key=lambda d: d.get("debut", 0), reverse=True)
    return resumes


def charger_historique(chemin):
    with open(chemin, encoding="utf-8") as f:
        return json.load(f)


def nettoyer_historique(jours):
    if not jours:
        return
    limite = time.time() - jours * 86400
    for d in lister_historique():
        if d.get("debut", 0) < limite:
            try:
                os.remove(d["chemin"])
            except OSError:
                pass


def exporter_csv(hist, chemin):
    import csv
    with open(chemin, "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f, delimiter=";")
        w.writerow(["source", "destination", "taille", "empreinte source", "empreinte copie", "état", "message",
                    "version de Mimicopy"])
        for x in hist.get("fichiers", []):
            w.writerow([x["src"], x["dst"], x["taille"], x.get("h_src") or "", x.get("h_dst") or "",
                        ETATS_FICHIER.get(x["etat"], x["etat"]), x.get("message", ""),
                        hist.get("application") or ""])


def titre_operation(d):
    sources = d.get("sources") or []
    n = len(sources)
    nom = os.path.basename(sources[0].rstrip("/")) if n else "liste de fichiers"
    quoi = nom if n == 1 else f"{n} éléments"
    t = d.get("type") or d.get("mode")
    if t in ("verification", "verifier"):
        return f"Vérification de {quoi}"
    verbe = "Déplacement" if t in ("deplacement", "deplacer") else "Copie"
    return f"{verbe} de {quoi}"


# ---------------------------------------------------- simulation (lot D2) --

def cle_action_simulation(ev):
    """Lot D2 — clé de rendu d'un événement « action » (fonction pure).

    Événements émis par le moteur EN --simulation UNIQUEMENT (garde-fou
d'exécution du lot D1 : jamais en mode réel). Note D1 (a) : le type
« renommer » couvre AUSSI le déplacement direct sur le même disque ; le
renommage de conflit porte une « empreinte », le déplacement direct non —
c'est ce qui les distingue pour le rendu. Types inconnus (moteur plus
récent) : la chaîne est conservée telle quelle et le résumé la libelle
génériquement ; type absent ou non textuel : « inconnu ».
    """
    a = ev.get("action")
    if not isinstance(a, str):
        return "inconnu"
    if a == "renommer":
        return "renommer-conflit" if ev.get("empreinte") else "renommer-direct"
    return a


LIBELLES_ACTIONS_SIMULATION = {
    "copier": "fichier(s) qui auraient été copiés",
    "renommer-conflit": "fichier(s) qui auraient été renommés (conflit : les deux versions conservées)",
    "renommer-direct": "élément(s) qui auraient été déplacés instantanément (même disque)",
    "supprimer-source": "original(aux) qui auraient été supprimés (déplacement)",
    "supprimer-miroir": "élément(s) qui auraient été supprimés de la destination (miroir)",
    "restaurer-backup": "sauvegarde(s) orpheline(s) qui auraient été restaurée(s)",
    "supprimer-backup": "sauvegarde(s) orpheline(s) qui auraient été supprimée(s)",
    "ecrire-empreintes": "fichier d'empreintes qui aurait été écrit dans la destination",
}


def resume_actions_simulation(compteurs):
    """Lot D2 — lignes de résumé françaises des actions « auraient été »
    (fonction pure, testable sans GTK).

    `compteurs` : {clé de rendu: nombre}, tel que tenu par
    Tache.actions_compteurs (voir cle_action_simulation). L'ordre de
    LIBELLES_ACTIONS_SIMULATION est conservé ; les clés inconnues (moteur
    plus récent) sont ajoutées en fin avec un libellé générique. Compteurs
    absents, nuls, négatifs ou non entiers sont ignorés.
    """
    def valide(n):
        return isinstance(n, int) and not isinstance(n, bool) and n > 0

    lignes = [f"{compteurs[cle]} {libelle}"
              for cle, libelle in LIBELLES_ACTIONS_SIMULATION.items()
              if valide(compteurs.get(cle))]
    lignes += [f"{n} action(s) de type « {cle} »"
               for cle, n in compteurs.items()
               if cle not in LIBELLES_ACTIONS_SIMULATION and valide(n)]
    return lignes


def resume_simulation(t):
    """Lot D2 — bilan d'une tâche lancée en simulation (dry-run).

    N'utilise JAMAIS le champ « historique » de l'événement « fin » : en
    simulation il indique le chemin que le mode RÉEL écrirait — fichier
    INEXISTANT (note du lot D1, CA4). Le bilan dit ce qui aurait été fait
    et rappelle que rien n'a été écrit. Note D1 (b) rappelée en fin de
    bilan quand des copies sont simulées : le type « copier » couvre aussi
    les liens symboliques et l'installation d'un temporaire déjà complet.
    """
    f = t.fin or {}
    if t.etat == "erreur":
        return f.get("message", "Erreur inconnue.")
    if t.etat == "annule":
        morceaux = ["Simulation annulée : aucun fichier n'a été créé, modifié ou supprimé."]
    elif t.etat == "erreurs":
        morceaux = ["Simulation terminée avec des erreurs : aucun fichier n'a été créé, "
                    "modifié ou supprimé."]
    else:
        morceaux = ["Simulation terminée : aucun fichier n'a été créé, modifié ou supprimé."]
    actions = resume_actions_simulation(t.actions_compteurs)
    if actions:
        morceaux.append("Ce que le mode réel aurait fait :")
        morceaux += ["• " + l for l in actions]
    else:
        morceaux.append("Aucune opération sur les fichiers n'aurait été faite.")
    if f.get("echecs"):
        morceaux.append(f"⚠ {f['echecs']} fichier(s) en échec — le mode réel échouerait "
                        "au même endroit (échec détectable sans écrire).")
    for r in (f.get("remarques") or [])[:6]:
        morceaux.append("• " + r)
    if t.actions_compteurs.get("copier"):
        morceaux.append("Note : en simulation, « copier » couvre aussi les liens symboliques "
                        "et l'installation d'un temporaire déjà complet (limite documentée "
                        "du moteur, lot D1).")
    return "\n".join(morceaux)


# ------------------------------------------------------------------ tâches --

def _compteur_exhaustif(question, cle, liste):
    """Compteur exhaustif annoncé par le moteur pour la question « backups ».

    La liste de l'événement est tronquée à 100 entrées (revue 10, F) : les
    compteurs « n », « n_absentes », « n_presentes » sont exhaustifs et
    pilotent les libellés des boutons. Repli sur la longueur de la liste si
    le compteur est absent, invalide (booléen, non entier, négatif) ou
    incohérent (inférieur au nombre d'entrées correspondantes dans la liste).
    """
    v = question.get(cle)
    if isinstance(v, bool) or not isinstance(v, int) or v < len(liste):
        return len(liste)
    return v


def actions_backups(question):
    """Lot 10 — décisions proposées pour la question « backups » (pure, sans GTK).

    À partir de l'événement « question » q="backups" émis par le moteur
    (sauvegardes orphelines `.mimicopy-backup-*` détectées dans la destination,
    verrou acquis), sépare les entrées de la liste (tronquée à 100) selon
    l'état de leur destination :
    - « restaurer » : « absente » vrai — destination absente, le moteur
      installera le backup vers elle (hard_link atomique), sans jamais
      écraser une destination existante ;
    - « supprimer » : « supprimable » vrai — destination présente en FICHIER
      RÉGULIER, les SEULES supprimables (revue 10, A : destination dossier,
      lien symbolique valide ou cassé, état inconnu → protégée).
    Les règles de sécurité sont celles du moteur ; cette fonction ne fait que
    refléter l'événement pour l'interface (libellés et boutons de
    DialogueBackups). Une entrée sans état exploitable (clés absentes ou non
    booléennes, entrée non dict) n'est dans AUCUNE liste : dans le doute,
    elle est protégée (garde-fou conservé).

    Retourne un dict :
    - « restaurer » / « supprimer » : les entrées de la liste (tronquée) ;
    - « total », « n_restaurer », « n_supprimer » : les compteurs EXHAUSTIFS
      du moteur (« n », « n_absentes », « n_presentes ») — ce sont eux qui
      pilotent les libellés des boutons, pas la liste tronquée (revue 10, F).
      Sémantique (revue 10b, M2, inchangée) : « n_absentes » = restaurables
      (destination absente), « n_presentes » = SUPPRIMABLES (destination
      présente en fichier régulier) — le nom est conservé mais le sens est
      celui-ci partout (moteur, app, documentation) ;
    - « n_protegees » : total - n_restaurer - n_supprimer (destination non
      fichier ou état indéterminé), borné à >= 0.
    """
    entrees = question.get("liste") or []
    restaurer, supprimer = [], []
    for e in entrees:
        if not isinstance(e, dict):
            continue
        if e.get("absente") is True:
            restaurer.append(e)
        elif e.get("supprimable") is True:
            supprimer.append(e)
        # sinon (destination non fichier — dossier, lien… — ou état inconnu) :
        # protégée, dans AUCUNE liste d'action
    total = _compteur_exhaustif(question, "n", entrees)
    n_restaurer = _compteur_exhaustif(question, "n_absentes", restaurer)
    n_supprimer = _compteur_exhaustif(question, "n_presentes", supprimer)
    return {
        "restaurer": restaurer,
        "supprimer": supprimer,
        "total": total,
        "n_restaurer": n_restaurer,
        "n_supprimer": n_supprimer,
        "n_protegees": max(total - n_restaurer - n_supprimer, 0),
    }


def pluriel(n, singulier, pluriel=None):
    """Libellé avec compte accordé en nombre : « 1 sauvegarde »,
    « 2 sauvegardes » (0 → singulier, usage français courant). Fonction PURE.

    `pluriel` permet les pluriels irréguliers (« original absent » →
    « originaux absents ») ; par défaut un « s » est ajouté.
    """
    if n <= 1:
        return f"{n} {singulier}"
    return f"{n} {pluriel if pluriel is not None else singulier + 's'}"


def accord(n, singulier, pluriel=None):
    """Accord d'un adjectif ou d'un verbe avec un compte, SANS le nombre :
    singulier pour 0 ou 1, pluriel au-delà. Fonction PURE."""
    if n <= 1:
        return singulier
    return pluriel if pluriel is not None else singulier + "s"


def libelles_confirmation_suppression(n):
    """Lot 10 (revue 10b, M4) — libellés du dialogue de confirmation de
    suppression des backups, calculés en fonction PURE (testables sans GTK).

    `n` est le compte EXHAUSTIF des sauvegardes supprimables annoncé par le
    moteur (« n_presentes » de la question « backups »), pas la liste
    tronquée. Le dialogue (cs_app.DialogueConfirmationSuppression) ne fait
    qu'afficher ces libellés ; le flux GTK lui-même (défaut Annuler, Échap,
    confirmation) est vérifié par smoke test manuel sur display réel,
    non automatisé. Accords en nombre via pluriel() (défaut UI 3) :
    « 1 sauvegarde » / « N sauvegardes ».
    """
    return {
        "titre": f"Supprimer définitivement {pluriel(n, 'sauvegarde')} ?",
        "bouton_confirmer": f"Supprimer {pluriel(n, 'sauvegarde')}",
        "bouton_annuler": "Annuler",
    }


def libelles_backups(actions):
    """Défaut UI 3 — libellés du DialogueBackups calculés en fonction PURE
    (testables sans GTK) à partir du dict renvoyé par actions_backups()
    (compteurs EXHAUSTIFS du moteur). Accords en nombre corrects :
    « 1 sauvegarde orpheline… trouvée », « 28 sauvegardes orphelines…
    trouvées », « Restaurer 1 original absent », « Supprimer 2 sauvegardes… ».

    Clés toujours présentes : « titre ». Clés présentes seulement si le
    compteur correspondant est non nul : « restaurer » + « bouton_restaurer",
    « supprimer » + « bouton_supprimer », « protegees ».
    """
    total = actions["total"]
    n_restaurer = actions["n_restaurer"]
    n_supprimer = actions["n_supprimer"]
    n_protegees = actions["n_protegees"]
    libelles = {
        "titre": (f"{pluriel(total, 'sauvegarde orpheline', 'sauvegardes orphelines')} "
                  f".mimicopy-backup-* {accord(total, 'trouvée', 'trouvées')} "
                  "dans la destination."),
    }
    if n_restaurer:
        libelles["restaurer"] = (f"« Restaurer » installe {pluriel(n_restaurer, 'sauvegarde')} "
                                 "vers sa destination, uniquement si celle-ci est absente : "
                                 "aucun fichier existant n'est écrasé.")
        libelles["bouton_restaurer"] = f"Restaurer {pluriel(n_restaurer, 'original absent', 'originaux absents')}"
    if n_supprimer:
        libelles["supprimer"] = (f"« Supprimer » (confirmation demandée) ne supprime que "
                                 f"{pluriel(n_supprimer, 'sauvegarde')} dont la destination "
                                 "existe en fichier régulier. Celles dont la destination est "
                                 "absente (seule copie de l'original) ou non fichier (dossier, "
                                 "lien…) sont conservées, même en cas de suppression.")
        libelles["bouton_supprimer"] = f"Supprimer {pluriel(n_supprimer, 'sauvegarde')}…"
    if n_protegees:
        libelles["protegees"] = (f"{pluriel(n_protegees, 'sauvegarde protégée', 'sauvegardes protégées')} "
                                 f"(destination non fichier) "
                                 f"{accord(n_protegees, 'ne sera touchée', 'ne seront touchées')} "
                                 "par aucune action.")
    return libelles


class Tache:
    """Une opération de la file d'attente, pilotant un processus moteur."""

    _compteur = 0

    def __init__(self, mode, sources, dest=None, options=None, liste=None, attendu=None, titre=None):
        Tache._compteur += 1
        self.num = Tache._compteur
        self.mode = mode  # copier | deplacer | verifier
        self.sources = list(sources)
        self.dest = dest
        self.options = dict(options or {})
        self.liste = liste
        self.attendu = attendu
        self.id = time.strftime("%Y%m%d-%H%M%S") + f"-{os.getpid()}-{self.num}"
        self.etat = "attente"  # attente | en_cours | fini | annule | erreurs | erreur
        self.dernier = {}  # dernier événement de progression
        self.debut = None
        self.fin = None
        self.fichiers = []  # derniers fichiers traités (pour l'affichage)
        self.echecs = []
        self.echantillons = []  # (fraction faite, débit, phase)
        self.question = None
        self.attente_verrou = None  # lot 4 : dernier événement « attente_verrou » (attente d'un verrou interprocessus)
        # Lot D2 : compteurs exacts des événements « action » émis en
        # simulation (clés de rendu : voir cle_action_simulation) — pilote
        # le bilan « ce que le mode réel aurait fait » (resume_simulation).
        self.actions_compteurs = {}
        self.proc = None
        self.ecouteurs = []
        self._titre = titre

    @property
    def titre(self):
        if self._titre:
            return self._titre
        return titre_operation({"sources": self.sources, "type": self.mode})

    @property
    def simulation(self):
        """Lot D2 : vraie si la tâche est un dry-run (--simulation moteur).

        Source unique de vérité : l'option « simulation » du dict options
        (même pattern que « miroir »). Jamais issue de la configuration :
        une simulation se décide tâche par tâche, pas comme réglage global.
        """
        return bool(self.options.get("simulation"))

    def arguments(self, cfg):
        o = {**cfg, **self.options}
        a = [moteur(), self.mode]
        if o.get("simulation"):
            # Lot D2 : dry-run, transmis dans TOUS les modes — le moteur
            # refuse explicitement les combinaisons sans objet (verifier,
            # --attendu) avec code 64 et message explicite (lot D1) : aucune
            # combinaison n'est avalée silencieusement côté application
            # (leçon du fix --limite du lot 7, défense en profondeur).
            a.append("--simulation")
        if self.mode != "verifier":
            a += ["--vers", self.dest, "--conflit", o["conflit"], "--conflit-different", o["conflit_different"],
                  "--essais", str(o["essais"])]
            a += ["--attente-reseau", str(o["attente_reseau"])]
            if o.get("fichier_empreintes"):
                a.append("--fichier-empreintes")
            if o.get("miroir"):
                a.append("--miroir")
            for m in o.get("exclusions", []):
                a += ["--exclure", m]
            if self.liste:
                a += ["--liste", self.liste]
        elif self.attendu:
            a += ["--attendu", self.attendu]
        a += ["--algo", o["algo"], "--historique", HISTORIQUE, "--id", self.id]
        if o.get("strict"):
            a.append("--strict")
        if o.get("limite"):
            a += ["--limite", str(int(o["limite"]))]
        if o.get("fils"):
            a += ["--fils", str(int(o["fils"]))]
        a.append("--")
        return a + self.sources

    # -- commandes envoyées au moteur
    def envoyer(self, cmd):
        try:
            if self.proc and self.proc.poll() is None:
                self.proc.stdin.write(cmd + "\n")
                self.proc.stdin.flush()
        except (OSError, ValueError):
            pass

    def pause(self):
        self.envoyer("pause")

    def reprendre(self):
        self.envoyer("reprendre")

    def annuler(self):
        if self.etat == "attente":
            self.etat = "annule"
            self._notifier({"t": "retire"})
        else:
            self.envoyer("annuler")

    def limiter(self, octets):
        self.envoyer(f"limite {int(octets)}")

    def repondre(self, sujet, reponse):
        self.question = None
        self.envoyer(f"{sujet} {reponse}")

    def _notifier(self, ev):
        for f in list(self.ecouteurs):
            try:
                f(self, ev)
            except Exception as e:  # une fenêtre fermée ne doit pas bloquer la copie
                print("mimicopy :", e)

    def _evenement(self, ev):
        t = ev.get("t")
        if t == "progres":
            self.dernier = ev
            total = max(ev.get("total", 1), 1)
            frac = min(ev.get("fait", 0) / total, 1.0)
            if not ev.get("pause"):
                self.echantillons.append((frac, ev.get("debit", 0.0), ev.get("phase")))
                if len(self.echantillons) > 4000:  # on allège la courbe
                    self.echantillons = self.echantillons[::2]
        elif t == "fichier":
            f = ev["f"]
            self.fichiers.append(f)
            if len(self.fichiers) > 300:
                del self.fichiers[:100]
            if f["etat"] in ETATS_ECHEC:
                self.echecs.append(f)
            elif f["etat"] in ("corrige", "verifie"):
                self.echecs = [x for x in self.echecs if x["dst"] != f["dst"]]
        elif t == "question":
            self.question = ev
        elif t == "attente_verrou":
            # lot 4 : le moteur attend un verrou interprocessus (autre
            # processus sur le même chemin) ; l'interface l'affiche.
            self.attente_verrou = ev
        elif t == "verrou_pris":
            self.attente_verrou = None
        elif t == "action":
            # Lot D2 : événements « action » émis par le moteur EN
            # SIMULATION UNIQUEMENT (garde-fou d'exécution D1 : jamais en
            # mode réel, le flux JSON réel est inchangé). Avant ce lot ils
            # tombaient en fall-through SANS plantage et étaient déjà
            # notifiés aux écouteurs (l'appel _notifier en fin de méthode,
            # commun à tous les types) — comportement conservé ; on les
            # compte ici pour le bilan « ce qui aurait été fait ».
            cle = cle_action_simulation(ev)
            self.actions_compteurs[cle] = self.actions_compteurs.get(cle, 0) + 1
        elif t == "fin":
            self.fin = ev
            self.attente_verrou = None
            self.etat = {"ok": "fini", "annule": "annule"}.get(ev.get("resultat"), "erreurs")
        elif t == "erreur":
            self.fin = ev
            self.attente_verrou = None
            self.etat = "erreur"
        self._notifier(ev)

    def executer(self, cfg):
        """Bloquant : lance le moteur et lit ses événements jusqu'à la fin."""
        self.etat = "en_cours"
        self.debut = time.time()
        try:
            self.proc = subprocess.Popen(self.arguments(cfg), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                         stderr=subprocess.PIPE, text=True, bufsize=1,
                                         # Notée dans l'historique. Variable et non option : un moteur
                                         # plus ancien refuserait une option inconnue.
                                         env={**os.environ, "MIMICOPY_APPLICATION": version_affichee()})
        except OSError as e:
            self._evenement({"t": "erreur", "message": f"Impossible de lancer le moteur : {e}"})
            return
        self._notifier({"t": "lance"})
        for ligne in self.proc.stdout:
            try:
                ev = json.loads(ligne)
            except ValueError:
                continue
            self._evenement(ev)
        self.proc.wait()
        if self.fin is None:
            err = (self.proc.stderr.read() or "").strip()
            self._evenement({"t": "erreur", "message": err or f"Le moteur s'est arrêté (code {self.proc.returncode})."})


class File:
    """File d'attente : les opérations s'exécutent une par une, dans l'ordre."""

    def __init__(self, sur_changement=None):
        self.taches = []
        self.verrou = threading.Lock()
        self.sur_changement = sur_changement  # appelé (depuis n'importe quel fil)
        self.en_pause = False
        self._fil = None

    def ajouter(self, tache):
        with self.verrou:
            self.taches.append(tache)
        self._changement()
        self._lancer_si_libre()
        return tache

    def courante(self):
        return next((t for t in self.taches if t.etat == "en_cours"), None)

    def en_attente(self):
        return [t for t in self.taches if t.etat == "attente"]

    def actives(self):
        return [t for t in self.taches if t.etat in ("attente", "en_cours")]

    def deplacer(self, tache, delta):
        with self.verrou:
            attente = self.en_attente()
            if tache not in attente:
                return
            i = attente.index(tache)
            j = max(0, min(len(attente) - 1, i + delta))
            if i == j:
                return
            autre = attente[j]
            a, b = self.taches.index(tache), self.taches.index(autre)
            self.taches[a], self.taches[b] = self.taches[b], self.taches[a]
        self._changement()

    def retirer(self, tache):
        if tache.etat == "attente":
            tache.annuler()
            self._changement()

    def mettre_en_pause(self, oui):
        """Suspend le démarrage des opérations suivantes (la courante continue)."""
        self.en_pause = oui
        self._changement()
        if not oui:
            self._lancer_si_libre()

    def nettoyer(self):
        with self.verrou:
            self.taches = [t for t in self.taches if t.etat in ("attente", "en_cours")]
        self._changement()

    def _changement(self):
        if self.sur_changement:
            self.sur_changement()
        ecrire_etat(self)

    def _lancer_si_libre(self):
        with self.verrou:
            if self.en_pause or (self._fil and self._fil.is_alive()):
                return
            suivante = next((t for t in self.taches if t.etat == "attente"), None)
            if not suivante:
                return
            suivante.etat = "en_cours"
            self._fil = threading.Thread(target=self._travailler, args=(suivante,), daemon=True)
            self._fil.start()

    def _travailler(self, tache):
        def suivi(_t, ev):
            if ev.get("t") in ("progres", "fin", "erreur", "lance"):
                ecrire_etat(self)

        tache.ecouteurs.append(suivi)
        try:
            cfg = charger_config()
            tache.executer(cfg)
        except Exception as e:
            # Lot 2.4 : une exception inattendue ne doit jamais bloquer la file.
            # La boucle de lecture du moteur est morte, une commande « annuler »
            # sur stdin ne serait pas traitée : on tue le processus s'il vit
            # encore, pour ne pas laisser de moteur orphelin.
            print(f"mimicopy : {tache.titre} : exception inattendue : {e!r}", file=sys.stderr)
            if tache.proc and tache.proc.poll() is None:
                try:
                    tache.proc.kill()
                    tache.proc.wait()
                except OSError:
                    pass
            if tache.etat not in ("fini", "annule", "erreurs", "erreur"):
                # Chemin habituel de signalement (cf. executer, OSError de lancement) :
                # met à jour etat/fin et notifie les écouteurs. Si « fin » était déjà
                # traité, on conserve le résultat réel plutôt que de l'écraser.
                tache._evenement({"t": "erreur", "message": f"Erreur interne : {e}"})
        finally:
            with self.verrou:
                self._fil = None
            try:
                self._changement()
            finally:
                # Même si la notification de changement lève (callback sur_changement
                # défaillant, erreur non-OSError dans ecrire_etat), l'enchaînement
                # automatique doit avoir lieu : la file ne reste jamais bloquée.
                self._lancer_si_libre()


# Lot 9 : sérialise les écritures d'état entre fils. ecrire_etat() est appelé
# concurremment par le fil de travail (listener « suivi » sur chaque événement
# progres/fin/erreur/lance, et le finally de _travailler) et par le fil UI
# (File.ajouter/mettre_en_pause/deplacer/retirer/nettoyer via _changement).
# Sans sérialisation, deux fils écrivent dans le MÊME ETAT + ".tmp" : le second
# open(..., "w") tronque le fichier pendant que le premier y écrit, les
# écritures se mélangent et os.replace publie un JSON invalide (lu par
# cs_icone.py, qui affiche alors « Aucune copie en cours »).
# Ordre des verrous (vérifié par lecture de tous les chemins d'appel) : aucun
# appelant de ecrire_etat() ne tient File.verrou (dans File.ajouter, deplacer,
# nettoyer et le finally de _travailler, _changement() est appelé APRÈS la
# sortie du with self.verrou ; le listener suivi est invoqué depuis
# Tache._notifier sans aucun verrou de File) ; et ecrire_etat() ne prend jamais
# File.verrou (courante()/en_attente() lisent taches sans verrou). Ce verrou
# est donc une feuille dans l'ordre des verrous : aucun deadlock possible.
_VERROU_ETAT = threading.Lock()


def ecrire_etat(file):
    """État résumé pour l'icône de la barre du haut.

    Lot 9 : le couple écriture dans ETAT + ".tmp" + os.replace est sérialisé
    par _VERROU_ETAT (voir le commentaire de _VERROU_ETAT). Les OSError restent
    avalées (comportement inchangé) : une erreur d'écriture ne doit jamais
    interrompre la file ou l'interface.
    """
    with _VERROU_ETAT:
        try:
            os.makedirs(os.path.dirname(ETAT), exist_ok=True)
            c = file.courante()
            # Lot D2 (CA4) : une tâche simulation n'est JAMAIS enregistrée
            # dans l'état persistant (lu par l'icône de la barre du haut) —
            # ni comme opération en cours, ni dans le compte des opérations
            # en attente. Pendant une simulation, l'icône affiche donc
            # « Aucune copie en cours » : c'est le prix assumé de l'invariant
            # « aucune trace persistante d'une simulation ».
            if c is not None and c.simulation:
                c = None
            attente = sum(1 for t in file.en_attente() if not t.simulation)
            d = {"maj": time.time(), "attente": attente, "en_cours": None, "pause_file": file.en_pause}
            if c:
                p = c.dernier
                d["en_cours"] = {
                    "titre": c.titre,
                    "pct": int(100 * p.get("fait", 0) / max(p.get("total", 1), 1)) if p else 0,
                    "phase": PHASES.get(p.get("phase"), "") if p else "",
                    "pause": bool(p.get("pause")) if p else False,
                }
            tmp = ETAT + ".tmp"
            with open(tmp, "w", encoding="utf-8") as f:
                json.dump(d, f)
            os.replace(tmp, ETAT)
        except OSError:
            pass


# ------------------------------------------- reprendre, recopier, revérifier --

def tache_recopier_echecs(hist):
    """Recopie uniquement les fichiers en échec d'une opération passée."""
    paires = [(x["src"], x["dst"]) for x in hist.get("fichiers", [])
              if x["etat"] in ("echec_copie", "echec_verif") and os.path.exists(x["src"])]
    if not paires:
        return None
    os.makedirs(DONNEES, exist_ok=True)
    liste = os.path.join(DONNEES, f"liste-{int(time.time() * 1000)}.txt")
    with open(liste, "w", encoding="utf-8") as f:
        for s, d in paires:
            # JSON Lines (lot 2.5) : non ambigu même si un chemin contient
            # une tabulation ou un saut de ligne.
            f.write(json.dumps({"src": s, "dst": d}, ensure_ascii=False) + "\n")
    mode = "deplacer" if hist.get("type") == "deplacement" else "copier"
    return Tache(mode, [], hist["dest"], {"conflit": "ecraser"}, liste=liste,
                 titre=f"Nouvelle copie de {len(paires)} fichier(s) en échec")


def tache_reprendre(hist):
    """Relance une opération interrompue : ce qui est déjà copié est gardé."""
    mode = "deplacer" if hist.get("type") == "deplacement" else "copier"
    sources = [s for s in hist.get("sources", []) if os.path.lexists(s)]
    if not sources:
        return None
    opts = {"conflit": "intelligent", "conflit_different": "ignorer", "algo": hist.get("algo", "b2"), "miroir": hist.get("miroir", False)}
    return Tache(mode, sources, hist["dest"], opts, titre="Reprise : " + titre_operation(hist))


def tache_reverifier(hist):
    """Revérifie les copies d'une opération passée à partir de l'historique."""
    lignes = [(hist.get("algo", "b2"), x["h_src"], x["dst"]) for x in hist.get("fichiers", [])
              if x["etat"] in ("verifie", "corrige") and x.get("h_src") and os.path.exists(x["dst"])]
    if not lignes:
        return None
    os.makedirs(DONNEES, exist_ok=True)
    attendu = os.path.join(DONNEES, f"attendu-{int(time.time() * 1000)}.txt")
    with open(attendu, "w", encoding="utf-8") as f:
        for a, h, d in lignes:
            # JSON Lines (lot 2.5), relu par le moteur via --attendu.
            f.write(json.dumps({"algo": a, "hash": h, "chemin": d}, ensure_ascii=False) + "\n")
    return Tache("verifier", [], attendu=attendu, titre=f"Revérification de {len(lignes)} fichier(s)")
