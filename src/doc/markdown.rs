use crate::i18n::tr;
use std::collections::BTreeMap;
use std::fmt::Write;

use super::{Block, Document, Inline, Section, read_date, meter_text};

impl Document {
    /// The document as a README.md with its pictures in img/ — the shape a Git
    /// forge shows as a project's page without being asked, and that a wiki
    /// takes as it is. Keyed by path relative to the folder.
    ///
    /// The pictures are files rather than inline: forges strip an <svg> written
    /// into Markdown, and keep an image they can link to.
    pub fn markdown(&self) -> BTreeMap<String, Vec<u8>> {
        let mut files = BTreeMap::new();
        let mut b = String::new();
        let _ = write!(b, "# {}\n\n", md_text(&self.title));
        if !self.description.is_empty() {
            let _ = write!(b, "{}\n\n", md_text(&self.description));
        } else {
            b.push_str("*Le projet n'a pas de description dans DSS.*\n\n");
        }
        let _ = write!(b, "- **{}**{} {}\n- **Instance**{} {}\n", tr("Project", "Projet"), colon(), md_code(&self.key), colon(), md_text(&self.instance));
        if !self.owner.is_empty() {
            let _ = writeln!(b, "- **{}**{} {}", tr("Owner", "Propriétaire"), colon(), md_text(&self.owner));
        }
        if !self.tags.is_empty() {
            let _ = writeln!(b, "- **Tags** : {}", md_text(&self.tags.join(", ")));
        }
        let _ = write!(b, "- **{}**{} {}\n\n", tr("Read on", "Lu le"), colon(), md_text(&read_date(self.read_at)));
        for n in &self.notes {
            let _ = write!(b, "> **{}**{} {}\n\n", tr("Note", "À noter"), colon(), md_text(n));
        }
        if !self.stats.is_empty() {
            b.push('|');
            for st in &self.stats {
                let _ = write!(b, " {} |", md_cell(&md_text(&st.label)));
            }
            b.push_str("\n|");
            for _ in &self.stats {
                b.push_str(" ---: |");
            }
            b.push_str("\n|");
            for st in &self.stats {
                let mut v = format!("**{}**", md_text(&st.value));
                if !st.sub.is_empty() {
                    let _ = write!(v, " ({})", md_text(&st.sub));
                }
                let _ = write!(b, " {v} |");
            }
            b.push_str("\n\n");
        }
        b.push_str("## Sommaire\n\n");
        for s in &self.sections {
            let _ = writeln!(b, "- [{}](#{})", md_text(&s.title), s.id);
            if s.id == "zones" {
                for sub in &s.sections {
                    let _ = writeln!(b, "  - [{}](#{})", md_text(&sub.title), sub.id);
                }
            }
        }
        b.push('\n');
        for s in &self.sections {
            write_section(&mut b, s, 2, &mut files);
        }
        let (instance, date) = (md_text(&self.instance), md_text(&read_date(self.read_at)));
        let _ = writeln!(b, "---\n\n*{}*", tr(format!("Written by legato from {instance}, on {date}."), format!("Écrit par legato à partir de {instance}, le {date}.")));
        files.insert("README.md".into(), b.into_bytes());
        files
    }
}

fn write_section(b: &mut String, s: &Section, level: usize, files: &mut BTreeMap<String, Vec<u8>>) {
    // An explicit anchor: the one a forge derives from a heading changes with
    // its accents and its punctuation, and differs from one forge to another.
    let _ = write!(b, "<a id=\"{}\"></a>\n\n{} {}\n\n", s.id, "#".repeat(level), md_text(&s.title));
    for blk in &s.blocks {
        write_block(b, blk, files);
    }
    for sub in &s.sections {
        write_section(b, sub, (level + 1).min(4), files);
    }
}

