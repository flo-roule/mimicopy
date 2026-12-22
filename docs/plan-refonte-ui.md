# Plan — Refonte UI libadwaita de Mimicopy

Statut : cadrage + maquette soumis à validation utilisateur
(`docs/maquette-refonte-ui.html`, à ouvrir dans un navigateur).
Aucune implémentation avant validation de la maquette.

## Contexte et diagnostic (faits observés)

Vérification graphique réelle (captures + AT-SPI) de l'application
installée : décorations du gestionnaire de fenêtres avec boutons
réduire/agrandir y compris sur les dialogues modaux, widgets GTK4 par
défaut, boutons d'action en bas à gauche, microcopie technique
(« sauvegarde(s) », « original(aux) »), 7 classes CSS, pas d'échelle
d'espacement ni de hiérarchie typographique. Direction validée par
l'utilisateur : **libadwaita** (look GNOME moderne natif).

Contrainte technique vérifiée sur la machine de développement :
**libadwaita 1.9.1 et GTK 4.22 sont déjà installés** — tous les widgets
modernes sont disponibles (ToolbarView, AlertDialog, AboutDialog,
StatusPage, PreferencesGroup, WrapBox). `installer.sh` devra malgré tout
déclarer la dépendance (`libadwaita-1-0`, `gir1.2-adw-1`) comme
indispensable pour les autres machines, avec message clair si absente.

## Principes (par ordre de priorité)

1. Utilisabilité : mêmes informations, mêmes actions, mêmes défauts
   sûrs qu'aujourd'hui (inventaire figé ci-dessous). La logique métier,
   le protocole stdin/JSON et les codes de retour ne changent pas ;
   le moteur Rust n'est pas touché.
2. Accessibilité : WCAG 2.2 AA — contrastes **recalculés** (pas
   estimés) à l'implémentation, navigation clavier complète
   (Tab/Échap/Entrée), focus visible, cibles ≥ 24×24 px, jamais
   l'information par la seule couleur.
3. Sobriété : outil métier du quotidien — pas d'effet « wahou », pas
   d'animation gratuite ; micro-interactions natives d'Adwaita uniquement.
4. Esthétique : hierarchy par la taille/graisse/espace, une couleur
   d'accent, cartes arrondies 12 px, espacements sur base 4/8.
