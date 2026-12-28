<!-- Généré par tools/generer_reference.py : ne pas modifier à la main. -->

# Réglages

Clés de `config.json`, dans `~/.config/mimicopy/` (ou `$XDG_CONFIG_HOME/mimicopy/`). Une valeur refusée est
remplacée par la valeur par défaut, avec un message sur la sortie d'erreur ; le fichier n'est pas corrigé. Une clé inconnue est ignorée.

| Clé | Dans les préférences | Par défaut | Valeurs acceptées |
| --- | --- | --- | --- |
| `algo` | Vérification : Empreinte | `"b2"` | `b2`, `sha256` |
| `conflit` | Fichiers déjà présents dans la destination : Par défaut | `"demander"` | `demander`, `intelligent`, `ignorer`, `recent`, `ecraser`, `renommer` |
| `conflit_different` | Fichiers déjà présents dans la destination : En mode « Analyser », fichiers vraiment différents | `"renommer"` | `renommer`, `ignorer`, `recent`, `ecraser` |
| `essais` | Vérification : Nouvelles copies si l'empreinte diffère | `2` | entier de 0 à 10 |
| `strict` | Vérification : Toujours relire depuis le disque (plus lent, plus sûr) | `false` | `true` ou `false` |
| `fichier_empreintes` | Vérification : Écrire un fichier d'empreintes dans la destination | `false` | `true` ou `false` |
| `fils` | Performances et réseau : Fichiers en parallèle (0 = automatique) | `0` | entier de 0 à 16 |
| `limite` | Performances et réseau : Débit maximum par défaut | `0` | entier de 0 à 18446744073709551615 |
| `attente_reseau` | Performances et réseau : Attente d'une reconnexion (minutes) | `600` | entier de 0 à 14400 |
| `exclusions` | Fichiers ignorés : Motifs d'exclusion | `["Thumbs.db", "desktop.ini", ".DS_Store", ".Trash-*", ".directory"]` | liste de motifs (`*` et `?`) |
| `favoris` | Destinations favorites | `[]` | liste de chemins absolus |
| `notifications` | Intégration : Notifications de fin d'opération | `true` | `true` ou `false` |
| `fermer_si_succes` | Intégration : Masquer la fenêtre quand tout s'est bien passé | `true` | `true` ou `false` |
| `menu_coller` | Intégration : « Coller avec Mimicopy » dans le clic droit d'un dossier | `true` | `true` ou `false` |
| `menu_verifier` | Intégration : « Vérifier l'intégrité » dans le clic droit | `true` | `true` ou `false` |
| `icone_au_demarrage` | Intégration : Icône dans la barre du haut à l'ouverture de session | `true` | `true` ou `false` |
| `historique_jours` | Historique : Conservation (jours, 0 = toujours) | `365` | entier de 0 à 3650 |

`attente_reseau` est en secondes, affiché en minutes. `limite` est en octets par seconde, 0 pour illimité.
