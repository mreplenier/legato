//! A dataset's rows, in the dataset panel's Data view.
//! What is on screen is always the answer to one read, and the
//! read is what the chips above the table describe: the filter, the order,
//! the columns left out. Every change to it is a new read — the server
//! decides where it goes and says which — and this keeps the spec, draws
//! the answer, and offers what can be asked next.

use crate::i18n::tr;
use std::collections::BTreeMap;

use eframe::egui::{self, Align2, Pos2, Rect, Sense, Stroke, pos2, vec2};

use super::Task;
use super::datadiff::{Ask, DataDiff};
use super::kit::{self, Entry, Skeleton};
use super::sample::{Offer, Sample, Said, col_name};
use super::theme::{Palette, mono, sans};
use crate::dss::data::{DatasetRead, SampleColumn};
use crate::dss::rowfilter::{FilterOp, FilterTerm};
use crate::dss::tablesql::{ReadSpec, SortKey};
use crate::ui::Server;

pub(crate) struct Rows {
    instance: String,
    project: String,
    pub name: String,
    spec: ReadSpec,
    /// A read on its way, the spec it asks and when it left.
    reading: Option<(String, Task<Result<DatasetRead, String>>, f64)>,
    /// The last answer, and the spec it answered: reused only for the very
    /// question it was.
    got: Option<(String, Result<DatasetRead, String>)>,
    /// What the menus offer, from the last read that came back — kept apart
    /// so that a read that failed still leaves a filter to undo.
    all: Vec<SampleColumn>,
    /// Each column's frequent values in those rows, the filter's
    /// suggestions: the value most likely to be typed is one already seen.
    top: Vec<(String, Vec<String>)>,
    ops: Option<BTreeMap<&'static str, &'static [FilterOp]>>,
    queryable: bool,
    query_note: String,
    sample: Sample,
    /// The form open in the bar, and whether its field is to take the
    /// keys: once, as it opens.
    form: Option<Form>,
    focus: bool,
    /// The list a form's select opens, under it.
    list: Option<(List, Pos2)>,
    /// The ⋯ menu, where it opens, and its list of instances.
    more: Option<Pos2>,
    against: Option<Pos2>,
    /// The instances the rows can be compared with, and the comparison on
    /// screen in their place.
    targets: Vec<String>,
    diff: Option<DataDiff>,
    search: String,
    /// The column held at the left edge, kept from one read to the next.
    pinned: String,
    /// The count asked for, and the filter it was asked with: a statement
    /// about the whole dataset, and only about that filter.
    count: Option<(String, Count)>,
    sent_open: bool,
    /// What the footer says, and whether it warns.
    pub note: (String, bool),
}

fn key(spec: &ReadSpec) -> String {
    serde_json::to_string(spec).unwrap_or_default()
}

impl Rows {
    pub fn new(server: &Server, instance: &str, project: &str, name: &str) -> Rows {
        Rows {
            instance: instance.into(),
            project: project.into(),
            name: name.into(),
            spec: ReadSpec::default(),
            reading: None,
            got: None,
            all: vec![],
            top: vec![],
            ops: None,
            queryable: false,
            query_note: String::new(),
            sample: Sample::default(),
            form: None,
            focus: false,
            list: None,
            more: None,
            against: None,
            targets: server.comparable(instance),
            diff: None,
            search: String::new(),
            pinned: String::new(),
            count: None,
            sent_open: false,
            note: (String::new(), false),
        }
    }

    /// Read unless the answer on hand is to this very spec.
    pub fn show(&mut self, server: &Server, ctx: &egui::Context) {
        let k = key(&self.spec);
        if self.reading.as_ref().is_some_and(|r| r.0 == k) || self.got.as_ref().is_some_and(|g| g.0 == k && g.1.is_ok()) {
            self.say();
            return;
        }
        self.load(server, ctx);
    }