5. Thèmes clair et sombre natifs (Adwaita les gère) ; reflow à 360 px
   sans défilement horizontal (la rangée de 3 boutons du dialogue
   backups — ~930 px aujourd'hui — sera redesignée, ex. WrapBox).

## Inventaire figé (ne change pas)

- Fenêtre principale : opération en cours (titre, destination, phase,
  %, courbe de débit, barre de progression, 10 statistiques, Pause,
  limite de débit, Annuler), bilan de fin (Ouvrir la destination,
  Recopier les échecs, Détails), « Fichiers traités », « À suivre »
  avec pause de file. **Format paysage** (préférence utilisateur
  validée le 2026-12-21) : cible ~960×560 px, disposition en deux
  colonnes — opération en cours à gauche, « À suivre » et « Fichiers
  traités » à droite (maquette écrans 1-2) ; le reflow 360 px
  (CA-R4) reste exigé, les colonnes s'empilant alors verticalement.
- Dialogues : conflits, miroir, backups orphelins (avec détail
  restaurable/supprimable/protégée par entrée), confirmation de
  suppression (Annuler par défaut, action destructive séparée).
- Fenêtres : Coller, Historique (liste + détail + filtre), Préférences,
  À propos (version, licence, nouveautés), Notes de version, Licence.
- Défauts sûrs : Ignorer par défaut dans les dialogues de question,
  Annuler par défaut dans la confirmation et **dans le dialogue Conflits**
  (changement validé par l'utilisateur en revue R1 : Entrée n'applique plus
  la politique radio — voir « Écarts validés »), Échap/fermeture = ignorer.

## Découpage en lots proposé

- **R1 — Socle + dialogues simples + À propos / Notes / Licence** :
  dépendance déclarée dans installer.sh + vérification au démarrage ;
  helpers de fenêtres (ToolbarView + HeaderBar, contrôles CSD) ;
  migration de DialogueConfirmationSuppression, DialogueMiroir,
  DialogueConflits vers Adw.AlertDialog ; FenetreAPropos vers
  Adw.AboutDialog ; Notes/Licence en header bar + cartes de sections.
  Effort : M.
- **R2 — DialogueBackups + FenetreColler** : AlertDialog, liste
  encadrée avec ligne de détail visible (acquis du fix UI), rangée de
  boutons responsive (WrapBox) pour satisfaire 360 px, accords soignés
  (fonctions pures existantes réutilisées). Effort : M.
- **R3 — Fenêtre principale + Historique + Préférences** : header bar,
  carte « opération en cours », StatusPage pour l'état vide,
  statistiques en grille, groupes encadrés pour « Fichiers traités » /
  « À suivre » ; **format paysage deux colonnes** (préférence
  utilisateur, cf. inventaire figé et maquette écrans 1-2) ; Historique
  et Préférences en style Adw (PreferencesGroup/PreferencesWindow).
  Effort : L.
- **R4 — Microcopie et finition** : traitement des « mot(s) » restants
  signalés par la revue du lot fix-ui (cs_app.py, cs_noyau.py) via les
  fonctions pluriel/accord existantes ; README et docs/versions.md ;
  captures finales. Effort : S.
  Compléments signalés par la revue à froid du lot R1 :
  - **titre de section des Notes de version non wrappé** : défilement
    horizontal mesuré à 360 px sur FenetreNotesVersion (défaut
    PRÉEXISTANT à R1, hors périmètre du lot) — faire wrapper le titre
    (ou ellipser avec infobulle) pour satisfaire CA-R4 ;
  - **re-mesure des contrastes sur d'autres accents que l'orange** :
    la méthode de mesure reproductible (tools/mesure-contrastes.py,
    couleurs résolues + composition alpha + formule WCAG) a été
    validée sur orange/bleu/vert en clair et sombre pour la pastille
    « Version installée » ; l'étendre aux autres textes colorés
    introduits par la refonte.

Chaque lot : tests d'abord si logique modifiée, pipeline
`tools/check.sh` vert, **revue à froid**, commit conventionnel séparé,
et **captures de vérification graphique** sur session réelle
déverrouillée (protocole : HOME/XDG isolés dans /tmp, aucune donnée
utilisateur touchée, captures avant/après).

## Critères d'acceptation transverses

- CA-R1 : inventaire figé respecté — chaque information et action
  existante est présente après migration (checklist par fenêtre).
- CA-R2 : contrastes WCAG 2.2 AA calculés pour tout texte coloré
  (statuts erreur/ok/attente compris), en clair et en sombre.
- CA-R3 : navigation clavier complète et focus visible sur chaque
  fenêtre ; Échap/fermeture = ignorer partout où c'est le cas aujourd'hui.
- CA-R4 : reflow à 360 px sans défilement horizontal sur chaque fenêtre.
- CA-R5 : aucun changement de comportement moteur, protocole JSON,
  codes de retour ou réponses stdin ; tests Python existants verts
  (seuls les pins de libellés validés en microcopie peuvent bouger).
- CA-R6 : captures avant/après sur session réelle pour chaque lot.

## Écarts validés (journal)

- **Revue R1 — bouton par défaut de DialogueConflits** : « Annuler
  l'opération » devient le bouton par défaut (apparence suggested +
  default-response) au lieu de « Continuer ». Changement de comportement
  validé par l'utilisateur en connaissance de cause : Entrée annule
  l'opération au lieu d'appliquer la politique radio (qui peut être
  « tout remplacer ») ; Annuler préserve les fichiers déjà vérifiés
  (lot 1). Inchangé : le clic sur « Continuer » route toujours la
  politique radio vers le moteur (« conflit »,<clé>[:<diff>]),
  Échap/fermeture = annuler, garde anti-double-réponse. Preuve par
  exécution (vraie classe + fausse tâche enregistreuse) et pins de tests
  mis à jour en conséquence.

