# Plan de robustesse de Mimicopy

Base : `449e380` (`origin/main`). Branche de travail : `vibe/lot1-pertes-donnees`.
Les lots sont exécutés séquentiellement, avec tests de non-régression et revue à froid.
Effort relatif : S = localisé, M = plusieurs fonctions, L = logique métier délicate.

## Lot 1 — Stopper les pertes de données

**Statut : terminé.** Effort : L.

Objectif : empêcher toute suppression ou tout remplacement irréversible lorsque les
entrées sont ambiguës, que la source change ou que la copie n'est pas vérifiée.

Fichiers modifiés : `moteur/src/main.rs`, `moteur/src/operation.rs`,
`moteur/src/etat.rs`, `app/cs_noyau.py`, `app/cs_app.py`, `README.md`, le présent plan et
cinq nouveaux fichiers dans `moteur/tests/`. Les tests et scripts existants, ainsi que
`tools/check.sh`, n'ont pas été modifiés.

Critères d'acceptation :

- [x] `deplacer --miroir` est refusé avant toute écriture ; sources et destination
      restent intactes et le code de retour est non nul.
- [x] Une liste contenant `source == destination`, deux fois la même destination ou
      une ligne ambiguë est refusée avant toute copie. La politique de conflit est
      appliquée aux entrées valides.
- [x] Deux sources qui recevraient la même destination avec `renommer` produisent deux
      fichiers distincts et vérifiés ; aucune destination planifiée n'est partagée.
- [x] Une source modifiée pendant la copie n'est pas supprimée en mode `deplacer` ;
      l'opération signale l'échec du nettoyage.
- [x] Si la copie ou sa vérification échoue, une destination préexistante est conservée
      ou restaurée. Le cas MTP ne supprime plus l'original avant d'avoir une copie sûre.
- [x] Le miroir ne supprime rien lorsque le parcours de la source est incomplet ou
      qu'une erreur autre que « absent » empêche de comparer un chemin.
- [x] Chaque scénario possède un test qui échouait avant le correctif et passe après.
- [x] Tests unitaires, tests d'intégration, Clippy et Ruff vérifiés dans un environnement
      `HOME`/`XDG_*` isolé.
- [x] Nouveaux fichiers de test formatés avec `rustfmt`. Le formatage global de l'ancien
      code reste dans le lot 3 pour ne pas mélanger un reformatage massif au correctif.
- [x] Revue à froid effectuée et lot commité.

Choix retenus : refus immédiat de `deplacer --miroir` plutôt qu'une réorganisation du
miroir ; rejet des listes ambiguës avant écriture ; conservation/restauration de la
destination au lieu de la remplacer avant vérification ; reprise uniquement depuis un
temporaire, jamais par ajout dans un fichier final existant ; conservation des copies
déjà vérifiées lors d'une annulation ou d'un échec ultérieur ; réservation d'un
temporaire uniquement pour les fichiers qui en utilisent un.

Preuves :

- Les 8 tests de `robustesse.rs` et le test de `miroir_incomplet.rs` échouaient sur la
  base. Après correction de deux erreurs de harnais, les 9 échouaient pour les défauts
  visés. L'assertion de mode du test miroir a été corrigée avec validation utilisateur :
  elle compare désormais le mode initial réel, dépendant de l'umask.
- Deux tests de `reprise.rs` et le test d'annulation de `sauvegarde.rs` échouent contre
  l'ancien binaire et passent contre le nouveau. Les cas nominaux restent verts.
- Première revue à froid : quatre bugs de restauration/annulation et deux collisions de
  chemins ont été confirmés par lecture. Sept tests de `revue_froide.rs` couvrent ces
  scénarios et la sur-réservation des dossiers ; ils sont rouges sur les binaires
  sauvegardés d'avant correction et verts après. Les hooks de debug `CS_TEST_DIRECT` et
  `CS_TEST_ECHEC_REPRISE` rendent les modes direct et retry déterministes. La
  synchronisation du test de retry a été remplacée avec validation utilisateur.
- Contre-revue : aucun bug bloquant restant. Ses remarques sur la documentation, la
  sur-réservation des dossiers/liens et la course du test de retry ont été traitées.
- État après corrections de revue : 35 tests Rust, 9 tests Python et 5 tests
  d'intégration existants passent. Clippy `--all-targets -D warnings` et Ruff passent.

Limites restantes :

- Deux processus externes écrivant les mêmes destinations ne partagent toujours pas de
  verrou interprocessus.
- Après un arrêt brutal, une sauvegarde `.mimicopy-backup-*` peut rester sur disque ; sa
  restauration n'est pas automatique.
