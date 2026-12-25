# Mimicopy

Mimicopy fait des copies et des déplacements vérifiés par empreinte (BLAKE2b ou SHA-256), avec file d'attente,
courbe de débit en temps réel, historique et icône dans la barre du haut.

## Installation

```bash
tar xzf mimicopy-X.Y.Z.tar.gz   # X.Y.Z : la version téléchargée
bash mimicopy-X.Y.Z/installer.sh
```

Lancez l'installateur avec votre compte, sans sudo. Il affiche les paquets manquants,
demande votre accord, puis les installe avec `sudo apt`. Tout le reste est installé dans
votre compte (`~/.local`). Désinstallation : `bash installer.sh --desinstaller` (vos
réglages et votre historique sont conservés). Si la version 2.0
(« Copie sécurisée ») est installée, elle est remplacée et ses réglages et son historique
sont repris.

## Utilisation

- **Clic droit sur des fichiers** : « Copie sécurisée vers », « Déplacement sécurisé vers »,
  « Synchroniser en miroir vers » (un dossier seul), « Vérifier l'intégrité ». Vos
  destinations favorites apparaissent en sous-menu.
- **Clic droit dans un espace vide d'un dossier** : « Coller avec Mimicopy » colle
  ce que vous avez copié (Ctrl+C) ou coupé (Ctrl+X) dans Fichiers.
- **Icône de la barre du haut** : avancement, copies en cours, « Coller les éléments
  copiés… », historique, préférences, nouveautés.
- **Nouveautés** : les évolutions version par version sont consultables dans
  l'application — depuis la fenêtre « À propos » (bouton « Voir les nouveautés »),
  le menu de l'icône (« Nouveautés ») ou la commande `mimicopy --nouveautes`.
  La version installée y est mise en évidence. Aucun accès à Internet n'est nécessaire.
- **Version** : « À propos », le détail d'une opération dans l'historique, l'export CSV
  et `mimicopy --version`. Un suffixe précise une installation faite entre deux
  versions : `+468b6a8` (commit), `.modifie` (fichiers changés localement),
  `+sources` (lancement sans installation), `+inconnu` (dépôt ou fichier illisible).
  Une archive sans dépôt git n'a que le numéro : elle ne se distingue pas d'une
  version publiée.
- **Terminal** : `mimicopy copier --vers DOSSIER fichiers…` (ou `deplacer`, `verifier` ;
  `--simulation` pour un dry-run, voir la section dédiée ci-dessous).

Toutes les opérations passent par une **file d'attente** et s'exécutent l'une après
l'autre. Vous pouvez réordonner ou retirer celles qui attendent, ou suspendre la file.

## Simulation (dry-run)

`--simulation` permet de voir ce qu'une opération **aurait** faite sans rien écrire :
aucune création, modification ou suppression de fichier (destination, backups
`.mimicopy-backup-*`, temporaires) — hors fichiers de verrou, créés comme en réel —,
rien dans l'historique ni dans l'état persistant,
et la configuration n'est pas modifiée depuis les dialogues.

- **Terminal** : `mimicopy copier --simulation --vers DOSSIER fichiers…`
  (aussi `deplacer` et `--miroir`). `verifier --simulation` est refusé
  (code 2 côté application, 64 côté moteur) : la vérification n'écrit déjà rien,
  la simulation y est sans objet. Côté moteur, `--attendu --simulation` est
  également refusé (code 64).
- **Application** : case « Simulation : voir ce qui serait fait, sans rien écrire »
  dans la fenêtre « Coller avec Mimicopy ». La tâche porte un badge « Simulation »
  (file d'attente et carte d'opération) et son bilan liste « ce que le mode réel
  aurait fait ».
- **Sortie moteur** : en plus du flux JSON habituel, un événement `action` par
  opération qui aurait été faite (`copier`, `renommer`, `supprimer-source`,
  `supprimer-miroir`, `restaurer-backup`, `supprimer-backup`, `ecrire-empreintes`),
  avec les chemins exacts. Ce flux est réservé à la simulation : en mode réel,
  aucun événement `action` n'est émis.
- **Questions interactives** (conflits, miroir, backups orphelins) : posées comme
  en réel, et la simulation suit vos réponses.
