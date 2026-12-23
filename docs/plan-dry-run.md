# Plan — Dry-run (mode simulation) de Mimicopy

Statut : cadrage validé par l'utilisateur. **D1 (moteur) fait, revu à froid et
commité (9ef0158)** ; **D2 (application) fait, revu à froid et commité
(3786334)** ; **D3 (documentation et finition) en cours** sur la branche
`vibe/dry-run`. Ne pas merger avant revue de D3.

## Objectif

Permettre de voir ce qu'une opération **aurait** faite sans rien écrire :
aucune création, modification ou suppression de fichier (destination,
backups `.mimicopy-backup-*`, temporaires), aucune écriture d'état ou
d'historique. Les actions qui auraient été entreprises sont émises en
JSON Lines. Le code de retour reflète ce que le mode réel aurait produit
**pour tout échec détectable sans écrire** (une simulation suppose que les
écritures réussiraient — voir choix 6).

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
   restaurer-backup / supprimer-backup / ecrire-empreintes — ce dernier
   ajouté par arbitrage de revue du lot D1 pour `--fichier-empreintes`,
   chemins source et destination, empreinte le cas échéant). Résumé
   final identique au mode réel.
6. **Code de retour** : **identique** au mode réel **pour tout échec
   détectable sans écrire** ; une simulation suppose que les écritures
   réussiraient — permissions en écriture, disque plein et stockage
   défaillant ne sont pas détectés (limite physique de tout dry-run,
   constatée en revue du lot D1 : destination en lecture seule →
   simulation code 0, réel code 1).
7. **Côté application (lot D2)** : tâche « simulation » dans la file
   d'attente avec affichage distinct, questions posées via les dialogues
   existants, **aucun enregistrement dans l'historique** ni dans
   l'état persistant.
8. **Backups orphelins en simulation** : la question est posée, les
   actions (restauration/suppression) sont émises comme « aurait fait »,
   rien n'est exécuté.
9. **Combinaisons sans objet refusées explicitement** (arbitrage de
   revue du lot D1) : `--attendu --simulation` est refusé (code 64)
   alors que le mode réel l'ignore silencieusement hors `verifier` —
   dérogation assumée au principe « mêmes entrées → même code », au nom
   de la défense en profondeur (leçon `--limite` du lot 7) ; un script
   passant `--attendu` hors `verifier` cassera en simulation avec une
   erreur d'usage. Le comportement du mode réel est inchangé (hors
   périmètre du lot D1). `verifier --simulation` est refusé (code 64,
   choix 2) ; `--liste --simulation` reste accepté.

## Critères d'acceptation (testables)

- CA1 : `mimicopy copier --simulation --vers D fichiers…` ne crée, ne
  modifie et ne supprime **aucun** fichier (comparaison d'arborescence
  complète avant/après, fichiers cachés inclus, dans D et dans le
  dossier de travail).
- CA2 : la sortie contient un événement `action` par opération qui
  aurait été faite, avec les chemins exacts (y compris renommages en
  cas de conflit « renommer » et suppressions en miroir).
- CA3 : code de retour identique entre `--simulation` et mode réel
  **pour tout échec détectable sans écrire** : cas nominal, source
  absente, destination racine invalide (chemin inexistant ou fichier
  régulier — détectable en lecture), corruption détectée, conflit avec
  chaque politique (`ignorer`, `ecraser`, `renommer`, `demander`).
  **Hors périmètre** : les échecs ne se manifestant qu'à l'écriture
  (destination en lecture seule, disque plein, stockage défaillant) —
  une simulation suppose que les écritures réussiraient (choix 6).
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
  CA3, CA6, CA7, CA8 côté moteur. Effort : L. **Fait — commit 9ef0158.**
