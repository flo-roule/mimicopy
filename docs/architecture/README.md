# Architecture

Mimicopy copie ou déplace des fichiers, relit chaque copie et compare les empreintes. L'interface est en Python (GTK 4),
le travail sur les fichiers est fait par un programme Rust séparé, le moteur.

## Quels blocs, et qui parle à qui ?

L'icône et l'extension ne copient rien : elles lancent la commande `mimicopy`. Une seule application tourne ; les
lancements suivants lui transmettent leur demande.

```mermaid
flowchart LR
  accTitle: Blocs de Mimicopy et fichiers partagés
  accDescr: L'extension et l'icône lancent l'application, qui confie ses tâches au noyau. Le noyau lance le moteur, qui lit la source, écrit la destination et l'historique. L'icône suit l'avancement dans etat.json.
  extension[Extension Nautilus] -->|lance| app[Application GTK 4]
  icone[Icône, GTK 3] -->|lance| app
  app -->|ajoute une tâche| noyau[Noyau : file d'attente]
  noyau -->|options et commandes| moteur[Moteur Rust]
  moteur -->|événements JSON| noyau
  moteur -->|lit, écrit, relit| fichiers[(Source et destination)]
  moteur -->|enregistre| historique[(Historique)]
  noyau -->|relit| historique
  noyau -->|écrit| etat[(etat.json)]
  icone -->|lit chaque seconde| etat
```

Sources : [extension](../../app/mimicopy_nautilus.py), [icône](../../app/cs_icone.py),
[application](../../app/cs_app.py), [noyau](../../app/cs_noyau.py), [moteur](../../moteur/src/main.rs),
[historique](../../moteur/src/operation.rs)

| Bloc | Rôle | Où |
|---|---|---|
| Extension Nautilus | actions du clic droit | [mimicopy_nautilus.py](../../app/mimicopy_nautilus.py) |
| Icône | avancement et raccourcis dans la barre du haut ; processus à part, car AppIndicator demande GTK 3 | [cs_icone.py](../../app/cs_icone.py) |
| Application | fenêtres, questions, notifications | [cs_app.py](../../app/cs_app.py) |
| Noyau | réglages, file d'attente, pilotage du moteur, historique ; sans GTK, donc testable seul | [cs_noyau.py](../../app/cs_noyau.py) |
| Moteur | copie, vérification, déplacement, miroir ; aucune dépendance externe | [moteur/src/](../../moteur/src/) |
| Installateur | installe dans le compte, compile le moteur si besoin | [installer.sh](../../installer.sh) |

Dans le moteur : [main.rs](../../moteur/src/main.rs) lit les options, [operation.rs](../../moteur/src/operation.rs) fait le
travail, [etat.rs](../../moteur/src/etat.rs) émet les événements et lit les commandes,
[verrou.rs](../../moteur/src/verrou.rs) coordonne les processus, [systeme.rs](../../moteur/src/systeme.rs) reconnaît le
stockage, [empreinte.rs](../../moteur/src/empreinte.rs) calcule BLAKE2b et SHA-256,
[json.rs](../../moteur/src/json.rs) écrit et lit le JSON.

## Comment l'application et le moteur se parlent-ils ?

Un processus moteur par tâche. Il écrit un événement JSON par ligne et lit des commandes sur son entrée standard. S'il
s'arrête sans événement `fin`, la tâche passe en erreur et la file continue.

```mermaid
sequenceDiagram
  accTitle: Échanges entre l'application et le moteur
  accDescr: Le noyau lance le moteur, qui annonce son début, pose ses questions, publie sa progression, puis termine par fin ou par une erreur. Un arrêt sans fin est traité comme une erreur.
  participant A as Application
  participant N as Noyau
  participant M as Moteur
  A->>N: ajoute une tâche
  N->>M: lance le processus avec ses options
  M-->>N: debut
  opt conflit, miroir ou sauvegarde orpheline
    M-->>N: question
    N-->>A: affiche le dialogue
    A->>M: réponse, transmise par le noyau
  end
  loop toutes les 250 ms
    M-->>N: progres
  end
  M-->>N: fichier, à chaque changement notable
  opt choix de l'utilisateur
    A->>M: pause, reprendre, limite ou annuler
  end
  alt opération menée à terme ou annulée
    M-->>N: fin
  else erreur fatale
    M-->>N: erreur
  else arrêt sans fin ni erreur
    N->>N: crée une erreur avec la sortie d'erreur du moteur
  end
  N->>M: lance la tâche suivante, dans un nouveau processus
```