    fn load(&mut self, server: &Server, ctx: &egui::Context) {
        let (s, i, p, n, spec) = (server.clone(), self.instance.clone(), self.project.clone(), self.name.clone(), self.spec.clone());
        let task = Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.dataset_rows(&client, &p, &n, &spec).await.map_err(|e| e.said())
        });
        self.reading = Some((key(&self.spec), task, ctx.input(|i| i.time)));
        self.note = (String::new(), false);
    }

    /// Escape: a list, the ⋯ menu, the table's own, then the form; true
    /// when one of them went.
    pub fn escape(&mut self) -> bool {
        if self.list.take().is_some() || self.more.take().is_some() || self.against.take().is_some() {
            return true;
        }
        if let Some(d) = &mut self.diff {
            // While it reads, Escape is the panel's.
            return match d.escape() {
                Some(true) => true,
                Some(false) => self.diff.take().is_some(),
                None => false,
            };
        }
        self.sample.escape() || self.form.take().is_some()
    }

    /// The rows the filter passes, here and on `instance`.
    fn compare(&mut self, server: &Server, ctx: &egui::Context, instance: &str, key: &str) {
        self.diff = Some(DataDiff::open(server, ctx, &self.instance, instance, &self.project, &self.name, &self.spec.filter, key));
        self.note = (String::new(), false);
    }

    fn open_form(&mut self, form: Form) {
        self.form = Some(form);
        self.focus = true;
    }

    /// A term not already asked, read at once.
    fn add_term(&mut self, server: &Server, ctx: &egui::Context, t: FilterTerm) {
        let same = |x: &FilterTerm| x.column == t.column && x.op == t.op && x.value == t.value;
        if !self.spec.filter.iter().any(same) {
            self.spec.filter.push(t);
        }
        self.form = None;
        self.load(server, ctx);
    }

    /// Every column is no column list at all, the read the
    /// server knows best.
    fn set_columns(&mut self, server: &Server, ctx: &egui::Context, names: Vec<String>) {
        if !self.pinned.is_empty() && !names.contains(&self.pinned) {
            self.pinned.clear();
        }
        self.spec.columns = if names.len() == self.all.len() { vec![] } else { names };
        self.form = None;
        self.load(server, ctx);
    }

    /// The operators the read offered for a column's kind.
    fn ops_for(&self, column: &str) -> &'static [FilterOp] {
        let numeric = self.all.iter().find(|c| c.name == column).is_some_and(|c| c.numeric);
        self.ops.as_ref().and_then(|o| o.get(if numeric { "num" } else { "text" })).copied().unwrap_or(&[])
    }

    /// COUNT(*) in the database, with the filter.
    fn run_count(&mut self, server: &Server, ctx: &egui::Context) {
        let (s, i, p, n, filter) = (server.clone(), self.instance.clone(), self.project.clone(), self.name.clone(), self.spec.filter.clone());
        let task = Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.dataset_count(&client, &p, &n, &filter).await.map(|r| r.count).map_err(|(_, e)| e.error)
        });
        self.count = Some((key(&ReadSpec { filter: self.spec.filter.clone(), ..Default::default() }), Count::Reading(task)));
    }

    fn count_text(&self) -> String {
        let asked = key(&ReadSpec { filter: self.spec.filter.clone(), ..Default::default() });
        let Some((_, c)) = self.count.as_ref().filter(|(k, _)| *k == asked) else { return String::new() };
        match c {
            Count::Reading(_) => tr("counting…", "comptage…").into(),
            Count::Failed => tr("count impossible", "comptage impossible").into(),
            Count::Got(n) => format!("{} {}", thousands(*n), if self.spec.filter.is_empty() { tr("in all", "au total") } else { tr("pass the filter", "passent le filtre") }),
        }
    }

    /// A change to what is read, read at once.
    fn ask(&mut self, server: &Server, ctx: &egui::Context, said: Said) {
        match said {
            Said::Note(t) => self.note = (t, false),
            Said::Filter(t) => self.add_term(server, ctx, t),
            Said::Compose(column) => self.open_form(Form::Filter { column, op: 0, value: String::new() }),
            Said::Pin(column) => self.pinned = column,
            Said::ServerSort(sort) => {
                self.spec.sort = sort.map(|(column, desc)| SortKey { column, desc });
                self.spec.random = false;
                self.load(server, ctx);
            }
            Said::Hide(c) => {
                let shown: Vec<String> = if self.spec.columns.is_empty() { self.all.iter().map(|x| x.name.clone()).collect() } else { self.spec.columns.clone() };
                let next: Vec<String> = shown.into_iter().filter(|x| *x != c).collect();
                if !next.is_empty() {
                    self.set_columns(server, ctx, next);
                }
            }
        }
    }

    /// `render`'s line for the footer: where the rows were read, or why
    /// they could not be.
    fn say(&mut self) {
        let Some((_, got)) = &self.got else { return };
        let asked = !self.spec.filter.is_empty() || self.spec.random || self.spec.sort.is_some();
        self.note = match got {
            Err(_) => (if asked { tr("Reading impossible: remove or fix what is asked.", "Lecture impossible : retirer ou corriger ce qui est demandé.") } else { tr("Reading impossible.", "Lecture impossible.") }.into(), true),
            Ok(r) if r.sample.filter.as_ref().is_some_and(|f| f.ignored > 0) => (tr("Filter not applied by this instance.", "Filtre non appliqué par cette instance.").into(), true),
            Ok(r) => {
                let s = &r.source;
                (
                    if s.kind == "sql" {
                        if s.direct.is_empty() { tr(format!("Read-only · read in the database, on {}.", s.connection), format!("Lecture seule · lu dans la base, sur {}.", s.connection)) } else { tr(format!("Read-only · read by {}, instead of {} in DSS.", s.direct, s.connection), format!("Lecture seule · lu par {}, à la place de {} dans DSS.", s.direct, s.connection)) }
                    } else if s.why.is_empty() {
                        tr("Read-only · read through DSS.", "Lecture seule · lu par DSS.").into()
                    } else {
                        tr(format!("Read-only · read through DSS (not directly: {}).", s.why), format!("Lecture seule · lu par DSS (pas en direct : {}).", s.why))
                    },
                    false,
                )
            }
        };
    }

    fn loading_text(&self) -> String {
        let name = &self.name;
        if self.spec.random {
            tr(format!("Drawing rows of {name} at random…"), format!("Tirage de lignes de {name} au hasard…"))
        } else if !self.spec.filter.is_empty() {
            tr(format!("Reading the first rows of {name} that pass the filter…"), format!("Lecture des premières lignes de {name} qui passent le filtre…"))
        } else if let Some(s) = &self.spec.sort {
            tr(format!("Reading {name} sorted by {}…", s.column), format!("Lecture de {name} trié par {}…", s.column))
        } else {
            tr(format!("Reading the first rows of {name}…"), format!("Lecture des premières lignes de {name}…"))
        }
    }

    /// A term as the operators the read offered name it.
    fn term_label(&self, t: &FilterTerm, case: &str) -> String {
        if t.op == "search" {
            return tr(format!("« {} » in the text", t.value), format!("« {} » dans le texte", t.value));
        }
        let op = self.ops_for(&t.column).iter().find(|o| o.op == t.op);
        let value = if op.is_some_and(|o| o.no_value) { String::new() } else { format!(" {}", t.value) };
        format!("{} {}{value}", col_name(&t.column, case), op.map_or(t.op.as_str(), |o| o.label()))
    }

    /// The view over `area`.
    pub fn ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, area: Rect, case: &str) {
        let ctx = ui.ctx().clone();
        if let Some((k, task, _)) = &mut self.reading
            && let Some(got) = task.ready()
        {
            let (k, got) = (k.clone(), std::mem::replace(got, Err(String::new())));
            self.reading = None;
            if let Ok(r) = &got {
                self.all = if r.all_columns.is_empty() { r.sample.columns.clone() } else { r.all_columns.clone() };
                self.top = r.sample.columns.iter().zip(&r.sample.profiles).map(|(c, pr)| (c.name.clone(), pr.top.iter().map(|t| t.value.clone()).collect())).collect();
                self.ops = r.sample.operators.clone();
                self.queryable = r.queryable;
                self.query_note = r.query_note.clone();
                self.sample = Sample::default();
            }
            self.got = Some((k, got));
            self.say();
        }
        if let Some((_, Count::Reading(task))) = &mut self.count
            && let Some(got) = task.ready()
        {
            let got = std::mem::replace(got, Err(String::new()));
            self.count.as_mut().unwrap().1 = match got {
                Ok(n) => Count::Got(n),
                Err(e) => {
                    self.note = (tr(format!("Count impossible: {e}"), format!("Comptage impossible : {e}")), true);
                    Count::Failed
                }
            };
        }
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, p.bg_panel);
        if let Some(d) = &mut self.diff {
            let (asked, note) = d.ui(ui, p, area, &self.all, case);
            if let Some(n) = note {
                self.note = n;
            }
            match asked {
                Some(Ask::Back) => {
                    self.diff = None;
                    self.say();
                }
                Some(Ask::Key(k)) => {
                    let instance = d.instance.clone();
                    self.compare(server, &ctx, &instance, &k);
                }
                None => {}
            }
            return;
        }
        let (left, w) = (area.left(), area.width());
        let mut y = area.top();

        // The chips of what was asked, each with its cross.
        let mut chips: Vec<(String, Unset)> = vec![];
        if !self.all.is_empty() {
            chips.extend(self.spec.filter.iter().enumerate().map(|(i, t)| (self.term_label(t, case), Unset::Filter(i))));
        }
        if let Some(s) = &self.spec.sort {
            chips.push((format!("{} {} {}", tr("sorted by", "trié par"), col_name(&s.column, case), if s.desc { "↓" } else { "↑" }), Unset::Sort));
        }
        if self.spec.random {
            chips.push((tr("at random", "au hasard").into(), Unset::Random));
        }
        if !self.spec.columns.is_empty() {
            let hidden = self.all.len().saturating_sub(self.spec.columns.len());
            let s = if hidden > 1 { "s" } else { "" };
            chips.push((tr(format!("{hidden} column{s} hidden"), format!("{hidden} colonne{s} masquée{s}")), Unset::Columns));
        }
        let mut unset = None;
        let mut fill = None;
        if !chips.is_empty() || self.form.is_some() {
            let mut by = y + 8.0;
            if !chips.is_empty() {
                (by, unset) = chip_bar(ui, &painter, p, left + 14.0, by, w - 28.0, &chips);
            }
            if let Some(mut form) = self.form.take() {
                if !chips.is_empty() {
                    by += 6.0;
                }
                (by, fill) = self.form_ui(ui, &painter, p, &mut form, left + 14.0, by, w - 28.0, case);
                self.form = Some(form);
            }
            by += 8.0;
            painter.hline(left..=(left + w), by + 0.5, Stroke::new(1.0, p.border));
            y = by + 1.0;
        }

        let reading = self.reading.as_ref().map(|r| r.2);
        if let Some(since) = reading {
            let ny = kit::note(&painter, p, left, y, w, &self.loading_text(), false);
            Skeleton::Table.paint(ui, &painter, p, left, ny, w, since);
        } else if let Some((_, got)) = &self.got {
            match got {
                Err(e) => {
                    kit::note(&painter, p, left, y, w, e, true);
                }
                Ok(r) => {
                    // A filter not applied, or a read that could not go where
                    // it should have, is said above the rows: these rows are
                    // not the ones the chips describe.
                    let ignored = r.sample.filter.as_ref().is_some_and(|f| f.ignored > 0);
                    let asked = !self.spec.filter.is_empty() || self.spec.sort.is_some() || self.spec.random;
                    if ignored && let Some(first) = r.sample.notes.first() {
                        y = kit::note(&painter, p, left, y, w, first, true);
                    }
                    if !r.source.fallback.is_empty() && asked {
                        y = kit::note(&painter, p, left, y, w, &tr(format!("Read through DSS rather than in the database: {}.", r.source.fallback), format!("Lu par DSS plutôt que dans la base : {}.", r.source.fallback)), true);
                    }
                    let mut shown = r.sample.clone();
                    if ignored && !shown.notes.is_empty() {
                        shown.notes.remove(0);
                    }
                    let head = if r.random {
                        tr("At random", "Au hasard")
                    } else if let Some(f) = &r.sample.filter {
                        if f.ignored > 0 {
                            tr("Not filtered", "Non filtrées")
                        } else if r.source.kind == "sql" {
                            tr("Filtered by the database", "Filtrées par la base")
                        } else {
                            tr("Filtered by DSS", "Filtrées par DSS")
                        }
                    } else {
                        ""
                    };
                    // What went to the source, folded under the rows.
                    let (summary, pre) = if r.source.kind == "sql" {
                        let to = if r.source.direct.is_empty() { format!("{} ({})", r.source.connection, r.source.r#type) } else { r.source.direct.clone() };
                        (tr(format!("Query sent to {to}"), format!("Requête envoyée à {to}")), r.source.sql.clone())
                    } else {
                        let mut parts = vec![];
                        if !r.source.formula.is_empty() {
                            parts.push(format!("filter = {}", r.source.formula));
                        }
                        if !r.source.sampling.is_empty() {
                            parts.push(format!("sampling = {}", r.source.sampling));
                        }
                        (tr("Parameters sent to DSS", "Paramètres envoyés à DSS").into(), parts.join("\n"))
                    };
                    let sent_h = super::run::details_height(self.sent_open, &pre, &[]);
                    self.sample.offer = Offer { filter: true, server_sort: r.queryable, hide: true, pin: true };
                    self.sample.pin = self.pinned.clone();
                    self.sample.server_sort = r.sorted.as_ref().and_then(|s| r.sample.columns.iter().position(|c| c.name == s.column).map(|j| (j, !s.desc)));
                    let rows = Rect::from_min_max(pos2(left, y), pos2(area.right(), (area.bottom() - sent_h).max(y)));
                    // ⋯ is not in the fonts here; it is drawn
                    // it 11 px wide, three dots 3.75 apart, its 1 px spacing after.
                    let (fw, mw) = (kit::tiny_width(&painter, p, tr("+ Filter", "+ Filtre")), 27.0);
                    let tail = self.count_text();
                    let mut said = self.sample.ui(ui, &painter, p, rows, &shown, head, &tail, 130.0 + 4.0 + fw + 4.0 + mw, case);
                    // The search, a filter, the rest under ⋯.
                    let t = self.sample.tools_at;
                    let field = Rect::from_min_size(t.min, vec2(130.0, 22.0));
                    let resp = kit::input(ui, &painter, p, field, ui.make_persistent_id("smp-search"), &mut self.search, tr("Search…", "Chercher…"), sans(12.0, 400), vec2(8.0, 0.0), true, None);
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        let v = std::mem::take(&mut self.search).trim().to_string();
                        if !v.is_empty() {
                            said = Some(Said::Filter(FilterTerm { op: "search".into(), value: v, ..Default::default() }));
                        }
                    }
                    let add = Rect::from_min_size(pos2(field.right() + 4.0, t.center().y - 10.0), vec2(fw, 20.0));
                    if kit::tiny(ui, &painter, p, add, ui.make_persistent_id("smp-add"), tr("+ Filter", "+ Filtre"), false) {
                        self.open_form(Form::Filter { column: String::new(), op: 0, value: String::new() });
                    }
                    let more = Rect::from_min_size(pos2(add.right() + 4.0, add.top()), vec2(mw, 20.0));
                    if kit::tiny(ui, &painter, p, more, ui.make_persistent_id("smp-more"), "", false) {
                        self.more = Some(pos2(more.left(), more.bottom() + 6.0));
                    }
                    for k in [-1.0, 0.0, 1.0] {
                        painter.circle_filled(pos2(more.left() + 12.8 + 3.75 * k, more.center().y + 1.0), 0.85, p.text_dim);
                    }
                    super::run::details(ui, &painter, p, &mut self.sent_open, left, rows.bottom(), w, &summary, &pre, &[]);
                    if let Some(said) = said {
                        self.ask(server, &ctx, said);
                    }
                }
            }
        }
        self.more_ui(ui, server, p);
        if let Some(f) = fill {
            match f {
                Fill::Term(t) => self.add_term(server, &ctx, t),
                Fill::Columns(names) => self.set_columns(server, &ctx, names),
                Fill::Draw => {
                    self.spec.random = true;
                    self.spec.sort = None;
                    self.form = None;
                    self.load(server, &ctx);
                }
                Fill::Close => self.form = None,
            }
        }
        if let Some(u) = unset {
            match u {
                Unset::All => self.spec = ReadSpec::default(),
                Unset::Filter(i) => {
                    self.spec.filter.remove(i);
                }
                Unset::Sort => self.spec.sort = None,
                Unset::Random => self.spec.random = false,
                Unset::Columns => self.spec.columns.clear(),
            }
            self.load(server, &ctx);
        }
    }

    /// The form in the bar from `top`, `w` wide: answers where it ends and
    /// what it asks.
    #[allow(clippy::too_many_arguments)]
    fn form_ui(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, form: &mut Form, x: f32, top: f32, w: f32, case: &str) -> (f32, Option<Fill>) {
        let base = ui.make_persistent_id("smp-form");
        let id = |k: &str| base.with(k);
        let primary_w = |t: &str| painter.layout_no_wrap(t.into(), sans(12.0, 500), p.text).size().x + 16.0;
        let mut fill = None;
        let bottom = match form {
            // The column, its operators, the value — gone
            // for an operator that takes none.
            Form::Filter { column, op, value } => {
                if column.is_empty() {
                    *column = self.all.first().map(|c| c.name.clone()).unwrap_or_default();
                }
                let ops = self.ops_for(column);
                let labels: Vec<&str> = ops.iter().map(|o| o.label()).collect();
                let no_value = ops.get(*op).is_some_and(|o| o.no_value);
                let mut items = vec![(140.0, 1.0, 26.0), (kit::select_width(painter, p, &labels, 9.0), 0.0, 26.0)];
                if !no_value {
                    items.push((140.0, 2.0, 26.0));
                }
                items.extend([(primary_w(tr("Filter", "Filtrer")), 0.0, 20.0), (kit::tiny_width(painter, p, tr("Cancel", "Annuler")), 0.0, 20.0)]);
                let (r, bottom) = flex(x, top, w, &items);
                if kit::select(ui, painter, p, r[0], id("col"), &col_name(column, case), 9.0).clicked() {
                    self.list = Some((List::Column, r[0].left_bottom() + vec2(0.0, 4.0)));
                }
                if kit::select(ui, painter, p, r[1], id("op"), labels.get(*op).copied().unwrap_or(""), 9.0).clicked() {
                    self.list = Some((List::Op, r[1].left_bottom() + vec2(0.0, 4.0)));
                }
                let mut submit = false;
                if !no_value {
                    let vid = id("val");
                    if std::mem::take(&mut self.focus) {
                        ui.memory_mut(|m| m.request_focus(vid));
                    }
                    let resp = kit::input(ui, painter, p, r[2], vid, value, tr("value", "valeur"), mono(12.0, 400), vec2(10.0, 0.0), true, None);
                    let top = self.top.iter().find(|(c, _)| c == column).map_or(&[][..], |(_, t)| t.as_slice());
                    let listed = kit::suggest(ui, painter, p, &resp, r[2], value, top);
                    let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
                    if resp.lost_focus() && esc && !listed {
                        fill = Some(Fill::Close);
                    }
                    submit = resp.lost_focus() && enter && !listed;
                }
                let k = r.len() - 2;
                submit |= kit::tiny_primary(ui, painter, p, r[k], id("filter"), tr("Filter", "Filtrer"));
                if kit::tiny(ui, painter, p, r[k + 1], id("cancel"), tr("Cancel", "Annuler"), false) {
                    fill = Some(Fill::Close);
                }
                if submit && !no_value && value.is_empty() {
                    // Nothing to look for: the value is asked again.
                    ui.memory_mut(|m| m.request_focus(id("val")));
                } else if submit && let Some(o) = ops.get(*op) {
                    fill = Some(Fill::Term(FilterTerm { column: column.clone(), op: o.op.into(), value: if no_value { String::new() } else { value.clone() }, ..Default::default() }));
                }
                // The select's list, under it.
                if let Some((which, at)) = self.list {
                    let (entries, chosen): (Vec<Entry>, Vec<usize>) = match which {
                        List::Column => self.all.iter().enumerate().map(|(i, c)| (Entry::Item { label: col_name(&c.name, case), hint: if c.name == *column { "✓".into() } else { String::new() }, disabled: false }, i)).unzip(),
                        List::Op => ops.iter().enumerate().map(|(i, o)| (Entry::Item { label: o.label().into(), hint: if i == *op { "✓".into() } else { String::new() }, disabled: false }, i)).unzip(),
                    };
                    if let Some(picked) = kit::menu(ui, p, id("list"), at, &entries) {
                        self.list = None;
                        match (which, picked.map(|i| chosen[i])) {
                            // Another column is another form: its operators,
                            // and the value to type again.
                            (List::Column, Some(i)) if self.all[i].name != *column => {
                                *column = self.all[i].name.clone();
                                *op = 0;
                                value.clear();
                                self.focus = true;
                            }
                            (List::Op, Some(i)) => {
                                *op = i;
                                self.focus = true;
                            }
                            _ => {}
                        }
                    }
                }
                bottom
            }
            // A box per column, in a grid that scrolls on
            // its own past 180 px.
            Form::Columns { ticked, scroll } => {
                let cols = ((w + 10.0) / 170.0).floor().max(1.0);
                let cw = (w - 10.0 * (cols - 1.0)) / cols;
                let cols = cols as usize;
                let rows = self.all.len().div_ceil(cols);
                let full = rows as f32 * 22.4 + rows.saturating_sub(1) as f32 * 2.0;
                let view = Rect::from_min_size(pos2(x, top), vec2(w, full.min(180.0)));
                if ui.rect_contains_pointer(view) {
                    *scroll -= ui.input(|i| i.smooth_scroll_delta.y);
                }
                *scroll = scroll.clamp(0.0, (full - view.height()).max(0.0));
                let clip = painter.with_clip_rect(view.intersect(painter.clip_rect()));
                for (i, c) in self.all.iter().enumerate() {
                    let at = pos2(x + (i % cols) as f32 * (cw + 10.0), top - *scroll + (i / cols) as f32 * 24.4);
                    let pick = Rect::from_min_size(at, vec2(cw, 22.4));
                    let resp = ui.interact(pick.intersect(view), id("pick").with(i), Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        ticked[i] = !ticked[i];
                    }
                    kit::check(&clip, p, Rect::from_min_size(at + vec2(0.0, 2.0), vec2(13.0, 13.0)), ticked[i]);
                    let tw = if c.r#type.is_empty() { 0.0 } else { painter.layout_no_wrap(c.r#type.clone(), sans(11.0, 400), p.text_faint).size().x + 6.0 };
                    let font = mono(12.0, 400);
                    let name = super::canvas::truncate(&col_name(&c.name, case), cw - 19.0 - tw, |t| painter.layout_no_wrap(t.into(), font.clone(), p.text).size().x);
                    clip.text(at + vec2(19.0, 3.0 + 12.0 * 1.45 / 2.0), Align2::LEFT_CENTER, name, font, p.text);
                    clip.text(pos2(pick.right(), at.y + 4.0 + 11.0 * 1.45 / 2.0), Align2::RIGHT_CENTER, &c.r#type, sans(11.0, 400), p.text_faint);
                }
                let note = tr("Only the ticked columns are read: the reading is lighter.", "Seules les colonnes cochées sont lues : la lecture est plus légère.");
                let g = super::sample::wrapped(painter, kit::unbreakable(note), sans(11.0, 400), p.text_faint, w, 11.0 * 1.45);
                let items = [(primary_w(tr("Read these columns", "Lire ces colonnes")), 0.0, 20.0), (kit::tiny_width(painter, p, tr("All", "Toutes")), 0.0, 20.0), (kit::tiny_width(painter, p, tr("Cancel", "Annuler")), 0.0, 20.0), (g.size().x, 0.0, g.size().y)];
                let (r, bottom) = flex(x, view.bottom() + 6.0, w, &items);
                if kit::tiny_primary(ui, painter, p, r[0], id("read"), tr("Read these columns", "Lire ces colonnes")) {
                    let names: Vec<String> = self.all.iter().zip(ticked.iter()).filter(|(_, t)| **t).map(|(c, _)| c.name.clone()).collect();
                    if names.is_empty() {
                        self.note = (tr("At least one column.", "Au moins une colonne.").into(), true);
                    } else {
                        fill = Some(Fill::Columns(names));
                    }
                }
                if kit::tiny(ui, painter, p, r[1], id("all"), tr("All", "Toutes"), false) {
                    fill = Some(Fill::Columns(self.all.iter().map(|c| c.name.clone()).collect()));
                }
                if kit::tiny(ui, painter, p, r[2], id("cancel"), tr("Cancel", "Annuler"), false) {
                    fill = Some(Fill::Close);
                }
                painter.galley(r[3].min, g, p.text_faint);
                bottom
            }
            // The draw armed, not sent — at random, the
            // source reads the whole dataset, or the whole filtered table,
            // to pick a hundred rows.
            Form::Random => {
                let filtered = !self.spec.filter.is_empty();
                let (text, warn) = if !self.queryable && filtered {
                    let why = if self.query_note.is_empty() { tr("the database cannot be queried directly", "la base ne peut pas être interrogée directement") } else { &self.query_note };
                    (tr(format!("A random draw is impossible with a filter here: {why}, and DSS does not say whether it draws before or after filtering."), format!("Tirage au hasard impossible avec un filtre ici : {why}, et DSS ne dit pas s'il tire avant ou après avoir filtré.")), true)
                } else if self.queryable {
                    let what = if filtered { tr("every row that passes the filter", "toutes les lignes qui passent le filtre") } else { tr("the whole table", "toute la table") };
                    (tr(format!("The database will sort {what} at random to keep a hundred. On a big table, it is long."), format!("La base va trier {what} au hasard pour en garder cent. Sur une grosse table, c'est long.")), false)
                } else {
                    (tr("DSS will read the whole dataset to draw a hundred rows from it. On a big table, it is long.", "DSS va lire tout le dataset pour en tirer cent lignes. Sur une grosse table, c'est long.").into(), false)
                };
                let color = if warn { p.warn } else { p.text_dim };
                let mut job = egui::text::LayoutJob::single_section(kit::unbreakable(&text), egui::TextFormat { font_id: sans(12.0, 400), color, line_height: Some(18.0), extra_letter_spacing: kit::TRACK, ..Default::default() });
                job.wrap.max_width = w;
                let g = painter.layout_job(job);
                let mut items = vec![(g.size().x, 0.0, g.size().y)];
                if warn {
                    items.push((kit::tiny_width(painter, p, tr("Close", "Fermer")), 0.0, 20.0));
                } else {
                    items.extend([(primary_w(tr("Draw at random", "Tirer au hasard")), 0.0, 20.0), (kit::tiny_width(painter, p, tr("Cancel", "Annuler")), 0.0, 20.0)]);
                }
                let (r, bottom) = flex(x, top, w, &items);
                painter.galley(r[0].min, g, color);
                if warn {
                    if kit::tiny(ui, painter, p, r[1], id("cancel"), tr("Close", "Fermer"), false) {
                        fill = Some(Fill::Close);
                    }
                } else {
                    if kit::tiny_primary(ui, painter, p, r[1], id("draw"), tr("Draw at random", "Tirer au hasard")) {
                        fill = Some(Fill::Draw);
                    }
                    if kit::tiny(ui, painter, p, r[2], id("cancel"), tr("Cancel", "Annuler"), false) {
                        fill = Some(Fill::Close);
                    }
                }
                bottom
            }
        };
        (bottom, fill)
    }

    /// The ⋯ menu, while it is open, or the instances it
    /// offers to compare with.
    fn more_ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette) {
        if let Some(at) = self.against {
            let entries: Vec<Entry> = std::iter::once(Entry::Head(tr("Compare the rows with", "Comparer les lignes à").into())).chain(self.targets.iter().map(Entry::item)).collect();
            if let Some(picked) = kit::menu(ui, p, ui.make_persistent_id("smp-against"), at, &entries) {
                self.against = None;
                if let Some(i) = picked {
                    let to = self.targets[i - 1].clone();
                    self.compare(server, ui.ctx(), &to, "");
                }
            }
            return;
        }
        let Some(at) = self.more else { return };
        let rows = self.got.as_ref().and_then(|g| g.1.as_ref().ok());
        let all = self.all.len();
        let shown = if self.spec.columns.is_empty() { all } else { self.spec.columns.len() };
        let entries = [
            Entry::Head(tr("This dataset's rows", "Lignes de ce dataset").into()),
            Entry::Item { label: tr("Columns shown…", "Colonnes affichées…").into(), hint: format!("{shown}/{all}"), disabled: false },
            Entry::item(if self.spec.random { tr("New random draw", "Nouveau tirage au hasard") } else { tr("Draw at random…", "Tirer au hasard…") }),
            Entry::Item { label: tr("Count the rows", "Compter les lignes").into(), hint: String::new(), disabled: !self.queryable },
            Entry::Item { label: tr("Copy the rows (TSV)", "Copier les lignes (TSV)").into(), hint: String::new(), disabled: rows.is_none_or(|r| r.sample.rows.is_empty()) },
        ]
        .into_iter()
        .chain(match &self.targets[..] {
            [] => vec![],
            [one] => vec![Entry::Sep, Entry::item(tr(format!("Compare the data with {one}"), format!("Comparer les données à {one}")))],
            _ => vec![Entry::Sep, Entry::item(tr("Compare the data with…", "Comparer les données à…"))],
        })
        .collect::<Vec<_>>();
        let Some(picked) = kit::menu(ui, p, ui.make_persistent_id("smp-more-menu"), at, &entries) else { return };
        self.more = None;
        let ctx = ui.ctx().clone();
        match picked {
            Some(6) if self.targets.len() == 1 => {
                let one = self.targets[0].clone();
                self.compare(server, &ctx, &one, "");
            }
            Some(6) => self.against = Some(at),
            Some(1) => {
                let on: Vec<bool> = self.all.iter().map(|c| self.spec.columns.is_empty() || self.spec.columns.contains(&c.name)).collect();
                self.open_form(Form::Columns { ticked: on, scroll: 0.0 });
            }
            Some(2) if self.spec.random => self.load(server, &ctx),
            Some(2) => self.open_form(Form::Random),
            Some(3) => self.run_count(server, &ctx),
            Some(4) => {
                let Some(r) = rows else { return };
                let (n, cut) = (r.sample.rows.len(), r.sample.cut.len());
                let s = |k: usize| if k > 1 { "s" } else { "" };
                let mut said = tr(format!("{n} row{} copied", s(n)), format!("{n} ligne{} copiée{}", s(n), s(n)));
                if cut > 0 {
                    let c = s(cut);
                    said += &tr(format!(" — {cut} value{c} cut for display, copied as is"), format!(" — {cut} valeur{c} coupée{c} à l'affichage, copiée{c} telle{c} quelle{c}"));
                }
                ctx.copy_text(self.sample.tsv(&r.sample));
                self.note = (said + ".", false);
            }
            _ => {}
        }
    }
}

