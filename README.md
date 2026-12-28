# Mimicopy

Mimicopy fait des copies et des déplacements vérifiés par empreinte (BLAKE2b ou SHA-256), avec file d'attente,
courbe de débit en temps réel, historique et icône dans la barre du haut.

## Installation

Il faut un Linux de bureau avec GTK 4 et libadwaita 1.7 ou plus récent. L'installateur propose les paquets manquants sur les
systèmes à `apt`, comme Ubuntu.

Depuis les sources, avec Rust 1.82 ou plus récent pour compiler le moteur. S'il manque, l'installateur propose le paquet
`cargo` d'Ubuntu, assez récent sur Ubuntu 26.04 ; ailleurs, passez par [rustup](https://rustup.rs).

```bash
git clone https://github.com/flo-roule/mimicopy.git
bash mimicopy/installer.sh
```

Si vous avez reçu une archive de version, elle contient le moteur déjà compilé :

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
  `--simulation` pour un [essai sans rien écrire](docs/guides/simulation.md)).
  Toutes les options : [ligne de commande](docs/reference/ligne-de-commande.md).

Toutes les opérations passent par une **file d'attente** et s'exécutent l'une après
l'autre. Vous pouvez réordonner ou retirer celles qui attendent, ou suspendre la file.

## Ce qui est garanti

- Chaque copie est relue et comparée à la source. Une copie fausse est refaite, puis écartée si l'échec persiste.
- Un fichier remplacé est gardé en sauvegarde jusqu'à la vérification du nouveau.
- En déplacement, un original n'est supprimé qu'après vérification de sa copie. Sur un même disque, c'est un simple
  renommage.

Le détail, l'annulation, le miroir, le réseau et les sauvegardes restées après un arrêt brutal :
[ce que fait une copie vérifiée](docs/guides/copie-verifiee.md).

## Limites connues

Les principales : une copie vers un dossier cloud n'est vérifiée que sur le client local, et deux machines qui écrivent dans
le même dossier ne se coordonnent pas. La liste complète est dans les [limites connues](docs/guides/limites.md).

## Documentation

- Utiliser : [copie vérifiée](docs/guides/copie-verifiee.md), [simulation](docs/guides/simulation.md),
  [limites](docs/guides/limites.md), [réglages](docs/reference/reglages.md).
- Comprendre : [architecture](docs/architecture/README.md), [protocole du moteur](docs/reference/protocole.md).
- Participer : [CONTRIBUTING.md](CONTRIBUTING.md).

Licence [MIT](LICENSE).
