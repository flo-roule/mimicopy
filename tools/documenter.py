#!/usr/bin/env python3
"""Contrôle la documentation Markdown et Mermaid d'un dépôt git.

controler   liens, ancres, diagrammes documentés, fichiers générés à jour, ADR (sans réseau ni navigateur)
diagrammes  syntaxe Mermaid, avec mermaid-cli (« mmdc » du PATH, ou variable MMDC)
generer     lance les commandes de génération de .documentation.toml
impact      code modifié depuis une référence sans que sa documentation le soit

Avec --sarif FICHIER, écrit aussi le résultat pour une CI : « error » pour un défaut, « note » pour un point à vérifier.

Réglages facultatifs, .documentation.toml à la racine (motifs fnmatch, « * » traverse les dossiers) :

    ignorer = ["docs/realise/*"]
    [[genere]]
    fichiers = ["docs/reference/cli.md"]
    commande = "python3 tools/doc_cli.py"
    [[impact]]
    code = ["src/db/*"]
    docs = ["docs/architecture/donnees.md"]

La commande est lancée sans shell (ni variable, ni « ; », ni redirection) ; « python3 » y désigne le Python du contrôle.
"""
import argparse
import json
import os
import posixpath
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import tomllib
from concurrent.futures import ThreadPoolExecutor
from fnmatch import fnmatch
from pathlib import Path
from urllib.parse import unquote

REGLAGES = ".documentation.toml"
CLES = {"genere": ("fichiers", "commande"), "impact": ("code", "docs")}
CLOTURE = re.compile(r"^ {0,3}(`{3,}|~{3,})\s*([\w-]*)")
CODE_EN_LIGNE = re.compile(r"(`+)(?!`).+?(?<!`)\1(?!`)")
LIEN = re.compile(r"\]\(\s*(?:<([^<>]*)>|((?:[^\s()]|\([^\s()]*\))+))(?:\s+[\"'(][^)]*)?\s*\)")
REFERENCE = re.compile(r"^ {0,3}\[[^\]^][^\]]*\]:\s*(?:<([^<>]*)>|(\S+))")
EXTERNE = re.compile(r"^(?:[a-zA-Z][a-zA-Z0-9+.-]*:|//)")
TITRE = re.compile(r"^ {0,3}#{1,6}\s+(.*?)(?:\s+#+)?\s*$")
ANCRE_HTML = re.compile(r"<[a-zA-Z][^>]*\s(?:id|name)=[\"']([^\"']+)")
SOURCES = re.compile(r"^\W*Sources?\W*\s*:")
# Les types de diagrammes qui acceptent accTitle et accDescr.
ACCESSIBLES = re.compile(r"^(graph|flowchart|sequenceDiagram|stateDiagram|classDiagram|erDiagram|gantt)\b")
# Nommé par numéro (0001-sujet.md) ou par date (2026-12-24-sujet.md, sans numéro à contrôler).
ADR = re.compile(r"(?:^|/)adr/(?:\d{4}-\d{2}-\d{2}|(\d{4}))-[^/]+\.md$")
DELAI = 600
LIEU = re.compile(r"^([^\s:,«][^:,«]*?\.\w+)(?::(\d+))?[ ,]")


class Refus(Exception):
    pass


def git(*a, dossier=None):
    r = subprocess.run(["git", *a], capture_output=True, text=True, cwd=dossier, encoding="utf-8")
    if r.returncode:
        raise Refus(r.stderr.strip())
    return r.stdout


def lister(racine, *a):
    return [x for x in git(*a, "-z", dossier=racine).split("\0") if x]


def lire_reglages(racine):
    chemin = racine / REGLAGES
    if not chemin.exists():
        return {"ignorer": [], "genere": [], "impact": []}
    try:
        d = tomllib.loads(chemin.read_text(encoding="utf-8"))
    except (tomllib.TOMLDecodeError, UnicodeDecodeError) as e:
        raise Refus(f"{REGLAGES} : {e}") from e

    def textes(v, ou):
        if not isinstance(v, list) or not all(isinstance(x, str) and x for x in v):
            raise Refus(f"{REGLAGES} : « {ou} » doit être une liste de textes.")
        return v

    if inconnus := set(d) - {"ignorer", *CLES}:
        raise Refus(f"{REGLAGES} : réglage inconnu : {', '.join(sorted(inconnus))}.")
    textes(d.setdefault("ignorer", []), "ignorer")
    for nom, cles in CLES.items():
        entrees = d.setdefault(nom, [])
        if not isinstance(entrees, list) or not all(isinstance(e, dict) and set(e) == set(cles) for e in entrees):
            raise Refus(f"{REGLAGES} : chaque [[{nom}]] demande exactement : {', '.join(cles)}.")
        for e in entrees:
            for cle in cles:
                if cle != "commande":
                    textes(e[cle], f"{nom}.{cle}")
                elif not isinstance(e[cle], str) or not e[cle].strip():
                    raise Refus(f"{REGLAGES} : « commande » doit être un texte.")
                else:
                    try:
                        vide = not shlex.split(e[cle])
                    except ValueError as erreur:
                        raise Refus(f"{REGLAGES} : « commande » illisible : {erreur}.") from None
                    if vide:
                        raise Refus(f"{REGLAGES} : « commande » est vide.")
    for e in d["genere"]:
        for f in e["fichiers"]:
            if f.startswith("/") or ".." in Path(f).parts:
                raise Refus(f"{REGLAGES} : chemin hors du dépôt : {f}")
    return d


