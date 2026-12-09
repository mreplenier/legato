// The list of every shortcut, as a panel of its own.
//
// The palette teaches the shortcuts of what is selected, one command at a
// time; this is the other half — all of them at once, including the ones no
// command carries because they only exist inside a text area. It is static on
// purpose: a shortcut is a fact about the keyboard handlers, not about the
// instance, so there is nothing to ask the server.

import { tr } from "./i18n.js";
import { escapeHTML } from "./api.js";

const $ = (id) => document.getElementById(id);

const el = { panel: $("shortcuts"), body: $("shortcuts-body") };

const MAC = /Mac|iPhone|iPad/.test(navigator.platform);

// "Ctrl" is the key a Mac does not have: ⌘ stands in for it there, and Alt is
// the Option key. The keys are written in English, and named here in French.
const NAMES = {
  Shift: tr("Shift", "Maj"), Backspace: tr("Backspace", "Retour"), Enter: tr("Enter", "Entrée"), Esc: tr("Esc", "Échap"),
  Del: tr("Del", "Suppr"), Space: tr("Space", "Espace"), Click: tr("Click", "Clic"), click: tr("click", "clic"),
  "Double-click": tr("Double-click", "Double-clic"), "Right click": tr("Right click", "Clic droit"), drag: tr("drag", "glisser"),
  Wheel: tr("Wheel", "Molette"),
};
const KEYS = MAC ? { ...NAMES, Ctrl: "⌘", Alt: "⌥", Shift: "⇧", Maj: "⇧", Backspace: "⌫", Retour: "⌫" } : NAMES;