fn write_block(b: &mut String, blk: &Block, files: &mut BTreeMap<String, Vec<u8>>) {
    match blk {
        Block::Para(v) => {
            let _ = write!(b, "{}\n\n", md_inlines(v));
        }
        Block::Quiet(v) => {
            let _ = write!(b, "*{}*\n\n", md_inlines(v));
        }
        Block::Note(v) => {
            let _ = write!(b, "> **{}**{} {}\n\n", tr("Note", "À noter"), colon(), md_inlines(v));
        }
        Block::Shares(v) => {
            let parts: Vec<String> = v.iter().map(|sh| format!("{} ({})", md_text(&sh.label), sh.count)).collect();
            let _ = write!(b, "- **{}**{} {}\n\n", tr("Dataset storage", "Stockage des datasets"), colon(), parts.join(", "));
        }
        Block::Meter(m) => {
            let _ = write!(b, "*{}*\n\n", md_text(&meter_text(*m)));
        }
        Block::Fields(v) => {
            for f in v {
                let _ = writeln!(b, "- **{}** : {}", md_text(&f.label), md_inlines(&f.value));
            }
            b.push('\n');
        }
        Block::Table(t) => {
            b.push('|');
            for h in &t.head {
                let _ = write!(b, " {} |", md_cell(&md_text(h)));
            }
            b.push_str("\n|");
            for _ in &t.head {
                b.push_str(" --- |");
            }
            b.push('\n');
            for row in &t.rows {
                b.push('|');
                for (i, cell) in row.iter().enumerate() {
                    let typed;
                    let cell = if t.cols.get(i).is_some_and(|c| c == "type") && !cell.is_empty() {
                        typed = vec![super::code(&cell[0].text)];
                        &typed
                    } else {
                        cell
                    };
                    let _ = write!(b, " {} |", md_cell(&md_inlines(cell)));
                }
                b.push('\n');
            }
            b.push('\n');
        }
        Block::Figure(f) => {
            let path = format!("img/{}", f.name);
            files.insert(path.clone(), f.svg.clone());
            if f.wide {
                let _ = write!(b, "[{}]({path})\n\n", md_text(&f.caption));
            } else {
                let _ = write!(b, "![{}]({path})\n\n", md_text(&f.caption));
            }
        }
    }
}

/// A label's colon: French typography puts a space before it.
fn colon() -> &'static str {
    tr(":", " :")
}

fn md_inlines(v: &[Inline]) -> String {
    let mut b = String::new();
    for (i, r) in v.iter().enumerate() {
        // Zones come as chips with nothing between them, which a page spaces
        // and plain text has to separate.
        if i > 0 && !r.swatch.is_empty() && !v[i - 1].swatch.is_empty() {
            b.push_str(", ");
        }
        let t = if r.mono { md_code(&r.text) } else { md_text(&r.text) };
        if !r.anchor.is_empty() {
            let _ = write!(b, "<a id=\"{}\"></a>{t}", r.anchor);
        } else if !r.r#ref.is_empty() && r.count > 0 {
            let _ = write!(b, "[{t}](#{}) ({})", r.r#ref, r.count);
        } else if !r.r#ref.is_empty() {
            let _ = write!(b, "[{t}](#{})", r.r#ref);
        } else {
            b.push_str(&t);
        }
    }
    b
}

/// Prose with the characters Markdown would read as markup escaped: a name with
/// underscores is a name, not an emphasis.
fn md_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A name in backticks, with enough of them that a backtick in the name does
/// not end it.
pub(super) fn md_code(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    let mut fence = "`".to_string();
    while s.contains(&fence) {
        fence.push('`');
    }
    if s.starts_with('`') || s.ends_with('`') {
        format!("{fence} {s} {fence}")
    } else {
        format!("{fence}{s}{fence}")
    }
}

/// Keeps a table cell on its row: a pipe would end it, a newline the row.
pub(super) fn md_cell(s: &str) -> String {
    s.replace('|', "\\|").split_whitespace().collect::<Vec<_>>().join(" ")
}
