//! The recipe's settings, in the editor's place for the code (editor.js's
//! `showSettings`): the name, which has its own button because a rename is
//! not a save, then the description and the tags, saved together by the
//! footer's "Save" on the definition as DSS returns it.

use crate::i18n::tr;
use eframe::egui::{self, Rect, Stroke};

use super::form::{self, LINE};
use super::theme::Palette;
use crate::ui::recipes::RecipeResponse;

pub struct Settings {
    pub name: String,
    pub desc: String,
    pub tags: String,
    /// The description and tags DSS holds.
    held: (String, Vec<String>),
    pub editable: bool,
    /// The description's height, as its grip leaves it.
    desc_h: f32,
}

impl Settings {
    pub fn new(r: &RecipeResponse) -> Settings {
        Settings { name: r.name.clone(), desc: r.short_desc.clone(), tags: r.tags.join(", "), held: (r.short_desc.clone(), r.tags.clone()), editable: r.settings_editable, desc_h: 46.0 }
    }

    /// `readTags`: comma separated, blanks dropped.
    pub fn tags(&self) -> Vec<String> {
        form::split_tags(&self.tags)
    }

    /// `settingsChanged`.
    pub fn changed(&self) -> bool {
        self.desc.trim() != self.held.0 || self.tags() != self.held.1
    }

    /// What DSS holds after a save.
    pub fn saved(&mut self, r: &RecipeResponse) {
        self.held = (r.short_desc.clone(), r.tags.clone());
    }

    /// `rsRename.disabled`, the other way round.
    pub fn can_rename(&self, current: &str) -> bool {
        let n = self.name.trim();
        self.editable && !n.is_empty() && n != current
    }

    /// Draws the view over `area`; answers the name to rename to when
    /// "Rename" or Enter in the name asks for it.
    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, area: Rect, current: &str) -> Option<String> {
        let painter = ui.painter_at(area);
        // `.editor-settings.ds-body`: over the code, 4 px then 14 in.
        painter.rect_filled(area, 0.0, p.bg_panel);
        let x = area.left() + 14.0;
        let w = area.width() - 28.0;
        let mut y = area.top() + 4.0;
        let mut asked = None;

        // `Identity`: the name and its button, and what a rename does.
        y += 13.0;
        form::legend(&painter, p, x, y, tr("Identity", "Identité"), "");
        y += LINE + 9.0;
        form::label(&painter, p, x, y, tr("Name", "Nom"));
        y += LINE + 5.0;
        let (bottom, rename) = form::name_row(ui, &painter, p, x, y, w, &mut self.name, self.editable, "rs-name");
        if rename && self.can_rename(current) {
            asked = Some(self.name.trim().to_string());
        }
        y = bottom + 5.0 + 6.0;
        y += form::hint(&painter, p, x, y, w, tr("The code and the history follow the new name; code not yet saved is saved first.", "Le code et l'historique suivent le nouveau nom ; un code pas encore enregistré l'est d'abord."), false) + 13.0;
        painter.hline(x..=x + w, y, Stroke::new(1.0, p.border));
        y += 1.0;

        // `Description`: two lines of it, then the tags and their chips.
        y += 13.0;
        form::legend(&painter, p, x, y, "Description", "");
        y += LINE + 9.0;
        form::describe(ui, &painter, p, x, y, w, &mut self.desc, &mut self.desc_h, &mut self.tags, self.editable, tr("What is this script for?", "À quoi sert ce script ?"), "rs");
        asked
    }
}