- Le contrôle des métadonnées source précède `remove_file` sans verrouiller les writers
  externes ; la course entre ce contrôle et la suppression n'est pas éliminée.
- Le `metadata().ok()?` de `analyser` peut encore confondre une course de fichier avec un
  fichier déjà traité ; ce fail-open et le code de retour des remarques restent au lot 2.
- `--liste --conflit demander` est encore converti en `ignorer`, la question ne portant
  que sur les éléments top-level ; ce comportement sera tranché au lot 2.

## Lot 2 — Fiabiliser les résultats et la file Python

**Statut : terminé** (branche `vibe/lots-2-3-robustesse`, commits `fc35ff0` à
`eecf087`). Effort : M. Détail, critères cochés, arbitrages et restes à arbitrer :
`plan-lots-2-3-detaille.md` (sections 2.1 à 2.6).

- Propager les erreurs de planification, de lecture et de nettoyage aux événements et
  aux codes de retour.
- Distinguer les fichiers non vérifiés (`modifie`, `sans_empreinte`, chemin absent).
- Valider la configuration Python et garantir la libération de la file avec `try/finally`.
- Remplacer les formats texte ambigus des listes et empreintes attendues.

## Lot 3 — Verrouiller la qualité et la livraison

**Statut : terminé** (même branche, commits `2873828`/`0297aee`, `e23d3b3`,
`3979cf6`, `da42854`). Effort : M. Détail et arbitrages :
`plan-lots-2-3-detaille.md` (sections 3.1 à 3.4).

- Isoler tous les tests avec `HOME`/`XDG_*` temporaires.
- Couvrir déplacement, miroir, conflits, reprise, annulation et corruption à taille/date
  identiques.
- Rendre les contrôles sécurité et format bloquants, avec des messages d'erreur exacts.
- Échouer l'installation si les dépendances indispensables restent absentes et documenter
  la construction reproductible du binaire distribué.


## Lot 4 — Verrou interprocessus

**Statut : terminé, vérifié, revu à froid et commité** (`36c17eb`).
Effort : L. Conception validée par l'utilisateur :
verrou par destination (flock, zero dépendance via extern "C"), copie/déplacement
en exclusif, verifier en partagé, attente visible et annulable. Critères et
limites : `plan-lot4-verrou.md` (critères cochés, constat de réalisation,
choix de conception et questions ouvertes pour la revue).

## Lot 5 — Notes de version dans l'application

**Statut : terminé, vérifié, revu à froid et commité** (`78669e6`).
Effort : M. Conception validée par l'utilisateur :
fenêtre dédiée « Notes de version » + fenêtre « À propos » enrichie (bouton
« Voir les nouveautés »), pas d'affichage automatique ; entrée du menu de
l'icône et commande `mimicopy --notes-version`. Source : `docs/versions.md`
installé dans `$LIB/versions.md`, parsé sans GTK dans `cs_noyau.py`.
Critères, format du fichier et journal : `plan-lot5-notes-version.md`.

## Lot 6 — Éliminer les derniers silencieux

**Statut : terminé, vérifié, revu à froid et commité** (`bb06926`).
Effort : M. Deux volets, continuité des lots 2.1/2.2/2.6
(même mécanisme `erreur_planification`) :
A. refus explicite des valeurs `--conflit` / `--conflit-different` invalides
(code 64 dans `main.rs`, tous modes, y compris chaque partie des formes
combinées « intelligent:renommer » ; erreur fatale code 3 dans `executer()`
pour la réponse stdin à la question « conflits ») — suppression des fallbacks
silencieux « ignorer » / « renommer » ;
B. « Non supprimé (miroir) », « comparaison miroir incomplète » et échec
d'écriture du fichier d'empreintes passent par `erreur_planification` → code
de retour non nul. Ne comptent pas : refus utilisateur du miroir (code 0
conservé) et « source incomplète » (déjà couvert par `plan.incomplets`).
Choix de conception, preuves rouge/vert et appelants Python vérifiés :
`plan-lot6-silencieux.md`. Tests : `moteur/tests/silencieux.rs` (13 tests).
Retouche de revue appliquée : refus code 64 des formes combinées
« demander:* » (trou réel : dégradé silencieux sans question), garde-fou
uid 0 sur les tests chmod, `rust-version = "1.82"` déclaré dans
`moteur/Cargo.toml` (MSRV documenté au README, lot 3.4).

## Lot 7 — Aligner les compteurs UI sur le code de retour

