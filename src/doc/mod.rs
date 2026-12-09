//! A project turned into documentation: pictures of its flow, and the
//! documents built around them.
//!
//! Everything here works on what the client has already read and laid out —
//! the graph, the layout's final coordinates — and produces finished files. A
//! document opened from a disk, a wiki or a Git forge has no page to compute
//! anything in, so nothing is left for a browser to work out.

mod html;
mod markdown;
mod svg;

use crate::i18n::tr;
use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Datelike, FixedOffset, Timelike};

pub use html::Font;
pub use svg::{SVG_DARK, SVG_LIGHT, flow_svg, map_svg, zone_svg};
use svg::{attr, hold_parts, zone_name};

use crate::dss::projects::{DatasetSchema, Project};
use crate::layout::{self, LayoutResult, ZoneBox};
use crate::model::{Graph, Node, NodeKind};

/// A project's documentation, independent of how it is written out. Built once
/// from what was read and rendered as many times as there are formats, so that
/// the HTML page and the Markdown files cannot say different things.
#[derive(Clone, Debug, Default)]
pub struct Document {
    pub title: String,
    /// Which project this is and where it was read; `read_at` when, since a
    /// document outlives the flow it describes.
    pub key: String,
    pub instance: String,
    pub read_at: Option<DateTime<FixedOffset>>,
    pub owner: String,
    pub tags: Vec<String>,
    pub description: String,
    /// What the reading could not get, said before anything else.
    pub notes: Vec<String>,
    pub stats: Vec<Stat>,
    pub sections: Vec<Section>,
}

/// One figure of the project at a glance. A ratio — how much of the project is
/// described — carries its share, which a page draws as a bar. `r#ref` is the
/// section the figure counts; `gap`, on a ratio, the gap its remainder counts.
#[derive(Clone, Debug, Default)]
pub struct Stat {
    pub value: String,
    pub label: String,
    pub sub: String,
    pub ratio: f64,
    pub has_ratio: bool,
    pub r#ref: String,
    pub gap: String,
}

/// A chapter, or a part of one. `id` is its anchor, unique in the document;
/// `kind` what it is about, for a format that draws one thing differently from
/// another; `gaps` what a dataset's entry lacks to be documented.
#[derive(Clone, Debug, Default)]
pub struct Section {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub swatch: String,
    pub badge: String,
    pub icon: String,
    pub count: usize,
    pub gaps: Vec<String>,
    pub blocks: Vec<Block>,
    pub sections: Vec<Section>,
}

/// The gaps a dataset's entry can have.
pub const GAP_DESCRIPTION: &str = "description";
pub const GAP_COMMENTS: &str = "comments";

/// One piece of a section's body.
#[derive(Clone, Debug)]
pub enum Block {
    /// A paragraph of prose.
    Para(Vec<Inline>),
    /// A short list of labelled values.
    Fields(Vec<Field>),
    Table(Table),
    /// How a count divides — the datasets by where they are stored.
    Shares(Vec<Share>),
    /// How much of something is done.
    Meter(Meter),
    Figure(Figure),
    /// What the document could not say, said where it would have. Never
    /// folded away.
    Note(Vec<Inline>),
    /// A remark that the expected thing is absent, set apart but not alarming.
    Quiet(Vec<Inline>),
}

#[derive(Clone, Debug, Default)]
pub struct Field {
    pub label: String,
    pub value: Vec<Inline>,
}

