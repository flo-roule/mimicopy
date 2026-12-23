#!/usr/bin/env python3
"""Version et changelog d'une application, à partir des messages de commit.

message    vérifie un message (titre et description de PR) lu sur l'entrée standard
preparer   calcule la version, l'écrit et complète CHANGELOG.md (sans committer)
controler  vérifie que les versions et le changelog concordent
"""
import argparse
import datetime
import re
import subprocess
import sys
import tomllib
from pathlib import Path

TYPES = "feat|fix|perf|docs|refactor|test|chore|build|ci|style|revert"
TITRE = re.compile(rf"^(?P<type>{TYPES})(\([^)]*\))?(?P<rupture>!)?: (?P<sujet>.+)$")
AVEC_PHRASE = {"feat", "fix", "perf", "revert"}
RUBRIQUES = ("Important", "Nouveautés", "Corrections", "Améliorations")
ENTETE = "# Nouveautés\n\n<!-- Généré par publier.py : ne pas modifier à la main. -->\n"


class Refus(Exception):
    pass


def git(*a):
    r = subprocess.run(["git", *a], capture_output=True, text=True)
    if r.returncode:
        raise Refus(r.stderr.strip())
    return r.stdout


def lire_message(message):
    titre = message.strip().split("\n")[0]
    m = TITRE.match(titre)
    if not m:
        raise Refus(f"Titre hors format « type: sujet » : {titre}")
    phrases = [p.strip() for p in re.findall(r"^Changelog:(.*)$", message, re.M) if p.strip()]
    rupture = bool(m["rupture"]) or "BREAKING CHANGE:" in message
    if not phrases and (rupture or m["type"] in AVEC_PHRASE):
        raise Refus(f"Ligne « Changelog: … » absente : {titre}")
    return m["type"], rupture, [p for p in phrases if p.lower() != "aucun"], titre


def versions():
    try:
        config = tomllib.loads(Path(".publication.toml").read_text(encoding="utf-8"))["version"]
    except (OSError, KeyError, tomllib.TOMLDecodeError) as e:
        raise Refus(f".publication.toml illisible : {e}") from e
    trouvees = []
    for c in config:
        chemin = Path(c["fichier"])
        texte = chemin.read_text(encoding="utf-8")
        ms = list(re.finditer(c["motif"], texte, re.M))
        if len(ms) != 1 or not re.fullmatch(r"\d+\.\d+\.\d+", ms[0][1]):
            raise Refus(f"{chemin} : le motif doit désigner une seule version X.Y.Z")
        trouvees.append((chemin, texte, ms[0]))
    if len({m[1] for _, _, m in trouvees}) != 1:
        raise Refus("Versions différentes : " + ", ".join(f"{p}={m[1]}" for p, _, m in trouvees))
    return trouvees


def preparer(depuis):
    if git("branch", "--show-current").strip() in ("main", "master", ""):
        raise Refus("Préparer la publication sur une branche dédiée.")
    if git("status", "--porcelain").strip():
        raise Refus("La copie de travail a des modifications non committées.")
    fichiers = versions()
    actuelle = fichiers[0][2][1]
    if not depuis:
        depuis = f"v{actuelle}"
        if not git("tag", "--list", depuis).strip():
            raise Refus(f"Tag {depuis} absent : préciser --depuis <commit>.")
    entrees = {r: [] for r in RUBRIQUES}
    niveau, erreurs = 0, []
    for message in git("log", "--reverse", "--no-merges", "--format=%B%x00", f"{depuis}..HEAD").split("\x00"):
        if not message.strip():
            continue
        try:
            genre, rupture, phrases, _ = lire_message(message)
        except Refus as e:
            erreurs.append(str(e))
            continue
        if genre in AVEC_PHRASE or rupture:
            niveau = max(niveau, 3 if rupture else 2 if genre == "feat" else 1)
        rubrique = ("Important" if rupture else "Nouveautés" if genre == "feat"
                    else "Corrections" if genre in ("fix", "revert") else "Améliorations")
        entrees[rubrique] += phrases
    if erreurs:
        raise Refus("\n".join(erreurs))
    if not niveau or not any(entrees.values()):
        raise Refus("Rien à publier pour l'utilisateur.")
    a, b, c = map(int, actuelle.split("."))
    nouvelle = {3: f"{a + 1}.0.0", 2: f"{a}.{b + 1}.0", 1: f"{a}.{b}.{c + 1}"}[niveau]
    section = f"## {nouvelle} ({datetime.date.today().isoformat()})\n"
    for r in RUBRIQUES:
        if entrees[r]:
            section += f"\n### {r}\n\n" + "".join(f"- {p}\n" for p in entrees[r])
    journal = Path("CHANGELOG.md")
    ancien = journal.read_text(encoding="utf-8") if journal.exists() else ENTETE
    tete, separateur, reste = ancien.partition("\n## ")
    texte = tete.rstrip() + "\n\n" + section + ("\n## " + reste if separateur else "")
    for chemin, contenu, m in fichiers:
        chemin.write_text(contenu[:m.start(1)] + nouvelle + contenu[m.end(1):], encoding="utf-8")
    journal.write_text(texte, encoding="utf-8")
    print(nouvelle)


def controler():
    version = versions()[0][2][1]
    m = re.search(r"^## (\S+)", Path("CHANGELOG.md").read_text(encoding="utf-8"), re.M)
    if not m or m[1] != version:
        raise Refus(f"Version {version}, changelog {m[1] if m else 'vide'}.")
    print(version)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("action", choices=("message", "preparer", "controler"))
    ap.add_argument("--depuis", help="commit de départ quand il n'y a pas encore de tag")
    args = ap.parse_args()
    try:
        if args.action == "message":
            lire_message(sys.stdin.read())
        elif args.action == "preparer":
            preparer(args.depuis)
        else:
            controler()
    except (Refus, OSError) as e:
        print(e, file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