def analyser(texte):
    """(lignes de prose, le code étant vidé ; blocs Mermaid sous forme (n° de ligne, source, n° de fin))."""
    prose, blocs, ouverte, debut, langue = [], [], None, 0, ""
    lignes = texte.splitlines()
    for n, ligne in enumerate(lignes, 1):
        m = CLOTURE.match(ligne)
        if ouverte is None:
            if m:
                ouverte, debut, langue = m[1], n, m[2].lower()
                prose.append("")
            else:
                prose.append(CODE_EN_LIGNE.sub(lambda c: " " * len(c[0]), ligne))
            continue
        prose.append("")
        if m and m[1][0] == ouverte[0] and len(m[1]) >= len(ouverte) and ligne.strip() == m[1]:
            if langue == "mermaid":
                blocs.append((debut, "\n".join(lignes[debut:n - 1]) + "\n", n))
            ouverte = None
    return prose, blocs


def ancres(texte):
    prose, _ = analyser(texte)
    brutes, trouvees, vues = texte.splitlines(), set(), {}
    for i, ligne in enumerate(prose):
        trouvees.update(ANCRE_HTML.findall(ligne))
        m = TITRE.match(brutes[i]) if TITRE.match(ligne) else None
        titre = m[1] if m else None
        # Titre souligné : la ligne d'au-dessus.
        if i and re.fullmatch(r" {0,3}(=+|-+)\s*", ligne) and prose[i - 1].strip() and not TITRE.match(prose[i - 1]):
            titre = brutes[i - 1].strip()
        if titre is None:
            continue
        titre = re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", titre)
        titre = re.sub(r"<[^>]+>", "", titre)
        base = re.sub(r"[^\w\- ]", "", titre.lower()).replace(" ", "-")
        n = vues.get(base, 0)
        vues[base] = n + 1
        trouvees.add(f"{base}-{n}" if n else base)
    return trouvees


class Depot:
    def __init__(self):
        self.racine = Path(git("rev-parse", "--show-toplevel").strip())
        self.reglages = lire_reglages(self.racine)
        self.suivis = {f for f in lister(self.racine, "ls-files") if (self.racine / f).exists()}
        self.dossiers = {""} | {str(p) for f in self.suivis for p in Path(f).parents}
        self.generes = {f for e in self.reglages["genere"] for f in e["fichiers"]}
        self.documents = sorted(f for f in self.suivis if f.lower().endswith(".md")
                                and not any(fnmatch(f, m) for m in self.reglages["ignorer"]))
        self._ancres = {}

    def lire(self, f):
        try:
            return (self.racine / f).read_text(encoding="utf-8")
        except UnicodeDecodeError as e:
            raise Refus(f"{f} : n'est pas en UTF-8.") from e

    def ancres(self, f):
        if f not in self._ancres:
            self._ancres[f] = ancres(self.lire(f))
        return self._ancres[f]


def controler_lien(depot, document, cible):
    """Le défaut d'un lien, ou None."""
    if not cible or EXTERNE.match(cible):
        return None
    chemin, _, ancre = cible.partition("#")
    chemin = unquote(chemin.partition("?")[0])
    if chemin.startswith("/"):
        fichier = posixpath.normpath(chemin.lstrip("/") or ".")
    elif chemin:
        fichier = posixpath.normpath(posixpath.join(posixpath.dirname(document), chemin))
    else:
        fichier = document
    if fichier not in depot.suivis:
        if fichier in depot.dossiers or fichier == ".":
            return None
        return f"lien mort ou fichier non suivi par git : {cible}"
    if ancre and fichier.lower().endswith(".md") and unquote(ancre) not in depot.ancres(fichier):
        return f"ancre absente : {cible}"
    return None


