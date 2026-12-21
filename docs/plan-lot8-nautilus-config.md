# Lot 8 — Validation de configuration dans l'extension Nautilus

Base : branche `vibe/lots-2-3-robustesse` (PR #5, lots 2 à 7 commités).
Effort : M.

Constat (revue lot 2.3, non traité) : `app/mimicopy_nautilus.py` a son
propre lecteur `config()` sans validation. Conséquences : des favoris
relatifs (filtrés par `cs_noyau.charger_config` depuis le lot 2.3)
restent affichés dans le menu Nautilus, et une valeur comme
`"menu_verifier": "oui"` y est honorée alors que l'app la refuserait.
La validation est incohérente entre processus.

Objectif : une seule lecture/validation de la configuration, partagée par
l'app, l'icône et l'extension Nautilus.

## Piste technique (validée par l'implémenteur)

`cs_noyau.py` n'importe pas GTK et n'a plus d'effet de bord à l'import
(depuis le lot 3.1) : l'extension l'importe en ajoutant le dossier lib à
`sys.path`, puis utilise `charger_config()`. Repli prévu si `cs_noyau`
est absent (app non installée) : le comportement actuel des menus (déjà
conditionné à la présence du programme) reste correct.

## Critères d'acceptation

- [x] L'extension Nautilus utilise la même configuration validée que
      l'app (favoris filtrés identiques, interrupteurs stricts) ;
      plus de lecteur `config()` dupliqué. — `config()` délègue à
      `cs_noyau.charger_config()` ; l'ancien lecteur brut survit uniquement
      en repli `_config_brute()` quand le noyau est introuvable (repli
      prévu par le présent plan), sans validation — comportement dégradé
      assumé et documenté.
- [x] Repli propre si `cs_noyau` est introuvable (pas de crash de Nautilus,
      menus dégradés comme aujourd'hui quand le programme est absent). —
      testés en sous-processus : noyau absent, noyau cassé (erreur à
      l'import), `charger_config()` qui lève, programme non exécutable.
- [x] Aucun effet de bord à l'import de `cs_noyau` dans le processus
      Nautilus (vérifier : pas de migration, pas d'écriture, pas de GTK). —
      vérifié par revue du code (aucun appel de `migrer()`, aucune
      écriture, aucune lecture de presse-papiers au niveau module ; pas
      d'import GTK) et par un test d'instantané de toute l'arborescence
      factice avant/après import (dossiers 2.0 `copie-securisee` non
      renommés, aucun fichier créé ; seul `__pycache__` est exclu,
      écriture de bytecode standard déjà présente avec l'app).
- [x] La logique de construction des menus reste testable : tests unitaires
      ajoutés (mock de `gi`/Nautilus si nécessaire, ou extraction d'une
      fonction pure testable) — documenter ce qui n'est pas testable sans
      Nautilus réel. — fonction pure `specs_fichiers()` + faux
      `gi.repository` (tests/gi_factice.py) + harnais en sous-processus
      (tests/harness_nautilus.py) ; limites documentées dans le docstring
      de tests/test_nautilus.py.
- [x] `tools/check.sh` complet vert (bandit/semgrep sur le nouveau code
      d'import) ; revue à froid. — pipeline vert à la date d'implémentation
      (voir journal) ; revue à froid effectuée (revue 8), lot commité dans
      `943f2e3`.
- [x] Plan coché + journal ; courte section dans `docs/plan-robustesse.md`.

## Constat de réalisation (implémenteur)

Choix d'import et de repli :

- **Résolution du dossier lib** : `dossier_lib()` déduit `lib/mimicopy`
  sous la racine de `PROGRAMME` (`~/.local/bin/mimicopy` →
  `~/.local/lib/mimicopy`), calqué sur les variables `BIN`/`LIB` de
  installer.sh (qui ignorent toutes deux `XDG_DATA_HOME`). Déduire plutôt
  que recoder garde la cohérence si un chemin change.
- **Import** : `noyau()` insère le dossier lib en tête de `sys.path`,
  importe `cs_noyau`, puis retire l'entrée (le `sys.path` de Nautilus
  reste propre). Import paresseux au premier appel de `config()`, résultat
  mis en cache — y compris l'échec (installer.sh relance Nautilus après
  installation via `nautilus -q`, et cela évite de retenter un import
  voué à l'échec à chaque clic droit). `except Exception` large
  volontaire : Nautilus ne doit jamais crasher.
- **Repli** : `_config_brute()` reproduit l'ancien lecteur (JSON brut,
  sans validation) ; `config()` bascule dessus si le noyau est absent,
  si l'import échoue ou si `charger_config()` lève. Les menus restent
  conditionnés à `os.access(PROGRAMME, os.X_OK)` comme aujourd'hui.
- **Testabilité** : la logique de décision du menu fichiers est extraite
  en fonction pure `specs_fichiers(cfg, ps, executable, dossier)` qui
  renvoie des specs de données ; la classe `Mimicopy` ne fait que les
  rendre en `MenuItem`. Un `MagicMock` ne pouvant pas servir de classe de
  base (conflit de métaclasse), les tests injectent un faux
  `gi.repository` à vraies classes triviales (tests/gi_factice.py), et le
  mécanisme d'import réel est testé en sous-processus dans un
  interpréteur neuf où le dossier `app/` est absent de `sys.path`
  (tests/harness_nautilus.py) — cs_noyau n'y est importable que depuis
  le lib déduit, comme dans Nautilus.

Limites de testabilité (documentées dans tests/test_nautilus.py) :
enregistrement de l'extension par Nautilus et rendu GTK réel ;
`Mimicopy._coller()` (lecture du presse-papiers via Gdk/Gio/GLib) — seule
sa partie pure `_lancer_collage()` est testée ; `chemin()` sur de vrais
partages GVFS.

Points de conception signalés (hors lot, à arbitrer) :

- En repli (noyau absent), la config brute honore toujours les valeurs
  non validées (favoris relatifs, `"menu_verifier": "oui"`) : c'est le
  comportement dégradé d'avant le lot 8, conservé délibérément pour ne
  pas casser les menus si l'app est partiellement installée. Supprimer
  aussi ce repli (menus absents sans noyau) serait un choix possible.
- `charger_config()` journalise les valeurs invalides sur stderr, qui
  dans le processus Nautilus part au journal de session : acceptable
  (même comportement que l'app), à confirmer en revue.
- L'extension ne repli pas sur `shutil.which("mimicopy")` comme
  cs_icone.py le fait pour PROGRAMME : si le lanceur est déplacé hors de
  `~/.local/bin`, le lib déduit ne suit pas. Cohérence avec l'existant
  de l'extension conservée ; à arbitrer si besoin.

Fichiers modifiés : `app/mimicopy_nautilus.py` (refactor),
`tests/test_nautilus.py` (nouveau, 29 tests), `tests/gi_factice.py`
(nouveau), `tests/harness_nautilus.py` (nouveau), le présent plan,
`docs/plan-robustesse.md`. Aucun changement à installer.sh ni à
cs_noyau.py.


**Retouche post-revue (agent principal)** : échec d'import de cs_noyau
désormais journalisé sur stderr (diagnosabilité — un cs_noyau cassé laissait
les menus en mode non validé sans indice). Limite documentée : le cache
d'échec persiste dans le processus Nautilus jusqu'à son redémarrage
(atténué par `nautilus -q` en fin d'installation) ; impact = comportement
d'avant lot 8, pas de crash.


## Journal

- [x] Lot 8 terminé, vérifié, revu à froid et commité (`943f2e3`).
- Implémentation et vérifications faites : 111 tests Python verts (29
  nouveaux), ruff, py_compile sur l'extension, bandit et semgrep verts sur
  le nouveau code (le `except Exception: pass` initial de `config()`
  déclenchait B110 — restructuré), `tools/check.sh` complet vert. Revu à
  froid (revue 8, retouche stderr incluse) et commité dans `943f2e3`.
