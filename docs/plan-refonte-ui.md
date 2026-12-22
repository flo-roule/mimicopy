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

## Questions ouvertes pour l'utilisateur

1. Validation de la maquette (structure, hiérarchie, microcopie) —
   amendements éventuels avant R1.
2. Ordre des lots R1→R4 : convient-il ? R3 (fenêtre principale) est le
   plus gros morceau ; faut-il le faire en premier pour l'impact visible ?
3. Protocole de vérification graphique : les captures nécessitent une
   session déverrouillée — à convenir à chaque lot (je préviendrai).
4. Hors périmètre proposé : l'icône de barre des tâches (extension
   AppIndicator inactive sur cette machine) et le moteur Rust.
