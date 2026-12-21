"""Harnais : exécute l'extension Nautilus dans un interpréteur neuf.

Lancé en sous-processus par tests/test_nautilus.py (scénario en argv[1]) pour
tester le mécanisme réel d'import de cs_noyau (sys.path + dossier lib déduit
de PROGRAMME) dans les mêmes conditions qu'un processus Nautilus :
interpréteur frais, HOME/XDG_* fournis par l'environnement, et dossier app/
ABSENT de sys.path — l'extension est importée depuis une copie placée dans un
dossier d'extensions factice (variable MIMICOPY_TEST_EXTENSIONS), comme
installer.sh la copie dans ~/.local/share/nautilus-python/extensions. cs_noyau
n'est donc importable que depuis le dossier lib déduit de PROGRAMME.

Scénarios :
  config          — affiche ext.config() en JSON sur stdout ;
  menus CHEMINS   — CHEMINS = liste JSON de chemins ; affiche en JSON les
                    menus fichiers et fond construits pour ces chemins.
"""

import json
import os
import sys

ICI = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, ICI)  # gi_factice
sys.path.insert(0, os.environ["MIMICOPY_TEST_EXTENSIONS"])  # l'extension, copiée

import gi_factice  # noqa: E402

gi_factice.installer()  # avant l'import de l'extension (gi en tête de module)

import mimicopy_nautilus as ext  # noqa: E402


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


def _description(items):
    return [{
        "nom": it.name,
        "label": it.label,
        "sous_menu": [s.label for s in it.sous_menu.items] if it.sous_menu else None,
    } for it in items]


def main():
    scenario = sys.argv[1]
    if scenario == "config":
        print(json.dumps(ext.config()))
    elif scenario == "menus":
        chemins = json.loads(sys.argv[2])
        provider = ext.Mimicopy()
        sortie = {
            "fichiers": _description(provider.get_file_items([_Fichier(c) for c in chemins])),
            "fond": _description(provider.get_background_items(_Fichier(chemins[0]))),
        }
        print(json.dumps(sortie))
    else:
        raise SystemExit(f"scénario inconnu : {scenario}")


main()
