# Lot 7 — Aligner les compteurs UI sur le code de retour

Base : branche `vibe/lots-2-3-robustesse` (PR #5, lots 2 à 6 commités).
Effort : M. Choix validé par l'utilisateur : `modifie` et `sans_empreinte`
sont **comptés comme erreurs** dans l'UI (cohérent avec le lot 2.2 qui les
fait échouer la vérification). Les libellés restent distingués.

Constat (revues lots 2.2/3.2) : une revérification avec des fichiers
`modifie`/`sans_empreinte` termine en « erreurs », mais la ligne « Erreurs »
de la progression affiche 0, ces fichiers ne sont pas surlignés et
`sans_empreinte` est absent du filtre « Seulement les problèmes ».

Extension arbitrée en cours de lot (agent principal, même objectif « compter
comme erreurs ce qui fait échouer ») : `erreur_planification()` (dossier
illisible, introuvable, échecs miroir du lot 6…) fait échouer le code de
retour sans alimenter la ligne « Erreurs » de la progression → elle
incrémente désormais aussi `etat.erreurs`.

## Critères d'acceptation

- [x] `cs_noyau.py` : `modifie` et `sans_empreinte` rejoignent `ETATS_ECHEC`
      (surlignage dans la liste des fichiers et l'historique, filtre
      « Seulement les problèmes »). Le filtre de `remplir_fichiers`
      (cs_app.py) cite `modifie` explicitement : simplifié en `"corrige"`
      seul, `modifie` étant désormais couvert par `ETATS_ECHEC`.
- [x] `operation.rs` `verifier()` : `etat.erreurs` est incrémenté pour les
      fichiers classés `modifie` / `sans_empreinte` → la ligne « Erreurs »
      de la progression (événements `progres`) reflète la réalité.
- [x] `operation.rs` `fin()` : le compteur `echecs` de l'événement `fin`
      inclut `modifie` et `sans_empreinte` (sans effet sur copier/deplacer,
      qui ne produisent pas ces états — vérifié : les seules assignations
      sont dans `verifier()`). `liste_echecs` les inclut aussi (cohérence de
      l'événement : son filtre contient déjà `corrompu`, lui-même hors du
      compteur `echecs`).
- [x] `operation.rs` `ecrire_historique()` : le champ `echecs` de
      l'historique inclut aussi `modifie`/`sans_empreinte` — **choix :
      aligné** sur `fin()` pour que les deux enregistrements de la même
      opération portent les mêmes compteurs. Précédent assumé : `verifies`
      inclut déjà `corriges` dans les deux. Les compteurs distincts
      `modifies`/`sans_empreinte`/`corrompus` sont conservés.
- [x] `corrompu` : **périmètre inchangé** — compteur `corrompus` distinct,
      hors de `echecs` dans `fin()` comme dans l'historique, comme aujourd'hui.
- [x] Extension `erreur_planification()` (etat.rs) : incrémente aussi
      `etat.erreurs`. **Pas de double comptage**, vérifié site par site :
      aucun appel ne correspond à un fichier de `e.fichiers` (liens
      symboliques suivis dans `plan.liens`, extras miroir hors des fichiers,
      échecs de planification avec `return` anticipé avant
      `ajouter_fichier`) et aucun échec de fichier n'appelle
      `erreur_planification`.
- [x] **Retouche A (revue)** : deux sites de `parcourir()` qui faisaient
      échouer le code de retour via `plan.incomplets` avec simple
      `remarque()` convertis en `erreur_planification()` —
      `reserver_destination` en échec sur un lien symbolique et
      `symlink_metadata` en échec sur une entrée. Même justification :
      code de retour booléen (pas de double comptage visible) et ce ne sont
      pas des fichiers de `e.fichiers`. Tests dédiés rouge/vert
      (déclenchements déterministes documentés dans les tests).
- [x] Tests : Python (`TestEtatsEchec`, 6 tests dans `tests/test_noyau.py`)
      et Rust (5 tests : 3 dans `moteur/tests/verifier_etats.rs` —
      compteurs fin + historique, progression `modifie`/`sans_empreinte`,
      progression erreur de planification — et 2 dans
      `moteur/tests/planification_incomplete.rs` pour la retouche A),
      **rouges sur l'ancien code** pour ce qui change (preuves
      ci-dessous), verts après correctifs.
- [x] `docs/plan-lot7-compteurs-ui.md` (présent fichier) coché + journal ;
      courte section dans `docs/plan-robustesse.md`.
- [x] Pipeline complet vert ; revue à froid effectuée (revue 7) ; lot commité
      dans `4bff248`.

## Choix documentés

