# Nouveautés

<!-- Lu par l'application (écran « Nouveautés »). Les nouvelles sections sont
     générées par tools/publier.py : ne pas les modifier à la main. -->

## 2.3.0 (2026-12-23)

### Nouveautés

- Une simulation montre ce qu'une copie, un déplacement ou un miroir ferait, sans rien modifier.
- L'écran « Nouveautés » présente les changements de chaque version par rubrique, avec leur date.
- La version de Mimicopy s'affiche dans « À propos », dans l'historique et dans l'export, avec un repère précis entre deux versions.
- L'état de chaque sauvegarde retrouvée se lit dès l'ouverture de la fenêtre de restauration.
- Une commande incorrecte dans le terminal est signalée comme une erreur.

### Corrections

- L'installation n'utilise plus un ancien moteur de copie resté dans le dossier.

## 2.2.0 (2026-12-21)

### Nouveautés

- Les nouveautés de chaque version se consultent dans l'application, depuis « À propos » ou le menu de l'icône.
- Si une copie a été coupée brutalement, Mimicopy retrouve les sauvegardes restées dans le dossier et propose de les restaurer ou de les supprimer.
- Deux opérations vers la même destination ne s'exécutent plus en même temps : la seconde attend, et vous pouvez l'annuler.

### Corrections

- Un fichier remplacé est conservé ou restauré tant que sa nouvelle copie n'est pas vérifiée.
- Un original modifié pendant un déplacement n'est plus supprimé.
- Le miroir ne supprime rien quand la source n'a pas pu être lue en entier.
- Un fichier introuvable, modifié ou sans empreinte fait maintenant échouer la vérification, au lieu d'être passé sous silence.
- Une source absente ou illisible est signalée comme une erreur, et le nombre d'erreurs affiché correspond au résultat réel.
- Un conflit qui apparaît pendant la copie est signalé, au lieu d'être ignoré.
- « Garder les deux » est respecté quand vous recopiez les fichiers en échec.
- La file d'attente continue même si une opération s'arrête sur une erreur inattendue.
- La limite de débit s'applique aussi aux vérifications.
- Un réglage invalide est remplacé par sa valeur par défaut, dans l'application comme dans le clic droit de Fichiers.
- Les préférences et la file d'attente ne risquent plus d'être abîmées par deux enregistrements simultanés.

### Améliorations

- L'installation s'arrête avec une explication si un élément indispensable manque, et signale les fonctions qui ne marcheront pas.

## 2.1.0 (2026-12-19)

Mimicopy succède à « Copie sécurisée » (2.0). Vos réglages et votre historique sont repris.

- Les copies passent par une file d'attente : elles se suivent, se réordonnent, se retirent ou se mettent en pause.
- Une courbe montre le débit pendant la copie et la vérification.
- L'historique permet de reprendre une copie interrompue, de recopier les fichiers en échec, de revérifier et d'exporter la liste.
- Une icône dans la barre du haut montre l'avancement et donne accès au collage, à l'historique et aux préférences.
- Le clic droit de Fichiers propose la copie, le déplacement, le miroir, la vérification et « Coller avec Mimicopy ».
- Une notification annonce la fin d'une opération, et vos destinations favorites sont enregistrées.

## 2.0

« Copie sécurisée » devient une application avec ses fenêtres et une icône dans la barre du haut, lancée à l'ouverture de session.

## 1.0

Première version, « Copie vérifiée » : le clic droit de Fichiers propose des copies et des déplacements vérifiés, dont un vers une clé USB.
