"""Harnais : exécute DialogueConflits.valider dans un interpréteur neuf.

Lancé en sous-processus par tests/test_noyau.py (TestDialogueConflitsSimulation)
pour tester l'arbitrage « config.json en simulation » (lot D2, après revue à
froid) dans les mêmes conditions qu'un processus réel : interpréteur FRAIS —
le faux module « gi » installé dans sys.modules par tests/test_nautilus.py au
moment de la découverte ne pollue pas celui-ci — et vrai GTK 4 importé SANS
display (aucun widget n'est instancié : valider est appelée comme méthode non
liée sur une doublure SimpleNamespace + fausses cases).

argv : harness_dialogue_conflits.py SIMULATION RETENIR   (« 0 » ou « 1 »)
Sortie : une ligne JSON sur stdout :
  {"enregistrer_config_appele": bool, "cfg_conflit": str|null,
   "cfg_conflit_different": str|null, "repondu": bool, "ligne_stdin": str}
Code de sortie 3 si cs_app n'est pas importable (GTK 4 absent) — le parent
transforme cela en skip avec la raison.
"""

import io
import json
import os
import sys
import types
from unittest import mock

ICI = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(ICI, "..", "app"))

import cs_noyau as N  # noqa: E402

try:
    import cs_app
except Exception as e:  # gi absent, GTK 4 absent…
    print(json.dumps({"erreur_import": f"{type(e).__name__}: {e}"}))
    sys.exit(3)


class _Case:
    """Doublure de CheckButton/DropDown (get_active / get_selected)."""

    def __init__(self, actif=False, selected=0):
        self._actif = actif
        self._selected = selected

    def get_active(self):
        return self._actif

    def get_selected(self):
        return self._selected


class _Proc:
    """Moteur factice : stdin capture la réponse envoyée (envoyer garde sur poll)."""

    def __init__(self):
        self.stdin = io.StringIO()

    def poll(self):
        return None


def main():
    simulation = sys.argv[1] == "1"
    retenir = sys.argv[2] == "1"
    tache = N.Tache("copier", ["/src/a"], "/dst",
                    {"simulation": True} if simulation else {})
    tache.proc = _Proc()
    dialogue = types.SimpleNamespace(
        choix={"ecraser": _Case(actif=True)},  # radio « ecraser » active
        dd_diff=_Case(selected=0),              # DIFFERENTS[0] = « renommer »
        retenir=_Case(actif=retenir),
        tache=tache,
        repondu=False,
        destroy=lambda: None,
    )
    with mock.patch.object(N, "enregistrer_config") as espion:
        cs_app.DialogueConflits.valider(dialogue, None)
    cfg = espion.call_args[0][0] if espion.called else None
    print(json.dumps({
        "enregistrer_config_appele": espion.called,
        "cfg_conflit": cfg.get("conflit") if cfg else None,
        "cfg_conflit_different": cfg.get("conflit_different") if cfg else None,
        "repondu": dialogue.repondu,
        "ligne_stdin": tache.proc.stdin.getvalue(),
    }))


if __name__ == "__main__":
    main()