**Statut : terminé, vérifié, revu à froid et commité** (`4bff248`, fix
séparé `9fbf923`).
Effort : M. Choix validé par l'utilisateur :
`modifie` et `sans_empreinte` sont comptés comme erreurs dans l'UI
(surlignage via `ETATS_ECHEC`, filtre « Seulement les problèmes », ligne
« Erreurs » de la progression, compteurs `echecs` de l'événement `fin` et de
l'historique), libellés distingués conservés ; `corrompu` garde son compteur
distinct, périmètre inchangé. Extension arbitrée en cours de lot :
`erreur_planification()` alimente aussi `etat.erreurs` (pas de double
comptage, vérifié site par site). Vérifications : `copier`/`deplacer` ne
produisent jamais `modifie`/`sans_empreinte` (assignations uniquement dans
`verifier()`) ; appelants Python de `fin.echecs` sans effet d'affichage.
Tests rouges sur l'ancien code puis verts (3 Rust dans
`moteur/tests/verifier_etats.rs`, 6 Python dans `tests/test_noyau.py`) ;
pipeline complet vert. Choix documentés, preuves rouge/vert et point hors
lot (`--limite` accepté en mode `verifier` sans effet — fix séparé prévu) :
`plan-lot7-compteurs-ui.md`.

## Lot 8 — Validation de configuration dans l'extension Nautilus

