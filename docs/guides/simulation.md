# Simuler une opération

Une simulation montre ce qu'une copie, un déplacement ou un miroir ferait. Elle n'écrit, ne modifie et ne supprime aucun
de vos fichiers, n'ajoute rien à l'historique et ne change pas vos réglages. Seuls les fichiers de verrou sont créés,
comme en réel.

## La lancer

- **Application** : case « Simulation : voir ce qui serait fait, sans rien écrire » dans la fenêtre « Coller avec
  Mimicopy ». La tâche porte un badge « Simulation » et son bilan liste « ce que le mode réel aurait fait ».
- **Terminal** : `mimicopy copier --simulation --vers DOSSIER fichiers…`, aussi avec `deplacer` et `--miroir`.
- **Moteur seul** : `mimicopy-moteur` accepte la même option. Il émet alors un événement
  [`action`](../reference/protocole.md#action) par opération qui aurait été faite, jamais en mode réel.

`verifier --simulation` est refusé : la vérification n'écrit déjà rien.

## Ce qui se passe comme en réel

- Les questions (conflits, miroir, sauvegardes orphelines) sont posées, et la simulation suit vos réponses. La case
  « Toujours faire ce choix » est grisée.
- Le verrou de destination est pris : une vraie opération vers le même dossier attend la fin de la simulation.
- Le code de retour du moteur est le même, pour tout échec détectable sans écrire.

## Limites

- Les écritures sont supposées réussir. Droits d'écriture, disque plein et stockage défaillant ne sont pas détectés : vers
  un dossier en lecture seule, la simulation réussit et la copie réelle échoue.
- L'icône de la barre du haut n'affiche pas les simulations.
