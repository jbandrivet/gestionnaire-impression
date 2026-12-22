# Gestionnaire Impression

![Niveaux d'encre](docs/encre.png)

Une petite fenêtre pour s'occuper de ses imprimantes sous Linux :

- **Niveaux d'encre** : demandés en direct aux imprimantes, en Wi-Fi ou en USB ;
- **Photocopie** : scanne la feuille et l'imprime, noir ou couleur, en 1 à 99 exemplaires ;
- **Numérisation** : plusieurs pages, texte reconnu, nom proposé, PDF (ZIP à partir de 2 pages) ;
- **Impression** : choix de l'imprimante, du document et du nombre d'exemplaires ;
- **Recto verso** : même si l'imprimante n'imprime qu'un côté, il dit quand retourner le tas ;
- **Imprimantes** : en ajouter (Wi-Fi, USB, adresse) et en supprimer.

Certaines vieilles imprimantes ne donnent pas leur niveau d'encre.

## Installer

Ubuntu 22.04 ou plus récent, Debian 12 ou plus récent. Télécharger le `.deb` de la
[dernière version](https://github.com/jbandrivet/gestionnaire-impression/releases/latest), puis :

```
sudo apt install ./gestionnaire-impression_*_amd64.deb
```

Ensuite il se met à jour tout seul : au démarrage, il regarde la dernière version
publiée ici et l'installe sans mot de passe (règle polkit pour la personne devant
l'écran). La nouvelle version sert au lancement suivant.

Dans un terminal, `gestionnaire-impression --encre` affiche les niveaux.

## Compiler

```
cargo build --release
packaging/make-deb.sh   # fabrique le .deb (Docker nécessaire)
```

Licence : GPL-3.0 ou plus récente.
