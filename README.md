# Mimicopy 2.1

Mimicopy fait des copies et des déplacements vérifiés par empreinte (BLAKE2b ou SHA-256), avec file d'attente,
courbe de débit en temps réel, historique et icône dans la barre du haut.

## Installation

```bash
tar xzf mimicopy-2.1.tar.gz
bash mimicopy-2.1/installer.sh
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
  copiés… », historique, préférences.
- **Terminal** : `mimicopy copier --vers DOSSIER fichiers…` (ou `deplacer`, `verifier`).

Toutes les opérations passent par une **file d'attente** et s'exécutent l'une après
l'autre. Vous pouvez réordonner ou retirer celles qui attendent, ou suspendre la file.

## Ce que fait chaque copie

1. Copie dans un fichier temporaire, en calculant l'empreinte de la source au passage.
2. Écriture effective sur le disque, puis relecture de chaque copie et comparaison des
   empreintes. Vers une clé USB, un disque externe ou un partage réseau, la relecture
   se fait sur le support lui-même et non dans la mémoire cache.
3. Nouvelle copie des fichiers dont l'empreinte diffère. Si l'échec persiste, la copie
   fautive est renommée en `.echec-verification`.
4. En déplacement, seuls les originaux dont la copie a été vérifiée sont supprimés. Sur
   un même disque, le déplacement est un simple renommage, instantané et sans risque.
5. L'empreinte est enregistrée dans les attributs du fichier copié, pour pouvoir
   **revérifier plus tard** et détecter une corruption silencieuse.

**Fichiers déjà présents, mode « Analyser » (recommandé)** : le moteur compare les
contenus. Un fichier identique n'est pas recopié. Une copie interrompue reprend là où
elle s'était arrêtée. Une copie abîmée (même taille et même date, contenu différent)
est refaite. Pour un fichier réellement différent, votre choix s'applique : garder les
deux, garder l'existant, remplacer s'il est plus ancien, ou remplacer.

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

## Sources

Le moteur (`moteur/`) est en Rust, sans aucune dépendance externe :
`cd moteur && cargo build --release`. L'installateur le compile tout seul si le binaire
fourni ne fonctionne pas sur votre système.

## Développement

Le pipeline qualité et sécurité se lance d'une commande :

```bash
bash tools/check.sh
```

Il enchaîne : compilation et tests unitaires Rust (`cargo test`), tests unitaires Python
(`unittest`), lint Rust (`clippy`) et Python (`ruff`), analyse sécurité Python (`bandit`),
audit des dépendances Rust (`cargo-audit`), détection de secrets (`gitleaks`), analyse
statique (`semgrep`, règles du projet dans `.semgrep.yml`) et tests d'intégration du
binaire compilé.

Les pull requests sont testées automatiquement sur la machine de développement par
[Testos](https://github.com/boudicourt/testos), qui poste le résultat sur la PR.
