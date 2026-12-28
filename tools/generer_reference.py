#!/usr/bin/env python3
"""Écrit docs/reference/ à partir du code : commandes, protocole du moteur et réglages. Lancé par tools/documenter.py.

Le code Rust est lu par motifs. Un motif qui ne trouve plus rien, ou deux sources qui se contredisent, arrêtent le
script : mieux vaut un échec visible qu'un tableau incomplet.
"""
import ast
import json
import re
import sys
from pathlib import Path

RACINE = Path(__file__).resolve().parent.parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(RACINE / "app"))

import cs_noyau as N  # noqa: E402  (sans GTK ni effet à l'import)

ENTETE = "<!-- Généré par tools/generer_reference.py : ne pas modifier à la main. -->\n\n"
JETON = re.compile(r'"(?:\\.|[^"\\])*"|\'(?:\\.|[^\'\\])\'|//[^\n]*')
TYPES = {"s": "texte", "n": "entier", "f": "décimal", "b": "booléen", "opt_s": "texte ou `null`", "brut": "liste JSON"}
NON_LISTES = ('"fin"', '"compteurs"')  # champs de l'historique, hors protocole


def lire(chemin: str) -> str:
    return (RACINE / chemin).read_text(encoding="utf-8")


def exiger(condition, message: str) -> None:
    if not condition:
        raise SystemExit(f"generer_reference.py : {message}")


def trouver(motif: str, texte: str, quoi: str, drapeaux: int = re.S) -> list:
    trouves = re.findall(motif, texte, drapeaux)
    exiger(trouves, f"{quoi} : introuvable dans le code, adapter le script.")
    return trouves


def un(motif: str, texte: str, quoi: str, drapeaux: int = re.S) -> str:
    trouves = trouver(motif, texte, quoi, drapeaux)
    exiger(len(trouves) == 1, f"{quoi} : {len(trouves)} passages au lieu d'un.")
    return trouves[0]


def tableau(titres: list, lignes: list) -> str:
    exiger(lignes, f"tableau vide : {titres}")
    rendu = [titres, ["---"] * len(titres), *lignes]
    return "\n".join("| " + " | ".join(str(c).replace("|", "\\|") for c in x) + " |" for x in rendu)


def code(valeurs) -> str:
    return ", ".join(f"`{v}`" for v in valeurs)


# ------------------------------------------------------------ lecture du Rust --

def sans_commentaires(texte: str) -> str:
    return JETON.sub(lambda m: "" if m[0].startswith("//") else m[0], texte)


def fin_parenthese(texte: str, i: int) -> int:
    """Position après la parenthèse qui ferme celle ouverte en i, en sautant les textes."""
    profondeur = 0
    while i < len(texte):
        if m := JETON.match(texte, i):
            i = m.end()
            continue
        profondeur += {"(": 1, ")": -1}.get(texte[i], 0)
        i += 1
        if not profondeur:
            return i
    raise SystemExit("generer_reference.py : parenthèse non fermée.")


def champs(texte: str, i: int) -> list:
    """Champs (nom, type, valeur brute) d'une suite d'appels .s("nom", …).n("nom", …) commençant en i."""
    trouves = []
    while m := re.compile(r'\s*\.(\w+)\(').match(texte, i):
        i = fin_parenthese(texte, m.end() - 1)
        if m[1] in TYPES:
            nom, _, valeur = texte[m.end():i - 1].strip().partition(",")
            exiger(m[1] != "brut" or "[" in valeur or "liste_chaines" in valeur or nom.strip() in NON_LISTES,
                   f"champ {nom.strip()} : ni texte, ni nombre, ni liste.")
            trouves.append((nom.strip().strip('"'), m[1], valeur.strip().rstrip(",").strip()))
    return trouves


def objets(texte: str, debut: str = r"Obj::new\(\)") -> list:
    return [champs(texte, m.end()) for m in re.finditer(debut, texte)]


def liste_champs(cs: list) -> list:
    return [[f"`{nom}`", TYPES[genre]] for nom, genre, _ in cs]


# ----------------------------------------------------------- ligne de commande --

