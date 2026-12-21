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
  dossier) est couvert. Cas particulier documenté (revue à froid) :
  `verifier --attendu FICHIER` **sans argument** verrouille en partagé les
  **fichiers** listés, alors que `copier` verrouille le **dossier** `--vers`
  en exclusif — ces deux flux ne se coordonnent pas entre eux.
- `verifier` sans argument (depuis `--attendu`) : verrou partagé sur chaque
  chemin listé.
- `--liste` : seul le dossier `--vers` est verrouillé ; des destinations
  arbitraires hors de ce dossier (chemins absolus de la liste) ne sont pas
  coordonnées entre processus. Limite acceptée en l'état (revue à froid).
- **Question « miroir » pendant le verrou** (arbitrage revue à froid = limite
  documentée, pas de restructuration) : la collecte miroir dépend du résultat
  de la copie ; pendant la question de confirmation, le verrou exclusif de la
  destination **reste tenu** et les autres opérations sur cette destination
  attendent (événement `attente_verrou` visible, annulables).

## Critères d'acceptation

- [x] Deux `copier` vers la **même** destination ne s'exécutent pas
      simultanément : le second émet un événement d'attente visible, puis
      termine après le premier ; aucun entrelacement d'écritures.
- [x] Deux `copier` vers des destinations **différentes** ne se bloquent pas.
- [x] Un `copier` annulé **pendant l'attente du verrou** sort en code 2.
- [x] Deux `verifier` parallèles sur le même chemin ne se bloquent pas
      (verrou partagé) ; un `verifier` pendant un `copier` sur ce chemin
      attend la fin de la copie.