Sources : [Tache et File](../../app/cs_noyau.py), [Application](../../app/cs_app.py), [Etat](../../moteur/src/etat.rs),
[executer](../../moteur/src/operation.rs). Champs exacts : [protocole](../reference/protocole.md).

## Que se passe-t-il pour chaque fichier copié ?

La copie passe par un fichier temporaire. L'ancien fichier reste en sauvegarde tant que la nouvelle copie n'est pas
vérifiée. Tous les fichiers sont copiés, puis tous sont relus.

```mermaid
sequenceDiagram
  accTitle: Copie vérifiée et ses échecs
  accDescr: Le moteur copie vers un temporaire, garde l'ancien fichier en sauvegarde, relit la copie et compare. En cas d'échec répété ou d'annulation, l'ancien fichier est remis.
  participant S as Source
  participant M as Moteur
  participant D as Destination
  loop chaque fichier
    S->>M: lit et calcule l'empreinte
    M->>D: écrit le temporaire
    M->>D: garde l'ancien fichier en sauvegarde
    M->>D: donne au temporaire le nom final
  end
  M->>D: force l'écriture sur le disque
  loop chaque copie
    D->>M: relit et calcule l'empreinte
    alt empreintes égales
      M->>M: fichier vérifié
    else différentes, ou copie en échec
      M->>D: recommence, 2 fois par défaut
      M->>D: toujours faux : écarte la copie fautive
    end
  end
  opt déplacement, copie vérifiée
    alt original inchangé
      M->>S: supprime l'original
    else original modifié ou illisible
      M->>M: garde l'original, signale une erreur
    end
  end
  M->>D: vérifié : supprime la sauvegarde
  M->>D: sinon : remet l'ancien fichier
```

Sources : [copier, relire, executer, finaliser_sauvegardes](../../moteur/src/operation.rs)

Cas qui ne suivent pas ce chemin :

- **Déplacement sur le même disque**, destination libre : simple renommage, sans relecture.
- **Téléphone (MTP)** : écriture directe sous le nom final, un fichier à la fois.
- **Coupure réseau** : le moteur émet `attente_reseau`, réessaie toutes les 2 s, puis reprend le fichier depuis le début.
- **Mode « Analyser »** (`intelligent`) : le fichier présent est d'abord comparé ; identique, il n'est pas recopié.
- **Simulation** : même parcours, sans écriture. Chaque branche `cfg.simulation` doit suivre le chemin réel.

L'effet pour l'utilisateur est décrit dans le [guide de la copie vérifiée](../guides/copie-verifiee.md).

## Que se passe-t-il si deux opérations visent la même destination ?

La seconde attend, de façon visible et annulable. Le noyau Linux libère le verrou à la mort du processus : il n'y a pas
de verrou périmé.

```mermaid
sequenceDiagram
  accTitle: Attente du verrou de destination
  accDescr: Le premier moteur prend le verrou. Le second attend et l'annonce, puis continue, s'arrête sur annulation, ou poursuit sans coordination si le verrou est impossible.
  participant A as Premier moteur
  participant V as Fichier de verrou
  participant B as Second moteur
  A->>V: prend le verrou exclusif
  B->>V: essaie de le prendre
  V-->>B: occupé
  B->>B: émet attente_verrou, puis toutes les 5 s
  loop toutes les 300 ms
    B->>V: réessaie
  end
  alt premier moteur terminé ou arrêté
    A->>V: libère
    B->>B: émet verrou_pris et continue
  else annulation
    B->>B: s'arrête avec le code 2
  else verrou impossible à poser
    B->>B: ajoute une remarque, continue sans coordination
  end
```

Sources : [acquerir](../../moteur/src/verrou.rs), [executer et verifier](../../moteur/src/operation.rs)

- `copier` et `deplacer` prennent un verrou exclusif sur la destination ; `verifier`, un verrou partagé par chemin.
- Le verrou est pris après la question sur les conflits, avant toute écriture. Les noms libres sont recalculés ensuite.
- Les sauvegardes orphelines ne sont cherchées que verrou en main : sinon, elles pourraient servir à un autre moteur.

