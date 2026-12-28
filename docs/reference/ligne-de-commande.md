<!-- Généré par tools/generer_reference.py : ne pas modifier à la main. -->

# Ligne de commande

## Application : `mimicopy`

```text
mimicopy copier   [--vers DOSSIER] [--miroir] [--simulation] FICHIER...
mimicopy deplacer [--vers DOSSIER] [--simulation] FICHIER...
mimicopy verifier CHEMIN...
mimicopy --file | --historique | --preferences | --coller | --a-propos
mimicopy --nouveautes | --version
```

Ancien nom encore accepté : `--notes-version`.

## Moteur : `mimicopy-moteur`

Le texte de `mimicopy-moteur --aide` :

```text
mimicopy-moteur : copie, déplacement et revérification de fichiers
avec contrôle d'intégrité par empreinte.

Utilisation :
  mimicopy-moteur copier   --vers DOSSIER [options] [--] SOURCE...
  mimicopy-moteur deplacer --vers DOSSIER [options] [--] SOURCE...
  mimicopy-moteur verifier [--attendu FICHIER] [--] CHEMIN...

Options :
  --conflit demander|intelligent|ignorer|recent|ecraser|renommer  (défaut : demander)
                          intelligent : compare le fichier présent ; identique → rien,
                          copie interrompue → reprise, copie abîmée → recopie
  --conflit-different X   pour « intelligent », fichiers vraiment différents
                          (ignorer|recent|ecraser|renommer, défaut : renommer)
                          Toute valeur inconnue de --conflit ou
                          --conflit-different est refusée (code 64), y
                          compris chaque partie des formes combinées
                          « intelligent:renommer » (« demander » ne prend
                          pas de suffixe) ; une réponse invalide à la
                          question « conflits » est une erreur fatale
                          (code 3) — plus de conversion silencieuse.
  --algo b2|sha256        empreinte (défaut : b2 = BLAKE2b-512)
  --essais N              nouvelles copies si l'empreinte diffère (défaut : 2)
  --strict                relit depuis le disque et non depuis le cache
  --miroir                supprime de la destination ce qui n'est plus dans la source
  --miroir-confirme       sans demander confirmation (sinon : question)
  --exclure MOTIF         nom de fichier à ignorer (* et ?), répétable
  --limite OCTETS         débit maximum par seconde (0 = illimité)
  --fils N                fichiers traités en parallèle (défaut : automatique)
  --fichier-empreintes    écrit empreintes-ID.ALGO dans la destination
  --historique DOSSIER    où enregistrer l'historique
  --id ID                 identifiant de l'opération
  --liste FICHIER         paires à copier, une par ligne. Deux formats,
                          détectés d'après la première ligne non vide :
                          « { » suivi (après les espaces) d'un guillemet
                          ou de « } » => JSON Lines
                          (« {"src": "...", "dst": "..."} » par ligne) ;
                          « [ » => refusé (tableau JSON, message exact) ;
                          sinon ancien format « source<TAB>destination »
                          (encore accepté, avec un avertissement dans les
                          remarques). Un BOM UTF-8 en tête est ignoré. Mélanger les deux formats dans un
                          même fichier est refusé ; une ligne invalide
                          est une erreur explicite. En JSON Lines, les
                          chemins peuvent contenir tabulations, sauts de
                          ligne, guillemets, antislashs et unicode
                          (échappements JSON standards).
                          (« --conflit demander », y compris en forme
                          combinée « demander:X » ou par défaut,
                          y est refusé : code 64)
  --attendu FICHIER       pour « verifier » : empreintes attendues, une
                          par ligne, mêmes formats et détection que
                          --liste : JSON Lines
                          (« {"algo": "b2", "hash": "...", "chemin": "..."} »)
                          ou ancien format « algo<TAB>hash<TAB>chemin »
                          (avertissement dans les remarques). Une ligne
                          invalide, un algorithme inconnu ou une
                          empreinte vide sont des erreurs explicites.
  --attente-reseau S      attente maximale d'une reconnexion (défaut : 600)
  --simulation             dry-run (copier/deplacer/miroir) : AUCUNE écriture
                          persistante (destination, backups
                          .mimicopy-backup-*, temporaires, renommages,
                          suppressions, historique) ; un événement « action »
                          est émis par opération qui aurait été faite
                          (copier, supprimer-source, renommer,
                          supprimer-miroir, restaurer-backup,
                          supprimer-backup, ecrire-empreintes ; champs
                          source, destination, empreinte le cas échéant) ;
                          les questions interactives (conflits, miroir,
                          backups orphelins) sont posées comme en réel et
                          leurs réponses honorées ; le verrou de destination
                          est pris comme en réel pendant toute la
                          simulation ; le code de retour est identique au
                          mode réel pour tout échec détectable sans écrire —
                          une simulation suppose que les écritures
                          réussiraient : permissions en écriture, disque
                          plein et stockage défaillant ne sont PAS détectés.
                          Refusé explicitement (code 64)
                          avec « verifier » (qui n'écrit jamais rien) et
                          avec --attendu (réservé à verifier) ; --liste
                          reste utilisable. Seuls fichiers écrits : ceux
                          du verrou de destination.

Sortie : un événement JSON par ligne. En --simulation, s'y ajoutent les
événements « action » (absents du mode réel, dont le flux est inchangé) ;
rien n'est écrit dans l'historique (le champ « historique » de l'événement
« fin » indique le chemin que le mode réel écrirait). Entrée : commandes « pause »,
« reprendre », « annuler », « limite N », « conflit X », « miroir oui|non »,
« backups restaurer|supprimer|ignorer » (lot 10 : sauvegardes orphelines
`.mimicopy-backup-*` détectées après acquisition du verrou, question posée
avant toute écriture ; fermeture/EOF/réponse invalide = ignorer, cette
question n'annule jamais l'opération).

Verrou interprocessus (flock(2), sans dépendance) : « copier » et
« deplacer » prennent un verrou exclusif sur la destination, « verifier »
un verrou partagé sur chaque chemin racine, avant tout parcours. Les
fichiers de verrou vivent dans XDG_RUNTIME_DIR/mimicopy/verrous/ (repli :
/tmp/mimicopy-<uid>/verrous/), nommés par hash du chemin canonique. Une
opération qui attend le verrou émet « attente_verrou » (au début de
l'attente puis toutes les 5 s) puis « verrou_pris » ; une annulation
pendant l'attente sort en code 2. Limites : même machine uniquement,
chevauchements parent/enfant non détectés.
```

`mimicopy-moteur --version` affiche son numéro.

## Codes de retour du moteur

| Code | Sens |
| --- | --- |
| `0` | terminé sans erreur (`resultat` : `ok`) |
| `1` | terminé avec des erreurs (`resultat` : `erreurs`) |
| `2` | annulé (`resultat` : `annule`) |
| `3` | erreur fatale : événement `erreur`, sans événement `fin` |
| `64` | arguments refusés : message sur la sortie d'erreur, aucun événement |
