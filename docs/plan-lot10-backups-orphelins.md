# Lot 10 — Sauvegardes orphelines `.mimicopy-backup-*` : détection + question

Base : branche `vibe/lots-2-3-robustesse` (PR #5, lots 2 à 9 commités).
Effort : L (restauration de fichiers, protocole question/réponse, UI).
Choix validé par l'utilisateur : **détection + question dans l'app**.

Contexte : pendant un remplacement, l'ancienne destination est conservée
dans `.<nom>.mimicopy-backup-<pid>-<epoch>-<n>` (cf. `chemin_sauvegarde`)
jusqu'à la vérification. Après un arrêt brutal, ce fichier reste et
l'original peut être invisible. Grâce au verrou du lot 4, à l'acquisition
d'une opération sur un dossier, aucun autre moteur n'y travaille : les
backups présents sont orphelins.

## Règles de sécurité (non négociables)

- **Jamais d'écrasement** d'une destination existante lors d'une
  restauration sans confirmation explicite séparée.
- **Jamais de suppression** d'un backup dont la destination n'est pas un
  **fichier régulier confirmé** (absente, dossier, lien symbolique valide
  ou cassé, état indéterminable : c'est peut-être la seule copie de
  l'original) — révisé par la revue 10 (bloquant A).
- Fermer la question ou ne pas répondre = **ignorer** (l'opération
  continue) ; cette question ne doit **jamais annuler** l'opération.
- Scan limité au **premier niveau** du dossier destination (pas de
  récursion) — limite documentée.
- **Scan uniquement si le verrou exclusif est acquis** (revue 10, bloquant
  B) : en fail-open du verrou, un backup visible peut être actif (autre
  moteur) — on ne scanne pas, on ne pose pas de question.

## Côté moteur (Rust)

- [x] À l'acquisition du verrou dans `executer()`, **uniquement si le
      verrou est acquis** (revue 10, B), scanner le dossier destination
      pour le motif `.mimicopy-backup-*` ; déduire la destination de
      chaque backup (retirer le `.` initial et le suffixe
      `.mimicopy-backup-<pid>-<epoch>-<n>`, epoch >= 1_000_000_000 —
      revue 10, E ; parsing sur octets OsStr, revue 10, G).
- [x] Si des backups existent : événement `t="question"`, `q="backups"`
      avec la liste (backup, destination, `absente`, `supprimable`,
      taille, date — liste tronquée à 100) et les compteurs exhaustifs
      `n`/`n_absentes`/`n_presentes` via
      `etat.demander(..., "backups", "ignorer")`.
- [x] Réponse `restaurer` : installation **atomique** par
      `fs::hard_link` puis `fs::remove_file` du backup (revue 10, C) pour
      chaque backup dont la destination est **absente**, avec **re-vérification
      que le backup est toujours un fichier régulier juste avant l'acte**
      (revue 10b, M1) ; EEXIST (destination existante ou réapparue) = refus
      propre avec remarque, jamais d'écrasement ; tout autre échec de l'acte
      → **remarque explicite, backup conservé, aucune erreur de
      planification** (revue 10b, M3, arbitrage « remarque + poursuivre ») ;
      échec du remove_file suivant = remarque (destination déjà en place,
      même inode).
- [x] Réponse `supprimer` : supprimés uniquement les backups dont la
      destination est un **fichier régulier**, re-vérifié au moment de
      supprimer (revue 10, A) ; absente, dossier, lien (valide ou cassé),
      état indéterminable → conservés (remarque explicite).
- [x] Réponse `ignorer` / EOF / fermeture : rien, l'opération continue.
- [x] Vérifier que le miroir exclut toujours ces fichiers (déjà le cas via
      `contains(".mimicopy-backup-")`) et documenter le parsing du nom
      (limite : un nom contenant lui-même `.mimicopy-backup-`).

## Côté app (Python)

- [x] `cs_noyau.Tache` : transporter la question `backups` (mécanisme
      `question`/`repondre` existant à réutiliser).
- [x] `cs_app.py` : `DialogueBackups` listant chaque backup avec sa
      destination et son état (restaurable / supprimable / protégée),
      boutons contextuels dont les libellés utilisent les compteurs
      **exhaustifs** `n_absentes`/`n_presentes` (revue 10, F) : « Restaurer
      N originaux absents » (si concerné), « Supprimer N sauvegardes… »
      (si concerné) qui ouvre un **dialogue de confirmation séparé**
      (`DialogueConfirmationSuppression` : action destructive, bouton par
      défaut = Annuler, Échap/fermeture = annuler, seule la confirmation
      envoie « backups supprimer »), « Ignorer » par défaut. Libellés
      français explicites sur ce qui sera fait et sur les protégées ;
      fermeture = ignorer. Branchement dans `rafraichir()` comme
      `conflits`/`miroir`.
- [x] Logique de décision (quelles actions sont proposées selon les cas,
      compteurs exhaustifs avec repli sur la liste si incohérents)
      extraite en fonction pure testable sans GTK (`actions_backups`).

## Tests

- [x] Rust (nouveau `moteur/tests/backups_orphelins.rs`, 24 tests) :
      restauration d'un original absent ; ignorer conserve tout ;
      suppression limitée aux destinations fichier régulier ; refus de
      supprimer un backup dont la destination est absente, dossier ou lien
      (valide/cassé) ; opération qui continue après la réponse ; restauration
      atomique (destination réapparue = EEXIST) ; double backup ; noms
      non-UTF8 ; suffixe date ignoré (epoch) ; >100 backups (compteurs
      exhaustifs) ; fail-open du verrou (aucune question) ; mode verifier ;
      annuler et double réponse pendant la question ; **revue 10b** : backup
      remplacé par un lien symbolique pendant la délibération (M1, refus
      propre), backup disparu pendant la délibération (M3, remarque + code 0),
      backup conservé re-détecté au run suivant. Rouge prouvé sur le binaire
      v1 (`MIMICOPY_MOTEUR_TEST=/tmp/mimicopy-moteur-lot10-v1`) pour les
      régressions A, B, E, G, sur le binaire v2
      (`/tmp/mimicopy-moteur-lot10-v2`, compilé avec `CARGO_TARGET_DIR`
      dédié) pour M1/M3, et sur le binaire d'avant le lot 10 pour les tests
      dépendant de la question.
- [x] Python : fonction de décision (compteurs exhaustifs, protégées,
      replis) + transport question/réponse + libellés de confirmation en
      fonction pure (revue 10b, M4) ; smoke test UI sur display réel
      (libellés exhaustifs, flux de confirmation, garde anti-double-réponse).
- [x] Plan coché + journal ; section Lot 10 dans `docs/plan-robustesse.md` ;
      README : la limite « restauration ou suppression reste manuelle »
      est remplacée par le comportement réel.
- [ ] Pipeline complet vert ; revue à froid (profil puissant).

## Arbitrages de conception (v1, soumis à la revue à froid)

- **Réponse invalide à la question** → remarque + repli sur « ignorer »
  (fail-safe), jamais d'erreur fatale : le plan interdit que cette question
  annule l'opération, et aucune action n'est prise sur une réponse ambiguë.
- **« annuler » reçu pendant cette question** → rien n'est fait aux backups ;
  seul le drapeau global d'annulation (commande stdin « annuler ») interrompt
  l'opération, comme partout ailleurs.
- **Destination à l'état indéterminable** (stat en erreur hors NotFound) →
  l'entrée est écartée du scan avec remarque : dans le doute, on conserve.
- **Échec de suppression** → `erreur_planification` (précédent miroir du
  lot 6 : l'utilisateur a confirmé, l'échec n'est pas un refus).

## Revue 10 (verdict bloquant) — corrections appliquées (v2)

Décisions validées par l'utilisateur, appliquées telles quelles :

- **A (bloquant)** — la suppression exige une destination **fichier
  régulier** (`symlink_metadata(...).is_file()`), re-vérifiée au moment de
  supprimer ; dossier, lien symbolique (valide ou cassé), absent ou état
  indéterminable → backup **conservé**, jamais supprimé, avec remarque
  explicite. Preuve rouge v1 : la question classait `lien-casse`,
  `lien-valide` et `dos` en `n_presentes` (supprimables). Tests :
  `suppression_refusee_quand_la_destination_est_un_dossier`,
  `suppression_refusee_quand_la_destination_est_un_lien_symbolique`
  (avec témoin fichier régulier supprimé).
- **B (bloquant)** — si `_verrou_destination.is_none()` (fail-open du lot
  4), **aucun scan, aucune question** ; l'opération poursuit normalement.
  Test déterministe : `XDG_RUNTIME_DIR/mimicopy` en lien symbolique →
  `acquerir()` échoue → `aucune_question_si_le_verrou_n_est_pas_acquis`.
- **C** — restauration atomique par `fs::hard_link(backup, destination)`
  puis `fs::remove_file(backup)` (même répertoire, même FS, zero-dépendance
  std conservée) : EEXIST = refus propre sans fenêtre de course (l'ancienne
  approche re-vérification + rename avait une fenêtre TOCTOU). Autre échec
  de hard_link (FS sans liens physiques type exFAT, permission) →
  `erreur_planification`, backup conservé. Échec du remove_file suivant →
  remarque (destination déjà en place, même inode, rien perdu). Test :
  `destination_reapparue_entre_la_question_et_la_restauration_n_est_pas_ecrassee`.
  La fenêtre exacte « entre le contrôle et l'acte » n'existe plus côté
  restauration (l'acte EST le contrôle, atomique).
- **D** — TOCTOU symétrique sur supprimer : mitigation au mieux
  (re-vérification `is_file()` immédiatement avant `remove_file`) ;
  **limite résiduelle acceptée et documentée** : fenêtre de quelques
  microsecondes pour un processus externe hors verrou.
- **E** — garde-fou epoch dans `analyser_nom_sauvegarde` : exiger
  epoch >= 1_000_000_000 (2e nombre du suffixe) ; un suffixe « date »
  (`.config.mimicopy-backup-2024-01-15`) est ignoré. Test :
  `suffixe_date_n_est_pas_un_backup`. Seuls les tests du lot 10 ont été
  ajustés (epochs factices >= 1e9) ; les tests des lots précédents sont
  intacts.
- **F** — consentement/acte au-delà de 100 backups : (1) `actions_backups`
  et `DialogueBackups` utilisent les compteurs exhaustifs
  `n_absentes`/`n_presentes` pour les libellés des boutons (repli sur la
  liste si absents/invalides/incohérents) ; (2) dialogue de confirmation
  GTK4 séparé avant toute suppression (`DialogueConfirmationSuppression` :
  destructive, défaut = Annuler, Échap/fermeture = annuler) — le clic sur
  « Supprimer » n'envoie rien, seule la confirmation envoie
  « backups supprimer ». Garde-fou sur les entrées à état inconnu conservé.
  Sémantique des compteurs précisée : `n_absentes` = restaurables
  (destination absente), `n_presentes` = supprimables (destination fichier
  régulier) ; les protégées (destination non fichier) ne comptent dans
  aucun des deux et sont affichées à part (`n_protegees` côté app).
- **G** — parsing sur octets (`OsStrExt::as_bytes` /
  `OsStringExt::from_vec`, unix) : un nom de destination non-UTF8 est
  préservé octet par octet (l'affichage JSON reste en `to_string_lossy`,
  sans effet sur l'acte). Test : `restauration_preserve_les_noms_non_utf8`.
- **H** — couverture comblée : double backup pour une même destination
  (premier restauré, second refusé EEXIST et conservé — arbitrage
  documenté), destination dossier/lien (A), >100 backups (F),
  fail-open du verrou (B), mode `verifier` ne scanne pas, réponse
  « annuler » (code 2 global, backups intacts) et double réponse (seule la
  première est consommée).

## Revue 10b (verdict sain, 4 mineurs) — arbitrages finaux appliqués (v3)

- **M1 (corrigé)** — fenêtre côté SOURCE du hard_link : pendant la
  délibération utilisateur (fenêtre de **minutes**), un processus externe
  peut remplacer le backup par un **lien symbolique** ; `hard_link` ne
  déréférence pas les liens → la destination deviendrait un lien vers une
  cible choisie et le nom du backup serait supprimé (l'acte différerait du
  consentement). Correction : juste avant `fs::hard_link`, re-vérification
  `symlink_metadata(backup).is_file()` ; si le backup n'est plus un fichier
  régulier (lien, dossier, disparu…) → remarque explicite nommant le backup,
  **aucun acte**, backup conservé, l'opération poursuit (code 0). Test
  déterministe : `backup_remplace_par_un_lien_pendant_la_deliberation_n_est_pas_restaure`
  (rouge prouvé sur le binaire v2 : la destination était créée). **Limite
  résiduelle documentée** (au même endroit que la limite D, voir ci-dessous) :
  fenêtre de quelques microsecondes entre cette re-vérification et le
  hard_link.
- **M3 (arbitrage « remarque + poursuivre »)** — tout échec de l'acte de
  restauration autre que EEXIST (EEXIST reste un refus propre avec remarque)
  → **remarque explicite nommant le backup, backup conservé, AUCUNE erreur
  de planification** : le code de retour global reste **0**, l'opération de
  copie poursuit et réussit ; le backup sera **re-détecté au run suivant**
  (testé : `backup_conserve_est_re_detecte_lors_de_l_operation_suivante`).
  Le sens sûr est « acte ≤ consentement » : on fait moins que prévu, jamais
  plus. Test mis à jour :
  `backup_disparu_pendant_la_deliberation_remarque_et_operation_reussit`
  (attend code 0 + remarque, rouge prouvé sur v2 qui renvoyait code 1).
  Le chemin « FS sans liens durs (exFAT) » n'est pas testable
  automatiquement sans hook/LD_PRELOAD : couvert par lecture de code et par
  l'expérience LD_PRELOAD du reviewer ; le comportement y est désormais
  remarque + code 0.
- **M2 (sans changement de code)** — le nom `n_presentes` est conservé avec
  sa sémantique redéfinie (supprimables = destinations **fichier régulier**) ;
  cohérence vérifiée partout : commentaires de `operation.rs`, docstring de
  `cs_noyau.actions_backups` (précisée), plan, README.
- **M4 (couverture)** — les libellés du dialogue de confirmation sont
  extraits en fonction pure `cs_noyau.libelles_confirmation_suppression(n)`
  (testée dans `tests/test_noyau.py` : compte exhaustif dans les libellés,
  forme exacte, « Annuler » constant) et utilisés par
  `DialogueConfirmationSuppression`. **Point non vérifié automatiquement** :
  le flux GTK du dialogue (bouton par défaut = Annuler, Échap/fermeture =
  annuler, confirmation envoyant « backups supprimer », garde
  anti-double-réponse) a été vérifié par **smoke test manuel sur display
  réel uniquement**, non automatisé (pas de harnais GTK dans les tests).

## Limites résiduelles documentées (acceptées)

- **TOCTOU supprimer** (revue 10, D) : fenêtre de quelques microsecondes
  entre le contrôle `is_file()` de la destination et `remove_file` du
  backup, pour un processus externe hors verrou — mitigation au mieux en
  place, risque résiduel accepté.
- **TOCTOU restauration côté source** (revue 10b, M1) : fenêtre de quelques
  microsecondes entre la re-vérification `is_file()` du backup et le
  `hard_link` — même nature que la limite D, mitigation au mieux en place
  (la fenêtre de délibération, elle, est couverte par la re-vérification).
- **Verrou (lot 4)** : le verrou ne coordonne que les processus de la
  **même machine** (NFS multi-machine non couvert) et les chevauchements
  **parent/enfant** ne sont pas détectés ; en fail-open (verrou
  impossible), le scan des backups est **sauté** (revue 10, B) — les
  backups orphelins ne sont alors ni détectés ni proposés.
- Scan du **premier niveau** uniquement (pas de récursion) ; mode
  `verifier` non concerné (pas de destination unique) ; un fichier créé à
  la main dont le nom épouse exactement le motif **avec epoch plausible**
  (>= 1_000_000_000) est indistinguable d'un vrai backup ; la liste de la
  question est tronquée à 100 entrées (compteurs exhaustifs) ; sur un FS
  sans liens physiques (exFAT…), la restauration est abandonnée avec une
  **remarque explicite** (backup conservé, opération poursuivie, code 0 —
  revue 10b, M3) plutôt que de dégrader en renommage non atomique.

## Journal

- [x] Lot 10 terminé, vérifié, revu à froid et commité.
