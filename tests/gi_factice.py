"""Faux module « gi.repository » pour tester l'extension Nautilus hors Nautilus.

Un MagicMock ne peut pas servir de classe de base (conflit de métaclasse) :
ce factice expose de vraies classes triviales qui enregistrent ce que
l'extension leur demande (MenuItem créés, sous-menus, callbacks « activate »),
ce qui permet d'assertionner la construction des menus sans Nautilus réel.

Ne simule pas Gdk/Gio/GLib : la lecture du presse-papiers (Mimicopy._coller)
reste non testable sans Nautilus réel — voir le docstring de
tests/test_nautilus.py.
"""

import sys
import types


class MenuItem:
    """Enregistre name/label/tip, le callback « activate » et le sous-menu."""

    def __init__(self, name, label, tip):
        self.name = name
        self.label = label
        self.tip = tip
        self.rappel = None
        self.sous_menu = None

    def connect(self, signal, rappel):
        assert signal == "activate", signal
        self.rappel = rappel

    def set_submenu(self, sous_menu):
        self.sous_menu = sous_menu

    def activate(self):
        """Déclenche le callback « activate » (pour les tests)."""
        if self.rappel is not None:
            self.rappel()


class Menu:
    def __init__(self):
        self.items = []

    def append_item(self, item):
        self.items.append(item)


class _GObject:
    pass


class _MenuProvider:
    pass


def installer():
    """Installe le factice dans sys.modules ; renvoie le namespace Nautilus.

    À appeler AVANT d'importer mimicopy_nautilus (qui fait
    « from gi.repository import GObject, Nautilus » en tête de module).
    """
    gi = types.ModuleType("gi")
    repository = types.ModuleType("gi.repository")
    repository.GObject = types.SimpleNamespace(GObject=_GObject)
    repository.Nautilus = types.SimpleNamespace(MenuProvider=_MenuProvider,
                                                MenuItem=MenuItem, Menu=Menu)
    gi.repository = repository
    sys.modules["gi"] = gi
    sys.modules["gi.repository"] = repository
    return repository.Nautilus