- **Verrou de destination** : pris comme en réel pendant toute la simulation —
  une vraie opération sur la même destination attend (attente visible et
  annulable, comme aujourd'hui).
- **Limites** : le code de retour est identique au mode réel pour tout échec
  détectable sans écrire ; une simulation suppose que les écritures réussiraient —
  permissions en écriture, disque plein et stockage défaillant ne sont **pas**
  détectés (destination en lecture seule : simulation code 0, réel code 1).
  L'icône de la barre du haut n'affiche pas les simulations (« Aucune copie en
  cours » pendant une simulation), et la case « Toujours faire ce choix » des
  dialogues de conflits y est grisée : un choix fait pendant une simulation
  n'est pas persisté dans la configuration.

## Ce que fait chaque copie

1. Copie dans un fichier temporaire, en calculant l'empreinte de la source au passage.
2. Écriture effective sur le disque, puis relecture de chaque copie et comparaison des
   empreintes. Vers une clé USB, un disque externe ou un partage réseau, la relecture
   se fait sur le support lui-même et non dans la mémoire cache.
3. Nouvelle copie des fichiers dont l'empreinte diffère. Si l'échec persiste, la copie
   fautive est renommée en `.echec-verification`.
4. En déplacement, seuls les originaux dont la copie a été vérifiée et qui n'ont pas
   changé pendant l'opération sont supprimés. Sur un même disque, le déplacement est
   un simple renommage, instantané et sans recopie.
5. L'empreinte est enregistrée dans les attributs du fichier copié, pour pouvoir
   **revérifier plus tard** et détecter une corruption silencieuse.

**Fichiers déjà présents, mode « Analyser » (recommandé)** : le moteur compare les
contenus. Un fichier identique n'est pas recopié. Une copie interrompue reprend là où
elle s'était arrêtée, uniquement depuis son fichier temporaire. Une copie abîmée (même
taille et même date, contenu différent) est refaite. Pour un fichier réellement
différent, votre choix s'applique : garder les deux, garder l'existant, remplacer s'il
est plus ancien, ou remplacer.

**Remplacements protégés** : une destination existante est conservée dans une sauvegarde
`.mimicopy-backup-*` jusqu'à la vérification de la nouvelle copie. Tant que la copie n'est
pas vérifiée, l'ancienne destination est restaurée en cas d'échec ou d'annulation. Une
copie vérifiée est conservée même si une étape ultérieure échoue ou si l'opération est
annulée ensuite. Les destinations,
les temporaires et les listes chaînées ou ambiguës sont refusés avant la copie en cas de
collision.

**Déplacement et miroir** : ces deux modes sont incompatibles. Le miroir ne supprime
rien lorsque la source n'a pas pu être parcourue ou comparée complètement. Si une source
change pendant un déplacement, son original est conservé et l'opération signale une
erreur de nettoyage.

**Réseau** (Freebox, NAS, pCloud…) : en cas de coupure, la copie attend le retour de la
connexion (10 minutes par défaut) au lieu d'échouer. Une limite de débit est réglable
pendant la copie.

**Téléphones (MTP)** : la copie se fait fichier par fichier, sous le nom final, puis
chaque fichier est relu sur le téléphone. Le téléphone ne garde pas les empreintes dans
ses fichiers : la revérification passe par l'historique.

## Limites connues

- Remplacer Ctrl+V dans Fichiers n'est pas possible sous Ubuntu (Wayland) : aucune
  application ne peut intercepter les raccourcis d'une autre. D'où « Coller avec Mimicopy » dans le clic droit.
- L'icône a besoin de l'extension GNOME « AppIndicator » (activée par défaut sur Ubuntu).
- La copie vers un dossier cloud (pCloud…) est vérifiée sur la copie locale du client,
  pas sur le serveur.
- Après un arrêt brutal, une sauvegarde `.mimicopy-backup-*` peut rester dans le dossier.
  À l'opération suivante sur ce dossier, une fois le verrou acquis et avant toute
  écriture, le moteur les détecte et l'application demande quoi en faire :
  **restaurer** les originaux absents (installation atomique par lien physique de la
  sauvegarde vers sa destination, uniquement si celle-ci est absente et si la
  sauvegarde est toujours un fichier régulier au moment de l'acte — jamais
  d'écrasement d'un fichier existant, y compris réapparu entre-temps),
  **supprimer** les sauvegardes dont la destination existe **en fichier régulier**
  (après une confirmation séparée) — jamais celles dont elle est absente, dossier,
  lien ou état indéterminé, qui peuvent être la seule copie de l'original — ou
  **ignorer** (choix par défaut ; fermer la question = ignorer, cela n'annule jamais
  l'opération). Un backup non restauré ou non supprimé est conservé et vous sera
  re-proposé au run suivant. Limites : la détection ne couvre que le **premier
  niveau** du dossier (pas de récursion) et est **sautée si le verrou n'a pas pu
  être acquis** ; le mode « vérifier » n'est pas concerné ; un fichier créé à la
  main dont le nom épouse exactement le motif (avec une date epoch plausible) est
  indistinguable d'une vraie sauvegarde ; sur un système de fichiers sans liens
  physiques (exFAT…), la restauration est abandonnée avec une remarque explicite
  (backup conservé, opération poursuivie) plutôt que de dégrader en renommage non
  atomique.
- Deux moteurs se coordonnent désormais par un **verrou par destination** (flock) :
  deux copies vers le même dossier ne s'exécutent pas en même temps — la seconde
  attend, avec un affichage dédié dans l'interface — et une vérification attend la
  fin d'une copie sur le même chemin (deux vérifications parallèles, elles, ne se
  bloquent pas). Limites assumées :
  - le verrou ne coordonne que les processus de la **même machine** ;
  - les chevauchements **parent/enfant** ne sont pas détectés : copier vers
    `/dest` et vérifier `/dest/fichier.txt` n'entrent pas en conflit. Cas
    particulier : `verifier --attendu FICHIER` **sans argument** verrouille en
    partagé les **fichiers** listés, alors que `copier` verrouille le **dossier**
    `--vers` en exclusif — ces deux flux ne se coordonnent donc pas entre eux ;
  - avec `--liste`, seul le dossier `--vers` est verrouillé : des destinations
    arbitraires hors de ce dossier (chemins absolus de la liste) ne sont pas
    coordonnées entre processus ;
  - pendant la question « miroir » (confirmation des suppressions), le verrou
    exclusif de la destination **reste tenu** : les autres opérations sur cette
    destination attendent (événement `attente_verrou`, annulables).
