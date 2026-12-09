//! The list of every shortcut, as shortcuts.js and app.css's `.shortcuts`
//! have it: a modal over the window, opened by the dock's « ? », the palette
//! and Ctrl+Shift+?. Static on purpose: a shortcut is a fact about the key
//! handlers, not about the instance.

use eframe::egui::{self, Align2, Rect, Sense, Stroke, pos2, vec2};

use super::kit;
use super::motion::{self, Look};
use super::theme::{Palette, sans};
use crate::i18n::tr;

/// `GROUPS`: a chord is written with "+", a choice between two with " / ";
/// the keys in English, `key` names them in French, and every text comes in
/// English and in French.
const GROUPS: &[([&str; 2], &[(&str, [&str; 2])])] = &[
    (["Everywhere", "Partout"], &[
        ("Ctrl+K", ["Palette: search everything, any command", "Palette : tout chercher, toute commande"]),
        ("/", ["The same, one-handed", "La même, d'une main"]),
        ("Ctrl+Shift+?", ["This list", "Cette liste"]),
        ("Ctrl+,", ["Settings", "Réglages"]),
        ("T", ["Light / dark theme", "Thème clair / sombre"]),
        ("Esc", ["Close the last panel opened, one per press, down to the home page", "Fermer le dernier panneau ouvert, un par appui, jusqu'à l'accueil"]),
        ("Alt+U / Alt+L", ["In any field one writes in: the selection in uppercase / lowercase (also Ctrl+Shift+U / L, except on Linux)", "Dans tout champ où l'on écrit : la sélection en majuscules / minuscules (aussi Ctrl+Maj+U / L, hors Linux)"]),
        ("Alt+← / Alt+→", ["Go back / forward to the previous / next place: a project, an object (also the mouse buttons)", "Revenir à la place précédente / suivante : un projet, un objet (aussi les boutons de la souris)"]),
    ]),
    (["The home page", "L'accueil"], &[
        ("↑ / ↓", ["Go through the projects", "Parcourir les projets"]),
        ("Enter", ["Open the chosen project", "Ouvrir le projet choisi"]),
        ("Esc", ["Clear the search", "Vider la recherche"]),
    ]),
    (["The flow", "Le flow"], &[
        ("F", ["Fit to screen", "Ajuster à l'écran"]),
        ("C", ["Center on the selected object", "Centrer sur l'objet sélectionné"]),
        ("← / →", ["Select the step upstream / downstream; on a zone, the zone that feeds it / that it feeds", "Sélectionner l'étape en amont / en aval ; sur une zone, la zone qui l'alimente / qu'elle alimente"]),
        ("↑ / ↓", ["Select the object, or the zone, above / below", "Sélectionner l'objet, ou la zone, au-dessus / au-dessous"]),
        ("R", ["Reload from DSS", "Recharger depuis DSS"]),
        ("L", ["Frame the object's lineage", "Cadrer le lineage de l'objet"]),
        ("I", ["Isolate the lineage, or leave it", "Isoler le lineage, ou en sortir"]),
        ("Shift+L", ["Column lineage of the selected dataset — of a script: the one it writes —, or close it", "Lineage des colonnes du dataset sélectionné — d'un script : celui qu'il écrit —, ou le refermer"]),
        ("H", ["Recent changes", "Changements récents"]),
        ("A", ["Project scenarios", "Scénarios du projet"]),
        ("V", ["Project variables", "Variables du projet"]),
        ("Q", ["SQL console: write a query and send it to Snowflake", "Console SQL : écrire une requête et l'envoyer à Snowflake"]),
    ]),
    (["With the mouse, on the flow", "À la souris, sur le flow"], &[
        ("Wheel", ["Zoom around the pointer", "Zoomer autour du pointeur"]),
        ("Shift+click", ["Add or remove an object, or a zone, from the selection", "Ajouter ou enlever un objet, ou une zone, de la sélection"]),
        ("Shift+drag", ["Select everything the frame touches", "Sélectionner tout ce que le cadre touche"]),
        ("Double-click", ["Center on the object, open the zone on the map, fit if it is the background; on a band's name, rename it", "Centrer sur l'objet, ouvrir la zone sur la carte, ajuster si c'est le fond ; sur le nom d'une bande, le renommer"]),
        ("Right click", ["The menu of the object or of the zone", "Le menu de l'objet ou de la zone"]),
    ]),
    (["The column lineage", "Le lineage des colonnes"], &[
        ("F", ["Fit the tables to the screen", "Ajuster les tables à l'écran"]),
        ("Shift+L / Esc", ["Back to the flow", "Revenir au flow"]),
    ]),
    (["The selected object", "L'objet sélectionné"], &[
        ("E", ["Edit the script's code", "Éditer le code du script"]),
        ("Shift+E", ["Open the script beside the editor, read-only, to compare it or copy a piece of it; it stays there when the editor changes script", "Ouvrir le script à côté de l'éditeur, en lecture seule, pour le comparer ou en copier un bout ; il y reste quand l'éditeur change de script"]),
        ("F2", ["Rename the script or the dataset (also a click on its name at the top of the panel)", "Renommer le script ou le dataset (aussi un clic sur son nom en haut du panneau)"]),
        ("S", ["Settings of the script or the dataset, or storage of the selection", "Réglages du script ou du dataset, ou stockage de la sélection"]),
        ("D", ["First rows of the dataset", "Premières lignes du dataset"]),
        ("Shift+Q", ["Query the dataset's Snowflake table in the SQL console", "Interroger la table Snowflake du dataset dans la console SQL"]),
        ("N / Shift+N", ["New script / new dataset", "Nouveau script / nouveau dataset"]),
        ("B", ["Build this object", "Construire cet objet"]),
        ("Shift+B", ["Build what is missing upstream", "Construire ce qui manque en amont"]),
        ("Alt+B", ["Rebuild all upstream (to confirm)", "Tout reconstruire en amont (à confirmer)"]),
        ("Del / Backspace", ["Delete the object or the selection (to confirm)", "Supprimer l'objet ou la sélection (à confirmer)"]),
    ]),
    (["A dataset's rows", "Les lignes d'un dataset"], &[
        ("Click", ["On a row's number: see it as a card", "Sur le numéro d'une ligne : la voir en fiche"]),
        ("↑ / ↓", ["Previous / next row in the card (also K / J)", "Ligne précédente / suivante dans la fiche (aussi K / J)"]),
        ("Esc", ["Close the card, the filter or the comparison, then the panel", "Fermer la fiche, le filtre ou la comparaison, puis le panneau"]),
    ]),
    (["Code fields", "Les champs de code"], &[
        ("Tab / Shift+Tab", ["Indent / unindent the lines touched", "Indenter / désindenter les lignes touchées"]),
        ("Enter", ["Keep the indentation; after a parenthesis, open a block; before the closing one, bring it back to its opening one's level", "Garder l'indentation ; après une parenthèse, ouvrir un bloc ; devant la fermante, la ramener au niveau de son ouvrante"]),
        ("Ctrl+← / →", ["Previous / next word (a.col_name: three stops); with Shift, extend the selection", "Mot précédent / suivant (a.col_name : trois arrêts) ; avec Maj, étendre la sélection"]),
        ("Ctrl+Backspace / Del", ["Delete to the start / end of the word", "Effacer jusqu'au début / à la fin du mot"]),
        ("( [ { ' \"", ["Close the pair, or wrap the selection", "Fermer la paire, ou entourer la sélection"]),
        ("Backspace", ["Between an empty pair, delete both", "Entre une paire vide, effacer les deux"]),
        ("Ctrl+Z", ["Undo, a pair of parentheses at once", "Annuler, une paire de parenthèses d'un coup"]),
        ("Ctrl+Shift+Z / Ctrl+Y", ["Redo", "Rétablir"]),
        ("Ctrl+F / Ctrl+H", ["Find / replace (script editor, console); the script read beside is searched, without replacing", "Rechercher / remplacer (éditeur de script, console) ; le script lu à côté se cherche, sans remplacer"]),
        ("Enter / Shift+Enter", ["In the search: next / previous result (also F3 / Shift+F3)", "Dans la recherche : résultat suivant / précédent (aussi F3 / Maj+F3)"]),
        ("Alt+C / W / R", ["In the search: case, whole word, regular expression", "Dans la recherche : casse, mot entier, expression régulière"]),
        ("Ctrl+Alt+Enter", ["In the search: replace all", "Dans la recherche : tout remplacer"]),
    ]),
    (["Several carets", "Plusieurs curseurs"], &[
        ("Alt+click", ["Add a caret, or remove the clicked one (script editor, console)", "Ajouter un curseur, ou retirer celui du clic (éditeur de script, console)"]),
        ("Alt+Shift+↑ / ↓", ["Add a caret on the line above / below (also Ctrl+Alt+↑ / ↓, except on GNOME)", "Ajouter un curseur sur la ligne au-dessus / au-dessous (aussi Ctrl+Alt+↑ / ↓, hors GNOME)"]),
        ("Alt+Shift+drag", ["Draw a column of carets", "Tracer une colonne de curseurs"]),
        ("Ctrl+D", ["Select the word, then each of its next occurrences", "Sélectionner le mot, puis chacune de ses occurrences suivantes"]),
        ("Alt+Enter", ["In the search: a caret on each result", "Dans la recherche : un curseur sur chaque résultat"]),
        ("Esc", ["Back to a single caret; typing, deleting, pasting and moving apply to all, one Ctrl+Z undoes them at once", "Revenir à un seul curseur ; saisie, effacement, collage et déplacements valent pour tous, un Ctrl+Z les annule d'un coup"]),
    ]),
    (["The script editor", "L'éditeur de script"], &[
        ("Ctrl+S", ["Save (the editor does not do it on its own)", "Enregistrer (l'éditeur ne le fait pas tout seul)"]),
        ("Ctrl+Enter", ["Run the query", "Exécuter la requête"]),
        ("Ctrl+Shift+F", ["Format the SQL", "Formater le SQL"]),
        ("Ctrl+Space", ["Offer a completion", "Proposer une complétion"]),
        ("↑ / ↓", ["Go through the suggestions", "Parcourir les propositions"]),
        ("Enter / Tab", ["Take the suggestion", "Prendre la proposition"]),
        ("Esc", ["Close the completion, the linter's card, then the editor", "Fermer la complétion, la carte du linter, puis l'éditeur"]),
    ]),
    (["The SQL console", "La console SQL"], &[
        ("Ctrl+Enter", ["Run — the selection alone if there is one", "Exécuter — la sélection seule s'il y en a une"]),
        ("Ctrl+Shift+F", ["Format the SQL", "Formater le SQL"]),
        ("Ctrl+Space", ["Offer a completion: the project's tables on the connection", "Proposer une complétion : les tables du projet sur la connexion"]),
        ("Esc", ["Close the completion, the history, the result, then the console", "Fermer la complétion, l'historique, le résultat, puis la console"]),
        ("Ctrl+J", ["Open or close the console, from anywhere", "Ouvrir ou fermer la console, de n'importe où"]),
    ]),
    (["Scenarios and variables", "Scénarios et variables"], &[
        ("Ctrl+S", ["Save a step's code, or the variables", "Enregistrer le code d'une étape, ou les variables"]),
        ("Tab", ["Indent", "Indenter"]),
    ]),
    (["The palette", "La palette"], &[
        ("> @ ! : # * $", ["Commands, datasets, scripts, columns, projects, scenarios, code", "Commandes, datasets, scripts, colonnes, projets, scénarios, code"]),
        ("Tab / Shift+Tab", ["Go to the next / previous kind of result", "Passer au type de résultat suivant / précédent"]),
        ("↑ / ↓", ["Go through the results", "Parcourir les résultats"]),
        ("Enter", ["Open the chosen result", "Ouvrir le résultat choisi"]),
        ("Shift+Enter", ["Light on the flow everything that answers", "Allumer sur le flow tout ce qui répond"]),
    ]),
    (["The work panels", "Les panneaux de travail"], &[
        ("Ctrl+Enter", ["Create from the composer, apply the storage, save the settings", "Créer depuis le composeur, appliquer le stockage, enregistrer les réglages"]),
        ("Enter", ["In a new zone's field: create it", "Dans le champ d'une nouvelle zone : la créer"]),
        ("Double-click", ["On a panel's edge: give it back its size", "Sur le bord d'un panneau : lui rendre sa taille"]),
    ]),
];