/// What a chip's cross takes back.
#[derive(Clone, Copy)]
enum Unset {
    All,
    Filter(usize),
    Sort,
    Random,
    Columns,
}

/// The read's chips, wrapping, "Remove all" after more than one; answers
/// where they end and which cross was pressed.
fn chip_bar(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, left: f32, top: f32, w: f32, chips: &[(String, Unset)]) -> (f32, Option<Unset>) {
    let (x0, right) = (left, left + w);
    let (mut x, mut y) = (x0, top);
    let mut pressed = None;
    let font = mono(12.0, 400);
    let mut place = |cw: f32| {
        if x > x0 && x + cw > right {
            x = x0;
            y += 20.0 + 4.0;
        }
        let at = pos2(x, y);
        x += cw + 4.0;
        at
    };
    for (k, (label, what)) in chips.iter().enumerate() {
        let text = super::canvas::truncate(label, 280.0, |t| painter.layout_no_wrap(t.into(), font.clone(), p.text).size().x);
        let tw = painter.layout_no_wrap(text.clone(), font.clone(), p.text).size().x;
        let cw = 1.0 + 8.0 + tw + 2.0 + 16.0 + 2.0 + 1.0;
        let r = Rect::from_min_size(place(cw), vec2(cw, 20.0));
        painter.rect(r, 10.0, p.accent_soft, Stroke::new(1.0, p.accent.gamma_multiply(0.45)), egui::StrokeKind::Inside);
        painter.text(pos2(r.left() + 9.0, r.center().y), Align2::LEFT_CENTER, text, font.clone(), p.text);
        let xr = Rect::from_center_size(pos2(r.right() - 3.0 - 8.0, r.center().y), vec2(16.0, 16.0));
        let id = ui.make_persistent_id(("smp-chip", k));
        let resp = ui.interact(xr, id, Sense::click());
        if resp.hovered() {
            painter.rect_filled(xr, 8.0, p.bg_hover);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        painter.text(xr.center(), Align2::CENTER_CENTER, "×", mono(12.0, 400), if resp.hovered() { p.text } else { p.text_dim });
        if resp.clicked() {
            pressed = Some(*what);
        }
    }
    if chips.len() > 1 {
        let label = tr("Remove all", "Tout retirer");
        let bw = kit::tiny_width(painter, p, label);
        let r = Rect::from_min_size(place(bw), vec2(bw, 20.0));
        if kit::tiny(ui, painter, p, r, ui.make_persistent_id("smp-unset-all"), label, false) {
            pressed = Some(Unset::All);
        }
    }
    (y + 20.0, pressed)
}

/// A form in the bar.
enum Form {
    /// The column, the operator's place among the column's, the value.
    Filter { column: String, op: usize, value: String },
    /// Each column of the dataset, ticked or not, and the grid's scroll.
    Columns { ticked: Vec<bool>, scroll: f32 },
    Random,
}

/// The filter form's two selects.
#[derive(Clone, Copy)]
enum List {
    Column,
    Op,
}

/// What a form asks of the read.
enum Fill {
    Term(FilterTerm),
    Columns(Vec<String>),
    Draw,
    Close,
}

enum Count {
    Reading(Task<Result<i64, String>>),
    Got(i64),
    Failed,
}

/// `flex-wrap: wrap` from (`x`, `top`) in `w`, 6 px apart either way:
/// items are (basis, grow, height), each line's room left shared by grow
/// and its items centred on it. Answers their places and where it ends.
fn flex(x: f32, top: f32, w: f32, items: &[(f32, f32, f32)]) -> (Vec<Rect>, f32) {
    let mut out = Vec::with_capacity(items.len());
    let (mut start, mut y) = (0, top);
    while start < items.len() {
        let (mut end, mut used) = (start + 1, items[start].0.min(w));
        while end < items.len() && used + 6.0 + items[end].0 <= w {
            used += 6.0 + items[end].0;
            end += 1;
        }
        let line = &items[start..end];
        let grow: f32 = line.iter().map(|i| i.1).sum();
        let h = line.iter().map(|i| i.2).fold(0.0, f32::max);
        let mut ix = x;
        for &(basis, g, ih) in line {
            let iw = basis.min(w) + if grow > 0.0 { (w - used) * g / grow } else { 0.0 };
            out.push(Rect::from_min_size(pos2(ix, y + (h - ih) / 2.0), vec2(iw, ih)));
            ix += iw + 6.0;
        }
        (start, y) = (end, y + h + 6.0);
    }
    (out, y - 6.0)
}

/// Thousands set apart by a narrow no-break
/// space.
fn thousands(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_read_as_french_writes_them() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1\u{202f}000");
        assert_eq!(thousands(-1234567), "-1\u{202f}234\u{202f}567");
    }

    #[test]
    fn a_line_shares_its_room_and_the_rest_wraps() {
        // The filter form at 440: the buttons go under, 30 px shared 1:2.
        let (r, bottom) = flex(0.0, 0.0, 440.0, &[(140.0, 1.0, 26.0), (118.0, 0.0, 26.0), (140.0, 2.0, 26.0), (49.0, 0.0, 20.0), (60.0, 0.0, 20.0)]);
        assert_eq!((r[0].width(), r[2].left(), r[2].width()), (150.0, 280.0, 160.0));
        assert_eq!((r[3].top(), r[4].left(), bottom), (32.0, 55.0, 52.0));
    }
}
