# Lot 5 — Notes de version dans l'application

Base : branche `vibe/lots-2-3-robustesse` (PR #5). Effort : M.
Choix UX validé par l'utilisateur : **fenêtre dédiée + À propos enrichi**,
pas d'affichage automatique.

Objectif : afficher la version installée et les évolutions version par
version, dans l'application.

## Conception validée

- **Source** : nouveau fichier `docs/versions.md` dans le dépôt, **installé**
  par `installer.sh` dans `~/.local/lib/mimicopy/versions.md` (à côté de
  cs_app.py). L'app le lit au runtime : les notes suivent les releases sans
  toucher au code. Repli sobre si le fichier est absent ou illisible.
- **Accès** : nouvelle fenêtre « Notes de version » ouverte depuis (a) la
  fenêtre À propos (bouton « Voir les nouveautés »), (b) le menu de l'icône
  de la barre du haut (nouvelle entrée + commande `--notes-version`).
- **Contenu** : versions de la plus récente à la plus ancienne, version
  installée mise en évidence. parsing ligne par ligne d'un sous-ensemble
  markdown sobre (titres de version, paragraphes, listes à puces) — pas de
  parser markdown complet.
- **Contenu initial** : 1.0, 2.0, 2.1 reconstitués depuis l'historique git et
  le README ; section « 2.2 (en préparation) » listant les changements de la
  branche (lots 2, 3, 4) — ils existent dans le code de la branche. Le bump
  de `VERSION` / Cargo.toml reste une décision de release de l'utilisateur.

## Critères d'acceptation

- [x] `docs/versions.md` existe avec les sections 1.0, 2.0, 2.1 et
      « 2.2 (en préparation) », rédigé depuis les sources du projet.
- [x] `installer.sh` installe ce fichier dans `$LIB/versions.md`
      (désinstallation : le retire) ; `cs_noyau.py` expose son chemin.
- [x] `cs_noyau.py` : fonction de chargement/parsing des notes **testable sans
      GTK** (tri des versions, version courante repérée, cas fichier absent /
      invalide gérés sans crash).
- [x] Fenêtre « Notes de version » : versions triées de la plus récente à la
      plus ancienne, version installée mise en évidence, texte sélectionnable,
      défilement, utilisable au clavier, thèmes clair et sombre respectés
      (aucune couleur en dur), libellés en français.
- [x] Fenêtre À propos : version + bouton « Voir les nouveautés » ouvrant la
      fenêtre ; menu de l'icône : entrée « Notes de version » ; commande
      `mimicopy --notes-version`.
- [x] Retouches de revue : accès au texte complet de la licence rétabli
      (`LICENSE` installé dans `$LIB/LICENSE`, retiré à la désinstallation ;
      bouton « Licence » dans « À propos » ouvrant `FenetreLicence`, repli
      sobre si absent) ; Échap ferme les fenêtres Notes de version, Licence
      et À propos (`fermer_sur_echap()` mutualisé).
- [x] Tests Python unitaires du parsing (nouveau fichier ou extension de
      `tests/test_noyau.py`) : nominal, fichier absent, contenu invalide,
      tri des versions.
- [ ] `tools/check.sh` complet vert ; README documente l'accès aux notes ;
      revue à froid effectuée. (check.sh vert et README à jour au moment de
      la livraison du lot ; la revue à froid reste à la charge de l'agent
      principal — case laissée décochée à cet effet, cf. journal.)

## Journal

- [x] Cadrage commité.
- [ ] Lot 5 terminé, vérifié, revu à froid et commité.
- Lot 5 implémenté et vérifié (non commité à dessein) : 69 tests unitaires
  Python verts (dont 18 nouveaux tests de parsing dans `tests/test_notes.py`
  et 1 test installateur versions.md installé/retiré), `ruff check app/ tests/`
  vert, `py_compile` OK sur les trois modules, `bash -n installer.sh` OK,
  `tools/check.sh` complet vert. Format de `docs/versions.md` choisi et
  documenté en tête de fichier : titres de version `## <numéro>` (numéro en
  tête de titre, précision possible entre parenthèses), contenu en paragraphes
  et listes à puces. L'UI n'a pas pu être lancée graphiquement dans
  l'environnement de travail : vérifier à la revue la fenêtre « Notes de
  version », le bouton « Voir les nouveautés » et l'entrée du menu de l'icône.
  Points signalés pour la revue : (a) la fenêtre « À propos » est désormais une
  fenêtre dédiée (`FenetreAPropos`) plutôt que `Gtk.AboutDialog`, qui ne permet
  pas d'y ajouter un bouton ; (b) la section 2.2 mentionne aussi le
  lot 5 lui-même (notes de version), en plus des lots 2/3/4 listés.
- Retouches de revue (arbitrées par l'agent principal, non commitées) :
  - **Licence** : la régression d'accès au texte complet (l'ancien
    `Gtk.AboutDialog` via `set_license_type`) est corrigée — `installer.sh`
    installe le `LICENSE` de la racine dans `$LIB/LICENSE` (retiré à la
    désinstallation), `cs_noyau.py` expose `LICENCE` + `charger_licence()`
    (sans GTK, repli sobre « » si absent/illisible), et `FenetreAPropos` a un
    bouton « Licence » ouvrant `FenetreLicence` (même pattern que
    `FenetreNotesVersion` : ScrolledWindow, label sélectionnable, Échap,
    thème respecté). Texte non embarqué dans le code (pas de duplication avec
    LICENSE). Tests : installateur installé/retiré + 6 tests de lecture dans
    `tests/test_notes.py`.
  - **Échap** : gestion mutualisée (`fermer_sur_echap()` dans cs_app.py)
    appliquée à `FenetreNotesVersion`, `FenetreLicence` et `FenetreAPropos`.
  - **Journal obsolète corrigé** : l'ancienne note « les protections du lot 1
    ne figurent pas dans docs/versions.md » est **obsolète** — l'agent
    principal a depuis ajouté les protections anti-pertes de données du lot 1
    (PR #4) à la section 2.2 de `docs/versions.md`, ainsi qu'une convention de
    numérotation documentée en tête de fichier. Il ne reste que les points
    (a) et (b) de l'entrée ci-dessus.
  - Vérifications après retouches : 76 tests unitaires Python verts,
    `ruff check app/ tests/` vert, `py_compile` OK, `bash -n installer.sh` OK,
    `tools/check.sh` complet vert. Toujours pas de lancement graphique de
    l'UI dans l'environnement de travail (à vérifier à la revue : bouton
    « Licence », fenêtre de licence, Échap sur les trois fenêtres).
