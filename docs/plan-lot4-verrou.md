# Lot 4 — Verrou interprocessus

Base : branche `vibe/lots-2-3-robustesse` (PR #5, lots 2 et 3 commités).
Effort : L (concurrence, FFI unsafe minimal, protocole d'événements).

Objectif : deux moteurs externes ne doivent plus écrire sur les mêmes
destinations sans se coordonner (limite connue du README et du plan lot 1).

## Conception validée par l'utilisateur

- **Granularité** : verrou **par destination**, fichier dans
  `XDG_RUNTIME_DIR/mimicopy/verrous/` (repli : `/tmp/mimicopy-<uid>/verrous/`),
  nommé par hash du chemin canonique de la destination (`DefaultHasher`, std).
- **Primitives** : `flock(2)` via déclaration `extern "C"` (aucune dépendance
  externe, unsafe minimal et justifié). Libération automatique à la mort du
  processus : pas de verrou obsolète.
- **copier / deplacer** : verrou **exclusif** (LOCK_EX).
- **verifier** : verrou **partagé** (LOCK_SH) sur chaque chemin racine vérifié —
  plusieurs vérifications parallèles possibles, bloquées pendant une copie
  (évite les faux « corrompu » sur fichier en cours d'écriture).
- **Attente** : boucle `LOCK_NB` + sommeil court en surveillant l'annulation ;
  événement JSON visible pendant l'attente ; l'attente doit être **visible dans
  l'UI** sans réécrire l'interface (réutiliser le mécanisme d'affichage
  d'attente existant ou ajouter un champ dédié sobre).
- **Annulation pendant l'attente** : possible, code de retour 2 comme une
  annulation normale.

## Limites assumées (à documenter README + plan)

- Le verrou coordonne les processus **de la même machine** uniquement.
- Chevauchements **parent/enfant** non détectés : le hash porte sur le chemin
  canonique exact ; copier vers `/dest` et vérifier `/dest/fichier.txt`
  n'entrent pas en conflit. Le cas principal visé (deux copies vers le même
  dossier) est couvert.
- `verifier` sans argument (depuis `--attendu`) : verrou partagé sur chaque
  chemin listé.

## Critères d'acceptation

- [ ] Deux `copier` vers la **même** destination ne s'exécutent pas
      simultanément : le second émet un événement d'attente visible, puis
      termine après le premier ; aucun entrelacement d'écritures.
- [ ] Deux `copier` vers des destinations **différentes** ne se bloquent pas.
- [ ] Un `copier` annulé **pendant l'attente du verrou** sort en code 2.
- [ ] Deux `verifier` parallèles sur le même chemin ne se bloquent pas
      (verrou partagé) ; un `verifier` pendant un `copier` sur ce chemin
      attend la fin de la copie.
- [ ] L'attente du verrou est visible dans l'app Python (affichage sobre,
      réutilisant l'existant).
- [ ] Tests Rust dédiés (nouveau fichier `moteur/tests/verrou.rs`) prouvés
      rouges sur le code sans verrou pour les scénarios d'exclusion, verts
      après ; harnais `BacASable` existant (XDG_RUNTIME_DIR isolé).
- [ ] README mis à jour : la limite « Ne lancez pas deux moteurs sur les
      mêmes destinations » est remplacée par le comportement réel + limites
      ci-dessus ; doc `//!` de `main.rs` complétée.
- [ ] Pipeline `tools/check.sh` complet vert ; revue à froid effectuée.

## Journal

- [ ] Cadrage commité.
- [ ] Lot 4 terminé, vérifié, revu à froid et commité.