**Statut : terminé, vérifié, revu à froid et commité** (`943f2e3`).
Effort : M. Source unique de vérité : l'extension
import `cs_noyau` depuis le dossier lib déduit de PROGRAMME
(`~/.local/bin/mimicopy` → `~/.local/lib/mimicopy`, calqué sur BIN/LIB de
installer.sh) et réutilise `charger_config()` — favoris relatifs filtrés et
interrupteurs stricts identiques à l'app. Repli obligatoire sans crash de
Nautilus : lecture brute (comportement dégradé d'avant le lot) si le noyau est
absent, cassé ou défaillant ; menus toujours conditionnés à la présence du
programme exécutable. Logique du menu extraite en fonction pure
`specs_fichiers()` ; tests sans Nautilus réel via un faux `gi.repository` et
un harnais en sous-processus (mécanisme d'import réel, absence d'effet de bord
à l'import vérifiée par instantané). Points signalés pour la revue : repli brut
qui honore encore les valeurs non validées, journalisation stderr de
`charger_config()` dans le processus Nautilus, pas de repli `shutil.which`
comme cs_icone.py. Détail, limites de testabilité et journal :
`plan-lot8-nautilus-config.md`.

## Lot 9 — Sérialiser les écritures d'état (etat.json)

**Statut : terminé, vérifié, revu à froid et commité** (`372c422`).
Effort : S. Bug préexistant signalé en revue du lot
2.4 : `ecrire_etat()` écrivait dans `ETAT + ".tmp"` puis `os.replace`, appelé
concurremment par le fil de travail (listener `suivi` sur chaque `progres`)
et le fil UI (`File.ajouter` via `_changement`) → `.tmp` partagé mélangeable,
ETAT transitoirement invalide, icône affichant « Aucune copie en cours ».
Correctif : verrou dédié `_VERROU_ETAT` dans `cs_noyau.py` autour de tout le
corps de `ecrire_etat` — vérifié par lecture de tous les chemins d'appel
qu'aucun n'appelle `ecrire_etat` en tenant `File.verrou` et que
`ecrire_etat` ne prend jamais `File.verrou` : le verrou est une feuille
dans l'ordre des verrous, aucun deadlock possible. OSError toujours avalées.
Alternative « .tmp unique par fil » non retenue (résidus possibles, moins
simple) ; portée intra-processus suffisante (instance unique de l'app,
icône en lecture seule). `cs_icone.py` inchangé : avec le verrou côté
écrivain + `os.replace` atomique, le lecteur ne voit plus jamais de JSON
invalide ; le `except (OSError, ValueError)` existant reste en filet de
sécurité. Honnêteté sur le rouge : test blanc-boîte déterministe (open
espion à rendez-vous dans la section critique) rouge 3/3 sur l'ancien code ;
test boîte noire (4 écrivains + 1 lecteur, payloads ~100 Ko) rouge 10/10
sur cette machine mais dépendant de l'ordonnancement — documenté comme
non déterministe en principe, la preuve déterministe repose sur le test
blanc-boîte. Tests : `tests/test_noyau.py`
(`TestEcritureEtatConcurrence`, 3 tests) ; 114 tests Python verts,
concurrence relancée 5×, ruff et `tools/check.sh` complet verts. Détail,
analyse des appels et journal : `plan-lot9-etat-concurrent.md`.

## Lot 10 — Sauvegardes orphelines `.mimicopy-backup-*` : détection + question

**Statut : terminé, vérifié, revu à froid et commité** (revue 10 bloquante
puis revue 10b saine, delta M1/M3/M4 validé GO par revue10b). Effort : L. Détail, critères, arbitrages et limites
résiduelles : `plan-lot10-backups-orphelins.md`. Après un arrêt brutal, un
backup `.<nom>.mimicopy-backup-<pid>-<epoch>-<n>` peut rester dans la
destination alors que l'original est invisible. Choix validé : détection +
question dans l'app. Côté moteur (`operation.rs`) : scan du **premier
niveau** de la destination APRÈS l'acquisition du verrou exclusif (lot 4) et
AVANT toute écriture — **uniquement si le verrou est acquis** (revue 10,
bloquant B) ; question `q="backups"` (liste tronquée à 100 avec champs
`absente`/`supprimable`, compteurs exhaustifs `n`/`n_absentes`/`n_presentes`
— sémantique M2 : `n_presentes` = supprimables fichier régulier) via
`etat.demander(..., "backups", "ignorer")`. Parsing sur **octets** (OsStr,
revue 10, G), suffixe à la dernière occurrence du marqueur + **epoch >=
1_000_000_000** (revue 10, E). Restauration = **atomique** par `hard_link` +
`remove_file` (revue 10, C : EEXIST = refus propre, jamais d'écrasement),
avec **re-vérification que le backup est toujours un fichier régulier juste
avant l'acte** (revue 10b, M1 : lien symbolique planté pendant la
délibération) ; tout échec de l'acte autre que EEXIST → **remarque +
code 0**, backup conservé, re-détecté au run suivant (revue 10b, M3,
arbitrage « remarque + poursuivre », « acte ≤ consentement »). Suppression =
uniquement les backups dont la destination est un **fichier régulier**,
re-vérifié au moment de supprimer (revue 10, bloquant A) ; limites
résiduelles TOCTOU documentées (D et M1). Côté app :
`cs_noyau.actions_backups` (fonction pure, compteurs exhaustifs pour les
libellés — revue 10, F), `cs_noyau.libelles_confirmation_suppression`
(revue 10b, M4), `DialogueBackups` + **dialogue de confirmation séparé**
avant suppression (défaut = Annuler, Échap/fermeture = annuler, seule la
confirmation envoie « backups supprimer » — flux GTK vérifié par smoke test
manuel sur display réel uniquement, non automatisé). Tests :
`moteur/tests/backups_orphelins.rs` (24 tests ; régressions A, B, E, G
rouges prouvées sur le binaire v1, M1/M3 sur le binaire v2, via
`MIMICOPY_MOTEUR_TEST`), `tests/test_noyau.py` (`TestBackupsOrphelins`).
README mis à jour.

## Journal

- [x] Lot 1 terminé, vérifié, revu à froid et commité.
- [x] Lot 2 terminé, vérifié et revu à froid (6 sous-lots, chacun revu à froid).
- [x] Lot 3 terminé, vérifié et revu à froid (4 sous-lots, chacun revu à froid).
- [x] Lot 4 terminé, vérifié et revu à froid.
- [x] Lot 5 terminé, vérifié et revu à froid.
- [x] Lot 6 terminé, vérifié et revu à froid.
- [x] Lot 7 terminé, vérifié et revu à froid.
- [x] Lot 8 terminé, vérifié et revu à froid.
- [x] Lot 9 terminé, vérifié et revu à froid.
- [x] Lot 10 terminé, vérifié, revu à froid et commité.
- [x] Fix séparé `vibe/fix-printerr` (bug préexistant signalé par la revue du lot D2,
  tracée dans « Limites restantes » sur la branche du lot D2) : les trois sites
  `ligne.printerr(...)` de `do_command_line` dans `app/cs_app.py` (commande inconnue,
  `copier` sans fichiers, `deplacer --miroir`) passent à `ligne.printerr_literal(...)`
  — `printerr` n'existe pas en PyGObject (seuls `print_literal`/`printerr_literal`
  sont exposés) : avant, `AttributeError`, traceback et code de retour 0 au lieu du
  code 2 prévu. Preuves rouge/vert par exécution de copies isolées dans
  `/tmp` (APP_ID unique, backend broadway GTK4 et bus D-Bus privés, HOME jetable) :
  sur le code d'origine les 3 chemins sortent en traceback + exit 0 ; après correctif,
  message clair sur stderr + exit 2. Aucun test existant ne pinçait ces chemins.
