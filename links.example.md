# Exemple de fichier de liens

Passe ce fichier à `ytd` avec `-f` :

    ytd -f links.example.md -o ~/Movies -j 3

Les URLs sont extraites où qu'elles se trouvent : liens markdown, listes,
chevrons, ou texte libre. Tu peux donc garder tes notes autour.

## Format libre

- [La toute première vidéo de YouTube](https://www.youtube.com/watch?v=jNQXAC9IVRw)
- <https://youtu.be/xU47nhruN-Q>
* https://www.youtube.com/watch?v=8Qn_spdM5Zg — un commentaire après le lien

## Ce qui est ignoré

Les lignes de commentaire commençant par `#` ou `//`, et tous les liens qui ne
pointent pas vers YouTube :

    https://example.com/ma-doc

Les doublons sont retirés automatiquement, l'ordre du fichier est conservé.
Une URL de playlist est développée en ses vidéos.
