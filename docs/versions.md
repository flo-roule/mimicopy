# Notes de version de Mimicopy

Ce fichier est lu par l'application et affiché dans la fenêtre
« Notes de version » (à côté de cs_app.py une fois installé).

Format (documenté, parser sobre dans cs_noyau.py) : une section par version,
introduite par une ligne `## <numéro>` — le numéro de version en tête de titre,
suivi éventuel d'une précision, ex. `## 2.2 (en préparation)`. Le contenu suit,
en paragraphes et listes à puces (`-`, affiché `•`). Les sections sont affichées
de la plus récente à la plus ancienne, quel que soit leur ordre dans ce fichier ;
un titre sans numéro est affiché en fin de liste. Tout ce qui précède le premier
titre `##` (ce préambule) est ignoré par l'application.

Convention de numérotation : utiliser le même nombre de composantes que la
version de l'application (`VERSION` dans cs_noyau.py), ex. `## 2.1` et non
`## 2.1.0` — c'est ce numéro qui détermine le badge « Version installée ».
Le jour d'une release, renommer la section « en préparation » en version
publiée et mettre à jour VERSION et Cargo.toml.

## 2.3 (en préparation)

- Mode simulation (dry-run) `--simulation` pour `copier`, `deplacer` et
  `miroir` : aucune création, modification ou suppression de fichier, rien
  dans l'historique ni dans l'état persistant ; un événement JSON « action »
  par opération qui aurait été faite (chemins exacts) ; code de retour
  identique au mode réel pour tout échec détectable sans écrire (une
  simulation suppose que les écritures réussiraient : permissions en
  écriture, disque plein, stockage défaillant non détectés) ; verrou de
  destination pris comme en réel ; `verifier --simulation` et
  `--attendu --simulation` refusés explicitement (code 64).
- Côté application : simulation lançable depuis la fenêtre « Coller avec
  Mimicopy » (case dédiée) ou en ligne de commande
  (`mimicopy copier --simulation --vers DOSSIER fichiers…`) ; badge
  « Simulation » dans la file d'attente et sur la carte d'opération ; bilan
  « ce que le mode réel aurait fait » ; questions interactives posées comme
  en réel ; rien dans l'historique (l'icône de la barre du haut n'affiche
  pas les simulations) ; la case « Toujours faire ce choix » des dialogues
  est grisée en simulation — un choix fait pendant un dry-run n'est pas
  persisté dans la configuration.

## 2.2

Changements depuis la 2.1 :

- Protections contre les pertes de données : refus des listes ambiguës et de
  `--miroir` avec un déplacement avant toute écriture ; destination
  préexistante conservée ou restaurée tant que la copie n'est pas vérifiée
  (sauvegardes `.mimicopy-backup-*`) ; original conservé si la source change
  pendant un déplacement ; le miroir ne supprime rien si la source n'a pas pu
  être parcourue complètement.
- Codes de retour fiabilisés : les erreurs de planification, de lecture et de
  nettoyage se traduisent par un code de retour non nul et un état « erreurs »
  dans l'application ; une source absente fait désormais échouer l'opération.
- Vérification stricte : un fichier modifié depuis la copie, sans empreinte
  enregistrée ou introuvable fait échouer la vérification (avant : saut
  silencieux, code de retour 0).
- Configuration validée : le type et les bornes de chaque réglage sont vérifiés
  au chargement ; une valeur invalide est remplacée par le défaut et signalée
  sur stderr, sans crash ni réécriture du fichier.
- File d'attente libérée même si une tâche lève une exception inattendue : la
  copie suivante démarre, le moteur orphelin est terminé.
- Formats JSON Lines pour `--liste` et `--attendu` : une ligne par élément,
  non ambiguë même si un chemin contient une tabulation ou un saut de ligne.
- Refus explicite de `--liste` avec `--conflit demander` (code 64) : la question
  ne portant que sur les éléments de tête, la combinaison était trompeuse.