- **Revue R2 — écarts du dialogue backups et de FenetreColler** (validés
  par l'utilisateur) : (1) pas de couleurs sémantiques dans les lignes de
  détail (« restaurable » / « supprimable ») — emphase portée par la
  graisse du texte, car les couleurs du thème Yaru sont sous le seuil WCAG
  AA (orange #f99b11 = 2,16:1, vert #109b26 = 3,66:1 sur fond clair, contre
  4,5:1 exigé ; re-calculé indépendamment par la revue) ; (2) pas de barre
  de titre ni de bouton ✕ sur le dialogue flottant — style natif libadwaita,
  cohérent avec les dialogues migrés en R1 ; fermeture par les boutons
  (Ignorer a le même effet que ✕) et par Échap, titre posé pour l'alt-tab ;
  (3) nom de sauvegarde en chasse fixe (`.cs-mono`) sans fond teinté,
  ellipsé s'il est long ; (4) boutons d'action dans l'extra-child
  (Adw.WrapBox) plutôt qu'en barre de réponses native — contrainte du
  contrat « Supprimer n'envoie rien et ouvre la confirmation par-dessus » ;
  (5) ligne de détail enveloppée plutôt qu'ellipsée (plus d'information
  visible à 360 px) ; (6) liste bornée à 360 px de haut pour garder
  explications et boutons visibles ; (7) FenetreColler : Échap-pour-fermer
  ajouté (cohérence clavier R1) et favoris ellipsés (infobulle = chemin
  complet). Preuves : routage vérifié par exécution (63 checks de la revue,
  aucun double envoi), focus initial natif prouvé, largeur minimale
  mesurée 300 px ≤ 360.