- [x] L'attente du verrou est visible dans l'app Python (affichage sobre,
      réutilisant l'existant).
- [x] Tests Rust dédiés (nouveau fichier `moteur/tests/verrou.rs`) prouvés
      rouges sur le code sans verrou pour les scénarios d'exclusion, verts
      après ; harnais `BacASable` existant (XDG_RUNTIME_DIR isolé).
- [x] README mis à jour : la limite « Ne lancez pas deux moteurs sur les
      mêmes destinations » est remplacée par le comportement réel + limites
      ci-dessus ; doc `//!` de `main.rs` complétée.
- [x] Pipeline `tools/check.sh` complet vert ; revue à froid effectuée.
      (Pipeline `tools/check.sh` complet vert ; revue 4 effectuée,
      retouches A à E et contre-revue traitées — commit `36c17eb`.)

## Constat de réalisation (lot 4)

Fichiers : `moteur/src/verrou.rs` (nouveau), `moteur/src/operation.rs`
(deux points d'acquisition + réservation de premier niveau rejouée après le
verrou, cf. retouches de revue), `moteur/src/main.rs` (module + doc `//!`),
`moteur/tests/verrou.rs` (nouveau, 7 tests), `app/cs_noyau.py`,
`app/cs_app.py`, `tests/test_noyau.py` (4 tests), `README.md`,
`docs/plan-lot4-verrou.md`, `docs/plan-robustesse.md`.

**Choix de conception (points laissés ouverts par le plan) :**

1. **Moment d'acquisition dans `executer()`** : l'événement « debut » est émis
   **avant** l'acquisition ; le verrou est pris après la phase de questions
   (conflits) et la création du contexte, **avant tout renommage ou écriture**
   (la planification ne fait que lire). Justification : l'interface affiche
   immédiatement l'opération puis l'attente ; on ne tient pas le verrou
   pendant une question utilisateur qui peut durer ; l'annulation pendant
   l'attente emprunte le chemin `fin(…, "annule", …)` existant (code 2).
   Le garde (`Verrou`) est une locale de `executer()` : il couvre toute
   l'opération et flock(2) libère de toute façon à la mort du processus.
   **Retouche de revue à froid** : la réservation de premier niveau (détection
   de doublons + calcul des noms libres) est également faite **après** le
   verrou, sur l'état frais — voir la section « Retouches de revue à froid ».
2. **Fréquence de l'événement d'attente** : `attente_verrou` (avec `chemin`
   et `debut` en epoch) émis au début de l'attente puis toutes les **5 s** ;
   boucle de tentative toutes les **300 ms** (dans la fourchette 200–500 ms
   du plan) ; `verrou_pris` émis à l'acquisition après attente. Pas de flot
   de lignes.
3. **Affichage Python minimal** : `cs_noyau.py` transporte l'événement
   (`Tache.verrou`, effacé sur `verrou_pris`/`fin`/`erreur`) ; `cs_app.py`
   ajoute une ligne « Verrou » dans la grille existante (« en attente du
   verrou de <chemin> depuis <durée> (une autre opération utilise ce
   chemin) », style `cs-attente` déjà utilisé pour l'attente réseau).
4. **`verifier()`** : verrou partagé sur l'**union dédupliquée** des sources
   données et des chemins de `--attendu` (canoniqués), prise **avant le
   parcours** ; sans argument, ce sont les chemins listés dans `--attendu`.
   Les gardes vivent dans une locale de `verifier()` jusqu'à la fin.

**Politique d'erreur (à valider en revue)** : si le verrou est impossible à
poser (dossier de verrous inutilisable, erreur flock inattendue — distincte
d'EWOULDBLOCK), le moteur journalise une **remarque explicite** dans
l'événement final et **poursuit sans coordination** plutôt que de faire
échouer l'opération. Garde-fou /tmp : le dossier de base préexistant est
refusé s'il est un lien, n'est pas un dossier ou n'appartient pas à l'uid ;
le dossier de verrous est chmod 700.

**Preuves rouge/vert** : acquisition temporairement désactivée
(`essayer` renvoyant toujours « acquis ») → les 4 scénarios d'exclusion
échouent déterministement sur l'absence de l'événement `attente_verrou`
(délai dépassé avec message listant les lignes reçues) ; le scénario
« destinations différentes » reste vert, comme attendu. Code restauré →
5/5 verts. Preuve refaite avec le code de test final.

**Stabilité des tests** : 30 suites `cargo test` complètes consécutives
vertes, plus des relances unitaires. Investigation d'un échec intermittent
observé plus tôt (voir rapport de lot) : l'acquisition de verrou *du banc de
test lui-même* (test blanc-boîte) a échoué transitoirement sous forte charge
machine (EWOULDBLOCK sans titulaire visible dans /proc/locks, cause racine
non identifiée malgré dumps /proc/locks, vérification de sortie du processus
vérifié et sonde inode-zombie). Le banc durcit donc sa propre acquisition
par un réessai borné (10 s, message explicite) qui ne peut pas masquer un
bug moteur — les assertions sur le comportement du moteur restent strictes,
et les tests moteur-contre-moteur (ceux qui prouvent la fonctionnalité)
n'ont jamais fléché.

**Limites restantes / questions pour la revue :**

- `--liste` : seul le dossier `--vers` est verrouillé ; des destinations
  hors de ce dossier (chemins absolus de la liste) ne sont pas coordonnées.
  L'app Python n'utilise `--liste` que pour « recopier les échecs », dont
  les destinations sont dans le dossier de l'opération d'origine. À trancher :
  étendre le verrou aux dossiers parents des destinations de `--liste` ?
- Fichiers de verrou persistants (vides) dans `XDG_RUNTIME_DIR/mimicopy/verrous/`
  tant que la session vit : nettoyés au reboot (tmpfs), pas de nettoyage à
  chaud (supprimer un fichier verrouillé casserait flock).

## Retouches de revue à froid (arbitrées par l'agent principal)

- **A. Planification périmée avant verrou — CORRIGÉ.** Scénario reproduit
  déterministement (le test tient le verrou pendant que deux `copier`
  `--conflit renommer` planifient le même nom libre) : sans correction, le
  second processus perdait sa copie (saut silencieux `sautes:1`,
  `resultat:"ok"`). Correction : la réservation de premier niveau est extraite
  dans `reserver_premier_niveau()` et appelée **après** l'acquisition du
  verrou, sur l'état frais, sans re-poser la question « conflits ». Choix de
  mise en œuvre : passe unique après le verrou plutôt que passe avant +
  rejeu — la passe avant produisait exactement l'état périmé signalé, et un
  rejeu exigerait de conserver les noms d'origine. Preuve : nouveau test
  `renommer_deux_copier_simultanes_preservent_les_deux_copies` rouge sur le
  code avant correction (`verifies: Some(0)` au lieu de `Some(1)` pour le
  second), vert après (6/6 runs) ; suite complète verte (tests robustesse /
  revue_froide sur les collisions compris).
- **B. Question miroir pendant le verrou — LIMITE DOCUMENTÉE** (pas de
  restructuration) : voir « Limites assumées » et README.
- **C. Micro-bug UI — CORRIGÉ** : le champ `debut` de `attente_verrou` est
  capturé une fois avant la closure d'annonce (durée affichée sans dents de
  scie).
- **D. Clarté — FAIT** : `Tache.verrou` renommé en `Tache.attente_verrou`
  (homonymie avec `File.verrou`, un `threading.Lock`) dans cs_noyau.py,
  cs_app.py et les tests Python.
- **E. Documentations — FAIT** : exemple parent/enfant précis
  (`verifier --attendu` sans argument verrouille les fichiers, `copier`
  verrouille le dossier) dans README + plan ; limite `--liste` clarifiée ;
  commentaire « errno 11 = EWOULDBLOCK, hypothèse Linux (Ubuntu/Nautilus) »
  dans verrou.rs. Points 1 (fail-open), 2 (durcissement du banc de test) et
  4 (fichiers persistants) de la revue : validés tels quels, inchangés.

### Contre-revue (dernières retouches arbitrées)

- **Retouche 1 (lot 4, `verrou.rs`) — garde-fou de `dossier()` durci — FAIT.**
  Le contrôle « pas un lien / bien un dossier / bon uid » ne s'appliquait que
  si le chemin existait déjà ; `create_dir_all` suit les liens (TOCTOU, ou lien
  planté avant le premier usage sur /tmp). Correction : extraction de
  `verifier_dossier(chemin, doit_exister)` appliquée au dossier de base AVANT
  création, puis au base ET à la feuille `verrous` APRÈS `create_dir_all`.
  Même politique d'erreur (Err → remarque + fail-open, arbitré). Preuve : test
  `dossier_verrous_en_lien_symbolique_refuse` (feuille `verrous` en lien
  symbolique vers un dossier « attaquant ») — rouge sur le code avant correction
  (fichier de verrou créé au travers du lien, aucune remarque), vert après
  (fail-open avec remarque, zéro fichier dans la cible), 3/3 runs.
  Observation non arbitrée, signalée pour suite éventuelle : le dossier de base
  du repli /tmp est créé avec les permissions par défaut (0755 & umask) — seul
  le dossier `verrous` est chmod 700 ; un chmod 700 sur la base serait un
  durcissement complémentaire à arbitrer.
- **Retouche 2 (`--liste --conflit renommer`)** : fix SÉPARÉ, hors périmètre de
  ce document — traité et commité dans `00c98d5` par l'agent principal,
  relu en revue 4b (fichiers : `planifier_fichier` dans
  `moteur/src/operation.rs`, nouveau `moteur/tests/liste_renommer.rs`).

## Journal

- [x] Cadrage commité (8c6922f).
- [x] Lot 4 terminé, vérifié, revu à froid et commité.
      (Revue à froid effectuée : revue 4 (retouches A à E et contre-revue
      traitées), commit `36c17eb` ; fix séparé `--liste --conflit renommer`
      relu en revue 4b, commit `00c98d5`.)