def commandes() -> str:
    app = ast.parse(lire("app/cs_app.py"))
    usage = [x.strip() for x in ast.get_docstring(app).splitlines() if x.strip().startswith("mimicopy ")]
    exiger(usage, "app/cs_app.py : plus d'usage en tête du fichier.")
    fonctions = {f.name: f for f in ast.walk(app) if isinstance(f, ast.FunctionDef)}
    exiger({"do_command_line", "main"} <= set(fonctions), "app/cs_app.py : do_command_line ou main absente.")
    acceptees = {c.value for f in ("do_command_line", "main") for c in ast.walk(fonctions[f])
                 if isinstance(c, ast.Constant) and isinstance(c.value, str) and re.fullmatch(r"--[a-z-]+", c.value)}
    decrites = set(re.findall(r"--[a-z-]+", " ".join(usage)))
    anciennes = acceptees - decrites
    exiger(anciennes == {"--notes-version"} and decrites <= acceptees,
           f"app/cs_app.py : l'usage en tête ne correspond plus au code ({sorted(acceptees ^ decrites)}).")

    principal = lire("moteur/src/main.rs")
    aide = "\n".join(re.sub(r"^//! ?", "", x) for x in principal.splitlines() if x.startswith("//!"))
    reconnues = {o for bras in trouver(r'^ {12}("--.*) =>', principal, "options du moteur", re.M)
                 for o in re.findall(r'"(--[a-z-]+)"', bras)}
    non_decrites = {o for o in reconnues if not re.search(rf"^ .*{o}(?![\w-])", aide, re.M)}
    exiger(non_decrites == {"--aide", "--help"},
           f"moteur/src/main.rs : options absentes de l'aide : {sorted(non_decrites - {'--aide', '--help'})}.")
    for o in re.findall(r"^  (--[a-z-]+)", aide, re.M):
        exiger(o in reconnues, f"moteur/src/main.rs : l'aide décrit {o}, que le code ne lit pas.")
    un(r'Some\("(--version)"\) =>', principal, "moteur --version")

    operation = lire("moteur/src/operation.rs")
    resultats = un(r'match resultat \{\s*"ok" => (\d+),\s*"annule" => (\d+),\s*_ => (\d+),', operation,
                   "codes de fin du moteur")
    fatale = un(r"fn erreur_fatale\(.*?\n    (\d+)\n\}", operation, "code d'erreur fatale")
    usage_refuse = un(r"fn sortir\(.*?exit\((\d+)\)", principal, "code d'usage refusé")
    codes = [(resultats[0], "terminé sans erreur (`resultat` : `ok`)"),
             (resultats[2], "terminé avec des erreurs (`resultat` : `erreurs`)"),
             (resultats[1], "annulé (`resultat` : `annule`)"),
             (fatale, "erreur fatale : événement `erreur`, sans événement `fin`"),
             (usage_refuse, "arguments refusés : message sur la sortie d'erreur, aucun événement")]
    return (
        "# Ligne de commande\n\n## Application : `mimicopy`\n\n```text\n" + "\n".join(usage) + "\n```\n\n"
        f"Ancien nom encore accepté : {code(sorted(anciennes))}.\n\n"
        "## Moteur : `mimicopy-moteur`\n\nLe texte de `mimicopy-moteur --aide` :\n\n```text\n" + aide + "\n```\n\n"
        "`mimicopy-moteur --version` affiche son numéro.\n\n## Codes de retour du moteur\n\n"
        + tableau(["Code", "Sens"], [[f"`{c}`", sens] for c, sens in codes]))


# ------------------------------------------------------------------ protocole --

def protocole() -> str:
    sources = {f: sans_commentaires(lire(f"moteur/src/{f}.rs")) for f in ("etat", "operation", "verrou")}
    etat, tout = sources["etat"], "\n".join(sources.values())
    evenements, questions = [], {}
    for cs in objets(tout):
        if not cs or cs[0][0] != "t":
            continue
        nom, reste = cs[0][2].strip('"'), cs[1:]
        if nom == "question":
            questions[reste[0][2].strip('"')] = reste
        else:
            evenements.append((nom, reste))
    annonces = len(re.findall(r'\.s\(\s*"t"', tout))
    exiger(annonces == len(evenements) + sum(1 for _ in questions), "un événement du moteur n'a pas été compris.")
    un(r'(\{\{\\"t\\":\\"fichier\\",\\"f\\":\{\}\}\})', etat, "événement fichier")
    fichier = objets(un(r"impl Fichier \{(.*?)\n\}", etat, "impl Fichier"))[0]
    parfois = [c for cs in objets(etat, r"\bo = o\b") for c in cs]
    exiger(fichier and parfois, "champs de « fichier » ou champs facultatifs de « progres » introuvables.")

    morceaux = ["# Protocole du moteur\n\nLe moteur écrit un objet JSON par ligne sur sa sortie standard. "
                "Le champ `t` donne le type.\nL'ordre des échanges est décrit dans "
                "l'[architecture](../architecture/README.md#comment-lapplication-et-le-moteur-se-parlent-ils-).\n\n"
                "## Événements"]
    for nom, cs in sorted(evenements, key=lambda e: e[0]):
        mode = next((v for c, _, v in cs if c == "mode" and v == '"verifier"'), "")
        titre = f"### `{nom}`" + (" (mode `verifier`)" if mode else "")
        lignes = liste_champs(cs)
        if nom == "progres":
            lignes += [[f"`{c}`, parfois absent", TYPES[t]] for c, t, _ in parfois]
        morceaux.append(f"{titre}\n\n" + tableau(["Champ", "Type"], lignes))
    morceaux.append("### `fichier`\n\nUn seul champ, `f`, un objet :\n\n" + tableau(["Champ", "Type"], liste_champs(fichier)))

    # ------ questions, avec la commande qui y répond et la réponse quand l'entrée se ferme
    lignes = []
    for prefixe, defaut in trouver(r'\.demander\(q, "(\w+)", "([^"]+)"\)', tout, "réponses aux questions"):
        q = next((q for q in questions if q.startswith(prefixe)), None)
        exiger(q, f"question sans événement : {prefixe}")
        lignes.append([f"`{q}`", code(c for c, _, _ in questions.pop(q) if c != "q"), f"`{prefixe} …`", f"`{defaut}`"])
    exiger(not questions, f"questions sans réponse : {sorted(questions)}")
    morceaux.append("### `question`\n\nLe champ `q` dit laquelle. Le moteur attend la réponse sur son entrée standard.\n\n"
                    + tableau(["`q`", "Autres champs", "Réponse", "Si l'entrée se ferme"], lignes))

    corps = un(r"match cmd \{(.*?)\n                \}", etat, "commandes lues par le moteur")
    lues = [c for bras in re.findall(r'^ {20}("\w+"(?: \| "\w+")*) =>', corps, re.M) for c in re.findall(r'"(\w+)"', bras)]
    exiger(lues, "aucune commande lue par le moteur.")
    morceaux.append("## Commandes\n\nUne par ligne sur l'entrée standard du moteur : " + code(lues)
                    + ".\nLeurs arguments sont dans l'[aide du moteur](ligne-de-commande.md#moteur--mimicopy-moteur). "
                    "Une commande inconnue est ignorée.")

    phases = set(trouver(r'\.phase\("(\w+)"\)', tout, "phases")) | {un(r'phase: Mutex::new\("(\w+)"\)', etat, "phase initiale")}
    exiger(phases == set(N.PHASES), f"phases différentes entre le moteur et l'application : {phases ^ set(N.PHASES)}")
    morceaux.append("## Phases\n\nValeurs du champ `phase` de `progres`.\n\n"
                    + tableau(["Phase", "Affichée"], [[f"`{c}`", t] for c, t in N.PHASES.items()]))

    poses = set(trouver(r'\betat(?:: | = )"(\w+)"', sources["operation"], "états des fichiers"))
    exiger(poses <= set(N.ETATS_FICHIER), f"états inconnus de l'application : {poses - set(N.ETATS_FICHIER)}")
    for e in N.ETATS_FICHIER:
        exiger(f'"{e}"' in sources["operation"], f"état inconnu du moteur : {e}")
    morceaux.append("## États d'un fichier\n\nValeurs du champ `etat` d'un fichier, dans `fichier` et dans l'historique.\n\n"
                    + tableau(["État", "Affiché", "Compté comme problème"],
                              [[f"`{c}`", t, "oui" if c in N.ETATS_ECHEC else "non"] for c, t in N.ETATS_FICHIER.items()]))
    return "\n\n".join(morceaux)


