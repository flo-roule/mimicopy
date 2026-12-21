# Lot 9 — Sérialiser les écritures d'état (etat.json)

Base : branche `vibe/lots-2-3-robustesse` (PR #5, lots 2 à 8 commités).
Effort : S/M. Bug préexistant signalé en revue du lot 2.4.

Constat : `cs_noyau.ecrire_etat()` écrit dans `ETAT + ".tmp"` puis
`os.replace`. Plusieurs fils peuvent l'appeler concurremment (fil de
travail via le listener `suivi` sur chaque événement `progres`, fil UI via
`_file_changee`/`ajouter`). Deux écritures dans le MÊME `.tmp` peuvent se
mélanger, puis un `os.replace` publie ce mélange dans `ETAT` : l'icône
(`cs_icone.py`) lit alors un JSON invalide (ValueError attrapé → affichage
« Aucune copie en cours » trompeur).

## Critères d'acceptation

- [x] Les écritures d'état sont sérialisées (piste privilégiée : un
      `threading.Lock` dédié dans `cs_noyau.py` autour de l'écriture
      `.tmp` + `os.replace` ; vérifier qu'aucun chemin n'appelle
      `ecrire_etat` en tenant `File.verrou` — documenter l'ordre des
      verrous pour éviter tout deadlock).