// A chord is written with "+", and a choice between two with " / ".
const GROUPS = [
  { title: tr("Everywhere", "Partout"), rows: [
    ["Ctrl+K", tr("Palette: search everything, any command", "Palette : tout chercher, toute commande")],
    ["/", tr("The same, one-handed", "La même, d'une main")],
    ["Ctrl+Shift+?", tr("This list", "Cette liste")],
    ["Ctrl+,", tr("Settings", "Réglages")],
    ["T", tr("Light / dark theme", "Thème clair / sombre")],
    ["Esc", tr("Close the last panel opened, one per press, down to the home page", "Fermer le dernier panneau ouvert, un par appui, jusqu'à l'accueil")],
    ["Alt+U / Alt+L", tr("In any field one writes in: the selection in uppercase / lowercase (also Ctrl+Shift+U / L, except on Linux)", "Dans tout champ où l'on écrit : la sélection en majuscules / minuscules (aussi Ctrl+Maj+U / L, hors Linux)")],
    ["Alt+← / Alt+→", tr("Go back / forward to the previous / next place: a project, an object (also the mouse buttons)", "Revenir à la place précédente / suivante : un projet, un objet (aussi les boutons de la souris)")],
  ] },
  { title: tr("The home page", "L'accueil"), rows: [
    ["↑ / ↓", tr("Go through the projects", "Parcourir les projets")],
    ["Enter", tr("Open the chosen project", "Ouvrir le projet choisi")],
    ["Esc", tr("Clear the search", "Vider la recherche")],
  ] },
  { title: tr("The flow", "Le flow"), rows: [
    ["F", tr("Fit to screen", "Ajuster à l'écran")],
    ["C", tr("Center on the selected object", "Centrer sur l'objet sélectionné")],
    ["← / →", tr("Select the step upstream / downstream; on a zone, the zone that feeds it / that it feeds", "Sélectionner l'étape en amont / en aval ; sur une zone, la zone qui l'alimente / qu'elle alimente")],
    ["↑ / ↓", tr("Select the object, or the zone, above / below", "Sélectionner l'objet, ou la zone, au-dessus / au-dessous")],
    ["R", tr("Reload from DSS", "Recharger depuis DSS")],
    ["L", tr("Frame the object's lineage", "Cadrer le lineage de l'objet")],
    ["I", tr("Isolate the lineage, or leave it", "Isoler le lineage, ou en sortir")],
    ["Shift+L", tr("Column lineage of the selected dataset — of a script: the one it writes —, or close it", "Lineage des colonnes du dataset sélectionné — d'un script : celui qu'il écrit —, ou le refermer")],
    ["H", tr("Recent changes", "Changements récents")],
    ["A", tr("Project scenarios", "Scénarios du projet")],
    ["V", tr("Project variables", "Variables du projet")],
    ["Q", tr("SQL console: write a query and send it to Snowflake", "Console SQL : écrire une requête et l'envoyer à Snowflake")],
  ] },
  { title: tr("With the mouse, on the flow", "À la souris, sur le flow"), rows: [
    ["Wheel", tr("Zoom around the pointer", "Zoomer autour du pointeur")],
    ["Shift+click", tr("Add or remove an object, or a zone, from the selection", "Ajouter ou enlever un objet, ou une zone, de la sélection")],
    ["Shift+drag", tr("Select everything the frame touches", "Sélectionner tout ce que le cadre touche")],
    ["Double-click", tr("Center on the object, open the zone on the map, fit if it is the background; on a band's name, rename it", "Centrer sur l'objet, ouvrir la zone sur la carte, ajuster si c'est le fond ; sur le nom d'une bande, le renommer")],
    ["Right click", tr("The menu of the object or of the zone", "Le menu de l'objet ou de la zone")],
  ] },
  { title: tr("The column lineage", "Le lineage des colonnes"), rows: [
    ["F", tr("Fit the tables to the screen", "Ajuster les tables à l'écran")],
    ["Shift+L / Esc", tr("Back to the flow", "Revenir au flow")],
  ] },
  { title: tr("The selected object", "L'objet sélectionné"), rows: [
    ["E", tr("Edit the script's code", "Éditer le code du script")],
    ["Shift+E", tr("Open the script beside the editor, read-only, to compare it or copy a piece of it; it stays there when the editor changes script", "Ouvrir le script à côté de l'éditeur, en lecture seule, pour le comparer ou en copier un bout ; il y reste quand l'éditeur change de script")],
    ["F2", tr("Rename the script or the dataset (also a click on its name at the top of the panel)", "Renommer le script ou le dataset (aussi un clic sur son nom en haut du panneau)")],
    ["S", tr("Settings of the script or the dataset, or storage of the selection", "Réglages du script ou du dataset, ou stockage de la sélection")],
    ["D", tr("First rows of the dataset", "Premières lignes du dataset")],
    ["Shift+Q", tr("Query the dataset's Snowflake table in the SQL console", "Interroger la table Snowflake du dataset dans la console SQL")],
    ["N / Shift+N", tr("New script / new dataset", "Nouveau script / nouveau dataset")],
    ["B", tr("Build this object", "Construire cet objet")],
    ["Shift+B", tr("Build what is missing upstream", "Construire ce qui manque en amont")],
    ["Alt+B", tr("Rebuild all upstream (to confirm)", "Tout reconstruire en amont (à confirmer)")],
    ["Del / Backspace", tr("Delete the object or the selection (to confirm)", "Supprimer l'objet ou la sélection (à confirmer)")],
  ] },
  { title: tr("A dataset's rows", "Les lignes d'un dataset"), rows: [
    ["Click", tr("On a row's number: see it as a card", "Sur le numéro d'une ligne : la voir en fiche")],
    ["↑ / ↓", tr("Previous / next row in the card (also K / J)", "Ligne précédente / suivante dans la fiche (aussi K / J)")],
    ["Esc", tr("Close the card, the filter or the comparison, then the panel", "Fermer la fiche, le filtre ou la comparaison, puis le panneau")],
  ] },
  { title: tr("Code fields", "Les champs de code"), rows: [
    ["Tab / Shift+Tab", tr("Indent / unindent the lines touched", "Indenter / désindenter les lignes touchées")],
    ["Enter", tr("Keep the indentation; after a parenthesis, open a block; before the closing one, bring it back to its opening one's level", "Garder l'indentation ; après une parenthèse, ouvrir un bloc ; devant la fermante, la ramener au niveau de son ouvrante")],
    ["Ctrl+← / →", tr("Previous / next word (a.col_name: three stops); with Shift, extend the selection", "Mot précédent / suivant (a.col_name : trois arrêts) ; avec Maj, étendre la sélection")],
    ["Ctrl+Backspace / Del", tr("Delete to the start / end of the word", "Effacer jusqu'au début / à la fin du mot")],
    ["( [ { ' \"", tr("Close the pair, or wrap the selection", "Fermer la paire, ou entourer la sélection")],
    ["Backspace", tr("Between an empty pair, delete both", "Entre une paire vide, effacer les deux")],
    ["Ctrl+Z", tr("Undo, a pair of parentheses at once", "Annuler, une paire de parenthèses d'un coup")],
    ["Ctrl+Shift+Z / Ctrl+Y", tr("Redo", "Rétablir")],
    ["Ctrl+F / Ctrl+H", tr("Find / replace (script editor, console); the script read beside is searched, without replacing", "Rechercher / remplacer (éditeur de script, console) ; le script lu à côté se cherche, sans remplacer")],
    ["Enter / Shift+Enter", tr("In the search: next / previous result (also F3 / Shift+F3)", "Dans la recherche : résultat suivant / précédent (aussi F3 / Maj+F3)")],
    ["Alt+C / W / R", tr("In the search: case, whole word, regular expression", "Dans la recherche : casse, mot entier, expression régulière")],
    ["Ctrl+Alt+Enter", tr("In the search: replace all", "Dans la recherche : tout remplacer")],
  ] },
  { title: tr("Several carets", "Plusieurs curseurs"), rows: [
    ["Alt+click", tr("Add a caret, or remove the clicked one (script editor, console)", "Ajouter un curseur, ou retirer celui du clic (éditeur de script, console)")],
    ["Alt+Shift+↑ / ↓", tr("Add a caret on the line above / below (also Ctrl+Alt+↑ / ↓, except on GNOME)", "Ajouter un curseur sur la ligne au-dessus / au-dessous (aussi Ctrl+Alt+↑ / ↓, hors GNOME)")],
    ["Alt+Shift+drag", tr("Draw a column of carets", "Tracer une colonne de curseurs")],
    ["Ctrl+D", tr("Select the word, then each of its next occurrences", "Sélectionner le mot, puis chacune de ses occurrences suivantes")],
    ["Alt+Enter", tr("In the search: a caret on each result", "Dans la recherche : un curseur sur chaque résultat")],
    ["Esc", tr("Back to a single caret; typing, deleting, pasting and moving apply to all, one Ctrl+Z undoes them at once", "Revenir à un seul curseur ; saisie, effacement, collage et déplacements valent pour tous, un Ctrl+Z les annule d'un coup")],
  ] },
  { title: tr("The script editor", "L'éditeur de script"), rows: [
    ["Ctrl+S", tr("Save (the editor does not do it on its own)", "Enregistrer (l'éditeur ne le fait pas tout seul)")],
    ["Ctrl+Enter", tr("Run the query", "Exécuter la requête")],
    ["Ctrl+Shift+F", tr("Format the SQL", "Formater le SQL")],
    ["Ctrl+Space", tr("Offer a completion", "Proposer une complétion")],
    ["↑ / ↓", tr("Go through the suggestions", "Parcourir les propositions")],
    ["Enter / Tab", tr("Take the suggestion", "Prendre la proposition")],
    ["Esc", tr("Close the completion, the linter's card, then the editor", "Fermer la complétion, la carte du linter, puis l'éditeur")],
  ] },
  { title: tr("The SQL console", "La console SQL"), rows: [
    ["Ctrl+Enter", tr("Run — the selection alone if there is one", "Exécuter — la sélection seule s'il y en a une")],
    ["Ctrl+Shift+F", tr("Format the SQL", "Formater le SQL")],
    ["Ctrl+Space", tr("Offer a completion: the project's tables on the connection", "Proposer une complétion : les tables du projet sur la connexion")],
    ["Esc", tr("Close the completion, the history, the result, then the console", "Fermer la complétion, l'historique, le résultat, puis la console")],
    ["Ctrl+J", tr("Open or close the console, from anywhere", "Ouvrir ou fermer la console, de n'importe où")],
  ] },
  { title: tr("Scenarios and variables", "Scénarios et variables"), rows: [
    ["Ctrl+S", tr("Save a step's code, or the variables", "Enregistrer le code d'une étape, ou les variables")],
    ["Tab", "Indenter"],
  ] },
  { title: tr("The palette", "La palette"), rows: [
    ["> @ ! : # * $", tr("Commands, datasets, scripts, columns, projects, scenarios, code", "Commandes, datasets, scripts, colonnes, projets, scénarios, code")],
    ["Tab / Shift+Tab", tr("Go to the next / previous kind of result", "Passer au type de résultat suivant / précédent")],
    ["↑ / ↓", tr("Go through the results", "Parcourir les résultats")],
    ["Enter", tr("Open the chosen result", "Ouvrir le résultat choisi")],
    ["Shift+Enter", tr("Light on the flow everything that answers", "Allumer sur le flow tout ce qui répond")],
  ] },
  { title: tr("The work panels", "Les panneaux de travail"), rows: [
    ["Ctrl+Enter", tr("Create from the composer, apply the storage, save the settings", "Créer depuis le composeur, appliquer le stockage, enregistrer les réglages")],
    ["Enter", tr("In a new zone's field: create it", "Dans le champ d'une nouvelle zone : la créer")],
    ["Double-click", tr("On a panel's edge: give it back its size", "Sur le bord d'un panneau : lui rendre sa taille")],
  ] },
];

