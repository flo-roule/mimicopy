# Limites connues

## Bureau

- Remplacer Ctrl+V dans Fichiers n'est pas possible sous Ubuntu (Wayland) : aucune application ne peut intercepter les
  raccourcis d'une autre. D'où « Coller avec Mimicopy » dans le clic droit.
- L'icône a besoin de l'extension GNOME « AppIndicator » (activée par défaut sur Ubuntu).
- À l'ouverture des fenêtres « Nouveautés » et « Licence », tout le texte apparaît surligné. Ce comportement de GTK 4 se
  reproduit avec une application témoin minimale.

## Copie

- La copie vers un dossier cloud (pCloud…) est vérifiée sur la copie locale du client, pas sur le serveur.
- Fermez les applications qui modifient les fichiers pendant un déplacement : le contrôle des métadonnées précède la
  suppression et ne peut pas verrouiller ces applications.
- La [simulation](simulation.md#limites) et les [sauvegardes orphelines](copie-verifiee.md#sauvegardes-orphelines) ont
  leurs propres limites.

## Opérations simultanées

Deux copies vers le même dossier ne s'exécutent pas en même temps : la seconde attend. Une vérification attend la fin d'une
copie sur le même chemin. Deux vérifications ne se bloquent pas. Ce verrou a des limites :

- Il ne coordonne que les processus de la **même machine**.
- Un dossier et son contenu ne sont pas rapprochés : copier vers `/dest` et vérifier `/dest/fichier.txt` n'entrent pas en
  conflit. C'est aussi le cas de `mimicopy-moteur verifier --attendu FICHIER`, qui verrouille chaque fichier listé.
- Avec `--liste`, seul le dossier `--vers` est verrouillé, pas les destinations situées ailleurs.
- Il reste pris pendant la question du miroir : les autres opérations vers cette destination attendent votre réponse.
- S'il ne peut pas être posé, l'opération continue sans coordination, avec une remarque dans le bilan.
