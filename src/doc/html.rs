use crate::i18n::tr;
use std::collections::HashMap;
use std::fmt::Write;

use base64::Engine;

use super::svg::{SVG_DARK, SVG_LIGHT, esc, kind_icon, num, plural};
use super::{Block, Document, Field, GAP_COMMENTS, GAP_DESCRIPTION, Inline, Section, Share, Table, read_date, meter_text};

/// A face the HTML page carries inside itself.
#[derive(Clone, Debug, Default)]
pub struct Font {
    pub family: String,
    /// "400", or a range such as "100 900" for a variable face.
    pub weight: String,
    /// The face's unicode-range, for a family split into subsets; empty for one
    /// that covers everything.
    pub range: String,
    pub woff2: Vec<u8>,
}

const PAGE_STYLE: &str = include_str!("page.css");
const PAGE_SCRIPT: &str = include_str!("page.js");
/// Where a picture opens at the size of the window, and the way back up.
const VIEWER: &str = include_str!("viewer.html");
const THEME_BUTTON: &str = include_str!("theme.html");
/// The script and the two snippets are written in English; these are their
/// words in French.
const SNIPPETS_FR: [(&str, &str); 13] = [
    (r#"{g:"Columns","#, r#"{g:"Colonnes","#),
    (r#"["Scripts","Columns"]"#, r#"["Scripts","Colonnes"]"#),
    (r#""and "+(l.length-LIMIT)+" more: narrow the search.""#, r#""et "+(l.length-LIMIT)+" autres : précisez la recherche.""#),
    (r#""<span>Full screen</span>";b.title="Open the picture full screen""#, r#""<span>Plein écran</span>";b.title="Ouvrir l'image en plein écran""#),
    (r#""Copy « "+t+" »""#, r#""Copier « "+t+" »""#),
    (r#"aria-label="Flow picture""#, r#"aria-label="Image du flow""#),
    (r#"aria-label="Zoom out" title="Zoom out (−)""#, r#"aria-label="Dézoomer" title="Dézoomer (−)""#),
    (r#"title="Fit to the window (0)""#, r#"title="Ajuster à la fenêtre (0)""#),
    (r#"aria-label="Zoom in" title="Zoom in (+)""#, r#"aria-label="Zoomer" title="Zoomer (+)""#),
    (r#"aria-label="Close" title="Close (Esc)""#, r#"aria-label="Fermer" title="Fermer (Échap)""#),
    ("Drag to move · wheel to zoom · a click on an object opens its entry", "Glisser pour se déplacer · molette pour zoomer · un clic sur un objet ouvre sa fiche"),
    (r#"aria-label="Back to top" title="Back to top""#, r#"aria-label="Haut de page" title="Haut de page""#),
    (r#"aria-label="Light or dark theme" title="Light or dark theme""#, r#"aria-label="Thème clair ou sombre" title="Thème clair ou sombre""#),
];

/// A snippet in the interface language.
fn snippet(s: &str) -> String {
    if !crate::i18n::french() {
        return s.into();
    }
    SNIPPETS_FR.iter().fold(s.to_string(), |s, (en, fr)| s.replace(en, fr))
}
/// A flow in three dots, so that a page passed along says where it came from.
const MARK_GLYPH: &str = include_str!("mark.svg");

impl Document {
    /// The document as one page that needs nothing beside it: the pictures
    /// inline, the styles, the faces and its few lines of script embedded. It
    /// is what gets mailed, attached to a ticket or archived.
    ///
    /// The faces are the client's own, passed in by the caller, because the
    /// cards in the pictures were sized for them.
    pub fn html(&self, fonts: &[Font]) -> Vec<u8> {
        let mut b = String::new();
        let _ = write!(b, "<!doctype html>\n<html lang=\"{}\">\n<head>\n<meta charset=\"utf-8\">\n", tr("en", "fr"));
        b.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
        b.push_str("<meta name=\"generator\" content=\"legato\">\n");
        let _ = writeln!(b, "<title>{} · documentation</title>", esc(&self.title));
        // The theme is set before anything paints, so that a reader who chose
        // dark does not get a flash of white on every visit.
        b.push_str("<script>try{var t=localStorage.getItem(\"legato-doc-theme\");if(t)document.documentElement.dataset.theme=t}catch(e){}</script>\n");
        b.push_str("<style>\n");
        for f in fonts {
            let _ = write!(
                b,
                "@font-face{{font-family:{};font-weight:{};font-style:normal;font-display:swap;src:url(data:font/woff2;base64,{}) format(\"woff2\")",
                go_quote(&f.family),
                f.weight,
                base64::engine::general_purpose::STANDARD.encode(&f.woff2)
            );
            if !f.range.is_empty() {
                let _ = write!(b, ";unicode-range:{}", f.range);
            }
            b.push_str("}\n");
        }
        b.push_str(PAGE_STYLE);
        // A theme chosen on the page outranks the pictures' own media query.
        let _ = write!(b, ":root[data-theme=light] .g{{{SVG_LIGHT}}}\n:root[data-theme=dark] .g{{{SVG_DARK}}}\n");
        let _ = writeln!(b, "@media print{{:root .g{{{SVG_LIGHT}}}}}");
        b.push_str("</style>\n</head>\n<body>\n");

        self.write_toc(&mut b);
        b.push_str("<main>\n");
        self.write_hero(&mut b);
        for (i, s) in self.sections.iter().enumerate() {
            write_chapter(&mut b, s, i + 1);
        }
        let (instance, date) = (esc(&self.instance), esc(&read_date(self.read_at)));
        let _ = write!(
            b,
            r##"<footer><span>{}</span><a href="#top">{}</a></footer>"##,
            tr(format!("Written by <b>legato</b> from {instance}, on {date}."), format!("Écrit par <b>legato</b> à partir de {instance}, le {date}.")),
            tr("Back to top ↑", "Haut de page ↑")
        );
        b.push_str("\n</main>\n");
        b.push_str(&snippet(THEME_BUTTON));
        b.push_str(&snippet(VIEWER));
        b.push_str("<script>\n");
        b.push_str(&snippet(PAGE_SCRIPT));
        b.push_str("</script>\n</body>\n</html>\n");
        b.into_bytes()
    }

    fn write_toc(&self, b: &mut String) {
        let _ = write!(b, r#"<nav class="toc" aria-label="{}">"#, tr("Contents", "Sommaire"));
        let _ = write!(
            b,
            r##"<a class="toc-project" href="#top"><span class="mark">{MARK_GLYPH}</span><span><b>{}</b><small>{}</small></span></a>"##,
            esc(&self.title),
            esc(&self.key)
        );
        b.push_str(r#"<label class="toc-filter"><svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true"><circle cx="7" cy="7" r="4.5" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M10.5 10.5 14 14" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/></svg>"#);
        let _ = write!(
            b,
            r#"<input id="toc-q" type="search" placeholder="{}" autocomplete="off" spellcheck="false" aria-label="{}"><kbd>/</kbd></label>"#,
            tr("Dataset, column, script…", "Dataset, colonne, script…"),
            tr("Search the documentation", "Rechercher dans la documentation")
        );
        b.push_str(r#"<ol class="toc-list">"#);
        for (i, s) in self.sections.iter().enumerate() {
            let _ = write!(b, r##"<li><a href="#{}"><span class="n">{:02}</span><span class="t">{}</span>"##, s.id, i + 1, esc(&s.title));
            if s.count > 0 {
                let _ = write!(b, r#"<span class="c">{}</span>"#, s.count);
            }
            b.push_str("</a>");
            if !s.sections.is_empty() {
                b.push_str("<ol>");
                for sub in &s.sections {
                    let _ = write!(b, r##"<li><a href="#{}" data-q="{}">"##, sub.id, esc(&sub.title.to_lowercase()));
                    if sub.kind == "zone" {
                        let _ = write!(b, r#"<i class="sw" style="{}"></i>"#, swatch_style(&sub.swatch));
                    }
                    let _ = write!(b, r#"<span class="t">{}</span></a></li>"#, esc(&sub.title));
                }
                b.push_str("</ol>");
            }
            b.push_str("</li>");
        }
        // The hits are filled by the script as the reader types: the recipes
        // and the columns, which the contents do not list.
        let _ = writeln!(b, "</ol><div class=\"toc-hits\" hidden></div><p class=\"toc-none\" hidden>{}</p></nav>", tr("Nothing matches.", "Rien ne correspond."));
    }

    fn write_hero(&self, b: &mut String) {
        b.push_str(r#"<header id="top" class="hero">"#);
        let _ = write!(b, r#"<p class="eyebrow"><span>{}</span><code>{}</code></p>"#, tr("Project documentation", "Documentation du projet"), esc(&self.key));
        let _ = write!(b, "<h1>{}</h1>", esc(&self.title));
        if !self.description.is_empty() {
            let _ = write!(b, r#"<p class="lede">{}</p>"#, esc(&self.description));
        } else {
            let _ = write!(b, r#"<p class="lede quiet">{}</p>"#, tr("The project has no description in DSS.", "Le projet n'a pas de description dans DSS."));
        }
        b.push_str(r#"<div class="meta">"#);
        let mut meta = vec![format!("Instance <b>{}</b>", esc(&self.instance))];
        if !self.owner.is_empty() {
            meta.push(format!("{} <b>{}</b>", tr("Owner", "Propriétaire"), esc(&self.owner)));
        }
        meta.push(format!("{} <b>{}</b>", tr("Read on", "Lu le"), esc(&read_date(self.read_at))));
        let _ = write!(b, "<span>{}</span>", meta.join("</span><span>"));
        for t in &self.tags {
            let _ = write!(b, r#"<span class="tag">{}</span>"#, esc(t));
        }
        b.push_str("</div>");
        for n in &self.notes {
            write_block(b, &Block::Note(super::plain(n)));
        }
        if !self.stats.is_empty() {
            b.push_str(r#"<div class="stats">"#);
            for s in &self.stats {
                let cls = if s.has_ratio { "stat ratio" } else { "stat" };
                let tag = if s.r#ref.is_empty() { "div" } else { "a" };
                if !s.r#ref.is_empty() {
                    let _ = write!(b, r##"<a class="{cls}" href="#{}""##, s.r#ref);
                    if !s.gap.is_empty() {
                        let _ = write!(b, r#" data-gap="{}" title="{}""#, s.gap, tr("See what is left to document", "Voir ce qui reste à documenter"));
                    }
                    b.push('>');
                } else {
                    let _ = write!(b, r#"<div class="{cls}">"#);
                }
                let _ = write!(b, r#"<span class="v">{}</span><span class="l">{}</span>"#, esc(&s.value), esc(&s.label));
                if s.has_ratio {
                    let _ = write!(b, r#"<span class="bar" style="--p:{}%"><span></span></span><span class="s">{}</span>"#, num(s.ratio * 100.0), esc(&s.sub));
                }
                let _ = write!(b, "</{tag}>");
            }
            b.push_str("</div>");
        }
        b.push_str("</header>\n");
    }
}

fn write_chapter(b: &mut String, s: &Section, n: usize) {
    let _ = write!(b, r#"<section id="{}" class="chapter">"#, s.id);
    let _ = write!(b, r##"<h2><span class="n">{n:02}</span><a class="self" href="#{}">{}</a>"##, s.id, esc(&s.title));
    if s.count > 0 {
        let _ = write!(b, r#"<span class="c">{}</span>"#, s.count);
    }
    b.push_str("</h2>");
    for blk in &s.blocks {
        write_block(b, blk);
    }
    write_gap_filter(b, &s.sections);
    for sub in &s.sections {
        write_card(b, sub);
    }
    b.push_str("</section>\n");
}

/// Narrows a chapter's entries to those still to document: the question a
/// reader of "14 % of datasets described" asks next is which ones. Hidden until
/// the script shows it, since without the script it would filter nothing.
fn write_gap_filter(b: &mut String, subs: &[Section]) {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for sub in subs {
        for g in &sub.gaps {
            *counts.entry(g).or_default() += 1;
        }
    }
    if counts.is_empty() {
        return;
    }
    let _ = write!(
        b,
        r#"<div class="gapf" hidden><span class="gapf-l">{}</span><div class="seg" role="group" aria-label="{}">"#,
        tr("Show", "Afficher"),
        tr("Filter the entries", "Filtrer les fiches")
    );
    let _ = write!(b, r#"<button type="button" class="seg-btn" data-gap="" aria-pressed="true">{}<b>{}</b></button>"#, tr("All", "Toutes"), subs.len());
    for (key, label) in [(GAP_DESCRIPTION, tr("Without a description", "Sans description")), (GAP_COMMENTS, tr("Columns to comment", "Colonnes à commenter"))] {
        if let Some(&c) = counts.get(key).filter(|c| **c > 0) {
            let _ = write!(b, r#"<button type="button" class="seg-btn" data-gap="{key}" aria-pressed="false">{label}<b>{c}</b></button>"#);
        }
    }
    b.push_str("</div></div>\n");
}

/// A zone or a dataset: a card with its own head, so that a dictionary of
/// three hundred entries reads as three hundred things rather than as one long
/// page of tables.
fn write_card(b: &mut String, s: &Section) {
    let _ = write!(b, r#"<section id="{}" class="card {}""#, s.id, s.kind);
    if !s.gaps.is_empty() {
        let _ = write!(b, r#" data-gaps="{}""#, s.gaps.join(" "));
    }
    b.push('>');
    b.push_str(r#"<header class="card-head">"#);
    match s.kind.as_str() {
        "zone" => {
            let _ = write!(b, r#"<i class="sw big" style="{}"></i>"#, swatch_style(&s.swatch));
        }
        "dataset" => {
            let _ = write!(
                b,
                r#"<span class="ico {}"><svg width="26" height="26" viewBox="0 0 26 26" aria-hidden="true"><path d="{}"/></svg></span>"#,
                s.icon,
                kind_icon(&s.icon, 13.0, 13.0)
            );
        }
        _ => {}
    }
    let _ = write!(b, r##"<h3><a class="self" href="#{}">{}</a></h3>"##, s.id, soft_break(&html_escape(&s.title)));
    if !s.badge.is_empty() {
        let _ = write!(b, r#"<span class="badge">{}</span>"#, esc(&s.badge));
    }
    if s.count > 0 {
        let unit = if s.kind == "dataset" { tr("column", "colonne") } else { tr("object", "objet") };
        let _ = write!(b, r#"<span class="c">{}</span>"#, esc(&plural(s.count, unit)));
    }
    b.push_str(r#"</header><div class="card-body">"#);
    for blk in &s.blocks {
        write_block(b, blk);
    }
    b.push_str("</div></section>\n");
}

fn write_block(b: &mut String, blk: &Block) {
    match blk {
        Block::Para(v) => {
            b.push_str(r#"<p class="prose">"#);
            write_inlines(b, v);
            b.push_str("</p>");
        }
        Block::Quiet(v) => {
            b.push_str(r#"<p class="quiet">"#);
            write_inlines(b, v);
            b.push_str("</p>");
        }
        Block::Note(v) => {
            b.push_str(r#"<p class="note"><svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true"><path d="M8 1.8 15 14H1z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"/><path d="M8 6.2v3.4M8 11.7v.1" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/></svg><span>"#);
            write_inlines(b, v);
            b.push_str("</span></p>");
        }
        Block::Fields(v) => write_fields(b, v),
        Block::Shares(v) => write_shares(b, v),
        Block::Meter(m) => {
            let p = if m.total > 0 { m.done as f64 / m.total as f64 * 100.0 } else { 0.0 };
            let cls = if m.done == m.total {
                "meter full"
            } else if m.done == 0 {
                "meter none"
            } else {
                "meter"
            };
            let _ = write!(b, r#"<div class="{cls}"><span class="bar" style="--p:{}%"><span></span></span><span>{}</span></div>"#, num(p), esc(&meter_text(*m)));
        }
        Block::Table(t) => write_table(b, t),
        Block::Figure(f) => {
            if f.wide {
                let _ = write!(
                    b,
                    r#"<details class="frame wide"><summary><span>{}</span><span class="hint">{}</span></summary><div class="fig">{}</div></details>"#,
                    esc(&f.caption),
                    tr("Show", "Afficher"),
                    String::from_utf8_lossy(&f.svg)
                );
                return;
            }
            let svg = if f.natural { String::from_utf8_lossy(&f.svg).into_owned() } else { fitted(&String::from_utf8_lossy(&f.svg)) };
            b.push_str(r#"<figure class="frame">"#);
            if !f.caption.is_empty() {
                let _ = write!(b, "<figcaption>{}</figcaption>", esc(&f.caption));
            }
            let _ = write!(b, r#"<div class="fig">{svg}</div></figure>"#);
        }
    }
    b.push('\n');
}

fn write_fields(b: &mut String, fs: &[Field]) {
    if fs.is_empty() {
        return;
    }
    b.push_str(r#"<dl class="fields">"#);
    for f in fs {
        let _ = write!(b, "<div><dt>{}</dt><dd>", esc(&f.label));
        write_inlines(b, &f.value);
        b.push_str("</dd></div>");
    }
    b.push_str("</dl>\n");
}

/// The kinds' colours, given to the storage types in order of size: a bar of
/// six greys says nothing about which part is which.
const SHARE_COLOURS: [&str; 6] = ["--k-dataset", "--k-model", "--k-folder", "--k-streaming", "--k-recipe", "--k-unknown"];

fn write_shares(b: &mut String, shares: &[Share]) {
    let total: usize = shares.iter().map(|s| s.count).sum();
    if total == 0 {
        return;
    }
    let colour = |i: usize| SHARE_COLOURS[i.min(SHARE_COLOURS.len() - 1)];
    let _ = write!(b, r#"<div class="shares"><div class="shares-head">{}</div><div class="stack">"#, tr("Dataset storage", "Stockage des datasets"));
    for (i, s) in shares.iter().enumerate() {
        let _ = write!(b, r#"<span style="flex:{};background:var({})" title="{} · {}"></span>"#, s.count, colour(i), esc(&s.label), s.count);
    }
    b.push_str(r#"</div><ul class="legend">"#);
    for (i, s) in shares.iter().enumerate() {
        let pct = (s.count as f64 / total as f64 * 100.0).round() as i64;
        let _ = write!(b, r#"<li><i style="background:var({})"></i>{}<b>{}</b><span>{pct} %</span></li>"#, colour(i), esc(&s.label), s.count);
    }
    b.push_str("</ul></div>\n");
}

fn write_table(b: &mut String, t: &Table) {
    b.push_str(r#"<div class="tw"><table><thead><tr>"#);
    for h in &t.head {
        let _ = write!(b, "<th>{}</th>", esc(h));
    }
    b.push_str("</tr></thead><tbody>");
    for (r, row) in t.rows.iter().enumerate() {
        match t.ids.get(r).filter(|id| !id.is_empty()) {
            Some(id) => {
                let _ = write!(b, r#"<tr id="{id}">"#);
            }
            None => b.push_str("<tr>"),
        }
        for (i, cell) in row.iter().enumerate() {
            let col = t.cols.get(i).map(String::as_str).unwrap_or("text");
            let first = cell.first().map(|c| c.text.as_str()).unwrap_or("");
            match col {
                "name" => {
                    b.push_str(r#"<td class="m">"#);
                    write_inlines(b, cell);
                }
                "type" => {
                    let _ = write!(b, r#"<td><span class="ty {}">{}</span>"#, type_family(first), esc(first));
                }
                "op" => {
                    let _ = write!(b, r#"<td><span class="op"><i></i>{}</span>"#, esc(first));
                }
                _ => {
                    b.push_str("<td>");
                    write_inlines(b, cell);
                }
            }
            b.push_str("</td>");
        }
        b.push_str("</tr>");
    }
    b.push_str("</tbody></table></div>");
}

/// The kind of value a column type holds, which is what its pill is coloured
/// by: a reader scanning a schema looks for the dates and the amounts, not for
/// the difference between int and bigint.
fn type_family(t: &str) -> &'static str {
    let t = t.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
    if has(&["date", "time"]) {
        "date"
    } else if has(&["int", "double", "float", "decimal", "number", "numeric"]) {
        "num"
    } else if has(&["bool"]) {
        "bool"
    } else if has(&["string", "char", "text"]) {
        "str"
    } else {
        "other"
    }
}

fn write_inlines(b: &mut String, v: &[Inline]) {
    for r in v {
        let t = soft_break(&html_escape(&r.text));
        if !r.swatch.is_empty() || r.r#ref.starts_with("zone-") {
            let _ = write!(b, r##"<a class="chip" href="#{}"><i class="sw" style="{}"></i>{t}"##, r.r#ref, swatch_style(&r.swatch));
            if r.count > 0 {
                let _ = write!(b, "<b>{}</b>", r.count);
            }
            b.push_str("</a>");
        } else if !r.anchor.is_empty() {
            let _ = write!(b, r#"<code id="{}" class="anchor">{t}</code>"#, r.anchor);
        } else if !r.r#ref.is_empty() && r.mono {
            let _ = write!(b, r##"<a class="ref" href="#{}"><code>{t}</code></a>"##, r.r#ref);
        } else if !r.r#ref.is_empty() {
            let _ = write!(b, r##"<a href="#{}">{t}</a>"##, r.r#ref);
        } else if r.mono {
            let _ = write!(b, "<code>{t}</code>");
        } else {
            b.push_str(&t);
        }
    }
}

/// A zone's colour as a style, or the faint token for a zone that has none.
fn swatch_style(c: &str) -> String {
    if c.is_empty() { "background:var(--text-faint)".into() } else { format!("background:{c}") }
}

/// Lets a long identifier wrap after its separators rather than in the middle
/// of a word: NUMERO_DOSSIER_ETABLISSEMENT_REFERENT breaks between its parts.
fn soft_break(s: &str) -> String {
    if s.len() < 24 {
        return s.into();
    }
    s.replace('_', "_<wbr>").replace('.', ".<wbr>").replace('/', "/<wbr>")
}

/// How far a picture is shrunk to fit the column before it scrolls instead.
const MIN_FIT: f64 = 0.7;

/// Lets a picture shrink with the column down to MIN_FIT of its size — the
/// width is the one `open` wrote on the root element.
fn fitted(svg: &str) -> String {
    let Some(i) = svg.find(r#" width=""#) else { return svg.into() };
    if svg.find('>').is_none_or(|gt| i > gt) {
        return svg.into();
    }
    let rest = &svg[i + r#" width=""#.len()..];
    let Some(w) = rest.find('"').and_then(|e| rest[..e].parse::<f64>().ok()) else { return svg.into() };
    format!(r#"{} style="max-width:100%;min-width:{}px;height:auto"{}"#, &svg[..i], num(w * MIN_FIT), &svg[i..])
}

/// html.EscapeString: what Go's page writer escaped names with.
fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '\'' => out.push_str("&#39;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&#34;"),
            _ => out.push(c),
        }
    }
    out
}

/// A string as Go's %q writes it, for the font family.
fn go_quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}