export const kbd = (chord) => chord.split("+").map((k) => `<kbd>${escapeHTML(KEYS[k] || k)}</kbd>`).join("");

// A cell may offer two chords; a lone "/" is the key itself, not a choice. A
// run of single characters separated by spaces is a set of keys, each its own.
const cell = (keys) => keys.split(" / ").map((c) => (/^\S( \S)+$/.test(c)
  ? c.split(" ").map((s) => `<kbd>${escapeHTML(s)}</kbd>`).join("")
  : kbd(c))).join('<span class="sep">/</span>');

function render() {
  el.body.innerHTML = GROUPS.map((g) => `
    <section class="shortcuts-group">
      <h3>${escapeHTML(g.title)}</h3>
      <dl>${g.rows.map(([k, what]) =>
        `<div><dt>${cell(k)}</dt><dd>${escapeHTML(what)}</dd></div>`).join("")}</dl>
    </section>`).join("");
}

export function isShortcutsOpen() {
  return !el.panel.hidden;
}

export function openShortcuts() {
  render();
  el.panel.hidden = false;
  el.panel.focus();
}

export function closeShortcuts() {
  el.panel.hidden = true;
}

export function toggleShortcuts() {
  if (isShortcutsOpen()) closeShortcuts();
  else openShortcuts();
}

// Modal, like the palette: the scrim closes it, and so does Escape — in the
// capture phase, because the global handler would otherwise unwind a layer of
// the flow behind a list the person is only reading.
el.panel.addEventListener("click", (e) => {
  if (e.target === el.panel) closeShortcuts();
});
window.addEventListener("keydown", (e) => {
  if (!isShortcutsOpen() || e.key !== "Escape") return;
  e.preventDefault();
  e.stopImmediatePropagation();
  closeShortcuts();
}, true);