- **fin() / `echecs`** : inclut `modifie` + `sans_empreinte`. Appelants
  Python vérifiés : `cs_noyau._evenement` ne lit pas `echecs` (il déduit
  l'état de `resultat`) ; `resume_fin` (cs_app.py) n'affiche `echecs` que
  dans la branche non-`verifier`, où ces états ne peuvent pas survenir →
  aucun changement d'affichage, alignement sémantique seulement. Les
  libellés distingués de la branche `verifier` (`modifies`,
  `sans_empreinte`, `corrompus`) sont conservés tels quels.
- **fin() / `liste_echecs`** : inclut `modifie` + `sans_empreinte`. Seul
  consommateur : `resume_fin`, branche non-`verifier` (sans effet) ; rendu
  cohérent pour tout consommateur futur de l'événement.
- **historique / `echecs`** : aligné sur `fin()` (voir critères). L'affichage
  du résumé d'historique (FenetreHistorique) liste tous les compteurs non
  nuls ; le chevauchement `echecs`/`modifies` y est assumé, comme
  `verifies`/`corriges` déjà aujourd'hui.
- **corrompu** : inchangé partout (compteur distinct, hors `echecs`),
  conformément au périmètre validé.
- **Extension `erreur_planification`** : voir critères ; test dédié
  (`progression_compte_aussi_les_erreurs_de_planification_dans_les_erreurs`).

## Limite assumée : divergence progression / fin (remarque 1 de la revue)

Les compteurs de la progression et ceux de l'événement `fin` / de
l'historique ne mesurent pas la même chose, et peuvent diverger — limite
assumée et documentée, pas un bug :

- la ligne « Erreurs » de la progression (`etat.erreurs`) compte des
  **événements** d'erreur : échecs de fichier, classement
  `modifie`/`sans_empreinte`, erreurs de planification (extension lot 7 +
  retouche A) — et elle est **décrémentée** quand un fichier est récupéré
  en « corrige » (nouvelle copie réussie) ;
- `fin.echecs` et le `echecs` de l'historique comptent des **fichiers**
  actuellement dans un état d'erreur (`echec_*`, `illisible`, `modifie`,
  `sans_empreinte`), hors `corrompu` (compteur distinct).

Divergences possibles, assumées : une erreur de planification est visible
dans la progression mais n'a pas de fichier dans `fin.echecs` ; `corrompu`
compte dans la progression mais pas dans `fin.echecs` ; un fichier récupéré
en « corrige » fait redescendre la progression sans apparaître dans
`fin.echecs`.

## Point hors lot : `--limite` en mode `verifier`

`--limite` était accepté en mode `verifier` (aide de `main.rs` sans
restriction de mode, `cs_noyau` la passe pour tous les modes) mais **sans
effet** : `etat.changer_limite(cfg.limite)` n'était appelé que dans
`executer()` (copier/deplacer), jamais dans `verifier()` → la limitation de
débit réglée dans l'UI ne s'appliquait pas aux revérifications.
**Traité dans un fix séparé (commit distinct, hors lot 7)** : appel ajouté
dans `verifier()` juste après `Etat::new`, test temporel plancher
(`limite_de_debit_appliquee_en_mode_verifier`, 4 Mio à 2 Mio/s ≥ 1,6 s).
Documenté dans son commit par l'agent principal.

## Preuves rouge / vert

Rouge (ancien code) :
- Python : `test_modifie_et_sans_empreinte_comptent_comme_des_erreurs`
  (« 'modifie' not found in ETATS_ECHEC ») et
  `test_evenement_fichier_modifie_rejoint_les_echecs_de_la_tache`.
- Rust : `compteurs_fin_et_historique_...` (événement fin réel :
  `"echecs":0,"modifies":1,"sans_empreinte":1,"liste_echecs":[]`) ;
  `progression_compte_les_fichiers_modifies_et_sans_empreinte_...`
  (progression en pause réelle : `"erreurs":0`) ;
  `progression_compte_aussi_les_erreurs_de_planification_...`
  (progression phase verification : `"erreurs":0` malgré « Introuvable »).
- Retouche A : `entree_illisible_comptee_dans_les_erreurs_de_la_progression`
  et `lien_en_double_reservation_compte_dans_les_erreurs_de_la_progression`
  (dernière progression post-planification réelle : `"erreurs":0` alors que
  la remarque d'erreur est journalisée et le code de retour vaut 1).
- Fix séparé B : `limite_de_debit_appliquee_en_mode_verifier` (4 Mio à
  2 Mio/s mesurés à 0,26 s au lieu de ≥ 1,6 s).

Vert (après correctifs) : suites Rust complètes vertes (×2 passes),
82 tests Python OK, clippy `--all-targets -D warnings` propre,
`fmt --check` OK, ruff OK, `tools/check.sh` complet vert.

Note méthodologique : les tests de progression sont déterministes sans
sleep aveugle — verrou exclusif lot 4 tenu par le test (bloque le
`verifier` avant son parcours), commande « pause » confirmée par une
progression `"pause":true` avant libération du verrou, vérification du
fichier intact gelée dans `lire_dans` (`attendre_si_pause`) ; lectures
bornées (30 s) et garde-fou qui tue le moteur si le test panique. Les tests
de la retouche A utilisent une autre mécanique déterministe : `--limite`
(respecté en mode copier) ralentit la copie d'un fichier de 4 Mio à ~2 s,
ce qui garantit des événements de progression après la fin de la
planification (quelques ms) ; les déclenchements d'erreur sont eux-mêmes
déterministes (dossier chmod 444 listable mais non statable ; collision de
réservation par canonicalisation d'un lien préexistant).

## Journal

- [x] Lot 7 terminé, vérifié, revu à froid et commité (`4bff248` ; fix
      séparé `--limite` en mode `verifier` : `9fbf923`).