- [ ] Alternative acceptable : `.tmp` unique par fil — mais alors
      documenter pourquoi c'est suffisant (atomicité d'`os.replace').
      → **Non retenue** : le verrou dédié est retenu (voir « Choix »).
- [x] Test de concurrence : écritures parallèles depuis plusieurs fils sur
      un `ETAT` temporaire → `ETAT` toujours JSON valide, aucun `.tmp`
      résiduel. Si le rouge sur l'ancien code n'est pas déterministe,
      le documenter honnêtement (analyse + test de non-régression) plutôt
      que de prétendre à une preuve artificielle.
- [x] `cs_icone.py` : vérifier si une dureté supplémentaire est utile
      (ex. conserver le dernier état valide en cas de JSON invalide) —
      décider et documenter, ne pas refaire l'icône.
- [x] Plan coché + journal ; courte section dans `docs/plan-robustesse.md`.
- [x] Pipeline complet vert ; revue à froid. (Pipeline vert ; revue à
      froid effectuée — revue 9 —, lot commité dans `372c422`.)

## Analyse des chemins d'appel (faite AVANT le correctif)

Tous les appels à `ecrire_etat()` sont dans `cs_noyau.py` :

1. `File._changement()` (appelé par `ajouter`, `deplacer`, `retirer`,
   `mettre_en_pause`, `nettoyer` et le `finally` de `_travailler`) :
   **dans tous les cas hors du `with self.verrou`** — vérifié ligne par
   ligne : dans `ajouter`, `deplacer`, `nettoyer` et le `finally` de
   `_travailler`, `_changement()` est appelé APRÈS la sortie du `with` ;
   `retirer` et `mettre_en_pause` ne prennent pas le verrou du tout.
2. Le listener `suivi` de `_travailler` (fil de travail), invoqué via
   `Tache._notifier` depuis `_evenement`/`executer` : ne tient jamais
   `File.verrou`.
3. Côté UI (`cs_app.py`) : `Application.ajouter` (fil UI, callbacks GTK) →
   `File.ajouter` → `_changement` → `ecrire_etat` sur le fil UI ;
   `_file_changee` (planifié par `GLib.idle_add` via `sur_changement`)
   ne fait que lire la file, n'écrit pas l'état.

Et `ecrire_etat()` ne prend jamais `File.verrou` (`courante()` /
`en_attente()` lisent `taches` sans verrou). Conclusion : un verrou
dédié `_VERROU_ETAT` est une **feuille** dans l'ordre des verrous —
jamais tenu en tenant `File.verrou`, et ne tenant jamais `File.verrou`.
Aucun deadlock possible. (Lecture de `taches` sans verrou dans
`courante()`/`en_attente()` : race bénigne préexistante, hors lot.)

Portée inter-processus : une seule instance de l'app tourne (les lancements
suivants lui transmettent leurs arguments, cf. cs_app.py) et l'icône ne
fait que lire ETAT — un `threading.Lock` intra-processus est donc
suffisant. `enregistrer_config()` a le même motif `.tmp` + `os.replace`
mais n'est appelé que depuis le fil UI : hors lot, signalé pour la revue.

## Durcissement ultérieur (validé) : `enregistrer_config()` sous `_VERROU_ETAT`

La limite signalée ci-dessus (« hors lot ») est **levée** : le corps de
`enregistrer_config()` (makedirs → open `.tmp` → `json.dump` → `os.replace`)
est désormais enveloppé dans `with _VERROU_ETAT:` — le MÊME verrou feuille
que `ecrire_etat()`, réutilisé plutôt qu'un verrou dédié (même fichier
`.tmp` + `os.replace`, même risque de JSON mélangé si deux fils y écrivent
concurremment).

Analyse deadlock (faite AVANT le correctif, lecture de tous les chemins
d'appel) :

- Seuls deux appelants, tous deux sur le fil UI (callbacks GTK) :
  `cs_app.py` `DialogueConflits.valider` (clic « Continuer ») et
  `Preferences.maj` (signaux des widgets) — aucun ne tient `File.verrou`
  ni `_VERROU_ETAT`.
- `ecrire_etat()` n'appelle jamais `enregistrer_config()` (pas de
  réentrance) ; `enregistrer_config()` n'appelle pas `ecrire_etat()`.
- Pendant `_VERROU_ETAT`, ni `ecrire_etat()` (`courante()`/`en_attente()`
  lisent `taches` sans `File.verrou`) ni le corps de `enregistrer_config()`
  (makedirs/open/replace) ne prennent d'autre verrou : `_VERROU_ETAT`
  reste une **feuille** dans l'ordre des verrous — aucun cycle d'attente,
  aucun deadlock possible, y compris si un futur appelant invoquait
  `enregistrer_config()` en tenant `File.verrou`.
- Comportement d'erreur inchangé : contrairement à `ecrire_etat()`, les
  `OSError` de `enregistrer_config()` ne sont PAS avalées (elles remontaient
  déjà aux appelants UI avant le durcissement).
- La lecture (`charger_config()`) n'est pas verrouillée : `os.replace` étant
  atomique, un lecteur concurrent voit l'ancien ou le nouveau fichier,
  jamais un JSON mélangé.

Preuves rouge/vert : `tests/test_noyau.py` →
`TestEnregistrerConfigConcurrence` (2 tests, même démarche que
`TestEcritureEtatConcurrence`) :

- **blanc-boîte — preuve rouge DÉTERMINISTE** (rendez-vous dans l'open
  espion : deux fils dans la section critique à coup sûr sans verrou) ;
- **boîte noire — corruption reproductible dans la quasi-totalité des runs**
  sur code vulnérable, pas garantie à 100 % (revue à froid : la première
  version, avec barrière AVANT `open_reel`, laissait ~15-20 % de passes
  vacuous — la barrière synchronisait l'arrivée au espion, pas l'ouverture ;
  le fil A pouvait terminer open→write→close→replace pendant que B se
  réveillait). Version durcie : barrière APRÈS l'ouverture réelle (les deux
  fils ont ouvert le MÊME `.tmp` avant toute écriture) + enveloppe retardant
  la 1re écriture du fil B jusqu'à la clôture du fil A → contenu court
  recouvrant le préfixe du contenu long : `config.json` relue = « Extra data »
  sans verrou ; JSON valide égal à l'un des contenus avec. Seul aléa résiduel :
  un fil retardé de plus de 2 s (négligeable).

Rouge prouvé sur le code sans correction (stash jetable, sans commit),
vert après.

## Choix : verrou dédié plutôt que `.tmp` unique par fil

Verrou `_VERROU_ETAT` (module `cs_noyau.py`) autour de tout le corps de
`ecrire_etat` (makedirs → construction du dict → open `.tmp` →
`json.dump` → `os.replace`). Raisons :

- Un `.tmp` unique par fil (ex. suffixe pid+tid) rendrait chaque écriture
  atomique grâce à `os.replace`, mais multiplierait les fichiers temporaires
  et laisserait un `.tmp` résiduel si le processus meurt entre open et
  replace ; le verrou est plus simple, sans résidu, et sérialise aussi la
  *lecture* de l'état de la file (cohérence du payload publié).
- Coût négligeable : écritures peu fréquentes (événements `progres`),
  payload petit en production.
- Les `OSError` restent avalées (comportement inchangé, testé).

## Honnêteté sur le rouge

Deux tests dans `tests/test_noyau.py` (`TestEcritureEtatConcurrence`) :

- **Blanc-boîte déterministe**
  (`test_section_critique_jamais_partagee_entre_fils`) : un `open` espion
  injecté dans le namespace de `cs_noyau` (qui ne définit pas `open` : le
  global masque le builtin pour ce module seul) fait un rendez-vous
  (barrière à 2 partis, timeout 2 s) à l'entrée de la section critique.
  Sur l'ancien code, les deux fils relâchés ensemble s'y retrouvent à
  coup sûr : **rouge 3/3 runs**. Avec `_VERROU_ETAT`, chacun entre seul
  (le premier attend jusqu'au timeout, barrière cassée ; le second
  trouve la barrière déjà cassée) : vert, sans falsifier l'ordonnancement.
- **Boîte noire, non-régression**
  (`test_etat_toujours_json_valide_et_sans_tmp_residuel`) : 4 fils
  écrivains (payloads ~100 Ko distincts, 25 itérations) + 1 fil lecteur
  qui relit ETAT en boucle, barrière de départ. Exigence : ETAT toujours
  JSON valide, aucun `.tmp` résiduel. Sur l'ancien code : **rouge 10/10
  runs sur cette machine**, avec le mode de défaillance prédit — le
  lecteur voit « Extra data: line 1 column 100134 », la queue d'un
  payload collée après le JSON complet d'un autre (mélange du `.tmp`
  publié par `os.replace`). **Limite documentée honnêtement** : ce rouge
  dépend de l'ordonnancement des fils (GIL, charge machine) ; il est
  empiriquement systématique ici mais n'est pas garanti déterministe
  partout. C'est pourquoi la preuve déterministe repose sur le test
  blanc-boîte, et celui-ci sur la non-régression.

Mécanisme (analyse) : le second `open(tmp, "w")` tronque le fichier
pendant que le premier fil y écrit via son propre descripteur (offset
conservé) ; les écritures se mélangent dans le même inode, et le premier
`os.replace` publie ce mélange — le second fil écrit ensuite directement
dans ETAT via son descripteur encore ouvert, son propre `os.replace`
échouant en `FileNotFoundError` (OSError avalée).

## Décision cs_icone.py : pas de durcissement supplémentaire

Avec le verrou côté écrivain + l'atomicité d'`os.replace`, un lecteur ne
peut plus jamais observer de fichier partiel : ETAT est toujours l'ancien
ou le nouveau inode, tous deux complets. Le `except (OSError, ValueError)`
préexistant de `Icone.maj()` est conservé comme filet de sécurité
(corruption externe, disque plein — auquel cas l'écriture `.tmp` échoue
en OSError avalée et ETAT garde son dernier contenu valide). L'icône
n'est pas refaite.

## Vérifications

- 114 tests Python verts (3 nouveaux), test de concurrence relancé 5× vert.
- Rouge sur l'ancien code : blanc-boîte 3/3, boîte noire 10/10 (voir
  limites ci-dessus).
- `ruff check app/ tests/` vert ; `tools/check.sh` complet vert
  (build Rust, tests Rust/Python, clippy, ruff, bandit, cargo-audit,
  gitleaks, semgrep, fmt, intégration, garde-fou HOME).
- Revu à froid (revue 9) puis commité dans `372c422`.

Fichiers modifiés : `app/cs_noyau.py` (verrou `_VERROU_ETAT` +
`ecrire_etat` sérialisée), `tests/test_noyau.py` (classe
`TestEcritureEtatConcurrence`, 3 tests), le présent plan,
`docs/plan-robustesse.md`. Aucun changement à `cs_icone.py`,
`cs_app.py`, `installer.sh`.

## Journal

- [x] Lot 9 terminé, vérifié, revu à froid et commité (`372c422`).
- Implémentation et vérifications faites : analyse des chemins d'appel
  documentée ci-dessus, verrou feuille `_VERROU_ETAT` (aucun deadlock
  possible), OSError toujours avalées, décision cs_icone documentée (pas de
  durcissement), rouge déterministe blanc-boîte 3/3 + boîte noire 10/10 sur
  l'ancien code (limites honnêtes documentées), 114 tests verts,
  concurrence relancée 5×, ruff et `tools/check.sh` complet verts. Revu à
  froid (revue 9) et commité dans `372c422`.
