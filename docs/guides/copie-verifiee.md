# Ce que fait une copie vérifiée

## Les étapes

1. Copie dans un fichier temporaire, en calculant l'empreinte de la source au passage.
2. Écriture effective sur le disque, puis relecture de chaque copie et comparaison des empreintes. Vers une clé USB, un
   disque externe ou un partage réseau, la relecture se fait sur le support lui-même et non dans la mémoire cache.
3. Nouvelle copie des fichiers dont l'empreinte diffère. Si l'échec persiste, la copie fautive est renommée en
   `.echec-verification`, ou supprimée sur un téléphone.
4. En déplacement, seuls les originaux dont la copie a été vérifiée et qui n'ont pas changé pendant l'opération sont
   supprimés. Sur un même disque, le déplacement est un simple renommage, instantané et sans recopie.
5. L'empreinte est enregistrée dans les attributs du fichier copié, pour pouvoir **revérifier plus tard** et détecter une
   corruption silencieuse. Un fichier déplacé sur un même disque n'a pas été relu : la revérification le signale « sans
   empreinte enregistrée », sauf s'il en avait déjà une.

## Quand un fichier existe déjà

Par défaut, Mimicopy demande quoi faire. Le mode « Analyser » (recommandé) compare les contenus :

- **identique** : pas recopié ;
- **copie interrompue** : reprise là où elle s'était arrêtée, uniquement depuis son fichier temporaire ;
- **copie abîmée** (même taille et même date, contenu différent) : refaite ;
- **réellement différent** : votre choix s'applique. Garder les deux, garder l'existant, remplacer s'il est plus ancien,
  ou remplacer.

**Remplacements protégés** : l'ancien fichier est conservé dans une sauvegarde `.mimicopy-backup-*` jusqu'à la
vérification de la nouvelle copie. En cas d'échec ou d'annulation avant cela, il est remis en place. Une copie vérifiée est
conservée, même si une étape ultérieure échoue ou si l'opération est annulée ensuite.

Deux sources qui visent le même fichier sont renommées si vous gardez les deux, sinon refusées.

## Annuler, puis reprendre

Annuler garde les copies déjà vérifiées et retire les autres. La vérification commence quand tout est copié : annuler
avant retire donc les fichiers copiés par cette opération. « Reprendre », dans l'historique, relance l'opération en mode
« Analyser » et ne recopie pas ce qui est resté.

## Déplacement et miroir

Ces deux modes sont incompatibles. Le miroir demande confirmation avant de supprimer. Il ne supprime rien lorsque la source
n'a pas pu être parcourue ou comparée complètement. Si une source change pendant un déplacement, son original est conservé
et l'opération signale une erreur de nettoyage.

## Réseau et téléphones

**Réseau** (Freebox, NAS, pCloud…) : en cas de coupure, la copie attend le retour de la connexion (10 minutes par défaut)
au lieu d'échouer. Une limite de débit est réglable pendant la copie.

**Téléphones (MTP)** : la copie se fait fichier par fichier, sous le nom final, puis chaque fichier est relu sur le
téléphone. Le téléphone ne garde pas les empreintes dans ses fichiers : la revérification passe par l'historique.

## Sauvegardes orphelines

Après un arrêt brutal, une sauvegarde `.mimicopy-backup-*` peut rester dans le dossier. À la copie suivante vers ce
dossier, avant toute écriture, Mimicopy demande quoi en faire :

- **Restaurer** les originaux absents. Un fichier existant n'est jamais écrasé, même réapparu entre-temps.
- **Supprimer** les sauvegardes dont la destination existe en fichier régulier, après une confirmation. Les autres sont
  conservées : elles peuvent être la seule copie de l'original.
- **Ignorer** : choix par défaut, et effet de la fermeture de la question. L'opération continue.

Une sauvegarde ni restaurée ni supprimée est proposée de nouveau la fois suivante.

Limites :

- Seul le premier niveau du dossier est examiné.
- Rien n'est cherché si le [verrou](limites.md#opérations-simultanées) n'a pas pu être pris, ni en mode « vérifier ».
- Sur un système de fichiers sans liens physiques (exFAT…), la restauration est abandonnée avec une remarque ; la
  sauvegarde est conservée et l'opération continue.
- Un fichier créé à la main avec exactement ce format de nom ne se distingue pas d'une vraie sauvegarde.
