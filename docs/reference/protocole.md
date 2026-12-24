<!-- Généré par tools/generer_reference.py : ne pas modifier à la main. -->

# Protocole du moteur

Le moteur écrit un objet JSON par ligne sur sa sortie standard. Le champ `t` donne le type.
L'ordre des échanges est décrit dans l'[architecture](../architecture/README.md#comment-lapplication-et-le-moteur-se-parlent-ils-).

## Événements

### `action`

| Champ | Type |
| --- | --- |
| `action` | texte |
| `source` | texte ou `null` |
| `destination` | texte ou `null` |
| `empreinte` | texte ou `null` |

### `attente_reseau`

| Champ | Type |
| --- | --- |
| `erreur` | texte |
| `chemin` | texte |

### `attente_verrou`

| Champ | Type |
| --- | --- |
| `chemin` | texte |
| `debut` | entier |

### `debut`

| Champ | Type |
| --- | --- |
| `id` | texte |
| `mode` | texte |
| `dest` | texte |
| `algo` | texte |
| `strict` | booléen |
| `stockage_dest` | texte |
| `fstype_dest` | texte |
| `amovible` | booléen |
| `reseau` | booléen |
| `fils` | entier |

### `debut` (mode `verifier`)

| Champ | Type |
| --- | --- |
| `id` | texte |
| `mode` | texte |
| `strict` | booléen |
| `fils` | entier |

### `erreur`

| Champ | Type |
| --- | --- |
| `message` | texte |

### `fin`

| Champ | Type |
| --- | --- |
| `resultat` | texte |
| `verifies` | entier |
| `corriges` | entier |
| `echecs` | entier |
| `corrompus` | entier |
| `modifies` | entier |
| `sans_empreinte` | entier |
| `deplaces_directement` | entier |
| `sautes` | entier |
| `exclus` | entier |
| `supprimes_miroir` | entier |
| `octets` | entier |
| `duree` | entier |
| `historique` | texte |
| `remarques` | liste JSON |
| `liste_echecs` | liste JSON |

### `progres`

| Champ | Type |
| --- | --- |
| `phase` | texte |
| `fait` | entier |
| `total` | entier |
| `copie_faits` | entier |
| `verif_faits` | entier |
| `octets` | entier |
| `fichiers_total` | entier |
| `fichiers_copies` | entier |
| `fichiers_verifies` | entier |
| `erreurs` | entier |
| `plan_fini` | booléen |
| `debit` | décimal |
| `debit_lisse` | décimal |
| `moyenne` | décimal |
| `restant` | entier |
| `ecoule` | entier |
| `attente` | entier |
| `pause` | booléen |
| `limite` | entier |
| `en_cours` | liste JSON |
| `a_ecrire`, parfois absent | entier |
| `reseau_rx`, parfois absent | décimal |
| `reseau_tx`, parfois absent | décimal |

### `verrou_pris`

| Champ | Type |
| --- | --- |
| `chemin` | texte |

### `fichier`

Un seul champ, `f`, un objet :

| Champ | Type |
| --- | --- |
| `src` | texte |
| `dst` | texte |
| `taille` | entier |
| `h_src` | texte ou `null` |
| `h_dst` | texte ou `null` |
| `etat` | texte |
| `message` | texte |

### `question`

Le champ `q` dit laquelle. Le moteur attend la réponse sur son entrée standard.

| `q` | Autres champs | Réponse | Si l'entrée se ferme |
| --- | --- | --- | --- |
| `backups` | `n`, `n_absentes`, `n_presentes`, `liste` | `backups …` | `ignorer` |
| `conflits` | `n`, `exemples` | `conflit …` | `intelligent:renommer` |
| `miroir` | `n`, `liste` | `miroir …` | `non` |

## Commandes

Une par ligne sur l'entrée standard du moteur : `pause`, `reprendre`, `annuler`, `limite`, `conflit`, `miroir`, `backups`.
Leurs arguments sont dans l'[aide du moteur](ligne-de-commande.md#moteur--mimicopy-moteur). Une commande inconnue est ignorée.

## Phases

Valeurs du champ `phase` de `progres`.

| Phase | Affichée |
| --- | --- |
| `preparation` | Préparation |
| `copie` | Copie |
| `ecriture` | Écriture sur le disque |
| `verification` | Vérification |
| `nouvelle_copie` | Nouvelle copie des fichiers en échec |
| `nettoyage` | Suppression des originaux vérifiés |
| `miroir` | Miroir |

## États d'un fichier

Valeurs du champ `etat` d'un fichier, dans `fichier` et dans l'historique.

| État | Affiché | Compté comme problème |
| --- | --- | --- |
| `prevu` | en attente | non |
| `copie` | copié | non |
| `verifie` | vérifié | non |
| `corrige` | vérifié après nouvelle copie | non |
| `deplace_direct` | déplacé (même disque) | non |
| `echec_copie` | échec de la copie | oui |
| `echec_verif` | empreinte différente | oui |
| `echec_nettoyage` | original conservé, suppression impossible | oui |
| `corrompu` | CORROMPU | oui |
| `illisible` | illisible | oui |
| `modifie` | modifié depuis la copie | oui |
| `sans_empreinte` | sans empreinte enregistrée | oui |
| `garde` | différent, laissé tel quel | non |