def controler_documents(depot):
    problemes = []
    for f in depot.documents:
        prose, blocs = analyser(depot.lire(f))
        for n, ligne in enumerate(prose, 1):
            trouves = [m[1] or m[2] for m in LIEN.finditer(ligne)]
            if r := REFERENCE.match(ligne):
                trouves.append(r[1] or r[2])
            problemes += [f"{f}:{n} : {p}" for c in trouves if (p := controler_lien(depot, f, c))]
        if f in depot.generes:
            continue
        for debut, source, fin in blocs:
            corps = re.sub(r"\A\s*---\n.*?\n---\n", "", source, flags=re.S)
            utiles = [x.strip() for x in corps.splitlines() if x.strip() and not x.strip().startswith("%%")]
            manque = []
            if utiles and ACCESSIBLES.match(utiles[0]):
                manque = [c for c in ("accTitle", "accDescr") if not any(x.startswith(c) for x in utiles)]
            suite = next((x for x in prose[fin:] if x.strip()), "")
            if not (SOURCES.match(suite) and LIEN.search(suite)):
                manque.append("ligne « Sources : » avec un lien, sous le diagramme")
            if manque:
                problemes.append(f"{f}:{debut} : diagramme sans {', '.join(manque)}")
    return problemes


def controler_adr(depot):
    problemes, vus = [], {}
    for f in depot.documents:
        m = ADR.search(f)
        if not m:
            continue
        dossier = posixpath.dirname(f)
        if m[1]:
            if autre := vus.get((dossier, m[1])):
                problemes.append(f"{f} : numéro déjà pris par {autre}")
            vus.setdefault((dossier, m[1]), f)
        index = f"{dossier}/README.md"
        if index in depot.suivis and posixpath.basename(f) not in unquote(depot.lire(index)):
            problemes.append(f"{f} : absent de l'index {index}")
    return problemes


def lancer(depot, entree):
    """Sans shell. « python3 » est le Python qui lance ce script : la bonne version, avec les bibliothèques du projet."""
    mots = shlex.split(entree["commande"])
    programme = sys.executable if mots[0] == "python3" else shutil.which(mots[0], path=os.environ.get("PATH"))
    if not programme and "/" in mots[0] and (depot.racine / mots[0]).is_file():
        programme = str(depot.racine / mots[0])
    if not programme:
        return f"« {entree['commande']} » : programme introuvable : {mots[0]}"
    try:
        r = subprocess.run([programme, *mots[1:]], cwd=depot.racine, capture_output=True, text=True,
                           errors="replace", timeout=DELAI)
    except OSError as e:
        return f"« {entree['commande']} » : {e}"
    except subprocess.TimeoutExpired:
        return f"« {entree['commande']} » : plus de {DELAI} s"
    if r.returncode:
        return f"« {entree['commande']} » : code {r.returncode}\n{(r.stderr or r.stdout).strip()[-1000:]}"
    return None


def controler_generes(depot):
    """Régénère, compare, puis remet la copie de travail comme elle était."""
    problemes = []
    for e in depot.reglages["genere"]:
        chemins = {f: depot.racine / f for f in e["fichiers"]}
        avant = {f: (p.read_bytes(), p.stat()) if p.exists() else None for f, p in chemins.items()}
        try:
            # Retirés d'abord : une commande qui n'écrit rien ne doit pas passer pour « à jour ».
            for p in chemins.values():
                p.unlink(missing_ok=True)
            echec = lancer(depot, e)
            apres = {f: p.read_bytes() if p.exists() else None for f, p in chemins.items()}
        finally:
            for f, p in chemins.items():
                if avant[f] is None:
                    p.unlink(missing_ok=True)
                else:
                    p.parent.mkdir(parents=True, exist_ok=True)
                    p.write_bytes(avant[f][0])
                    p.chmod(avant[f][1].st_mode)
                    os.utime(p, ns=(avant[f][1].st_atime_ns, avant[f][1].st_mtime_ns))
        if echec:
            problemes.append(f"génération en échec : {echec}")
            continue
        for f in chemins:
            if apres[f] is None:
                problemes.append(f"{f} : pas écrit par « {e['commande']} »")
            elif avant[f] is None or f not in depot.suivis:
                problemes.append(f"{f} : fichier généré absent de git (lancer « generer », puis committer)")
            elif apres[f].replace(b"\r\n", b"\n") != avant[f][0].replace(b"\r\n", b"\n"):
                problemes.append(f"{f} : périmé (lancer « generer », puis committer)")
    return problemes


def controler(depot, _):
    problemes = controler_documents(depot) + controler_adr(depot) + controler_generes(depot)
    return problemes, f"{len(depot.documents)} documents et {len(depot.generes)} fichiers générés contrôlés."


def generer(depot, _):
    for e in depot.reglages["genere"]:
        for f in e["fichiers"]:
            (depot.racine / f).parent.mkdir(parents=True, exist_ok=True)
    problemes = [p for e in depot.reglages["genere"] if (p := lancer(depot, e))]
    return problemes, f"{len(depot.generes)} fichiers générés."