/// Rows under a header. `cols` says what each column holds: "name", "type",
/// "op" or "text"; `ids`, when set, is each row's anchor.
#[derive(Clone, Debug, Default)]
pub struct Table {
    pub head: Vec<String>,
    pub cols: Vec<String>,
    pub rows: Vec<Vec<Vec<Inline>>>,
    pub ids: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Share {
    pub label: String,
    pub count: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Meter {
    pub done: usize,
    pub total: usize,
}

/// A picture of the flow. `name` is the file it is written to when the format
/// keeps pictures beside the text; `wide` one too large for a page; `natural`
/// one sized to be read at its own size, which a page scrolls rather than
/// shrinks.
#[derive(Clone, Debug, Default)]
pub struct Figure {
    pub name: String,
    pub svg: Vec<u8>,
    pub caption: String,
    pub wide: bool,
    pub natural: bool,
}

/// A run of text: a link when `r#ref` is set, the target of links when `anchor`
/// is, in the mono when it names something. `swatch` makes it a zone, with
/// `count` beside the name.
#[derive(Clone, Debug, Default)]
pub struct Inline {
    pub text: String,
    pub r#ref: String,
    pub anchor: String,
    pub mono: bool,
    pub swatch: String,
    pub count: usize,
}

fn text(s: &str) -> Inline {
    Inline { text: s.into(), ..Default::default() }
}
fn code(s: &str) -> Inline {
    Inline { text: s.into(), mono: true, ..Default::default() }
}
fn link(s: &str, r: String) -> Inline {
    Inline { text: s.into(), r#ref: r, mono: true, ..Default::default() }
}
fn plain(s: &str) -> Vec<Inline> {
    vec![text(s)]
}
fn field(label: &str, v: Vec<Inline>) -> Field {
    Field { label: label.into(), value: v }
}

/// A Meter in words, for a format that has no bar to draw.
fn meter_text(m: Meter) -> String {
    match m {
        Meter { done: 0, .. } => tr("No column has a comment.", "Aucune colonne n'a de commentaire.").into(),
        Meter { done, total } if done == total => tr("Every column has a comment.", "Toutes les colonnes ont un commentaire.").into(),
        Meter { done: 1, total } => tr(format!("1 column of {total} has a comment."), format!("1 colonne sur {total} a un commentaire.")),
        Meter { done, total } => tr(format!("{done} columns of {total} have a comment."), format!("{done} colonnes sur {total} ont un commentaire.")),
    }
}

/// What a document is built from: everything the client read about the project.
pub struct Input<'a> {
    pub project: Project,
    pub instance: String,
    pub read_at: Option<DateTime<FixedOffset>>,
    pub graph: &'a Graph,
    pub layout: &'a LayoutResult,
    /// The dataset listing's columns; None when the listing could not be read,
    /// which the dictionary then says instead of showing no columns.
    pub schemas: Option<Vec<DatasetSchema>>,
    pub notes: Vec<String>,
}

/// What was read turned into a document: an overview, one chapter per zone,
/// the recipes, and the data dictionary.
pub fn build(input: &Input) -> Document {
    let (g, res) = (input.graph, input.layout);
    let p = &input.project;
    let mut d = Document {
        title: p.name.clone(),
        key: p.key.clone(),
        instance: input.instance.clone(),
        read_at: input.read_at,
        owner: p.owner_name.clone(),
        tags: p.tags.clone(),
        description: p.description.trim().to_string(),
        notes: input.notes.clone(),
        ..Default::default()
    };
    if d.key.is_empty() {
        d.key = g.project_key.clone();
    }
    if d.title.is_empty() {
        d.title = d.key.clone();
    }
    if d.owner.is_empty() {
        d.owner = p.owner_login.clone();
    }
    let mut schemas = HashMap::new();
    for s in input.schemas.iter().flatten() {
        schemas.insert(s.name.as_str(), s);
    }
    let b = Builder { input, g, res, schemas, by_zone: res.zones.iter().map(|z| (z.id.as_str(), z)).collect() };
    d.stats = b.stats();
    d.sections.push(b.overview());
    let zones = b.zones();
    if !zones.sections.is_empty() {
        d.sections.push(zones);
    }
    d.sections.push(b.recipes());
    d.sections.push(b.dictionary());
    d
}

struct Builder<'a> {
    input: &'a Input<'a>,
    g: &'a Graph,
    res: &'a LayoutResult,
    schemas: HashMap<&'a str, &'a DatasetSchema>,
    /// The last box of each zone, as a Go map filled in order keeps it.
    by_zone: HashMap<&'a str, &'a ZoneBox>,
}

impl Builder<'_> {
    fn zone_box(&self, id: &str) -> ZoneBox {
        self.by_zone.get(id).map(|z| (*z).clone()).unwrap_or_default()
    }

