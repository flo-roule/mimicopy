# Plan : version unique, version visible et « Nouveautés »

Validé le 23/12/2026. Base : `origin/main` (468b6a8). Effort : M.
Mimicopy sert d'essai au skill « publication » (règles de version et de changelog).

Objectif : un seul numéro de version, visible partout où il aide à situer un
retour, et un changelog lisible par l'utilisateur dans l'application.

## Lots et critères d'acceptation

### 1. Version unique (2.2.0)

- [x] `.publication.toml` déclare `app/cs_noyau.py`, `moteur/Cargo.toml` et
      `moteur/Cargo.lock` ; `publier.py controler` affiche 2.2.0.
- [x] Un écart entre deux emplacements fait échouer `controler`.
- [x] `installer.sh` lit la version dans `cs_noyau.py` ; ni lui ni le README ne
      répètent le numéro courant.

### 2. Version visible

- [x] Commit étiqueté `vX.Y.Z` sans modification : `2.2.0`. Sinon
      `2.2.0+468b6a8`, suivi de `.modifie` si des fichiers suivis ont changé.
- [x] Lancement depuis les sources : `2.2.0+sources`. Archive sans dépôt git :
      version seule. Commit illisible : `2.2.0+inconnu`.
- [x] « À propos » affiche cette version, sélectionnable.
- [x] `mimicopy --version` répond sans écran ni instance ouverte et donne aussi la
      version du moteur.
- [x] Historique : champ `application` ; le champ `version` (format) reste à 1 ;
      un ancien historique reste lisible.
- [x] Export CSV : colonne « version de Mimicopy » ajoutée à la fin.

### 3. Nouveautés

- [x] `CHANGELOG.md` remplace `docs/versions.md`, est installé à côté de
      l'application et retiré à la désinstallation ; l'ancien `versions.md` est
      retiré à la mise à jour.
- [x] Rubriques et dates lisibles, version installée signalée, message si le
      fichier manque ; aucun accès réseau.
- [x] `--nouveautes` ouvre l'écran ; `--notes-version` marche toujours.

### 4. Contrôles

- [x] `tools/publier.py` : copie du script du skill, à l'identique.
- [x] `tools/check.sh` : `controler` toujours bloquant ; `message` bloquant sur
      une PR testée par Testos, sinon « -- ignoré : ».

## Démarrer le changelog

Les sections 2.2.0 et antérieures sont rédigées à la main à partir de
`docs/versions.md`. Les phrases des changements suivants (#8 à #11) sont dans la
PR de ce chantier. Première publication : `preparer --depuis 468b6a8`.

Titre et lignes à mettre dans la PR (GitHub doit être réglé sur `PR_TITLE` et
`PR_BODY` avant la fusion, sinon elles sont perdues) :

```
feat: rendre la version visible et livrer les nouveautés

Changelog: Une simulation montre ce qu'une copie, un déplacement ou un miroir ferait, sans rien modifier.
Changelog: L'écran « Nouveautés » présente les changements de chaque version par rubrique, avec leur date.
Changelog: La version de Mimicopy s'affiche dans « À propos », dans l'historique et dans l'export, avec un repère précis entre deux versions.
Changelog: L'état de chaque sauvegarde retrouvée se lit dès l'ouverture de la fenêtre de restauration.
Changelog: Une commande incorrecte dans le terminal est signalée comme une erreur.
```

## Points d'attention

- `vibe/refonte-ui` réécrit « À propos » et « Notes de version » : au rebase,
  reprendre `N.version_affichee()`, `CHANGELOG.md` et les rubriques.
- La version de l'application est transmise au moteur par la variable
  `MIMICOPY_APPLICATION`, pas par une option : un moteur plus ancien resté dans
  `bin/` refuserait l'option et toutes les copies échoueraient.
