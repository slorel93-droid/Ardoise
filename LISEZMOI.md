# Ardoise — tableau blanc infini (Windows)

`Ardoise.exe` est autonome : aucune installation, aucune DLL à fournir. Windows 10 ou 11 (64 bits).

## Prise en main
- **Coller** (Ctrl+V) : image (capture Win+Maj+S, image copiée d'un navigateur…), texte, lien web, fichiers copiés dans l'explorateur.
- **Glisser-déposer** : images, PDF (aperçu de la page avec ◀ ▶ pour feuilleter), n'importe quel fichier ou dossier (miniature Windows). Double-clic sur une carte → ouvre le fichier avec son application.
- **Double-clic dans le vide** → zone de texte. Double-clic sur une forme ou une note → écrire dedans.
- **Outils** (barre de gauche ou touches) : V sélection, H main, T texte, N note, R rectangle, O ellipse, D losange, A flèche, L ligne, P crayon, M surligneur, I pictogrammes, Ctrl+K lien.
- **Navigation** : molette = zoom, clic molette / clic droit glissé / Espace+glisser = déplacement, Ctrl+1 = tout afficher, mini-carte en bas à droite.
- **Images** : poignées (proportions gardées, Maj = libre), rognage, rotation, opacité, taille réelle, copier / enregistrer.
- **Divers** : Alt+glisser duplique, flèches du clavier pour ajuster, alignement / répartition en multi-sélection, verrouillage (Ctrl+L), annuler/rétablir, thème sombre, menu clic droit partout. F1 = tous les raccourcis.

## Dessins DWG / DXF
- **Insérer** : menu Insérer → « Dessin DWG / DXF… », bouton « + », glisser-déposer un .dwg / .dxf, ou « Ouvrir avec » Ardoise. DWG R12 à 2018+ et DXF (ASCII ou binaire), sans AutoCAD ni logiciel à installer. Sur tablette : copiez les fichiers dans Documents/Ardoise, ils apparaissent dans « + » → « Dessin DWG / DXF ».
- **Le dessin est vectoriel** : zoom sans perte, couleurs d'origine (ou tout en noir), épaisseur des traits, **calques** à afficher ou masquer dans le panneau Propriétés. On peut écrire, dessiner, ajouter des notes et des formes par-dessus.
- **Cote (Q)** : glissez d'un point à l'autre, la longueur réelle s'affiche à l'échelle du dessin (unité lue dans le fichier, modifiable). Les extrémités s'accrochent aux extrémités, milieux, centres et quadrants (carré vert) ; la ligne (L) et la flèche (A) aussi. Maj = horizontal / vertical / 45°, Ctrl = sans accroche. L'outil reste actif pour enchaîner les cotes.
- **Dessiner dans le dessin** : la ligne, la flèche et la cote s'accrochent aux points du DWG, jamais au bord de son cadre.
- **Modifier une zone** (Propriétés ou clic droit) : encadrez une partie du dessin, seules ses lignes deviennent modifiables (jusqu'à 20 000 à la fois) ; le reste du plan ne bouge pas. Sur un gros plan, « Modifier le dessin » passe tout seul à ce mode.
- **Modifier le dessin** (Propriétés ou clic droit, « décomposer ») : les calques visibles deviennent des lignes, traits, cercles et textes de l'ardoise, modifiables un par un (nommés d'après leur calque). Ctrl+Z pour revenir.
- **Modifier (CAO)** sur la sélection (Propriétés ou clic droit) : **Déplacer**, **Copier**, **Rotation**, **Échelle** avec un point de base qui s'accroche aux points du dessin, comme dans AutoCAD ; angle ou facteur aussi à taper. Échap ou clic droit annule.
- **Ajuster / couper (J)** : cliquez la partie d'une ligne à enlever, elle est coupée aux intersections avec les autres lignes et cercles (comme AJUSTER / TRIM).
- **Exporter en DWG / DXF** (menu Fichier ou Propriétés) : on repart du fichier d'origine, intact, et les annotations de l'ardoise y sont ajoutées dans les coordonnées du dessin (calque ARDOISE, cotes sur ARDOISE_COTES). Images, fichiers et tableaux ne sont pas exportés.
- Les formes remplies (rectangles, ellipses…) sont exportées avec leur remplissage : une hachure pleine (SOLID) de la même couleur, sous le contour.
- **Fusionner des calques** (Propriétés du dessin ou menu Fichier) : cochez les calques à réunir et choisissez le calque de destination. Les éléments gardent leur couleur ; à l'export, les calques vidés disparaissent du DWG.

## Imprimer à l'échelle
- **Fichier → Imprimer** (Ctrl+P) ouvre un aperçu : la feuille apparaît sur l'ardoise, ce qui est grisé autour ne sera pas imprimé. La fenêtre se place à droite.
- **Format** (A4 à A0, Letter, Tabloid) et **orientation** portrait / paysage.
- **Échelle** : « Ajuster à la page », ou 1:1 à 1:5000 (ou une valeur libre). Les mesures réelles viennent du dessin DWG / DXF imprimé (son unité, dans Propriétés) ; sans dessin, seule l'option « Ajuster à la page » est disponible.
- À l'échelle, la feuille garde sa taille réelle : glissez-la sur l'ardoise pour choisir la partie du plan à imprimer. Elle est centrée sur le papier avec 5 mm de marge.
- Choisissez le même format de papier dans la boîte de dialogue de l'imprimante ; si le papier est plus petit, l'échelle est gardée et les bords sont coupés (un message le signale).

## Importer depuis PowerPoint
- **Insérer** : menu Insérer → « Présentation PowerPoint… », bouton « + », ou glisser-déposer un .pptx. On choisit les diapositives ; chacune est posée sur l'ardoise avec son fond (cadre) et ses objets **modifiables** : formes (rectangles, ellipses, losanges, flèches, organigramme… avec leur texte et leurs couleurs), zones de texte et titres (taille, gras, italique, puces), traits et connecteurs (pointes de flèche, coudés, courbes), images (rognage gardé), tableaux, groupes. Les formes libres deviennent des traits.
- **Groupée par diapositive** (option) : un clic sélectionne la diapositive entière, un second clic l'objet. Clic droit → Dissocier pour libérer les objets.
- **Copier-coller** (Windows) : sélectionnez des formes dans PowerPoint, Ctrl+C, puis Ctrl+V dans l'ardoise : elles arrivent en éléments modifiables, pas en image.
- **Sur tablette** : copiez les .pptx dans Documents/Ardoise, ils apparaissent dans « + » → « Présentation PowerPoint ».
- Non repris : graphiques, SmartArt, vidéos, images EMF / WMF, décors du masque des diapositives, animations.

## Nouveautés v2
- **Bibliothèque de formes** (bouton à gauche ou touche I, avec recherche) : formes de base, organigramme, flèches pleines, UML, **réseau & informatique** (serveur, baie, pare-feu, routeur, commutateur, borne Wi-Fi, base de données, NAS, VM, conteneurs, utilisateurs, onduleur…) et pictogrammes. Cliquer ou glisser sur l'ardoise. Formes vectorielles : couleurs, contour, libellé modifiables.
- **Connecteurs accrochés** : avec la flèche (A) ou le connecteur coudé (C), partez d'un élément et relâchez sur un autre. Les points verts sont des ancrages fixes. La flèche suit quand on déplace les éléments. Tracé droit, coudé ou courbe. Ctrl pendant le glisser = sans accroche.
- **Repères d'alignement** magnétiques (lignes roses) en déplaçant (désactivables dans Affichage).
- **Groupes** : Ctrl+G / Ctrl+Maj+G. Un clic dans un groupe sélectionné isole l'élément. Redimensionnement d'une sélection multiple par ses poignées.
- **Tableaux** : coller des cellules copiées dans Excel (Ctrl+V) crée un tableau modifiable. Double-clic ou saisie directe dans une cellule, Tab / Entrée pour avancer (une ligne est ajoutée à la fin), flèches pour naviguer, Suppr pour vider, bord de colonne à glisser. Lignes/colonnes à ajouter/supprimer, en-tête, couleurs. « Copier pour Excel » pour le recoller dans Excel. Import direct d'un classeur .xlsx/.xls/.ods/.csv (menu Insérer ou clic droit sur une carte fichier Excel).
- **Impression** (Ctrl+P) : toute l'ardoise, la sélection ou la vue, ajustée sur une page avec orientation automatique ; « Microsoft Print to PDF » pour un PDF. L'export PNG (Ctrl+E) est maintenant en haute définition.

## Nouveautés v1.5

- **Correction** : en dézoomant puis en rezoomant, une note (ou un texte) pouvait changer de forme
  et son texte passer à la ligne autrement. Cause : les retours à la ligne et la hauteur étaient
  recalculés à l'écran avec une taille de police arrondie ; dézoomé, le texte prenait plus de lignes
  et la note grandissait sans jamais rétrécir. Ils sont maintenant calculés une seule fois à 100 % :
  le zoom ne modifie plus jamais l'ardoise. (Les notes déjà déformées se redimensionnent à la main.)
- Correction : avec un élément sélectionné, un zoom très fort ou très faible pouvait changer la taille
  de son texte (curseur « Taille » ramené dans sa plage).
- **Styles de texte** pour les textes et les notes (panneau de droite) : modèles *Titre*,
  *Sous-titre*, *Normal*, *Petit* ; **G**ras (Ctrl+B), *Italique* (Ctrl+I), Souligné (Ctrl+U),
  Barré (Ctrl+Maj+X) ; alignement gauche / centré / droite. Le style s'applique à tout le texte
  de l'élément, aussi pendant la saisie.

## Nouveautés v1.4.1

- **⏺ Filmer l'ardoise** (barre de gauche, sous 📷, ou **F9**) : filme directement la zone de dessin,
  sans réduire Ardoise. Après 3 s, dessinez, utilisez le laser (K) et parlez : tout est enregistré
  (MP4 + micro). **F9** ou le bouton ■ arrête. Pendant l'enregistrement, les panneaux latéraux restent
  fixes pour que la zone filmée ne change pas de taille ; si vous déplacez la fenêtre, la zone suit.
- La capture 📷 → « Vidéo » reste disponible pour filmer une autre zone de l'écran (Creo, PDF…),
  avec un bouton « Filmer l'ardoise ».

## Nouveautés v1.4

- **Pointeur laser** (barre de gauche, sous le surligneur, ou touche **K**) : pour les réunions. Un point
  lumineux suit la souris ; en maintenant le clic, il laisse une traînée qui s'efface toute seule.
  Rien n'est ajouté à l'ardoise. Couleur au choix dans le panneau de droite.
- **Vidéo** (capture 📷 / F8 → « ⏺ Vidéo ») : tracez la zone à filmer (ou « Écran entier »), sur
  n'importe quel écran. L'enregistrement démarre après 3 s ; une barre en haut d'Ardoise affiche le
  chrono, le niveau du micro, Pause, Arrêter et Annuler. **F9 arrête l'enregistrement même depuis une
  autre application** (Creo, PDF…).
  La vidéo (MP4 H.264, avec votre voix si « Micro » est coché) est enregistrée dans
  **Vidéos\Ardoise** et posée sur l'ardoise : double-clic pour la lire, « Dans l'explorateur » pour
  l'envoyer à un client. Utilise Media Foundation, intégré à Windows 10/11 (éditions « N » : installer
  le Media Feature Pack).