Ce que le verrou ne couvre pas : [limites](../guides/limites.md#opérations-simultanées).

## Quels états pour une tâche ?

```mermaid
stateDiagram-v2
  accTitle: États d'une tâche de la file
  accDescr: Une tâche attend, puis tourne. Elle finit réussie, terminée avec des erreurs, annulée ou en erreur. Une tâche en attente peut être retirée.
  [*] --> attente
  attente --> en_cours: la file est libre
  attente --> annule: retirée de la file
  en_cours --> fini: fin, résultat ok
  en_cours --> erreurs: fin, résultat erreurs
  en_cours --> annule: fin, résultat annule
  en_cours --> erreur: moteur absent, refus ou arrêt
  fini --> [*]
  erreurs --> [*]
  annule --> [*]
  erreur --> [*]
```

Sources : [Tache et File](../../app/cs_noyau.py)

Reprendre ou recopier depuis l'historique crée une nouvelle tâche. La file n'est pas enregistrée : les tâches en attente
sont perdues si l'application s'arrête. Les états d'un fichier sont dans la
[référence](../reference/protocole.md#états-dun-fichier).

## Quels fichiers, écrits par qui ?

| Fichier | Contenu | Écrit par | Lu par |
|---|---|---|---|
| `~/.config/mimicopy/config.json` | [réglages](../reference/reglages.md) | noyau | noyau, icône, extension |
| `~/.local/share/mimicopy/historique/ID.json` | une opération et tous ses fichiers | moteur, toutes les 30 s et à la fin | noyau |
| `~/.local/share/mimicopy/liste-*.txt`, `attendu-*.txt` | fichiers à recopier ou à revérifier | noyau | moteur |
| `$XDG_RUNTIME_DIR/mimicopy/etat.json` | opération en cours, pour l'icône ; ignoré après 15 s sans mise à jour | noyau | icône |
| `$XDG_RUNTIME_DIR/mimicopy/verrous/*.verrou` | verrous, un par chemin | moteur | moteur |
| `.NOM.mimicopy-tmp` | copie en cours, dans la destination | moteur | moteur |
| `.NOM.mimicopy-backup-PID-DATE-N` | ancien fichier, le temps de la vérification | moteur | moteur |
| `NOM.echec-verification` | copie dont l'empreinte reste différente | moteur | personne |
| attribut `user.mimicopy` | `algorithme:empreinte:taille:date` de la copie | moteur | moteur, pour `verifier` |

`XDG_CONFIG_HOME` et `XDG_DATA_HOME` sont respectés. Sans `XDG_RUNTIME_DIR`, le noyau écrit dans `/tmp/mimicopy/` et le
moteur dans `/tmp/mimicopy-UID/`.

## Où modifier quoi ?

| Pour… | Commencer par |
|---|---|
| ajouter une option au moteur | `main` et l'aide en tête de [main.rs](../../moteur/src/main.rs), puis `Tache.arguments` dans [cs_noyau.py](../../app/cs_noyau.py) |
| ajouter un événement | `Obj::new().s("t", …)` dans [moteur/src/](../../moteur/src/), puis `Tache._evenement` dans [cs_noyau.py](../../app/cs_noyau.py) |
| ajouter une question | `demander` dans [etat.rs](../../moteur/src/etat.rs), puis un dialogue ouvert par `FenetrePrincipale.rafraichir` dans [cs_app.py](../../app/cs_app.py) |
| ajouter un réglage | `DEFAUTS` et ses règles dans [cs_noyau.py](../../app/cs_noyau.py), puis `FenetrePreferences` dans [cs_app.py](../../app/cs_app.py) |
| changer la politique de conflit | `planifier_fichier` et `analyser` dans [operation.rs](../../moteur/src/operation.rs) |
| reconnaître un type de stockage | `stockage` dans [systeme.rs](../../moteur/src/systeme.rs) |
| changer le menu du clic droit | `specs_fichiers` dans [mimicopy_nautilus.py](../../app/mimicopy_nautilus.py) |
| installer un fichier de plus | [installer.sh](../../installer.sh), à l'installation et à la désinstallation |

À savoir avant d'y toucher :

- Les événements du moteur sont lus dans un fil à part de l'interface : passer par `GLib.idle_add` pour toucher aux fenêtres.
- Une réponse ambiguë ne doit rien détruire. Une question sans réponse prend la valeur de la
  [référence](../reference/protocole.md#question).
- Les variables `CS_TEST_*` provoquent des pannes pour les tests. Elles n'existent que dans le moteur compilé en débogage.
- L'installateur refuse un moteur d'une autre version que l'application.