def diagrammes(depot, _):
    blocs = [(f, debut, source) for f in depot.documents for debut, source, _ in analyser(depot.lire(f))[1]]
    if not blocs:
        return [], "0 diagramme."
    mmdc = shutil.which(os.environ.get("MMDC") or "mmdc")
    if not mmdc:
        return [f"{len(blocs)} diagrammes non vérifiés : mermaid-cli absent "
                "(npm i -D @mermaid-js/mermaid-cli, ou variable MMDC)."], ""
    options = ["-p", os.environ["MMDC_PUPPETEER"]] if os.environ.get("MMDC_PUPPETEER") else []

    with tempfile.TemporaryDirectory() as tmp:
        def rendre(i):
            f, debut, source = blocs[i]
            entree = Path(tmp, f"{i}.mmd")
            sortie = Path(tmp, f"{i}.svg")
            entree.write_text(source, encoding="utf-8")
            try:
                r = subprocess.run([mmdc, "-i", str(entree), "-o", str(sortie), *options], capture_output=True,
                                   text=True, errors="replace", timeout=120)
            except subprocess.TimeoutExpired:
                return f"{f}:{debut} : rendu trop long"
            if r.returncode or not sortie.exists():
                detail = [x for x in (r.stderr or r.stdout).strip().splitlines() if x.strip()][:5]
                return f"{f}:{debut} : " + "\n    ".join(detail or ["rendu en échec"])
            return None

        # Un navigateur par diagramme : quatre à la fois au plus.
        with ThreadPoolExecutor(min(4, os.cpu_count() or 1)) as pool:
            problemes = [p for p in pool.map(rendre, range(len(blocs))) if p]
    return problemes, f"{len(blocs)} diagramme{'s' if len(blocs) > 1 else ''} vérifié{'s' if len(blocs) > 1 else ''}."


def impact(depot, args):
    if args.base.startswith("-"):
        raise Refus(f"Référence invalide : {args.base}")
    changes = lister(depot.racine, "diff", "--name-only", "--no-renames", f"{args.base}...HEAD")
    alertes = []
    for e in depot.reglages["impact"]:
        code = [f for f in changes if any(fnmatch(f, m) for m in e["code"])]
        if code and not any(fnmatch(f, m) for f in changes for m in e["docs"]):
            plus = f" et {len(code) - 3} autres" if len(code) > 3 else ""
            alertes.append(f"{', '.join(code[:3])}{plus} : modifié sans {' ni '.join(e['docs'])}")
    if alertes and not args.strict:
        args.notes = alertes
        return [], ""
    return alertes, "Aucune documentation oubliée d'après les règles d'impact."


def ecrire_sarif(chemin, commande, problemes, notes):
    resultats = []
    for niveau, textes in (("error", problemes), ("note", notes)):
        for texte in textes:
            x = {"ruleId": commande, "level": niveau, "message": {"text": texte}}
            if m := LIEU.match(texte):
                lieu = {"artifactLocation": {"uri": m[1]}}
                if m[2]:
                    lieu["region"] = {"startLine": int(m[2])}
                x["locations"] = [{"physicalLocation": lieu}]
                if texte.startswith(" : ", m.end() - 1):
                    x["message"]["text"] = texte[m.end() + 2:]
            resultats.append(x)
    rapport = {"$schema": "https://json.schemastore.org/sarif-2.1.0.json", "version": "2.1.0",
               "runs": [{"tool": {"driver": {"name": "documenter"}}, "results": resultats}]}
    Path(chemin).parent.mkdir(parents=True, exist_ok=True)
    Path(chemin).write_text(json.dumps(rapport, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sous = p.add_subparsers(dest="commande", required=True)
    commun = argparse.ArgumentParser(add_help=False)
    commun.add_argument("--sarif", metavar="FICHIER", help="écrire aussi le résultat au format SARIF")
    for f in (controler, diagrammes, generer):
        sous.add_parser(f.__name__, parents=[commun]).set_defaults(action=f)
    s = sous.add_parser("impact", parents=[commun])
    s.add_argument("--base", required=True, help="référence git de comparaison, par exemple origin/main")
    s.add_argument("--strict", action="store_true", help="échouer au lieu d'avertir")
    s.set_defaults(action=impact)
    args = p.parse_args(namespace=argparse.Namespace(notes=[]))
    try:
        problemes, bilan = args.action(Depot(), args)
    except Refus as e:
        problemes, bilan = [str(e)], ""
    if args.sarif:
        ecrire_sarif(args.sarif, args.commande, problemes, args.notes)
    if args.notes:
        print("\n".join(f"À vérifier : {x}" for x in args.notes))
    if problemes:
        print("\n".join(f"✖ {x}" for x in problemes), file=sys.stderr)
        return 1
    if bilan:
        print(f"✔ {bilan}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