/// `KEYS`: "Ctrl" is the key a Mac does not have, ⌘ stands in for it there,
/// and Alt is the Option key.
pub(crate) fn key(k: &str) -> &str {
    match k {
        "Ctrl" if cfg!(target_os = "macos") => "⌘",
        "Alt" if cfg!(target_os = "macos") => "⌥",
        "Shift" | "Maj" if cfg!(target_os = "macos") => "⇧",
        "Backspace" | "Retour" if cfg!(target_os = "macos") => "⌫",
        "Shift" => tr("Shift", "Maj"),
        "Backspace" => tr("Backspace", "Retour"),
        "Enter" => tr("Enter", "Entrée"),
        "Esc" => tr("Esc", "Échap"),
        "Del" => tr("Del", "Suppr"),
        "Space" => tr("Space", "Espace"),
        "Wheel" => tr("Wheel", "Molette"),
        "Click" => tr("Click", "Clic"),
        "click" => tr("click", "clic"),
        "Double-click" => tr("Double-click", "Double-clic"),
        "Right click" => tr("Right click", "Clic droit"),
        "drag" => tr("drag", "glisser"),
        k => k,
    }
}

/// `cell`: the keys of a row, `None` between two chords (the `.sep`). A
/// lone "/" is the key itself; a run of single characters separated by
/// spaces is a set of keys, each its own.
fn cell(keys: &str) -> Vec<Option<&str>> {
    let mut out = vec![];
    for (i, chord) in keys.split(" / ").enumerate() {
        if i > 0 {
            out.push(None);
        }
        let set = chord.len() > 1 && chord.split(' ').all(|s| s.chars().count() == 1);
        if set {
            out.extend(chord.split(' ').map(Some));
        } else {
            out.extend(chord.split('+').map(|k| Some(key(k))));
        }
    }
    out
}

