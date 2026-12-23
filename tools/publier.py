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
REVERT = re.compile(r'^Revert "(?P<sujet>.+)"')  # titre écrit par git et GitHub
PHRASE = re.compile(r"^Changelog(?:\((?P<type>[^)]*)\))?:(?P<texte>.*)$")
# Fin d'une phrase repliée : ligne vide, puce, titre, séparateur ou mention finale (Co-authored-by: …).
FIN_PHRASE = re.compile(r"^(\s*$|[*-]\s|-{3}|#+\s|BREAKING CHANGE:|[A-Z]\w*(-\w+)+: )")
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


def lire_phrases(message, genre):
    """Couples (type, phrase). GitHub replie les longues lignes à la fusion : on les recolle."""
    phrases, ouverte = [], False
    for ligne in message.splitlines():
        m = PHRASE.match(ligne)
        if m:
            if m["type"] is not None and m["type"] not in AVEC_PHRASE:
                raise Refus(f"Type inconnu : Changelog({m['type']}), attendu {', '.join(sorted(AVEC_PHRASE))}.")
            phrases.append([m["type"] or genre, m["texte"].strip()])
            ouverte = phrases[-1][1].lower() != "aucun"
        elif ouverte and not FIN_PHRASE.match(ligne):
            phrases[-1][1] = f"{phrases[-1][1]} {ligne.strip()}".strip()
        else:
            ouverte = False
    return [(t, p) for t, p in phrases if p]


def lire_message(message):
    titre = message.strip().splitlines()[0] if message.strip() else ""
    m = TITRE.match(titre)
    if not m and not REVERT.match(titre):
        raise Refus(f"Titre hors format « type: sujet » : {titre}")
    genre = m["type"] if m else "revert"
    phrases = lire_phrases(message, genre)
    rupture = bool(m and m["rupture"]) or "BREAKING CHANGE:" in message
    if not phrases and (rupture or genre in AVEC_PHRASE):
        raise Refus(f"Ligne « Changelog: … » absente : {titre}")
    return genre, rupture, [(t, p) for t, p in phrases if p.lower() != "aucun"], titre


def rubrique(genre, rupture):
    return ("Important" if rupture else "Nouveautés" if genre == "feat"
            else "Corrections" if genre in ("fix", "revert") else "Améliorations")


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
    if git("status", "--porcelain", "--untracked-files=no").strip():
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
        for g in [genre, *(t for t, _ in phrases)]:
            if g in AVEC_PHRASE or rupture:
                niveau = max(niveau, 3 if rupture else 2 if g == "feat" else 1)
        for g, phrase in phrases:
            entrees[rubrique(g, rupture)].append(phrase)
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
    contenus = {chemin: contenu for chemin, contenu, _ in fichiers}
    # De la fin vers le début : les positions restent justes si un fichier porte plusieurs versions.
    for chemin, _, m in sorted(fichiers, key=lambda f: f[2].start(1), reverse=True):
        contenus[chemin] = contenus[chemin][:m.start(1)] + nouvelle + contenus[chemin][m.end(1):]
    for chemin, contenu in contenus.items():
        chemin.write_text(contenu, encoding="utf-8")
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
