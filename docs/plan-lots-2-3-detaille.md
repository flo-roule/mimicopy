# Plan détaillé — Lots 2 et 3 de robustesse

Base : `bd65c78` (`origin/main`, lot 1 mergé via PR #4). Branche de travail :
`vibe/lots-2-3-robustesse` (worktree isolé). Ce document détaille les critères
d'acceptation testables pour chaque point des lots 2 et 3 du `plan-robustesse.md`.

Effort relatif : S = localisé, M = plusieurs fonctions, L = logique métier délicate.

Décisions validées par l'utilisateur (2026-12-20) :
- Lot 2.5 : format **JSON Lines** (option A), avec rétrocompatibilité TAB + avertissement.
- Lot 2.6 : **refus explicite** de `--liste --conflit demander` (option A, code 64).
- Lot 3.3 : `cargo fmt` global dans un commit dédié **avant** de rendre le format bloquant.

---

## LOT 2 — Fiabiliser les résultats et la file Python

**Effort global : M.** Fichiers touchés : `moteur/src/operation.rs`, `moteur/src/etat.rs`,
`moteur/src/main.rs`, `app/cs_noyau.py`, `tests/test_noyau.py`, `moteur/tests/` (nouveaux).

### 2.1 — Propager les erreurs de planification aux codes de retour

**Effort : S. Statut : terminé (revue à froid + extension validée).**

**Constat de réalisation :** le critère « dossier illisible » était déjà couvert par
`plan.incomplets` (lot 1) ; le bug réel était les remarques graves sans compteur.
Mécanisme retenu : `Etat::erreurs_planification` (AtomicU64) + méthode
`Etat::erreur_planification()` qui journalise et compte ; lu dans le calcul final de
`executer()` après `planificateur.join()` (pas de course).

**Critères d'acceptation :**

- [x] Un dossier source illisible (permissions refusées) provoque un code de retour non nul
      et un événement `"resultat": "erreurs"`.
- [x] Un lien symbolique non copié (destination ne gérant pas les liens, ou échec de création
      du lien) provoque un code de retour non nul.
- [x] Une remarque de type « Fichier spécial ignoré » (fifo, socket) ne provoque **pas**
      d'erreur (comportement volontaire).
- [x] Test Rust : `moteur/tests/planification_incomplete.rs` (6 tests, rouge/vert prouvé).

**Extension validée par l'utilisateur (2026-12-20)** après revue à froid, même mécanisme :
- [x] M1 : source top-level introuvable (`executer`, ex-l. 1204) → code non nul. Change un
      contrat visible : une source absente fait désormais échouer l'opération (code 1).
- [x] M2 : fichier source face à un dossier de même nom dans la destination
      (`planifier_fichier`, ex-l. 795) → code non nul, politique de conflit inchangée.
- [x] M3 : destination à l'intérieur de la source (`executer`, ex-l. 1217) → code non nul.
- [x] Test « dossier illisible » sauté proprement sous uid 0 (chmod 000 inopérant).

**Reste à arbitrer (signalé par la revue, non traité)** : « Non supprimé (miroir) »,
« Miroir ignoré, comparaison incomplète », « Le fichier d'empreintes n'a pas pu être
écrit », lien dont la destination existe compté en `sautes`, « Introuvable » de
`verifier()` (lot 2.2). Le compteur n'est pas exposé dans l'événement JSON `fin`
(contrat d'interface, à décider).

### 2.2 — Distinguer les fichiers non vérifiés dans `verifier`

**Effort : S. Statut : terminé (revue à froid + extensions validées).**

**Critères d'acceptation :**

- [x] Un fichier `modifie` (taille ou mtime différent de l'attribut enregistré) provoque un
      code de retour non nul.
- [x] Un fichier `sans_empreinte` (pas d'attribut, pas d'entrée dans `--attendu`) provoque
      un code de retour non nul.
- [x] Un chemin listé dans `--attendu` mais absent du disque (« Introuvable » de
      `verifier()`) provoque un code de retour non nul (via `erreur_planification`).
- [x] Test Rust : `moteur/tests/verifier_etats.rs` (10 tests, rouge/vert prouvé), avec
      garde-fous uid 0 et xattr absents.

**Extensions validées par l'utilisateur (2026-12-20)** après revue à froid :
- [x] Dossier illisible dans `verifier()` (read_dir en erreur, entrées illisibles) →
      `erreur_planification`, code non nul (avant : saut silencieux, rc=0).
- [x] Exclusions dans `verifier()` : motifs `--exclure` appliqués aux fichiers **et aux
      dossiers** (aligné sur `parcourir()`) ; exclusions automatiques alignées sur
      `collecter_miroir()` (`.cs-tmp`, `.echec-verification`, `.mimicopy-backup-`).
- [x] Harnais `tests/integration.sh` : capture du code de retour du test 3 (contrat
      volontaire) et garde-fou xattr sur les tests 2 et 3.

**Effets de bord assumés (contrat)** : une tâche « verifier » contenant des fichiers
`modifie`/`sans_empreinte` est désormais en état « erreurs » dans l'app Python (au lieu de
« fini ») ; vérifier un dossier jamais copié par le moteur retourne « erreurs ».

**Reste à arbitrer (signalé, non traité)** : compteurs UI incohérents (ligne « Erreurs » à
0, `ETATS_ECHEC` sans `modifie`/`sans_empreinte`, compteur `echecs` de `fin`) — cosmétique,
lot UI ultérieur ; liens symboliques ignorés silencieusement dans un dossier vérifié
(préexistant) ; le test de nom `--exclure` s'applique aussi à une source passée
explicitement en argument (écart assumé avec `copier`).

### 2.3 — Valider la configuration Python

**Effort : S. Statut : terminé (revue à froid, OK pour intégrer).**

**Critères d'acceptation :**

- [x] `charger_config()` valide chaque clé : type attendu, bornes (référentiel
      `BORNES`/`CHOIX`/`INTERRUPTEURS`/`LISTES_CHAINES` dans `cs_noyau.py`, bornes alignées
      sur `FenetrePreferences`) ; test de couverture verrouillant que toute clé de
      `DEFAUTS` est dans le référentiel.
- [x] Une valeur invalide est remplacée par le défaut et journalisée sur stderr, sans
      crash ni réécriture du fichier ; config absente/illisible inchangée (défauts,
      silencieux).
- [x] Favoris filtrés : chaînes non vides **et chemins absolus** (justifié : créés via
      `Gtk.FileDialog`, consommés depuis des CWD imprévisibles — app, icône, extension).
      `exclusions` : non-chaînes et chaînes vides filtrées.
- [x] Tests Python : `tests/test_noyau.py` classe `TestValidationConfig` (20 nouveaux
      tests, 29 au total), config injectée en répertoire temporaire.
- [x] Retouche post-revue : borne haute de `limite` = 2⁶⁴−1 (max u64) — au-delà, le
      `parse::<u64>()` du moteur échouait et retombait sur débit illimité silencieux.

**Reste à arbitrer (signalé par la revue, non traité)** : `mimicopy_nautilus.py` a son
propre lecteur `config()` sans validation (incohérence entre processus — lot dédié à
envisager) ; floats intégraux JSON rejetés (stricteté assumée, aucun écrivain du dépôt
n'en produit) ; duplication du référentiel de bornes avec `cs_app.py` (source unique à
envisager) ; `_migrer()` s'exécute à l'import de `cs_noyau` et peut renommer le vrai
`~/.config/copie-securisee` — **à traiter dans le lot 3.1** (isolation des tests).

### 2.4 — Garantir la libération de la file avec `try/finally`

**Effort : S. Statut : terminé (revue à froid, OK pour intégrer).**

**Critères d'acceptation :**

- [x] `_travailler()` enveloppe `charger_config()` + `tache.executer(cfg)` dans un
      `try/except/finally` qui garantit dans tous les cas `self._fil = None` (sous
      verrou), `self._changement()`, `self._lancer_si_libre()` — y compris si
      `_changement()` lève (imbrication `try/finally`, retouche post-revue).
- [x] Une exception dans `executer` est journalisée sur stderr, le sous-processus vivant
      est tué (`proc.kill()` + `wait()` — la voie gracieuse `annuler` est écartée : la
      boucle de lecture est morte), et la tâche passe en état `"erreur"` via
      `tache._evenement(...)` sauf si un état final était déjà atteint (résultat réel
      conservé).
- [x] Tests Python : `TestFileRobustesse` (4 tests, mocks + `threading.Event`, attentes
      bornées, 20 relances sans flaky) : exception dans `executer` → tâche en « erreur »
      + enchaînement + `_fil` réinitialisé + processus orphelin tué ; exception après
      `fin` → résultat conservé ; enchaînement nominal ; callback `sur_changement`
      défaillant → enchaînement garanti.

**Reste à arbitrer (signalé par la revue, pré-existant, non traité)** : écritures
concurrentes de `ETAT + ".tmp"` depuis plusieurs fils (JSON transitoirement corrompu
possible, lu par `cs_icone.py` qui attrape le `ValueError`) — piste : tmp unique par fil
ou verrou dans `ecrire_etat`, lot dédié. Rappel : `_migrer()` à l'import de `cs_noyau`
→ lot 3.1.

### 2.5 — Formats non ambigus pour `--liste` et `--attendu`

**Effort : M. Statut : terminé (revue à froid approfondie, OK + retouches M1/M2/M3).**

**Décision validée : JSON Lines**, avec rétrocompatibilité de l'ancien format TAB
(avertissement dans les `remarques`).

**Critères d'acceptation :**

- [x] `--liste` accepte un fichier JSON Lines : `{"src": "...", "dst": "..."}` par ligne.
- [x] `--attendu` accepte un fichier JSON Lines : `{"algo": "b2", "hash": "...", "chemin": "..."}` par ligne.
- [x] L'ancien format TAB est encore accepté (rétrocompatibilité) avec un avertissement
      dans les `remarques` (propagé à l'événement `fin` et à l'historique).
- [x] Un chemin contenant un tab ou un newline est correctement parsé en JSON Lines
      (parser `objet_plat` dans `json.rs` : échappements standards + `\uXXXX` avec paires
      de substitution, zéro panic, refus strict des structures inattendues).
- [x] Test Rust : `moteur/tests/formats_lignes.rs` (12 tests, 9/9 rouges sur l'ancien
      code) + `TestFormatsLignes` Python (3 tests) ; round-trip réel Python→moteur vérifié
      (espaces, accents, tab, newline, guillemets, emoji).
- [x] `cs_noyau.py` : `tache_recopier_echecs` et `tache_reverifier` écrivent désormais du
      JSON Lines (`json.dumps`, `ensure_ascii=False`).

**Détection du format** (durcie après revue) : première ligne non vide ; `{` suivi
(après espaces) d'un guillemet ou de `}` ⇒ JSON Lines ; `[` ⇒ refus explicite
« objet JSON attendu, pas un tableau » ; sinon TAB. BOM U+FEFF retiré en tête. Mélange
des formats refusé dans les deux sens, sans repli silencieux. Limite assumée documentée :
un chemin TAB commençant par `{"` en première ligne est détecté JSON → erreur explicite
localisée (fail-closed, jamais de corruption silencieuse).

**Contrat validé par l'utilisateur** : `--attendu` est **strict** — ligne invalide, algo
inconnu, champ vide ou fichier illisible ⇒ erreur fatale (code 3), avant : ignoré
silencieusement (faux « ok » possible). Les validations de `lire_liste` sont partagées
entre les deux formats, messages TAB conservés à l'identique.

**Limites volontaires du parser** : objets plats uniquement (valeurs chaînes) ; clés
dupliquées refusées ; chemins dupliqués dans `--attendu` : dernier gagne (inchangé).

### 2.6 — Trancher le comportement de `--liste --conflit demander`

**Effort : S. Statut : terminé (revue à froid, OK).**

**Décision validée : refus explicite** (code 64), y compris quand « demander » vient de la
valeur par défaut, et y compris la forme combinée `demander:renommer` (trou trouvé par
l'agent principal en validation, corrigé : le refus porte sur la partie avant `:`).

**Critères d'acceptation :**

- [x] `--liste` avec conflit « demander » (explicite, défaut, ou forme combinée) → code 64,
      message listant les valeurs acceptées, aucune écriture (refus dans `main.rs`, avant
      `operation::executer`).
- [x] `--liste` avec un conflit valide (y compris formes combinées valides comme
      `intelligent:renommer`) : comportement inchangé.
- [x] Tests Rust : `moteur/tests/liste_conflit.rs` (5 tests, rouge/vert prouvé).
- [x] Doc d'usage (`//!` de `main.rs`) mise à jour. Seul appelant Python de `--liste`
      (`tache_recopier_echecs`, conflit `ecraser`) non affecté.

**Reste à arbitrer (signalé par la revue, hors lot)** : les valeurs de `--conflit`
*invalides* (« Demander », « demander » avec espace, « », « :renommer ») restent converties
silencieusement en `ignorer` dans `executer()` — piste : refuser toute valeur invalide
dans `main()`, tous modes ; `verifier --liste F` est désormais refusé alors que `--liste`
y est ignoré (invocation sans sens, mineur).

---

## LOT 3 — Verrouiller la qualité et la livraison

**Effort global : M.** Fichiers touchés : `tools/check.sh`, `installer.sh`, `tests/integration.sh`,
`moteur/tests/` (nouveaux), `README.md`, `.github/` ou équivalent CI (nouveau).

### 3.1 — Isoler tous les tests avec `HOME`/`XDG_*` temporaires

**Effort : M. Statut : terminé (revue à froid, OK + garde-fou recentré par l'agent principal).**

**Audit initial (preuves par sondes)** : les tests Rust étaient déjà isolés (harnais
`BacASable`) ; `tests/integration.sh` polluait le vrai HOME (historique du moteur) ;
`tests/test_noyau.py` importait `cs_noyau` avec le vrai environnement, et `_migrer()` à
l'import renommait de vrais dossiers `copie-securisee`.

**Critères d'acceptation :**

- [x] Tests Rust : audit complet, déjà isolés, aucun changement nécessaire.
- [x] `tests/integration.sh` : bascule `HOME`/`XDG_*` vers un bac `mktemp` **après** la
      compilation (cargo garde son registry), trap de nettoyage étendu.
- [x] `tests/test_noyau.py` : `HOME`/`XDG_*` temporaires définis **avant** l'import de
      `cs_noyau` (nettoyés par `atexit`, `XDG_RUNTIME_DIR` en 0700).
- [x] `tools/check.sh` : fonction `en_isolation` (HOME/XDG jetables, `CARGO_HOME`/
      `RUSTUP_HOME` préservés) sur `cargo test`, `unittest`, `integration.sh` — pas de
      bascule globale (bandit/semgrep installés en `--user` casseraient) ; garde-fou de
      fin de pipeline comparant les dossiers Mimicopy du vrai HOME.
- [x] `_migrer()` → `migrer()` public, **appel à l'import supprimé**, remplacé par
      `N.migrer()` dans `cs_app.main()` et `cs_icone.main()` (tous les points d'entrée
      vérifiés ; idempotent ; l'installateur migre déjà à l'installation).
- [x] Preuves : pipeline complet vert, vrai HOME strictement inchangé avant/après,
      test négatif du garde-fou (pollution détectée, rc=1).

**Arbitrage post-revue (agent principal)** : le garde-fou ne compare que les chemins
**nouveaux** (résidus de test, critère du plan) au lieu de l'instantané complet
(chemins/tailles/mtime) — élimine les faux positifs si l'application est utilisée
pendant le pipeline. Validé sur 4 cas : sain, mtime modifié (ignoré), nouveau fichier
(détecté), migration sauvage `copie-securisee` (détectée). Message invitant à relancer
sans utiliser Mimicopy le cas échéant.

**Limites documentées** : `ETAT` (XDG_RUNTIME_DIR) non surveillé ; `XDG_*` personnalisés
non couverts ; `find` GNU (projet Linux/Nautilus) ; fenêtre mineure avant le `trap` dans
`integration.sh` (préexistant pour TMP2/TMP3) — **résolu par le lot 3.2** (trap armé avant
le premier scénario, tous les bacs enregistrés).

**Effet de bord assumé** : un processus qui importe `cs_noyau` sans être l'app ou l'icône
ne déclenche plus la reprise 2.0 ; cas « extension Nautilus seule après MAJ sans
réinstallation » auto-cicatrisant au premier lancement de l'app.

### 3.2 — Couvrir les scénarios métier manquants en tests d'intégration

**Effort : M. Statut : terminé (revue à froid approfondie, OK + retouches).**

**Problème actuel :** `tests/integration.sh` ne couvre que 5 cas simples (copie, vérif,
corruption, BLAKE2b, SHA-256). Manquent : déplacement, miroir, conflits, reprise, annulation.

**Critères d'acceptation :**

- [x] **Déplacement** : copie puis suppression de la source ; vérifie que la source a disparu
      et que la destination est vérifiée. (test 6)
- [x] **Déplacement avec source modifiée** : modifie la source pendant la copie (via hook
      `CS_TEST_*`), vérifie que l'original est conservé et que l'état est `echec_nettoyage`.
      (test 7 — modification obtenue par synchronisation « pause » en release, sans hook,
      voir constat)
- [x] **Miroir** : destination avec un fichier en trop ; vérifie que le fichier est supprimé
      après confirmation (ou avec `--miroir-confirme`). (tests 9 et 10, + refus test 8)
- [x] **Miroir avec source incomplète** : dossier source illisible ; vérifie que rien n'est
      supprimé de la destination. (test 11, garde-fou uid 0)
- [x] **Conflit `renommer`** : deux sources avec le même nom ; vérifie que les deux sont
      copiées avec des noms distincts. (test 12)
- [x] **Reprise sur copie interrompue** : interrompt une copie (SIGKILL ou hook), relance,
      vérifie que la copie reprend depuis le temporaire. (test 13 — temporaire créé par le
      test avec le début de la source, message « reprise à N octets » asserté)
- [x] **Annulation** : lance une copie, envoie `annuler` sur stdin, vérifie code retour 2
      et que les fichiers déjà vérifiés sont conservés. (test 14 — synchronisé par
      pause/preuve, déterministe)
- [x] **Corruption à taille/date identiques** : copie, modifie le contenu sans changer la
      taille ni le mtime, revérifie ; vérifie que `corrompu` est détecté. (test 15, sonde
      xattr réutilisée)
- [x] Chaque scénario est un bloc indépendant dans `tests/integration.sh` avec son propre
      `mktemp -d` et cleanup. (bacs enregistrés dans `BACS`, trap unique `nettoyage`)

**Constat de réalisation :**

- 10 nouveaux blocs (tests 6 à 15) dans `tests/integration.sh`, helpers
  `ok`/`die`/`attendre_motif`/`lancer_controle`/`terminer_controle`/`preparer_miroir`/
  `fichier_rempli`. En-tête du script mis à jour (liste des scénarios).
- **Tous les scénarios tournent sur le binaire release, sans hook ni binaire debug ni
  modification du moteur.** Les hooks `CS_TEST_*` étant inertes en release, les scénarios
  7 et 14 (course inévitable sinon) sont rendus déterministes par synchronisation : le test
  pilote le moteur par stdin (commandes « pause »/« reprendre »/« annuler ») via un fifo et
  n'agit qu'après preuve d'état observée dans les événements JSON (« "pause":true »,
  « "etat":"verifie" »), `--limite` garantissant que l'opération est encore en cours.
- Tests 6/7 : destination préexistante + `--conflit ecraser` pour forcer le chemin
  « copie + vérification + nettoyage » (sinon raccourci « renommage même disque » de
  `executer()`, sans copie). Tests 8-11 : `--conflit ecraser` pour que la question
  « conflits » (dossier miroir préexistant) ne consomme pas la réponse « miroir ».
- Trap de nettoyage armé avant le premier scénario (corrige au passage la « fenêtre mineure
  avant le trap » signalée en limites du lot 3.1) ; `chmod -R u+rwX` préalable pour le
  dossier chmod 000 du test 11.
- Preuves : 15/15 verts ; 5 relances consécutives + 1 exécution sous charge CPU (8 cœurs
  saturés) sans échec ; contrôles négatifs concluants (sans temporaire → pas de message de
  reprise ; sans modification pendant l'opération → source supprimée ; sans restauration du
  mtime → « modifie » et non « corrompu ») ; vrai HOME inchangé, aucun résidu dans /tmp.


**Retouches post-revue (validées empiriquement)** : test 7 — assertion renforcée par
`cmp` destination/source (5/5 runs + 1 sous charge CPU, justification déterministe
documentée : pause dès le démarrage + `--limite` => le copieur lit jusqu'au nouvel EOF) ;
tous les bacs (TMP, TMP2, TMP3) enregistrés dans `BACS` dès leur création (preuve
anti-régression par run saboté : aucun résidu) ; message du test 12 reformulé (pas de
« vérifiés » non asserté).

**Écarts au plan initial, assumés et documentés** : test 7 — source modifiée pendant une
**pause** (hooks inertes en release) plutôt que pendant une copie active, chemin de
détection identique (`MetaSource` au nettoyage) ; test 13 — temporaire **fabriquée** par
le test plutôt qu'une vraie interruption SIGKILL (chemin reprise réel exercé, validation
par hash du préfixe). Réserves mineures documentées : faux rouge bruyant possible du
test 14 sous très forte charge (>~3,5 s entre preuve et pause) ; interruption réelle avec
destination préexistante (`.mimicopy-backup-*`) non couverte ; raccourci « renommage même
disque » (`deplace_direct`) non couvert en intégration — ajouts séparés possibles.
Comportement observé mais volontairement non asserté : à l'annulation, la copie non
vérifiée en cours est supprimée par `finaliser_sauvegardes` (politique de nettoyage, à
verrouiller dans un lot dédié si souhaité).

**Fichiers :** `tests/integration.sh` (extension massive), éventuellement hooks `CS_TEST_*`
additionnels dans `moteur/src/operation.rs`. (Réalisé : `tests/integration.sh` seul, aucun
hook ajouté.)

### 3.3 — Rendre les contrôles sécurité et format bloquants

**Effort : S. Statut : terminé (revue à froid, OK + messages neutralisés).**

**Critères d'acceptation :**

- [x] `cargo fmt` global sur tout le code Rust dans un **commit dédié préalable**
      (formatage pur, vérifié : seules des différences de whitespace/ponctuation
      neutre) ; `cargo fmt --check` passe ensuite.
- [x] `cargo audit` bloque le pipeline si des vulnérabilités sont détectées.
- [x] `cargo fmt --check` bloque avec message « FORMAT REQUIS : lancer cargo fmt… ».
- [x] `gitleaks` en `--exit-code 1` (bloquant), capture sans pipe vers `head` (le pipe
      masquait le code de retour sans `pipefail`) ; `--verbose` pour un détail
      actionnable, tronqué à 30 lignes.
- [x] `pip-audit` bloque si un `requirements.txt` existe (branche dormante : aucun
      requirements.txt dans le dépôt).
- [x] Preuves de blocage par sabotage sur copie jetable : format cassé, faux secret,
      requirements.txt vulnérable, dépendance Rust vulnérable, finding semgrep ERROR
      (bloquant) et WARNING (non bloquant, inchangé).
- [x] Pipeline complet vert sur l'état final.

**Retouche post-revue (agent principal)** : messages d'échec neutralisés — un code non
nul de cargo audit / gitleaks / pip-audit peut venir d'une erreur d'exécution (outil
absent, hors ligne) et non de détections ; les messages disent désormais « échec de
l'outil — détections ou erreur d'exécution ».

**Points de vigilance documentés** : cargo audit / pip-audit / semgrep nécessitent le
réseau (en CI hors-ligne, le pipeline échouera sur ces étapes — bloquer sur erreur
d'outil est assumé) ; rustfmt : une seconde passe peut être nécessaire sur du code neuf.
Hors lot signalé : `tests/integration.sh` code en dur `moteur/target/release/`
(incompatible avec un `CARGO_TARGET_DIR` custom).

### 3.4 — Installation stricte et construction reproductible

**Effort : M.**

**Problème actuel :** `installer.sh` continue même si des dépendances critiques manquent.
La construction du binaire distribué n'est pas documentée.

**Critères d'acceptation :**

- [x] `installer.sh` échoue (code non nul, message clair) si `python3-gi`, GTK 4 ou
      `nautilus-python` sont absents et que l'utilisateur refuse de les installer.
      (Traité pour les indispensables `python3-gi` + `gir1.2-gtk-4.0` ; écart
      « nautilus-python » documenté ci-dessous.)
- [x] `installer.sh --sans-dependances` affiche un avertissement explicite listant les
      fonctionnalités qui ne marcheront pas.
- [x] Le README documente la construction reproductible : version de Rust requise,
      commande exacte (`cargo build --release --locked`), vérification de la somme de
      contrôle du binaire.
- [x] Un fichier `moteur/Cargo.lock` est commité (il existait mais était ignoré par
      git) pour garantir des builds reproductibles.
- [x] Le pipeline CI (Testos ou autre) vérifie que le binaire compilé correspond à celui
      distribué (même hash). — **Écart documenté ci-dessous : inapplicable en l'état,
      traité par la documentation de la procédure de vérification.**

**Fichiers :** `installer.sh`, `README.md`, `.gitignore`, `moteur/Cargo.lock`
(désignoré), `tests/test_installer.py` (nouveau), `docs/plan-lots-2-3-detaille.md`.

**Constat (vérifié pendant le lot) :** `moteur/Cargo.lock` existait bien mais était
dans `.gitignore` ; le moteur n'a aucune dépendance externe. `installer.sh`
continuait l'installation après un refus (« r ») ou un échec d'installation des
paquets indispensables (avec terminal) ; `--sans-dependances` vérifiait GTK 4 sans
signaler les options manquantes. Le binaire distribué (`bin/mimicopy-moteur`) est
ignoré par git : il vit dans les tarballs de release.

**Traitement et écarts :**

- Indispensables = `python3-gi` + `gir1.2-gtk-4.0` (classification existante du
  script, conservée) : revérifiés après le choix de l'utilisateur, leur absence
  fait échouer l'installateur (code non nul, message nommant les paquets), y
  compris en l'absence de terminal. Les options restent non bloquantes mais sont
  signalées (avertissement listant les fonctionnalités absentes), en interactif
  comme avec `--sans-dependances`. **Écart assumé** avec le premier critère
  ci-dessus, qui classait `nautilus-python` parmi les indispensables : il reste une
  option non bloquante, signalée.
- Critère CI « même hash » : **inapplicable en l'état** (le binaire distribué
  n'est pas dans git). Pas de CI factice : la procédure de vérification
  (reconstruction `cargo build --release --locked` à version de Rust identique +
  comparaison de sha256, y compris avec `bin/mimicopy-moteur` s'il existe) est
  documentée dans le README à la place.
- Version de Rust retenue et documentée : **1.82+** (`Option::is_none_or`
  stabilisé en 1.82, `std::path::absolute` en 1.79, Cargo.lock format v4 lisible
  depuis Cargo 1.78). Vérifié empiriquement : build `--locked` en échec avec
  Rust 1.78, réussi avec 1.82 et 1.100.1 ; trois builds en trois dossiers
  différents (rustc 1.100.1) donnent le même sha256.
- Tests : `tests/test_installer.py` — harnais jetable (copie du projet, HOME
  factice, shims `dpkg-query`/`apt-get`/`sudo`/`python3`/`nautilus`, réponses
  interactives via pseudo-terminal, détachement setsid pour la branche « pas de
  terminal »). 10 tests couvrant les chemins d'échec et d'avertissement ; ils
  échouent (7/10) contre l'ancien `installer.sh`.

---

## Ordre d'exécution recommandé

```
Lot 2.1 (codes retour planification)     → S, rapide, sans dépendance
Lot 2.2 (états verifier)                  → S, rapide, sans dépendance
Lot 2.3 (validation config Python)        → S, rapide, sans dépendance
Lot 2.4 (try/finally file Python)         → S, rapide, sans dépendance
Lot 2.6 (tranche --liste --conflit)       → S, rapide, décision utilisateur requise
Lot 2.5 (formats JSON Lines)              → M, plus gros morceau du lot 2
Lot 3.3 (contrôles bloquants)             → S, nécessite un cargo fmt préalable
Lot 3.1 (isolation tests)                 → M, transverse
Lot 3.2 (scénarios intégration)           → M, gros morceau
Lot 3.4 (installation stricte)            → M, documentation + script
```

Les lots 2.1 à 2.4 et 2.6 sont indépendants et peuvent être faits dans n'importe quel ordre.
Le lot 2.5 (JSON Lines) touche les mêmes fichiers que 2.1 et 2.2 — à faire après eux.
Le lot 3.3 nécessite un `cargo fmt` préalable sur tout le code.

---


**Arbitrages de l'agent principal (post-implémentation, revus en revue à froid)** :
`--locked` partout où cargo build/test/clippy est invoqué (`tools/check.sh` ET
`tests/integration.sh`, retouche post-revue) ; `python3-nautilus` **conservé en option non bloquante** (classification
existante du script, délibérée : l'application fonctionne sans les actions du clic droit,
qui sont signalées en avertissement) — écart assumé avec le texte initial du critère 1.



**Limites documentées (revue à froid)** : la branche « Système sans apt » de
`installer.sh` ne contrôle pas les indispensables (préexistant, public cible
Ubuntu/Debian ; `--sans-dependances` vérifie GTK 4 par import Python) ; le chemin de
build cargo d'`installer.sh` n'est couvert que textuellement par les tests (moteur
factice) ; saisie invalide au prompt `T/i/r` traitée comme un refus (fail-closed).


## Journal

- [x] Cadrage : worktree `vibe/lots-2-3-robustesse` créé depuis `bd65c78`, décisions
      validées (JSON Lines, refus `--liste --conflit demander`, cargo fmt préalable).
- [x] Lot 2.1 terminé, vérifié, revu à froid et commité (avec extension M1/M2/M3 validée).
- [x] Lot 2.2 terminé, vérifié, revu à froid et commité (avec extensions validées :
      dossier illisible, exclusions dans verifier).
- [x] Lot 2.3 terminé, vérifié, revu à froid et commité.
- [x] Lot 2.4 terminé, vérifié, revu à froid et commité.
- [x] Lot 2.5 terminé, vérifié, revu à froid et commité (stricteté --attendu validée, retouches M1/M2/M3 incluses).
- [x] Lot 2.6 terminé, vérifié, revu à froid et commité (refus étendu au défaut et aux
      formes combinées).
- [x] Lot 3.1 terminé, vérifié, revu à froid et commité (garde-fou recentré sur les résidus).
- [x] Lot 3.2 : scénarios d'intégration écrits et exécutés (15/15 verts, relances et charge
      CPU) — validation, revue à froid et commit en attente (agent principal).
- [x] Lot 3.2 terminé, vérifié, revu à froid et commité (15 scénarios, 100 % release).
- [x] Lot 3.3 terminé, vérifié, revu à froid et commité (2 commits : fmt puis check.sh).
- [x] Lot 3.4 traité et vérifié (tests/test_installer.py : 10 tests sur harnais jetable,
      pipeline check.sh vert) — validation, revue à froid et commit en attente
      (agent principal).
- [x] Lot 3.4 terminé, vérifié, revu à froid et commité.
