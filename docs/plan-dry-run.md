# Plan — Dry-run (mode simulation) de Mimicopy

Statut : cadrage soumis à validation utilisateur. Aucune implémentation
avant validation.

## Objectif

Permettre de voir ce qu'une opération **aurait** faite sans rien écrire :
aucune création, modification ou suppression de fichier (destination,
backups `.mimicopy-backup-*`, temporaires), aucune écriture d'état ou
d'historique. Les actions qui auraient été entreprises sont émises en
JSON Lines. Le code de retour reflète ce que le mode réel aurait produit.

## Choix de cadrage proposés (à valider)

1. **Nom du flag** : `--simulation` (cohérent avec les flags français
   existants : `--vers`, `--conflit`, `--liste`, `--miroir`, `--limite`).
2. **Périmètre moteur** : `copier`, `deplacer`, `miroir`. `verifier` ne
   écrivant jamais rien, la combinaison `verifier --simulation` est
   **refusée explicitement (code 64)** plutôt qu'acceptée sans effet
   (leçon du fix `--limite` du lot 7).
3. **Questions interactives** (conflits, miroir, backups orphelins) :
   **posées comme en réel**, et la simulation suit les réponses de
   l'utilisateur (fidélité du scénario simulé).
4. **Verrou de destination** : **pris comme en réel** (exclusif pour
   copier/deplacer/miroir) pendant toute la simulation — la simulation
   reflète les attendus réels et ne fausse pas les mesures. Limite
   documentée : une simulation longue bloque les vraies opérations sur
   la destination (attente visible et annulable, comme aujourd'hui).
5. **Sortie** : flux d'événements JSON existant inchangé, **plus un
   événement `action` par opération qui aurait été faite** (type :
   copier / supprimer-source / renommer / supprimer-miroir /
   restaurer-backup / supprimer-backup, chemins source et destination,
   empreinte le cas échéant). Résumé final identique au mode réel.
6. **Code de retour** : **identique** au mode réel sur les mêmes entrées
   (une simulation qui aurait échoué retourne le même code non nul).
7. **Côté application (lot D2)** : tâche « simulation » dans la file
   d'attente avec affichage distinct, questions posées via les dialogues
   existants, **aucun enregistrement dans l'historique** ni dans
   l'état persistant.
8. **Backups orphelins en simulation** : la question est posée, les
   actions (restauration/suppression) sont émises comme « aurait fait »,
   rien n'est exécuté.

## Critères d'acceptation (testables)

- CA1 : `mimicopy copier --simulation --vers D fichiers…` ne crée, ne
  modifie et ne supprime **aucun** fichier (comparaison d'arborescence
  complète avant/après, fichiers cachés inclus, dans D et dans le
  dossier de travail).
- CA2 : la sortie contient un événement `action` par opération qui
  aurait été faite, avec les chemins exacts (y compris renommages en
  cas de conflit « renommer » et suppressions en miroir).
- CA3 : code de retour identique entre `--simulation` et mode réel sur
  les mêmes entrées : cas nominal, source absente, destination
  inutilisable, corruption détectée, conflit avec chaque politique
  (`ignorer`, `ecraser`, `renommer`, `demander`).
- CA4 : aucune écriture d'état/historique côté moteur ; côté app,
  la tâche simulation n'apparaît pas dans l'historique après coup.
- CA5 : les questions interactives sont posées en simulation et les
  réponses sont honors dans les actions émises (ex. conflit « demander »
  → réponse « ecraser » → action « aurait écrasé » émise, rien écrit).
- CA6 : le verrou de destination est bien pris pendant la simulation
  (test : une vraie opération sur la même destination attend pendant
  la simulation, puis reprend).
- CA7 : `verifier --simulation` est refusé avec code 64 et message
  explicite ; `deplacer --simulation` émet l'action « aurait supprimé
  la source » sans la supprimer.
- CA8 : `miroir --simulation` pose la question miroir, émet les
  suppressions « aurait supprimé » sans rien supprimer ; refus de
  confirmation = aucune action de suppression émise.

## Découpage en lots proposé

- **Lot D1 — Moteur** (`--simulation` copier/deplacer/miroir, émission
  des actions, zéro effet de bord, code de retour identique, refus
  verifier) : fichiers `moteur/src/main.rs`, `moteur/src/operation.rs`,
  nouveau fichier de tests d'intégration dédié. Critères : CA1, CA2,
  CA3, CA6, CA7, CA8 côté moteur. Effort : L.
- **Lot D2 — Application** (tâche simulation dans la file, affichage
  distinct, dialogues réutilisés, pas d'historique) : fichiers
  `app/cs_noyau.py`, `app/cs_app.py`, `tests/test_noyau.py`. Critères :
  CA4, CA5 côté app. Effort : M.
- **Lot D3 — Documentation et finition** : README (section usage),
  `docs/versions.md` (section de la prochaine version), aide `--help`.
  Critère : doc exacte par rapport au code. Effort : S.

Chaque lot : tests rouge d'abord, pipeline `tools/check.sh` vert,
revue à froid avant commit, commit conventionnel séparé, travail sur
branche dédiée (celle-ci) avec PR à la fin.

## Questions ouvertes pour l'utilisateur

- Validation des choix 1 à 8 ci-dessus (notamment : nom du flag,
  verrou pris pendant la simulation, refus de `verifier --simulation`,
  périmètre app inclus dès le départ).
- Faut-il un rendu « simulation » dans l'historique exporté (CSV) ?
  Proposé : non (rien dans l'historique).