- Astuce : filmez l'ardoise en utilisant le laser pour expliquer un schéma.

## Nouveautés v1.3

- **Copier du texte** : Ctrl+C / Ctrl+X dans une note, un texte ou une cellule en cours d'édition copie
  bien le texte sélectionné (avant, rien n'arrivait dans le presse-papiers).
- **Capture sur plusieurs écrans** : la capture (📷 / F8) photographie tous les écrans. En haut, choisissez
  « Écran 1 », « Écran 2 »… ou « Tous » (touche Tab pour passer de l'un à l'autre). Au départ, c'est
  l'écran où se trouve la souris.
- **Extraire le texte (OCR)** : dans la barre de capture, choisissez « 🔤 Texte » puis tracez la zone :
  le texte reconnu est inséré sur l'ardoise et copié dans le presse-papiers. Sur une image déjà posée :
  bouton « 🔤 Extraire le texte » (panneau de droite ou clic droit). Utilise la reconnaissance de texte
  intégrée à Windows 10/11, avec les langues installées dans Windows (rien à télécharger).

## Nouveautés v1.2

- **📷 Capture d'écran** (barre de gauche, ou **F8**, ou menu Insérer) : Ardoise se réduit, photographie
  l'écran, puis vous tracez la zone à garder à la souris. Dès que vous relâchez, la zone est insérée
  automatiquement sur l'ardoise comme une image (annulable avec Ctrl+Z).
  « Écran entier » prend tout l'écran ; Échap annule. Avec plusieurs écrans, c'est l'écran où se trouve
  la fenêtre d'Ardoise qui est capturé.

## Nouveautés v1.1
- **Écran d'accueil** (comme PowerPoint) au lancement : *Nouvelle ardoise*, *Ouvrir…*, *Reprendre la session* (les onglets laissés ouverts) et la liste des **récents** avec recherche. Bouton 🏠 en haut à gauche pour y revenir.
- **Onglets** : chaque ardoise s'ouvre dans son onglet. Ctrl+T / Ctrl+N nouvel onglet, Ctrl+W fermer, Ctrl+Tab / Ctrl+Maj+Tab pour passer de l'un à l'autre, clic molette sur un onglet pour le fermer. Le point bleu signale des modifications non enregistrées. Copier-coller entre onglets (images comprises).
- **Une seule fenêtre** : double-cliquer sur un `.ardoise` alors qu'Ardoise est déjà ouverte l'ajoute en onglet dans la fenêtre existante.
- **Calques** (comme Photoshop) : après une sélection (cadre de sélection ou clic), la section « Calques de la sélection » du panneau de droite liste les éléments du premier plan à l'arrière-plan. F7 ouvre le panneau **Calques** de toute l'ardoise.
  - 👁 œil : masquer / afficher un élément (un élément masqué n'est ni affiché, ni cliquable, ni imprimé).
  - 🔒 cadenas : verrouiller.
  - glisser une ligne : changer l'ordre d'empilement ; ⏶ ⏷ monter / descendre d'un niveau (Ctrl+PgPréc / Ctrl+PgSuiv), ⏫ ⏬ premier plan / arrière-plan.
  - double-clic sur le nom : renommer le calque.
  - Ctrl+H masque la sélection, Ctrl+Maj+H réaffiche tout.
- Correction : la sélection au cadre ne se bloque plus en touchant un élément.

## Fichiers
- Ctrl+S enregistre un fichier `.ardoise` (zip : JSON + images intégrées). Les fichiers/PDF sont des **liens** vers leur emplacement : s'ils sont déplacés, la carte indique « Fichier introuvable ».
- Les onglets ouverts sont sauvegardés automatiquement (toutes les 15 s, en changeant d'onglet et à la fermeture) dans `%APPDATA%\Ardoise\onglets\`. Au lancement, « Reprendre la session » les rouvre.
- Si on ne reprend pas la session, les ardoises **non enregistrées** ne sont pas perdues : elles passent dans `%APPDATA%\Ardoise\recuperation\` et apparaissent sur l'écran d'accueil (« Ardoises récupérées »).
- Ctrl+E exporte tout le contenu en PNG.

## Recompiler
Rust stable ≥ 1.89 : `cargo build --release` (sous Windows, cible MSVC ou GNU). L'exécutable est dans `target\release\ardoise.exe`.
Le rendu des PDF utilise l'API native `Windows.Data.Pdf` ; les miniatures viennent du shell Windows.

## Version Android (tablette)
La même base de code produit un `.apk` (Android 8 ou plus récent, processeurs ARM 64 bits).
- Compiler : `cargo install cargo-apk`, installer le SDK et le NDK Android (variables `ANDROID_HOME` et `ANDROID_NDK_ROOT`), puis `cargo apk build --release --lib`. L'apk est dans `target/release/apk/Ardoise.apk`.
- Les ardoises sont enregistrées dans `Documents/Ardoise` (ou, si ce dossier n'est pas accessible, dans le dossier privé de l'appli) et apparaissent dans les récentes de l'écran d'accueil.
- La copie de travail est enregistrée dès que l'appli passe en arrière-plan.
- Presse-papiers : texte seulement (pas d'images ni de fichiers).
- Pas encore disponibles sur Android : sélecteur de fichiers, aperçus PDF, capture d'écran, OCR, impression, enregistrement vidéo.

## Builds automatiques
GitHub Actions (`.github/workflows/build.yml`) compile à chaque push l'`ardoise.exe` (Windows) et l'`Ardoise.apk` (Android) ; on les télécharge dans l'onglet *Actions*, rubrique *Artifacts*.
Pour signer l'apk avec votre propre clé, ajoutez les secrets `ANDROID_KEYSTORE` (keystore en base64) et `ANDROID_KEYSTORE_PASSWORD` ; sinon il est signé avec une clé de test, installable en autorisant les « sources inconnues ».
