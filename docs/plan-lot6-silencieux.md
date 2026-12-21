# Lot 6 — Éliminer les derniers silencieux du moteur

Base : branche `vibe/lots-2-3-robustesse` (PR #5, lots 2 à 5 commités).
Effort : M. Continuité des lots 2.1 / 2.2 / 2.6 (même mécanisme
`erreur_planification`, mêmes fichiers `main.rs` / `operation.rs`).

Objectif : plus aucune erreur ou politique dégradée ne doit passer
silicieusement.

## A. Refuser les valeurs `--conflit` invalides (tous modes)

Constat (revue lot 2.6) : « Demander » (casse), « demander » avec espace,
chaîne vide, « :renommer » ne sont pas refusés et tombent dans le fallback
d'`executer()` → silencieusement convertis en `ignorer`.

Critères :
- [x] `main.rs` valide `--conflit` et `--conflit-different` (y compris chaque
      partie des formes combinées `intelligent:renommer`) et refuse toute
      valeur inconnue : code 64, message listant les valeurs acceptées.
- [x] La voie de réponse stdin « conflit X » (réponse à la question) est
      également validée : plus de conversion silencieuse dans `executer()`
      (supprimer ou rendre explicites les fallbacks `cfg.conflit = "ignorer"`
      / `conflit_different = "renommer"`).
- [x] Tests rouge/vert : valeurs invalides refusées (args et stdin), valeurs
      valides et formes combinées inchangées.

## B. Compter les échecs miroir / empreintes au code de retour

Constat (revue lot 2.1, non traité) : « Non supprimé (miroir) … »,
« Miroir ignoré, comparaison incomplète : … », « Le fichier d'empreintes n'a
pas pu être écrit » ne sont que des remarques.

Critères :
- [x] Un échec de suppression en miroir (« Non supprimé (miroir) ») et une
      comparaison miroir incomplète ("comparaison incomplète") passent par
      `erreur_planification` → code de retour non nul.
- [x] L'échec d'écriture du fichier d'empreintes passe par
      `erreur_planification`.
- [x] Ne PAS compter : « Miroir : N élément(s) en trop laissé(s) » (refus
      utilisateur, informatif) ; « Miroir ignoré, source incomplète » (déjà
      couvert par `plan.incomplets` — vérifier et documenter).
- [x] Tests rouge/vert pour chaque cas compté ; non-régression sur le refus
      utilisateur miroir (code 0 conservé).

## Constat de réalisation

**Choix sur les fallbacks : suppression, pas conservation en défense.**
Les deux fallbacks d'`executer()` (`cfg.conflit = "ignorer"`,
`cfg.conflit_different = "renommer"`) sont **supprimés** et remplacés par un
refus explicite, sur les DEUX voies :

- **Arguments (`main.rs`)** : `operation::valider_conflit(&cfg.conflit, true)`
  et `operation::valider_conflit_different(...)` — code 64 via `sortir()`,
  message listant les valeurs acceptées. La validation découpe la forme
  combinée sur le PREMIER `:` (`split_once`, comme `executer()`) et vérifie
  CHAQUE partie : « intelligent:bogus », « bogus:renommer », « :renommer »,
  « intelligent: », « intelligent:renommer:x » sont tous refusés. Placée
  AVANT le refus « --liste + demander » (lot 2.6) : une valeur inconnue est
  refusée pour elle-même quel que soit le mode ; « demander » reste une
  valeur valide et garde le message du lot 2.6 avec `--liste` (vérifié par
  `validation_avant_refus_liste_demander` et `liste_conflit.rs`).