- **Lot D2 — Application** (tâche simulation dans la file, affichage
  distinct, dialogues réutilisés, pas d'historique) : fichiers
  `app/cs_noyau.py`, `app/cs_app.py`, `tests/test_noyau.py`. Critères :
  CA4, CA5 côté app. Effort : M. **Fait — commit 3786334** (après revue à
  froid : `printerr_literal`, garde du handler « Détails », arbitrage
  utilisateur « config.json non persistée en simulation »).
- **Lot D3 — Documentation et finition** : README (section usage),
  `docs/versions.md` (section de la prochaine version), aide `--help`.
  Critère : doc exacte par rapport au code. Effort : S. **En cours** —
  inclut l'E2E automatisé avec le vrai moteur (note c ci-dessous).

Chaque lot : tests rouge d'abord, pipeline `tools/check.sh` vert,
revue à froid avant commit, commit conventionnel séparé, travail sur
branche dédiée (celle-ci) avec PR à la fin.

## Limites et arbitrages d'implémentation (lot D1, validés en revue à froid)

- **Fidélité du code de retour** (choix 6, CA3) : identique pour tout
  échec détectable sans écrire ; une simulation suppose que les
  écritures réussiraient — permissions en écriture, disque plein,
  stockage défaillant non détectés (divergence constatée en revue :
  destination en lecture seule → simulation code 0, réel code 1).
- **(a) Type `renommer`** : couvre aussi le déplacement sur le même
  disque (rename direct source → destination), pas seulement le
  renommage de conflit. L'application (lot D2) devra les distinguer
  dans son rendu (le renommage de conflit porte une `empreinte`, le
  déplacement direct non).
- **(b) Type `copier`** : couvre aussi la création de liens symboliques
  et l'installation d'un temporaire déjà complet (`.mimicopy-tmp`
  identique à la source) — imparfait mais accepté ; à documenter pour
  le rendu D2.
- **(c) Nettoyage « dossier vide » de `deplacer` en simulation** :
  limite théorique — `read_dir().flatten()` ignore les entrées en
  erreur ; cas dégénéré où la simulation émettrait `supprimer-source`
  pour un dossier que le réel n'aurait pas pu vider. Probabilité
  négligeable, non corrigé.
- **Actions non émises** (hors types du choix 5) : suppression du
  temporaire périmé dans `analyser`, renommage `.echec-verification`,
  suppressions des backups internes de sécurité (seuls les backups
  orphelins émettent `restaurer-backup` / `supprimer-backup`).
- **Forme de l'événement `action`** :
  `{"t":"action","action":<type>,"source":...,"destination":...,
  "empreinte":...}`, champs `null` si sans objet ; émis uniquement en
  `--simulation` (garde-fou d'exécution dans le moteur : hors
  simulation, l'émission est un no-op, le flux JSON réel est inchangé).
  Le champ `historique` de l'événement `fin` indique en simulation le
  chemin que le mode réel écrirait — **fichier inexistant**, ne pas le
  lire (note pour le lot D2).

### Notes d'implémentation (lot D2 — facts mesurés par la revue à froid)

- **(a) etat.json pendant une simulation** : le fichier est RÉÉCRIT
  (horodatage « maj » mis à jour) mais sans AUCUNE trace du contenu de
  la tâche (ni titre, ni progression, ni compte en attente). C'est
  acceptable — et préférable à ne rien écrire du tout : sinon l'icône
  afficherait un état PÉRIMÉ (dernière vraie opération) pendant toute
  la simulation.
- **(b) Icône de la barre des tâches** : elle affiche « Aucune copie en
  cours » pendant une simulation. Limite ASSUMÉE, conséquence directe
  de CA4 — ne pas « corriger » en réintroduisant la tâche dans
  etat.json, ce qui violerait CA4.
- **(c) E2E automatisé avec le vrai moteur** : la revue à froid de D2 en
  avait exécuté un (qui passe) sans le commiter. **Résolu en D3** :
  `tests/test_simulation_e2e.py` — headless, invoque le binaire compilé
  (`moteur/target/release/mimicopy-moteur`, même chemin que
  `tests/integration.sh`) en sous-processus dans un bac à sable
  HOME/XDG_* jetable ; vérifie zéro effet de bord (instantané octet par
  octet source + destination), actions émises, verrou pris dans le
  runtime sandboxé, et mode réel sans événement « action ». Sauté avec
  raison si le binaire n'est pas compilé (hors `tools/check.sh`, qui
  compile avant les tests Python).
- **(d) Arbitrage utilisateur (après revue à froid D2) — config.json en
  simulation : CONDITIONNÉ** : la case « Toujours faire ce choix » du
  dialogue de conflits (`DialogueConflits`) est **grisée** en simulation
  (infobulle « Non enregistré pendant une simulation ») et
  `valider()` n'appelle **pas** `enregistrer_config`, même si la case
  était cochée (double couche : grisée + garde dans le handler). Le
  choix reste actif pour la réponse envoyée au moteur (session en
  cours). Justification : persister une politique de conflit choisie
  pendant un dry-run changerait le comportement des futures opérations
  RÉELLES (ex. « tout remplacer » cochée « toujours » en simulation →
  les prochaines vraies copies écraseraient sans redemander). Hors
  simulation, comportement strictement inchangé (tests de
  non-régression). **La promesse « sans rien écrire » du dry-run couvre
  désormais AUSSI la configuration (config.json)** — plus seulement les
  fichiers, l'historique et l'état persistant.

## Questions ouvertes pour l'utilisateur

Questions initiales (validation des choix 1 à 9, rendu « simulation » dans
l'historique exporté CSV) : **tranchées** — choix validés et implémentés
tels quels (rien dans l'historique, donc rien à exporter).

Restent ouvertes :

- **Entrée de menu « Simuler » dans l'extension Fichiers (Nautilus)** :
  à cadrer séparément (lot dédié, hors D1-D3) — **non implémentée**.
  En attendant, `--simulation` est utilisable en terminal
  (`mimicopy copier --simulation --vers DOSSIER fichiers…`) et via la case
  « Simulation » de la fenêtre « Coller avec Mimicopy ».
- **E2E automatisé avec le vrai moteur** : résolu en D3
  (`tests/test_simulation_e2e.py`, voir note c) — consigné ici pour trace.
