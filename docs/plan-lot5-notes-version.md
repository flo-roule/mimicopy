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

- [ ] `docs/versions.md` existe avec les sections 1.0, 2.0, 2.1 et
      « 2.2 (en préparation) », rédigé depuis les sources du projet.
- [ ] `installer.sh` installe ce fichier dans `$LIB/versions.md`
      (désinstallation : le retire) ; `cs_noyau.py` expose son chemin.
- [ ] `cs_noyau.py` : fonction de chargement/parsing des notes **testable sans
      GTK** (tri des versions, version courante repérée, cas fichier absent /
      invalide gérés sans crash).
- [ ] Fenêtre « Notes de version » : versions triées de la plus récente à la
      plus ancienne, version installée mise en évidence, texte sélectionnable,
      défilement, utilisable au clavier, thèmes clair et sombre respectés
      (aucune couleur en dur), libellés en français.
- [ ] Fenêtre À propos : version + bouton « Voir les nouveautés » ouvrant la
      fenêtre ; menu de l'icône : entrée « Notes de version » ; commande
      `mimicopy --notes-version`.
- [ ] Tests Python unitaires du parsing (nouveau fichier ou extension de
      `tests/test_noyau.py`) : nominal, fichier absent, contenu invalide,
      tri des versions.
- [ ] `tools/check.sh` complet vert ; README documente l'accès aux notes ;
      revue à froid effectuée.

## Journal

- [ ] Cadrage commité.
- [ ] Lot 5 terminé, vérifié, revu à froid et commité.