- **Retouche de revue (trou réel, arbitré)** : une forme combinée dont la
  première partie est « demander » (« demander:renommer ») passait la
  validation ci-dessus puis était dégradée silencieusement en « ignorer »
  SANS poser la question — la condition d'`executer()` teste l'égalité sur
  la chaîne complète. Correctif dans `main.rs`, AVANT `valider_conflit` :
  refus code 64 de toute forme combinée dont la partie avant `:` est
  « demander », message « --conflit demander ne prend pas de suffixe ;
  utilisez demander seul ou intelligent:renommer ». « demander » SEUL reste
  accepté (hors --liste) et pose la question comme avant (non-régression
  testée). La voie stdin refusait déjà « demander:* » (`demander_permis =
  false` sur la réponse) — cas ajouté aux tests. Le filet d'`executer()`
  garde `demander_permis = true` (sinon il refuserait à tort le défaut
  « demander » sans conflit).
- **Réponse stdin (`executer()`)** : la réponse `r` de `etat.demander()` est
  validée par `valider_conflit(&r, false)` — `demander_permis = false` car
  redemander n'a pas de sens après la question. Refus = `erreur_fatale`
  (événement JSON « erreur », code 3), avant toute écriture. Le cas
  `r == "annuler"` garde son chemin d'annulation (code 2) et n'assigne plus
  `cfg.conflit`. Le défaut sur EOF (« intelligent:renommer ») est valide et
  inchangé.
- **Filet de sécurité** : après le `split_once(':')` d'`executer()`, les deux
  validations sont rejouées (arguments déjà validés dans `main.rs`, réponse
  déjà validée ci-dessus) : toute valeur invalide qui parviendrait là est
  refusée par `erreur_fatale` au lieu d'être convertie. Ce filet ne se
  déclenche jamais en pratique ; il rend le silencieux impossible par
  construction plutôt que par convention.