- **Lot R3 — écarts de forme VALIDÉS par l'utilisateur** (contre-revue R3,
  « GO avec réserves » ; le point « croix de l'en-tête » est également
  validé, sans changement) :
  (1) **seuil de bascule des colonnes** : la média-query « 1000 px » de la
  maquette HTML porte sur le viewport du navigateur ; transposée telle quelle
  à la largeur de la fenêtre, elle contredirait le format paysage 960 px
  validé (qui doit montrer les deux colonnes). Implémentation : Adw.WrapBox
  natif + largeurs minimales par colonne (set_size_request 320/280 px pour la
  principale → bascule vers l'empilement sous ~612 px de contenu ; 300/320 px
  pour l'Historique → ~632 px). Reflow 360 px prouvé par exécution broadway
  (fenêtre réelle non élargie, colonnes empilées pleine largeur).
  Note technique : un conteneur sur-mesure à vfuncs Python (do_measure /
  do_size_allocate) a été écarté après sonde — ces vfuncs ne sont pas
  dispatchées par GTK 4.22 / PyGObject dans cet environnement.
  (2) **Historique** : le Gtk.Paned horizontal est remplacé par le même
  WrapBox responsive — la poignée de redimensionnement des volets est perdue
  (le Paned imposait une largeur minimale incompatible avec le reflow 360 px).
  (3) **Fenêtre principale** : courbe de débit ramenée à 110 px de haut
  (150 avant) pour tenir dans la cible 560 px ; grille de statistiques en
  paires pour les valeurs courtes, pleine largeur pour les valeurs longues
  (fichier en cours, attente, verrou — messages de sécurité jamais
  ellipsés) ; switch de pause de file en première rangée permanente de la
  liste « À suivre » ; pas de pastille de compte sur « Fichiers traités »
  (la maquette en montre une) ; boutons d'action et du bilan dans des
  Adw.WrapBox (Annuler poussé à droite par espaceur extensible, passe à la
  ligne si la largeur manque).
  (4) **Préférences** : listes de choix en Adw.ComboRow, interrupteurs et
  nombres en Adw.ActionRow à suffixe, destinations favorites en ActionRows
  (monter/descendre/retirer en suffixes), « Ouvrir le dossier de
  l'historique » et « À propos » en rangées activables ; Échap ferme
  Historique et Préférences (cohérence clavier R1/R2).
  (5) **Contrastes des classes sémantiques préexistantes** cs-erreur /
  cs-ok / cs-attente (couleurs en dur #c01c28 / #26a269 / #c64600),
  réutilisées dans les NOUVEAUX contextes du lot (fond de carte, liste
  encadrée, fond fenêtre) : mesurés par tools/mesure-contrastes-r3.py
  (rendu réel échantillonné, 2 schemes x 4 accents Yaru). RÉSULTAT :
  scheme sombre — les trois classes SOUS le seuil AA (cs-erreur 1,78:1 sur
  carte / 2,29:1 sur fenêtre ; cs-ok 3,34 / 4,29 ; cs-attente 2,21 / 2,84) ;
  scheme clair — cs-ok SOUS le seuil (3,25:1 carte / 3,12:1 fenêtre),
  cs-erreur (6,11 / 5,85) et cs-attente (4,91 / 4,70) passent. Classes NON
  modifiées sans arbitrage → **arbitrage obtenu en contre-revue R3 : voir
  l'entrée « Contre-revue R3 — couleurs nommées natives pour les classes
  cs-* » ci-dessous (ratios avant/après, tous ≥ 4,5:1 après).**

- **Contre-revue R3 — couleurs NOMMÉES natives pour les classes cs-*
  (arbitrage utilisateur validé)** : `.cs-erreur` / `.cs-ok` /
  `.cs-attente` passent des couleurs en dur (#c01c28 / #26a269 / #c64600)
  aux couleurs nommées natives Adwaita `@error_color` / `@success_color` /
  `@warning_color` — noms vérifiés par introspection (lookup_color sur
  style context réel sous Yaru, 4 accents x 2 schemes) ; graisse 600
  conservée ; information toujours portée par le texte (pattern R2
  validé). Ces couleurs sont définies par libadwaita 1.9 en syntaxe
  relative oklab (`oklab(from @…_bg_color min(l, 0.5) a b)` en clair,
  `max(l, 0.85)` en sombre) : elles se résolvent HORS GAMME sRGB
  (composantes négatives ou > 1 lues par get_color()), le renderer
  clampant à l'écriture — la mesure se fait donc sur les PIXELS RENDUS
  (cœur des glyphes), recoupée par le get_color() clampé (écart
  ≤ 12/canal partout, aucun avertissement émis). Dégradé gracieux sur
  une libadwaita trop ancienne pour définir ces noms : la déclaration
  est ignorée par le parseur CSS, le texte garde sa couleur par défaut
  (l'information reste portée par le texte). Outil
  tools/mesure-contrastes-r3.py mis à jour en conséquence (vérification
  résolu == lookup_color(nom), premier plan sur pixels rendus) ; pin
  « aucune nouvelle couleur en dur » de tests/test_refonte_r3.py mis à
  jour (la CSS ne contient plus AUCUNE couleur en dur hors commentaires ;
  les trois classes déclarent le bon nom + graisse 600). Ratios mesurés
  (rendu réel broadway, identiques sur les 4 accents Yaru orange/bleu/
  vert/rouge ; fonds mesurés : clair carte/liste #ffffff, fenêtre
  #fafafa ; sombre carte/liste #3d3d3d, fenêtre #2c2c2c) :

  | classe | contexte | avant clair | après clair | avant sombre | après sombre |
  |---|---|---|---|---|---|
  | cs-erreur | carte / liste | 6,11 | **6,63** | 1,78 | **4,94** |
  | cs-erreur | fenêtre | 5,85 | **6,35** | 2,29 | **6,35** |
  | cs-ok | carte / liste | 3,25 | **5,48** | 3,34 | **7,29** |
  | cs-ok | fenêtre | 3,12 | **5,25** | 4,29 | **9,37** |
  | cs-attente | carte / liste | 4,91 | **6,22** | 2,21 | **6,82** |
  | cs-attente | fenêtre | 4,70 | **5,96** | 2,84 | **8,76** |

  Exigence ≥ 4,5:1 (WCAG AA) : **remplie partout après** (minimum
  4,94:1, cs-erreur sombre sur carte/liste) — aucun cas résiduel.
  Couleurs rendues après : clair — erreur (188,0,40), ok (0,123,1),
  attente (159,71,0) ; sombre — erreur (255,143,139), ok (132,234,133),
  attente (255,195,82). Sortie de l'outil : EXIT=0.

- **Contre-revue R3 — points de revue journalisés (sans changement de
  code)** :
  (1) **seuil de bascule des colonnes mesuré ~604–636 px** (vs 1000 px
  illustratif de la maquette, qui porte sur le viewport navigateur) :
  entre 660 et 1000 px l'implémentation garde deux colonnes utilisables,
  et au format paysage 960×560 validé les deux colonnes sont affichées —
  conforme. (2) **état vide StatusPage** : n'est réaffiché qu'au premier
  lancement sans tâche — comportement IDENTIQUE à avant R3 (le bilan de
  la dernière opération s'affiche ensuite), pas une régression.
  (3) **single-instance D-Bus** (fr.mimicopy.Mimicopy) : pinné par source
  seulement (pin APP_ID de tests/test_refonte_r3.py), non exercé en
  exécution réelle (l'enregistrement D-Bus bloque sous broadway
  headless — vérifié par sonde).

- **Contre-revue R3 — dette pipeline « discover headless » corrigée
  (infra, change set distinct)** : tests/test_refonte_r2.py n'instancie
  plus aucun widget au niveau module (l'ancienne sonde
  « Adw.AlertDialog() » segfaultait à l'import sans display — sous
  GTK 4.22, créer un widget sans display ouvert provoque un SIGSEGV
  qu'aucun try/except n'intercepte ; reproduit par la revue y compris
  avec le cs_app.py de HEAD) : les tests de widgets sont conditionnés à
  DISPLAY_OK (display ouvert à l'import de gi — `from gi.repository
import Adw` ouvre le display à l'import quand il est disponible, sonde
  broadway ; Gdk.Display.get_default() est une lecture sans effet de
  bord). r1/r2/r3 préservent désormais XDG_RUNTIME_DIR quand
  BROADWAY_DISPLAY est posé (pattern R3). Pins de non-régression ajoutés
  dans test_refonte_r2.py (parcours AST : aucun constructeur
  Adw./Gtk./cs_app. exécuté à l'import dans r1/r2/r3 ; XDG_RUNTIME_DIR
  affecté après le garde-fou BROADWAY_DISPLAY). Objectif mesurable
  atteint : « python3 -m unittest discover -s tests » headless termine
  sans segfault et sans hack (249 tests, OK, 47 skips documentés = tests
  de widgets). Point RESTE à arbitrer (hors périmètre demandé) :
  tests/test_nautilus.py, test_notes.py et test_noyau.py écrasent
  encore XDG_RUNTIME_DIR inconditionnellement à l'import — importés
  avant r1 par discover, ils empêchent l'ouverture du display broadway
  dans un discover complet sous broadway (les tests de widgets y sont
  skippés silencieusement, sans segfault) ; étendre le même pattern à
  ces trois modules rendrait le discover broadway pleinement
  fonctionnel sans hack.

## Questions ouvertes pour l'utilisateur

1. Validation de la maquette (structure, hiérarchie, microcopie) —
   amendements éventuels avant R1.
2. Ordre des lots R1→R4 : convient-il ? R3 (fenêtre principale) est le
   plus gros morceau ; faut-il le faire en premier pour l'impact visible ?
3. Protocole de vérification graphique : les captures nécessitent une
   session déverrouillée — à convenir à chaque lot (je préviendrai).
4. Hors périmètre proposé : l'icône de barre des tâches (extension
   AppIndicator inactive sur cette machine) et le moteur Rust.