# ------------------------------------------------------------------- réglages --

def reglages() -> str:
    # Préférences : self.section("rubrique"), puis self.interrupteur("libellé", "clé", …) et ses semblables.
    appels = [a for a in ast.walk(ast.parse(lire("app/cs_app.py")))
              if isinstance(a, ast.Call) and isinstance(a.func, ast.Attribute) and a.args
              and all(isinstance(x, ast.Constant) for x in a.args[:2])]
    libelles, rubrique = {"favoris": "Destinations favorites"}, ""
    for a in sorted(appels, key=lambda a: a.lineno):
        if a.func.attr == "section":
            rubrique = a.args[0].value
        elif a.func.attr in ("interrupteur", "nombre", "dropdown", "entree") and len(a.args) > 1:
            libelles[a.args[1].value] = f"{rubrique} : {a.args[0].value}"
    exiger(set(libelles) == set(N.DEFAUTS), f"réglages sans libellé, ou l'inverse : {set(libelles) ^ set(N.DEFAUTS)}")

    def accepte(cle):
        if cle in N.CHOIX:
            return code(N.CHOIX[cle])
        if cle in N.BORNES:
            return "entier de {} à {}".format(*N.BORNES[cle])
        if cle in N.INTERRUPTEURS:
            return "`true` ou `false`"
        exiger(cle in N.LISTES_CHAINES, f"réglage sans règle de validation : {cle}")
        return "liste de chemins absolus" if cle == "favoris" else "liste de motifs (`*` et `?`)"

    lignes = [[f"`{c}`", libelles[c], f"`{json.dumps(d, ensure_ascii=False)}`", accepte(c)] for c, d in N.DEFAUTS.items()]
    return ("# Réglages\n\nClés de `config.json`, dans `~/.config/mimicopy/` (ou `$XDG_CONFIG_HOME/mimicopy/`). Une valeur "
            "refusée est\nremplacée par la valeur par défaut, avec un message sur la sortie d'erreur ; le fichier n'est pas "
            "corrigé. Une clé inconnue est ignorée.\n\n" + tableau(["Clé", "Dans les préférences", "Par défaut", "Valeurs acceptées"], lignes)
            + "\n\n`attente_reseau` est en secondes, affiché en minutes. `limite` est en octets par seconde, 0 pour illimité.")


# Tout est calculé avant d'écrire : un échec ne laisse pas une référence à moitié à jour.
pages = {"ligne-de-commande.md": commandes(), "protocole.md": protocole(), "reglages.md": reglages()}
for nom, texte in pages.items():
    (RACINE / "docs/reference" / nom).write_text(ENTETE + texte + "\n", encoding="utf-8", newline="\n")