**Partie B** : trois remarques devient des `erreur_planification` (comptées
dans le calcul final `erreurs` → résultat « erreurs » → code 1) :
« Non supprimé (miroir) … », « Miroir ignoré, comparaison incomplète : … »,
« Le fichier d'empreintes n'a pas pu être écrit (…) : … » (message enrichi
du chemin et de la cause). Restent des remarques informatives, délibérément :
« Miroir : N élément(s) en trop laissé(s) » (refus utilisateur, code 0
conservé — test dédié) et « Miroir ignoré, source incomplète » : la condition
qui l'émet garantit qu'un chemin de `plan.incomplets` est préfixe de
`el.src` (ou l'inverse), donc `plan.incomplets` est non vide et le calcul
final (`!plan.incomplets.is_empty()`) fait DÉJÀ échouer le code de retour —
incrémenter `erreur_planification` ici dupliquerait le comptage (couvert par
`miroir_incomplet.rs` et le test 11 d'`integration.sh`, qui attend un code
non nul).

**Appelants Python vérifiés (aucun cassé)** :
- `cs_noyau.py` `Tache.arguments()` passe `--conflit` / `--conflit-different`
  depuis `charger_config()`, qui valide chaque valeur contre `CHOIX`
  (lot 2.3) : `conflit` ∈ (demander, intelligent, ignorer, recent, ecraser,
  renommer), `conflit_different` ∈ (renommer, ignorer, recent, ecraser) —
  toute valeur invalide est remplacée par le défaut dès le chargement.
- `cs_app.py` `DialogueConflits.valider()` répond `conflit <cle>` avec
  `cle` ∈ `CONFLITS[1:]` (jamais « demander ») et `conflit <cle>:<diff>`
  seulement si `cle == "intelligent"`, `diff` ∈ `DIFFERENTS` — toutes
  valides sous la nouvelle validation, y compris « demander » exclu des
  réponses.
- `tache_reprendre` (intelligent/ignorer) et `tache_nouvelle_copie`
  (ecraser + config validée) : valeurs valides. `DialogueMiroir` répond
  « miroir oui|non », inchangé. `mimicopy_nautilus.py` ne touche pas à
  `--conflit`.
- Conséquence assumée et voulue : un appelant qui passerait une valeur
  invalide (vieille config bricolée à la main, autre frontend) reçoit
  désormais un refus explicite (code 64 / événement « erreur ») au lieu
  d'une politique dégradée silencieuse.

## Preuves rouge/vert

Tests : `moteur/tests/silencieux.rs` (13 tests, `#![cfg(unix)]`).

Rouge initial (avant correctif, `cargo test --test silencieux`) : 8 échecs,
3 passes (les non-régressions). Preuves à l'appui :
- args invalides : code 0 obtenu au lieu de 64 (ex. `--conflit bogus` avec
  `--liste` copiait le fichier, résultat « ok ») ;
- réponse stdin « conflit bogus » : code 0, fichier laissé tel quel
  (conversion silencieuse en « ignorer ») ;
- « Non supprimé (miroir) … accès refusé » et « Miroir ignoré, comparaison
  incomplète » apparaissaient dans les remarques de l'événement « fin »
  avec `"resultat":"ok"`, code 0 ;
- échec d'écriture du fichier d'empreintes (EISDIR) : code 0.

Rouge de la retouche de revue (trou « demander:* ») : le nouveau test
`argument_conflit_demander_suffixe_est_refuse` échouait avec
`code=Some(0)` au lieu de `Some(64)` — `--conflit demander:renommer` hors
--liste avec conflit réel sautait le fichier silencieusement. Vert après le
correctif `main.rs` : 13/13.

Vert (après correctifs) : 13/13, suite complète `cargo test --locked` verte
DEUX runs consécutifs (aucune régression, y compris `liste_conflit.rs`,
`miroir_incomplet.rs`, `verrou.rs`) ; `cargo clippy --locked --all-targets
-- -D warnings` sans avertissement ; `cargo fmt -- --check` OK ;
`python3 -m unittest discover -s tests` 76 tests OK ; `ruff check app/
tests/` OK ; `bash tools/check.sh` complet OK (depuis la racine, voir
journal).

## Retouche de revue (arbitrée par l'agent principal)

1. **Trou « demander:* »** : corrigé dans `main.rs` (refus code 64 de toute
   forme combinée dont la première partie est « demander », avant
   `valider_conflit`) ; « demander » seul inchangé ; voie stdin déjà
   refusante (test ajouté) ; filet d'`executer()` conservé à
   `demander_permis = true`. Preuves rouge/vert ci-dessus.
2. **Harnais root** : les tests miroir basés sur EACCES (chmod 0o555 /
   0o444) sautent proprement sous uid 0 — garde-fou `uid_effectif()` lu dans
   `/proc/self/status` (sans dépendance libc), même pattern que
   `planification_incomplete.rs` / `verifier_etats.rs`.
3. **MSRV** : `rust-version = "1.82"` ajouté dans `moteur/Cargo.toml`
   ([package]) — le README documentait 1.82+ (lot 3.4, `Option::is_none_or`)
   sans que le manifeste le déclare. Build/test/clippy `--locked` toujours
   verts (Cargo.lock inchangé).

## Durcissement ultérieur (validé) : défense en profondeur « demander:* »

La retouche de revue ci-dessus refusait les formes « demander:* » dans
`main.rs` (première ligne de défense). Le durcissement ci-dessous ajoute la
défense en profondeur DANS `executer()` / `planifier_fichier()`, **sans
changer le comportement CLI** (l'amont refuse toujours code 64 avant) :

1. **Question « conflits » sur la PREMIÈRE partie** (`operation.rs`,
   `executer()`) : la condition passe de l'égalité stricte
   `cfg.conflit == "demander"` à « la première partie (split_once sur `:`)
   est « demander » ». Une forme « demander:X » qui parviendrait à
   `executer()` en contournant l'amont pose la question au lieu d'être
   dégradée silencieusement.
2. **Réponse stdin « demander:* » refusée** : `valider_conflit(&r, false)`
   (`demander_permis = false`) était DÉJÀ en place au lot 6 sur la réponse
   stdin — le durcissement la revérifie de bout en bout au niveau
   `executer()` (test dédié, contournement de l'amont) : refus explicite
   `erreur_fatale` code 3. Le filet post-split sur `cfg.conflit` garde
   délibérément `demander_permis = true` (sinon il refuserait à tort le
   défaut « demander » sans conflit — comportement CLI validé inchangé).
3. **`planifier_fichier()` : fin du saut silencieux par défaut**. Le bras
   `_` avalait « ignorer » (politique validée) MAIS AUSSI « demander » et
   toute valeur inconnue. Désormais : bras explicite `"ignorer"` (saut
   silencieux compté, inchangé), bras `"demander"` → `erreur_planification`
   (échec bruyant, code 1), bras `_` → `erreur_planification` (valeur
   inconnue). Atteignabilité de « demander » via la CLI : uniquement dans la
   fenêtre TOCTOU où un conflit apparaît en cours d'opération APRÈS la passe
   de détection (la question, posée sur l'état de la passe, ne couvre pas ce
   fichier) — **effet de bord assumé et signalé** : ce cas passe d'un saut
   silencieux (code 0, copie perdue sans trace) à une erreur explicite
   (code 1 + remarque), aligné sur l'objectif du lot (« plus aucune politique
   dégradée ne passe silencieusement »). Aucun test existant ne couvrait
   cette fenêtre.

**Mécanisme de test** : hook `CS_TEST_CONFLIT_BRUT` dans `main.rs`, compilé
sous `#[cfg(debug_assertions)]` — **inerte dans le binaire release** (même
pattern que `CS_TEST_DIRECT` / `CS_TEST_CORROMPRE`, cf. `tests/integration.sh`).
Il court-circuite la validation amont de `--conflit` pour permettre aux tests
d'exercer `executer()` / `planifier_fichier()` DIRECTEMENT avec
`cfg.conflit = "demander:renommer"` (le test `--liste` atteint
`planifier_fichier()` sans passe de détection de conflits, donc sans question
possible — chemin déterministe, sans course).

**Preuves rouge/vert** (`moteur/tests/silencieux.rs`, section C, 3 tests) :
rouge prouvé sur le code sans correction d'`operation.rs` (hook seul en
place) — aucune question posée + `"sautes":1` code 0 (test 1), code 0 au lieu
de 3 (test 2), code 0 au lieu de 1 (test 3) ; vert après correction, 16/16
puis suite complète verte.

## Fichiers modifiés

- `moteur/src/main.rs` : validation des arguments (code 64) avant le refus
  lot 2.6 ; refus des formes combinées « demander:* » (retouche de revue) ;
  aide documentée.
- `moteur/src/operation.rs` : constantes `VALEURS_CONFLIT` /
  `VALEURS_CONFLIT_DIFFERENT`, fonctions `valider_conflit` /
  `valider_conflit_different` ; suppression des fallbacks dans `executer()`
  + validation de la réponse stdin + filet de sécurité post-split ;
  3 remarques → `erreur_planification` (miroir ×2, empreintes) ;
  commentaires de non-comptage (refus utilisateur, source incomplète).
- `moteur/Cargo.toml` : `rust-version = "1.82"` (retouche de revue, MSRV).
- `moteur/tests/silencieux.rs` : nouveau, 13 tests (garde-fou uid 0 inclus).
- `docs/plan-lot6-silencieux.md`, `docs/plan-robustesse.md` : présente mise
  à jour.

## Journal

- [x] Lot 6 implémenté et vérifié (tests rouge/vert, clippy, fmt, unittest
      Python, ruff, `tools/check.sh` complet) — revu à froid (revue 6) puis
      commité dans `bb06926`.
- [x] Retouche de revue appliquée et revérifiée (trou « demander:* » refusé
      code 64 avec preuves rouge/vert ; garde-fou uid 0 sur les tests chmod ;
      `rust-version = "1.82"` dans Cargo.toml) : cargo test complet ×2,
      clippy --all-targets, fmt --check, unittest + ruff, `tools/check.sh`
      complet — tous verts. Retouche incluse dans le commit `bb06926`.
- [x] Lot 6 terminé, vérifié, revu à froid et commité (`bb06926`).