- Fermez les applications qui modifient les fichiers pendant un déplacement : le contrôle
  des métadonnées précède la suppression et ne peut pas verrouiller ces applications.
- À l'ouverture des fenêtres « Nouveautés » et « Licence », tout le texte apparaît
  surligné (sélection du début à la fin) : comportement GTK 4 des labels sélectionnables,
  reproduit à l'identique avec une application témoin minimale — il n'est pas propre à
  Mimicopy (défaut UI 2, documenté sans correction).

## Sources

Le moteur (`moteur/`) est en Rust, sans aucune dépendance externe.

**Construction reproductible.** Rust 1.82 ou plus récent est requis : le code utilise
`Option::is_none_or` (stabilisé en 1.82) et `std::path::absolute` (1.79), et le
`moteur/Cargo.lock` commité est au format v4, lisible à partir de Cargo 1.78.
(Vérifié : le build échoue avec Rust 1.78, réussit avec 1.82 et 1.100.) Commande
exacte :

```bash
cd moteur && cargo build --release --locked
```

`--locked` interdit toute résolution de nouvelle version : le build s'appuie
uniquement sur le `Cargo.lock` commité. Pour vérifier un binaire :

```bash
sha256sum moteur/target/release/mimicopy-moteur
```

Reconstruisez dans une seconde copie du même commit, **avec la même version de
Rust**, et comparez les deux sommes (constaté avec rustc 1.100.1 : trois builds
menés dans trois dossiers différents donnent le même sha256 ; deux versions de
Rust différentes donnent des binaires différents, c'est normal). Le binaire
distribué dans les tarballs de release (`bin/mimicopy-moteur`, non versionné dans
git) se compare de la même façon : `sha256sum bin/mimicopy-moteur`.

L'installateur compile le moteur avec cette même commande si le binaire fourni ne
fonctionne pas sur votre système ou n'a pas le numéro de version de l'application. Il
cherche `cargo` dans le `PATH`, puis dans `~/.cargo/bin` (ou `$CARGO_HOME/bin`). Si Rust
manque, il propose d'installer le paquet `cargo` d'Ubuntu (Rust 1.82 ou plus récent est
nécessaire : Ubuntu 26.04 convient).

## Développement

Le pipeline qualité et sécurité se lance d'une commande :

```bash
bash tools/check.sh
```

Il enchaîne : concordance des versions et du changelog, message de la PR (avec Testos),
compilation et tests unitaires Rust (`cargo test`), tests unitaires Python
(`unittest`), lint Rust (`clippy`) et Python (`ruff`), analyse sécurité Python (`bandit`),
audit des dépendances Rust (`cargo-audit`), détection de secrets (`gitleaks`), analyse
statique (`semgrep`, règles du projet dans `.semgrep.yml`) et tests d'intégration du
binaire compilé.

Les pull requests sont testées automatiquement sur la machine de développement par
[Testos](https://github.com/boudicourt/testos), qui poste le résultat sur la PR.

**Version et changelog.** La description d'une PR `feat`, `fix` ou `perf` contient une ou
plusieurs lignes `Changelog: phrase pour l'utilisateur` (ou `Changelog: aucun`), suivies
d'une ligne vide. `Changelog(fix): …` range une phrase dans une autre rubrique que le titre. `python3 tools/publier.py preparer` en tire la prochaine version et
la section de `CHANGELOG.md`, sur une branche dédiée. Les emplacements de la version sont
déclarés dans `.publication.toml`. Après la fusion de la PR de publication, le tag
`vX.Y.Z` posé sur `main` marque la version publiée et sert de point de départ à la suivante.