/// `--fs-sm` at the body's 1.45, and the `dt`'s 176 px.
const LINE: f32 = 13.0 * 1.45;
const DT: f32 = 176.0;

#[derive(Default)]
pub struct Shortcuts {
    pub open: bool,
    /// When it opened: the scrim fades in, the box rises.
    since: f64,
    scroll: f32,
}

impl Shortcuts {
    /// `toggleShortcuts`.
    pub fn toggle(&mut self, now: f64) {
        self.open = !self.open;
        self.since = now;
        self.scroll = 0.0;
    }

    /// Draws the list over `full`; answers a press of « Guided tour ».
    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, full: Rect) -> bool {
        if !self.open {
            return false;
        }
        let now = ui.input(|i| i.time);
        let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("shortcuts"));
        let mut painter = ui.ctx().layer_painter(layer);
        // `.palette`: the scrim fading in over --dur; `.palette-inner`'s
        // `rise` over --dur-morph, out of its blur.
        painter.rect_filled(full, 0.0, kit::scrim(p).gamma_multiply(kit::progress(ui, now, self.since, 0.0, kit::DUR, kit::ease)));
        let rise = kit::progress(ui, now, self.since, 0.0, kit::DUR_MORPH, kit::ease_morph);
        let pic = motion::painted(ui.ctx(), layer, Look { opacity: rise, blur: motion::into(rise), ..motion::STILL }, full);
        painter.multiply_opacity(pic.fade());

        // `.shortcuts-body`: `columns: 2 300px`, 28 apart, in 6 16 16.
        let w = 900f32.min(full.width() - 32.0);
        let inner_w = w - 2.0 - 32.0;
        let cols = if inner_w >= 2.0 * 300.0 + 28.0 { 2 } else { 1 };
        let col_w = (inner_w - 28.0 * (cols - 1) as f32) / cols as f32;
        let dd_font = sans(13.0, 400);
        let kbd_font = sans(12.0, 400);
        let tw = |t: &str, f: &egui::FontId| painter.layout_no_wrap(t.to_string(), f.clone(), p.text).size().x;
        let dd_job = |text: &str, color| {
            let mut job = egui::text::LayoutJob::single_section(kit::unbreakable(text), egui::TextFormat { font_id: dd_font.clone(), color, line_height: Some(LINE), extra_letter_spacing: kit::TRACK, ..Default::default() });
            job.wrap.max_width = col_w - DT - 12.0;
            job
        };
        // Each key's box, laid in the `dt`: 18 high, 3 apart, wrapping at 176.
        let lay_keys = |keys: &'static str| {
            let mut at = vec![];
            let (mut x, mut y) = (0.0f32, 0.0f32);
            for k in cell(keys) {
                let kw = match k {
                    Some(k) => (5.0 + tw(k, &kbd_font) + 5.0 + 2.0).max(18.0),
                    None => 2.0 + tw("/", &kbd_font) + 2.0,
                };
                if x > 0.0 && x + kw > DT {
                    x = 0.0;
                    y += 18.0 + 3.0;
                }
                at.push((k, x, y, kw));
                x += kw + 3.0;
            }
            (at, y + 18.0)
        };
        // A group's height: 12 above, its title and 6 under it, its rows
        // 4 above and below.
        let rows: Vec<Vec<_>> = GROUPS
            .iter()
            .map(|(_, rows)| {
                rows.iter()
                    .map(|(keys, what)| {
                        let (at, kh) = lay_keys(keys);
                        let g = painter.layout_job(dd_job(tr(what[0], what[1]), p.text_dim));
                        // `align-items: baseline`: the key's text sits a hair lower.
                        // Lines of 18.85: the galley's own height is rounded to pixels.
                        let h = (g.rows.len() as f32 * LINE).max(0.8 + kh);
                        (at, g, h)
                    })
                    .collect()
            })
            .collect();
        let group_h: Vec<f32> = rows.iter().map(|r| 12.0 + 12.0 * 1.45 + 6.0 + r.iter().map(|x| x.2 + 8.0).sum::<f32>()).collect();
        // `column-fill: balance`: groups in order, cut where the taller
        // column is the shortest.
        let total: f32 = group_h.iter().sum();
        let split = if cols == 1 {
            GROUPS.len()
        } else {
            (0..=GROUPS.len())
                .min_by(|&a, &b| {
                    let h = |k: usize| group_h[..k].iter().sum::<f32>().max(total - group_h[..k].iter().sum::<f32>());
                    h(a).total_cmp(&h(b))
                })
                .unwrap()
        };
        let body_h = group_h[..split].iter().sum::<f32>().max(group_h[split..].iter().sum());
        let head_h = 9.0 + 23.0 + 9.0 + 1.0;
        let h = (1.0 + head_h + 6.0 + body_h + 16.0 + 1.0).min(full.height() * 0.76);
        let top = full.top() + full.height() * 0.14 - 10.0 * (1.0 - rise);
        let inner = Rect::from_min_size(pos2(full.center().x - w / 2.0, top), vec2(w, h));

        // Modal: the scrim closes it, the box keeps its clicks.
        let bg = ui.interact(full, ui.scope_id().with("shortcuts-scrim"), Sense::click());
        if bg.clicked() && !inner.contains(bg.interact_pointer_pos().unwrap_or_default()) {
            self.open = false;
        }
        let _ = ui.interact(inner, ui.scope_id().with("shortcuts-box"), Sense::click());
        kit::lift_lg(&painter, p, inner);
        painter.rect(inner, kit::RADIUS_LG, p.bg_elevated, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);

        // `.shortcuts-head`: the title, and « Guided tour » in the corner.
        let head = Rect::from_min_size(inner.min + vec2(1.0, 1.0), vec2(w - 2.0, head_h - 1.0));
        painter.hline(inner.x_range(), head.bottom() + 0.5, Stroke::new(1.0, p.border));
        painter.text(pos2(head.left() + 16.0, head.center().y), Align2::LEFT_CENTER, tr("Keyboard shortcuts", "Raccourcis clavier"), sans(13.0, 500), p.text);
        let mut child = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(inner));
        child.multiply_opacity(rise);
        let tour_label = tr("Guided tour", "Visite guidée");
        let bw = kit::tiny_width(&painter, p, tour_label);
        let br = Rect::from_min_size(pos2(head.right() - 12.0 - bw, head.top() + 9.0), vec2(bw, 23.0));
        painter.rect_stroke(br, kit::RADIUS_SM, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
        let tour = kit::tiny(&mut child, &painter, p, br, ui.scope_id().with("shortcuts-tour"), tour_label, false);

        // The body scrolls on its own under the head.
        let body = Rect::from_min_max(pos2(inner.left() + 1.0, head.bottom() + 1.0), pos2(inner.right() - 1.0, inner.bottom() - 1.0));
        let room = (6.0 + body_h + 16.0 - body.height()).max(0.0);
        if child.rect_contains_pointer(body) {
            self.scroll = (self.scroll - ui.input(|i| i.smooth_scroll_delta.y)).clamp(0.0, room);
        }
        if self.scroll > room {
            self.scroll = room;
        }
        let bp = painter.with_clip_rect(body);
        let mut y = body.top() + 6.0 - self.scroll;
        let mut x = body.left() + 16.0;
        let top_y = y;
        for (g, ((title, _), rows)) in GROUPS.iter().zip(rows).enumerate() {
            if g == split {
                x += col_w + 28.0;
                y = top_y;
            }
            // `h3`: 12 px, upper case, 0.04 em apart, faint.
            y += 12.0;
            let job = egui::text::LayoutJob::single_section(tr(title[0], title[1]).to_uppercase(), egui::TextFormat { font_id: sans(12.0, 500), color: p.text_faint, extra_letter_spacing: 0.04 * 12.0, ..Default::default() });
            let tg = bp.layout_job(job);
            bp.galley(pos2(x, y + (12.0 * 1.45 - tg.size().y) / 2.0), tg, p.text_faint);
            y += 12.0 * 1.45 + 6.0;
            for (keys, g, h) in rows {
                y += 4.0;
                for (k, kx, ky, kw) in keys {
                    let r = Rect::from_min_size(pos2(x + kx, y + 0.8 + ky), vec2(kw, 18.0));
                    match k {
                        // `kbd`: bordered, on --bg-panel, 3 px round.
                        Some(k) => {
                            bp.rect(r, 3.0, p.bg_panel, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                            bp.text(r.center(), Align2::CENTER_CENTER, k, kbd_font.clone(), p.text_dim);
                        }
                        None => {
                            bp.text(r.center(), Align2::CENTER_CENTER, "/", kbd_font.clone(), p.text_faint);
                        }
                    }
                }
                bp.galley(pos2(x + DT + 12.0, y), g, p.text_dim);
                y += h + 4.0;
            }
        }
        pic.end(ui.ctx());
        tour
    }
}
