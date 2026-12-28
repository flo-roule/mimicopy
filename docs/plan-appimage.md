# Plan : livrer Mimicopy en AppImage

État : proposé le 28 décembre 2026, à valider avant tout code.

## Objectif

Un seul fichier `Mimicopy-X.Y.Z-x86_64.AppImage`, qui s'ouvre sans sudo et peut ajouter puis retirer lui-même le menu, l'icône
de la barre du haut et le clic droit de Fichiers.

## Ce qui bloque aujourd'hui

| Constat | Où | Conséquence dans une AppImage |
|---|---|---|
| L'icône et le démarrage automatique visent `~/.local/bin/mimicopy-icone` | [cs_app.py](../app/cs_app.py), `autostart` | Rien ne se lance sans `installer.sh` |
| L'icône et le clic droit visent `~/.local/bin/mimicopy` | [cs_icone.py](../app/cs_icone.py), [mimicopy_nautilus.py](../app/mimicopy_nautilus.py) | Même effet |
| Le clic droit importe `cs_noyau` depuis `~/.local/lib/mimicopy` | [mimicopy_nautilus.py](../app/mimicopy_nautilus.py), `noyau` | Réglages lus sans validation |
| `Adw.WrapBox` demande libadwaita 1.7 | [cs_app.py](../app/cs_app.py) | Ubuntu 24.04 (libadwaita 1.5) exclu |

Mesuré avec une AppImage d'essai : quand le programme principal se ferme, son dossier de montage disparaît, même si un
processus détaché s'en sert encore. L'icône doit donc être lancée par le fichier AppImage (`$APPIMAGE`), jamais par un chemin
du montage.

## Risques

1. **AppImage déplacée ou supprimée** : le menu, l'icône et le clic droit visent un fichier absent.
2. **Deux installations** : `installer.sh` et l'AppImage écrivent aux mêmes endroits.
3. **Copie en cours pendant une mise à jour** : remplacer le fichier ouvert ne doit pas interrompre une copie.

## Choix à valider

| Choix | Options | Recommandation |
|---|---|---|
| Contenu | **A.** Python et GTK du système, fichier léger. **B.** Tout inclus, fichier lourd, thème et accès aux partages à revérifier | **A** : l'application est déjà liée au bureau GNOME |
| Plancher | **A.** Ubuntu 26.04. **B.** Ubuntu 24.04, en remplaçant `Adw.WrapBox` | **A** : B demande de refaire la mise en page étroite |
| Ajout au menu | **A.** Sur demande (bouton et `--integrer`). **B.** Au premier lancement | **A** : rien n'est écrit sans accord |
| `installer.sh` | **A.** Gardé une version, puis retiré. **B.** Retiré tout de suite | **A** : laisse le temps de passer à l'AppImage |

## Lot 1 : un programme qui ne dépend plus de son emplacement (moyen)

Fichiers : `app/`, `tests/`.

- [ ] Une seule fonction donne la commande à lancer : `$APPIMAGE` s'il est défini, sinon le lanceur actuel.
- [ ] `mimicopy --icone` lance l'icône ; `cs_app.py`, `cs_icone.py` et le démarrage automatique passent par cette fonction.
- [ ] Un chemin avec espaces, accents ou guillemets donne un fichier `.desktop` valide.
- [ ] `APPIMAGE`, `APPDIR`, `ARGV0` et `OWD` ne sont pas transmis aux autres programmes lancés.
- [ ] Installation par `installer.sh` : comportement inchangé, tests existants verts sans modification.

## Lot 2 : construire le fichier (moyen)

Fichiers : `tools/construire-appimage.sh`, `livraison/` (AppRun, `.desktop`), `.gitignore`.

- [ ] Moteur compilé et image assemblée dans un conteneur Ubuntu 26.04.
- [ ] appimagetool 1.9.1 et type2-runtime 20251108 : empreintes SHA-256 contrôlées, arrêt si elles diffèrent.
- [ ] La construction échoue si un binaire exige une glibc plus récente que celle du plancher.
- [ ] `--version` donne la version, le commit et la version du moteur, sans écran.
- [ ] GTK, libadwaita ou `python3-gi` absent : message lisible avec la commande d'installation, code de retour non nul.
- [ ] Licence et nouveautés sont dans l'image.

## Lot 3 : menu, icône et clic droit réversibles (grand)

Maquette du réglage à valider avant le code.

- [ ] `--integrer` ajoute le menu, les icônes et le clic droit ; `--retirer` enlève exactement ce qui a été ajouté.
- [ ] Un fichier qui ne vient pas de Mimicopy n'est jamais écrasé.
- [ ] Le clic droit garde une copie de `cs_noyau` hors du montage et la tient à la même version que l'application.
- [ ] AppImage déplacée : les chemins sont corrigés au lancement suivant. AppImage absente : le clic droit n'affiche rien.
- [ ] `python3-nautilus` ou l'extension AppIndicator absents : signalés, avec la commande d'installation.
- [ ] Une installation faite par `installer.sh` est reprise ; réglages et historique sont conservés.

## Lot 4 : vérifier et documenter (petit)

- [ ] Ubuntu 26.04 vierge : installation des paquets, puis `--version` et une copie vérifiée, avec et sans FUSE.
- [ ] Essai à la main sur un vrai bureau : fenêtre, icône, clic droit, partage réseau, clé USB.
- [ ] Remplacer l'AppImage pendant une copie ne l'interrompt pas.
- [ ] README à jour : installation, plancher, retrait. Réglages de build du projet à jour dans Baguette.

## Validation

`tools/check.sh` vert à chaque lot, tests écrits d'abord pour les lots 1 et 3.

## Hors périmètre

Mise à jour automatique, processeurs ARM, publication d'une version (sur demande).