- Correctif : `--liste` honore `--conflit renommer` au lieu de sauter
  silencieusement les fichiers concernés.
- Verrou interprocessus par destination (flock) : deux opérations sur le même
  chemin ne s'exécutent plus en même temps ; l'attente est affichée dans
  l'interface et annulable.
- Contrôles qualité et sécurité désormais bloquants dans `tools/check.sh`
  (format Rust `cargo fmt`, clippy, ruff, bandit, semgrep, gitleaks,
  cargo-audit) ; code Rust formaté.
- Tests isolés du vrai HOME (bac à sable `HOME`/`XDG_*`, garde-fou en fin de
  pipeline) et 15 scénarios d'intégration : copie, vérification, corruption,
  déplacement, miroir, conflits, reprise, annulation.
- Installation stricte : échec si les dépendances indispensables restent
  absentes ; construction reproductible du moteur documentée
  (`cargo build --release --locked`, `Cargo.lock` versionné).
- Notes de version consultables dans l'application : fenêtre dédiée, bouton
  « Voir les nouveautés » dans la fenêtre « À propos », entrée « Notes de
  version » du menu de l'icône et commande `mimicopy --notes-version`.
- Refus explicite des valeurs `--conflit` invalides (code 64) et échecs du
  miroir comptés dans le code de retour.
- `--limite` est désormais appliqué en mode `verifier` (avant : accepté sans
  effet).
- Les compteurs d'erreurs de l'interface sont alignés sur le code de retour
  du moteur.
- L'extension Fichiers (Nautilus) applique la même configuration validée que
  l'application : une valeur invalide n'y est plus honorée silencieusement.
- L'état interne (file d'attente) est écrit de façon sérialisée : plus de
  risque de fichier d'état corrompu par deux écritures simultanées.
- Sauvegardes orphelines `.mimicopy-backup-*` : après un arrêt brutal, un
  backup resté dans la destination est détecté et l'application propose de le
  restaurer ou de le supprimer (avec confirmation), au lieu de le laisser sans
  explication. La restauration n'écrase jamais une destination existante et la
  suppression ne touche que les backups dont la destination est un fichier
  présent.
- Un conflit apparu en cours de copie avec la politique « demander » (défaut)
  fait désormais échouer l'opération avec une remarque, au lieu d'un saut
  silencieux.
- L'écriture des préférences est sérialisée : plus de risque de configuration
  corrompue.

## 2.1

Mimicopy succède à « Copie sécurisée » (2.0) : l'application est renommée et
ses réglages comme son historique sont repris automatiquement.

- Moteur de copie en Rust, sans aucune dépendance externe (empreintes BLAKE2b
  et SHA-256).
- File d'attente : les opérations s'exécutent l'une après l'autre, se
  réordonnent, se retirent ou se mettent en pause.
- Courbe de débit en temps réel, pendant la copie comme pendant la
  vérification.
- Historique des opérations : reprise d'une copie interrompue, nouvelle copie
  des seuls fichiers en échec, revérification, export CSV.
- Icône dans la barre du haut : avancement, opérations en attente, accès
  rapide (collage, historique, préférences).
- Extension pour Fichiers (Nautilus) : « Copie sécurisée vers », « Déplacement
  sécurisé vers », miroir, « Vérifier l'intégrité » et « Coller avec Mimicopy ».
- Notifications de fin d'opération et destinations favorites.

## 2.0

« Copie sécurisée » : réécriture de l'application en Python avec interface
graphique, moteur de copie dédié et icône résidente dans la barre du haut,
lancée à l'ouverture de session. L'intégration à Fichiers passe par une
extension Nautilus. Les réglages et l'historique sont stockés dans
`~/.config/copie-securisee` et `~/.local/share/copie-securisee` ; ils sont
repris par Mimicopy (2.1).

## 1.0

Première version, « Copie vérifiée » : des scripts bash (`copie-verifiee`)
ajoutent au clic droit de Fichiers des copies et déplacements vérifiés par
empreinte, dont un script dédié à la copie vers une clé USB.