    /// The project in four or five figures. Two of them are about the
    /// documentation itself, because that is what a document like this one is
    /// read to find out, and what it exists to make better.
    fn stats(&self) -> Vec<Stat> {
        let (mut datasets, mut recipes, mut described) = (0, 0, 0);
        for n in &self.g.nodes {
            if n.kind == NodeKind::Recipe {
                recipes += 1;
            } else if n.kind == NodeKind::Dataset && !n.foreign() {
                datasets += 1;
                if !description(n).is_empty() {
                    described += 1;
                }
            }
        }
        let stat = |v: usize, word: &str, r: &str| Stat { value: v.to_string(), label: noun(v, word), r#ref: r.into(), ..Default::default() };
        let mut out = vec![stat(datasets, "dataset", DICTIONARY_ID), stat(recipes, "script", RECIPES_ID)];
        let z = named_zones(self.res);
        if z > 0 {
            out.push(stat(z, "zone", ZONES_ID));
        }
        if datasets > 0 {
            out.push(ratio_stat(tr("Datasets described", "Datasets décrits"), described, datasets, GAP_DESCRIPTION));
        }
        if self.input.schemas.is_some() {
            let (mut cols, mut commented) = (0, 0);
            for n in &self.g.nodes {
                if n.kind != NodeKind::Dataset || n.foreign() {
                    continue;
                }
                for c in self.schemas.get(n.name.as_str()).map(|s| s.columns.as_slice()).unwrap_or(&[]) {
                    cols += 1;
                    if !c.comment.trim().is_empty() {
                        commented += 1;
                    }
                }
            }
            if cols > 0 {
                out.push(ratio_stat(tr("Columns commented", "Colonnes commentées"), commented, cols, GAP_COMMENTS));
            }
        }
        out
    }

    /// The project's picture — the map for a project with zones, the flow
    /// itself for one without — and where its data is stored.
    fn overview(&self) -> Section {
        let mut s = Section { id: "vue-d-ensemble".into(), title: tr("Overview", "Vue d'ensemble").into(), ..Default::default() };
        let mut conns: BTreeMap<&str, usize> = BTreeMap::new();
        for n in &self.g.nodes {
            if n.kind == NodeKind::Dataset && !n.foreign() && !n.sub_type.is_empty() {
                *conns.entry(&n.sub_type).or_default() += 1;
            }
        }
        if !conns.is_empty() {
            let mut shares: Vec<Share> = conns.into_iter().map(|(k, v)| Share { label: k.into(), count: v }).collect();
            shares.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.label.cmp(&b.label)));
            s.blocks.push(Block::Shares(shares));
        }
        let figure = |name: &str, svg: Vec<u8>, caption: &str| Figure { name: name.into(), svg, caption: caption.into(), ..Default::default() };
        match map_svg(self.res) {
            Some(m) => {
                s.blocks.push(Block::Figure(Figure { natural: true, ..figure("carte.svg", m, tr("The zones and what flows between them", "Les zones et ce qui circule entre elles")) }));
                s.blocks.push(Block::Figure(Figure { wide: true, ..figure("flow.svg", flow_svg(self.g, self.res), tr("The whole flow", "Le flow complet")) }));
            }
            None => s.blocks.push(Block::Figure(figure("flow.svg", flow_svg(self.g, self.res), tr("The project's flow", "Le flow du projet")))),
        }
        s
    }

    /// One chapter per zone, in reading order: the lanes left to right, each
    /// from the top down — the order the map is read in.
    fn zones(&self) -> Section {
        let mut s = Section { id: ZONES_ID.into(), title: "Zones".into(), ..Default::default() };
        if named_zones(self.res) == 0 {
            return s;
        }
        let mut boxes: Vec<&ZoneBox> = self.res.zones.iter().collect();
        boxes.sort_by(|a, b| {
            if (a.x - b.x).abs() > 1.0 {
                return a.x.partial_cmp(&b.x).unwrap();
            }
            a.y.partial_cmp(&b.y).unwrap()
        });
        // Two zones may make one file name — "Ventes" and "ventes" — and the
        // second picture must not overwrite the first.
        let mut files: HashMap<String, usize> = HashMap::new();
        let mut file_for = |z: &ZoneBox| {
            let mut base = format!("zone-{}", file_slug(&zone_name(z)));
            let n = files.entry(base.clone()).or_default();
            *n += 1;
            if *n > 1 {
                base += &format!("-{n}");
            }
            base + ".svg"
        };
        for z in boxes {
            let mut sec = Section {
                id: zone_anchor(&z.id),
                title: zone_name(z),
                kind: "zone".into(),
                swatch: colour(&z.color),
                count: z.datasets + z.recipes + z.others,
                ..Default::default()
            };
            let (mut from, mut to) = (Vec::new(), Vec::new());
            for l in &self.res.zone_links {
                if l.to == z.id {
                    from.push(zone_chip(&self.zone_box(&l.from), l.count));
                }
                if l.from == z.id {
                    to.push(zone_chip(&self.zone_box(&l.to), l.count));
                }
            }
            let mut rel = vec![field(tr("Content", "Contenu"), vec![text(&hold_parts(z).join(" · "))])];
            if !from.is_empty() {
                rel.push(field(tr("Receives from", "Reçoit de"), from));
            }
            if !to.is_empty() {
                rel.push(field(tr("Feeds", "Alimente"), to));
            }
            sec.blocks.push(Block::Fields(rel));
            if z.empty {
                sec.blocks.push(Block::Quiet(plain(tr("The zone is empty.", "La zone est vide."))));
                s.sections.push(sec);
                continue;
            }
            if let Some(svg) = zone_svg(self.g, self.res, &z.id) {
                sec.blocks.push(Block::Figure(Figure { name: file_for(z), svg, ..Default::default() }));
            }
            let mut t = table(&[tr("Object", "Objet"), "Type", "Description"], &["name", "text", "text"]);
            for n in self.sorted_nodes(|n| n.zone == z.id && n.kind != NodeKind::Recipe) {
                t.rows.push(vec![vec![self.r#ref(n)], plain(&kind_label(n)), or_dash(description(n))]);
            }
            if !t.rows.is_empty() {
                sec.blocks.push(Block::Table(t));
            }
            s.sections.push(sec);
        }
        s
    }

    /// Every recipe with what it reads and what it writes: the flow's edges, as
    /// a list that can be searched and printed.
    fn recipes(&self) -> Section {
        let mut s = Section { id: RECIPES_ID.into(), title: "Scripts".into(), ..Default::default() };
        let zoned = named_zones(self.res) > 0;
        let mut t = if zoned {
            table(&["Script", tr("Operation", "Opération"), tr("Reads", "Lit"), tr("Writes", "Écrit"), "Zone"], &["name", "op", "name", "name", "text"])
        } else {
            table(&["Script", tr("Operation", "Opération"), tr("Reads", "Lit"), tr("Writes", "Écrit")], &["name", "op", "name", "name"])
        };
        for n in self.sorted_nodes(|n| n.kind == NodeKind::Recipe) {
            let mut row = vec![
                vec![anchor_text(&n.name, recipe_anchor(&n.id))],
                plain(&layout::recipe_label(n)),
                self.refs(self.inputs(&n.id)),
                self.refs(self.outputs(&n.id)),
            ];
            if zoned {
                row.push(vec![zone_chip(&self.zone_box(&n.zone), 0)]);
            }
            t.rows.push(row);
        }
        s.count = t.rows.len();
        if t.rows.is_empty() {
            s.blocks.push(Block::Quiet(plain(tr("The project has no script.", "Le projet n'a pas de script."))));
            return s;
        }
        s.blocks.push(Block::Table(t));
        s
    }

    /// Every dataset of the project: where it lives, what it is for, what
    /// writes it and reads it, and its columns.
    fn dictionary(&self) -> Section {
        let mut s = Section { id: DICTIONARY_ID.into(), title: tr("Data dictionary", "Dictionnaire de données").into(), ..Default::default() };
        if self.input.schemas.is_none() {
            s.blocks.push(Block::Note(plain(tr("The dataset list could not be read: the schemas are missing below.", "La liste des datasets n'a pas pu être lue : les schémas manquent ci-dessous."))));
        }
        let zoned = named_zones(self.res) > 0;
        for n in self.sorted_nodes(|n| n.kind == NodeKind::Dataset && !n.foreign()) {
            let mut sec = Section {
                id: dataset_anchor(&n.id),
                title: n.name.clone(),
                kind: "dataset".into(),
                badge: n.sub_type.clone(),
                icon: n.kind.as_str().into(),
                ..Default::default()
            };
            let mut fields = Vec::new();
            let mut desc = "";
            for d in n.details.iter().flatten() {
                if d.kind == "prose" {
                    desc = &d.value;
                    continue;
                }
                fields.push(field(&d.label, vec![code(&d.value)]));
            }
            if let Some(z) = self.by_zone.get(n.zone.as_str()).filter(|_| zoned) {
                fields.push(field("Zone", vec![zone_chip(z, 0)]));
            }
            let ins = self.inputs(&n.id);
            if !ins.is_empty() {
                fields.push(field(tr("Written by", "Écrit par"), self.refs(ins)));
            }
            let outs = self.outputs(&n.id);
            if !outs.is_empty() {
                fields.push(field(tr("Read by", "Lu par"), self.refs(outs)));
            }
            if !desc.is_empty() {
                sec.blocks.push(Block::Para(vec![text(desc)]));
            } else {
                sec.blocks.push(Block::Quiet(plain(tr("No description.", "Pas de description."))));
                sec.gaps.push(GAP_DESCRIPTION.into());
            }
            sec.blocks.push(Block::Fields(fields));
            let schema = self.schemas.get(n.name.as_str());
            match schema {
                _ if self.input.schemas.is_none() => {}
                None => sec.blocks.push(Block::Note(plain(tr("DSS does not know this dataset's schema.", "DSS ne connaît pas le schéma de ce dataset.")))),
                Some(sc) if sc.columns.is_empty() => sec.blocks.push(Block::Note(plain(tr("DSS does not know this dataset's schema.", "DSS ne connaît pas le schéma de ce dataset.")))),
                Some(sc) => {
                    let mut t = table(&[tr("Column", "Colonne"), "Type", tr("Comment", "Commentaire")], &["name", "type", "text"]);
                    let mut documented = 0;
                    let mut seen: HashMap<String, usize> = HashMap::new();
                    for c in &sc.columns {
                        t.rows.push(vec![vec![code(&c.name)], vec![code(&c.r#type)], or_dash(&c.comment)]);
                        let mut id = column_anchor(&n.id, &c.name);
                        let k = seen.entry(id.clone()).or_default();
                        *k += 1;
                        if *k > 1 {
                            id += &format!("-{k}");
                        }
                        t.ids.push(id);
                        if !c.comment.trim().is_empty() {
                            documented += 1;
                        }
                    }
                    if documented < sc.columns.len() {
                        sec.gaps.push(GAP_COMMENTS.into());
                    }
                    sec.count = sc.columns.len();
                    sec.blocks.push(Block::Meter(Meter { done: documented, total: sc.columns.len() }));
                    sec.blocks.push(Block::Table(t));
                }
            }
            s.sections.push(sec);
        }
        s.count = s.sections.len();
        if s.sections.is_empty() {
            s.blocks.push(Block::Quiet(plain(tr("The project has no dataset.", "Le projet n'a pas de dataset."))));
        }
        s
    }

    fn sorted_nodes(&self, keep: impl Fn(&Node) -> bool) -> Vec<&Node> {
        let mut out: Vec<&Node> = self.g.nodes.iter().filter(|n| keep(n)).collect();
        out.sort_by_cached_key(|n| name_of(n).to_lowercase());
        out
    }

    fn inputs(&self, id: &str) -> Vec<&Node> {
        self.g.edges.iter().filter(|e| e.to == id).filter_map(|e| self.g.node(&e.from)).collect()
    }

    fn outputs(&self, id: &str) -> Vec<&Node> {
        self.g.edges.iter().filter(|e| e.from == id).filter_map(|e| self.g.node(&e.to)).collect()
    }

    /// A link to an object's entry in the document, or its name alone when it
    /// has none — an object of another project, a folder.
    fn r#ref(&self, n: &Node) -> Inline {
        let name = name_of(n);
        if n.foreign() {
            return code(&format!("{}.{name}", n.foreign_project));
        }
        let r = node_ref(n);
        if r.is_empty() { code(name) } else { link(name, r) }
    }

    fn refs(&self, ns: Vec<&Node>) -> Vec<Inline> {
        let mut out = Vec::new();
        for n in ns {
            append_list(&mut out, self.r#ref(n));
        }
        if out.is_empty() { plain("—") } else { out }
    }
}

fn table(head: &[&str], cols: &[&str]) -> Table {
    Table { head: head.iter().map(|s| s.to_string()).collect(), cols: cols.iter().map(|s| s.to_string()).collect(), ..Default::default() }
}

fn noun(n: usize, word: &str) -> String {
    if n > 1 { format!("{word}s") } else { word.into() }
}

fn ratio_stat(label: &str, done: usize, total: usize, gap: &str) -> Stat {
    let r = done as f64 / total as f64;
    Stat {
        value: format!("{} %", (r * 100.0).round() as i64),
        label: label.into(),
        sub: tr(format!("{done} of {total}"), format!("{done} sur {total}")),
        ratio: r,
        has_ratio: true,
        r#ref: DICTIONARY_ID.into(),
        gap: if done < total { gap.into() } else { String::new() },
    }
}

// The chapters' anchors, for what leads to a chapter from elsewhere.
const ZONES_ID: &str = "zones";
const RECIPES_ID: &str = "recipes";
const DICTIONARY_ID: &str = "dictionnaire";

fn zone_chip(z: &ZoneBox, count: usize) -> Inline {
    Inline { text: zone_name(z), r#ref: zone_anchor(&z.id), swatch: colour(&z.color), count, ..Default::default() }
}

/// A zone's colour if it is one, and nothing otherwise: it is whatever the
/// zone's author typed, and it goes into a style.
fn colour(c: &str) -> String {
    let a = attr(c);
    if a.starts_with('#') { a.into() } else { String::new() }
}

/// The anchor of an object's entry in the document: a dataset's in the
/// dictionary, a recipe's in the list of recipes. Empty for what has none.
pub(crate) fn node_ref(n: &Node) -> String {
    if n.foreign() {
        return String::new();
    }
    match n.kind {
        NodeKind::Dataset => dataset_anchor(&n.id),
        NodeKind::Recipe => recipe_anchor(&n.id),
        _ => String::new(),
    }
}

fn kind_label(n: &Node) -> String {
    let mut kind = match n.kind {
        NodeKind::Dataset => "Dataset",
        NodeKind::ManagedFolder => tr("Folder", "Dossier"),
        NodeKind::SavedModel => tr("Model", "Modèle"),
        NodeKind::ModelEvaluationStore => tr("Evaluations", "Évaluations"),
        NodeKind::StreamingEndpoint => tr("Stream", "Flux"),
        _ => tr("Object", "Objet"),
    }
    .to_string();
    if !n.sub_type.is_empty() {
        kind += &format!(" · {}", n.sub_type);
    }
    if n.foreign() {
        kind += &format!(" · {} {}", tr("project", "projet"), n.foreign_project);
    }
    kind
}

/// A cell that says it is empty rather than looking forgotten.
fn or_dash(s: &str) -> Vec<Inline> {
    if s.trim().is_empty() { plain("—") } else { plain(s) }
}

fn description(n: &Node) -> &str {
    n.details.iter().flatten().find(|d| d.kind == "prose").map(|d| d.value.as_str()).unwrap_or("")
}

/// Adds an item to a comma-separated run of inlines.
fn append_list(list: &mut Vec<Inline>, item: Inline) {
    if !list.is_empty() {
        list.push(text(", "));
    }
    list.push(item);
}

/// A name that is itself the target of links, written as a name.
fn anchor_text(name: &str, anchor: String) -> Inline {
    Inline { text: name.into(), mono: true, anchor, ..Default::default() }
}

fn name_of(n: &Node) -> &str {
    if n.name.is_empty() { &n.id } else { &n.name }
}

fn named_zones(res: &LayoutResult) -> usize {
    res.zones.iter().filter(|z| !z.id.is_empty()).count()
}

// Anchors are prefixed by kind: a recipe and a dataset may share a name, and a
// zone may be called like either.
fn dataset_anchor(id: &str) -> String {
    format!("ds-{}", anchor_slug(id))
}
fn recipe_anchor(id: &str) -> String {
    format!("rc-{}", anchor_slug(id))
}

/// A column's row under its dataset. Two columns may slug alike — "Montant" and
/// "montant" — and the dictionary numbers the second.
fn column_anchor(dataset: &str, column: &str) -> String {
    format!("{}--{}", dataset_anchor(dataset), anchor_slug(column))
}

pub(crate) fn zone_anchor(id: &str) -> String {
    if id.is_empty() { "zone-defaut".into() } else { format!("zone-{}", anchor_slug(id)) }
}

/// What an id attribute and a Markdown link both accept.
fn anchor_slug(s: &str) -> String {
    s.to_lowercase().chars().map(|r| if r.is_ascii_lowercase() || r.is_ascii_digit() || r == '-' || r == '_' { r } else { '-' }).collect()
}

/// A zone's name as a file name: readable, accents and all, and nothing a file
/// system or a URL would choke on.
fn file_slug(s: &str) -> String {
    let mut b = String::new();
    let mut dash = false;
    for r in s.trim().to_lowercase().chars() {
        if matches!(r, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '#' | '%') || r <= ' ' {
            if !dash {
                b.push('-');
            }
            dash = true;
            continue;
        }
        b.push(r);
        dash = false;
    }
    let out = b.trim_matches(['-', '.']);
    if out.is_empty() { "zone".into() } else { out.into() }
}

const FRENCH_MONTHS: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];

/// When the project was read, in the interface language.
fn read_date(t: Option<DateTime<FixedOffset>>) -> String {
    match t {
        None => "—".into(),
        Some(t) if crate::i18n::french() => format!("{} {} {} à {:02}:{:02}", t.day(), FRENCH_MONTHS[t.month0() as usize], t.year(), t.hour(), t.minute()),
        Some(t) => t.format("%B %-d, %Y at %H:%M").to_string(),
    }
}


#[cfg(test)]
mod tests;
