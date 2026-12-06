// A dataset's rows, in the dataset panel's Data view.
//
// What is on screen is always the answer to one read, and the read is what
// the chips above the table describe: the filter, the search, the order, a
// draw at random, the columns left out. Every change to it is a new read —
// the server decides where it goes (the table's own database when it can be
// asked, DSS's data endpoint otherwise) and says which, and this module only
// keeps the spec, draws the answer, and offers what can be asked next.
//
// Two things are not reads. Sorting the rows read and pinning a column are
// arrangements of what is already here, and say so; a comparison with another
// instance takes the table's place until it is left.

import { tr } from "./i18n.js";
import { api, colName, escapeHTML } from "./api.js";
import { copy, rowsAsTSV, sampleHTML, wireSample } from "./sample.js";
import { skeleton } from "./skeleton.js";

let box = null;
let openMenu = null;
let instancesToCompare = () => [];
let setNote = () => {};

// Which dataset, and what is asked of it.
let target = null; // { instance, project, name }
let spec = emptySpec();
// The last answer, keyed by the spec it answered: a read is only reused for
// the very question it was.
let read = null;
// What the forms offer, from the last read that came back — kept apart so
// that a read that failed still leaves a filter to fix.
let shape = null;
// Arrangements of the rows on screen; the open form, if any (« filter »,
// « columns », « random »); the count and the comparison asked for.
let localSort = null;
let pinned = "";
let form = null;
let formColumn = "";
let count = null;
let diff = null;

function emptySpec() {
  return { filter: [], columns: [], sort: null, random: false };
}

export function initRows(options) {
  box = options.box;
  openMenu = options.openMenu || openMenu;
  instancesToCompare = options.instancesToCompare || instancesToCompare;
  setNote = options.setNote || setNote;
  box.addEventListener("click", onClick);
  box.addEventListener("change", onChange);
  box.addEventListener("submit", onSubmit);
  box.addEventListener("keydown", onKeydown);
  // The table redraws its own headings; the chips and the form name columns too.
  document.addEventListener("legato:names", () => {
    if (diff) renderDiff();
    else if (read && !read.loading && !read.error) renderBar();
  });
}

// resetRows forgets everything about the dataset: the panel moved to another.
export function resetRows() {
  target = null;
  spec = emptySpec();
  read = null;
  shape = null;
  localSort = null;
  pinned = "";
  form = null;
  count = null;
  diff = null;
}

// showRows draws the rows of a dataset, reading them if they are not here.
export function showRows(t) {
  if (!target || target.name !== t.name || target.project !== t.project || target.instance !== t.instance) {
    resetRows();
    target = t;
  }
  if (diff) return renderDiff();
  load();
}

function specKey() {
  return JSON.stringify(spec);
}

// The spec as sent: empty parts left out, so that a plain read stays the
// plain read the server knows best.
function wireSpec() {
  const out = {};
  if (spec.filter.length) out.filter = spec.filter;
  if (spec.columns.length) out.columns = spec.columns;
  if (spec.sort) out.sort = spec.sort;
  if (spec.random) out.random = true;
  return Object.keys(out).length ? JSON.stringify(out) : "";
}

async function load({ again = false } = {}) {
  const key = specKey();
  if (!again && read && read.key === key && !read.error && !read.loading) {
    render();
    return;
  }
  const t = target;
  read = { key, loading: true };
  render();
  try {
    const res = await api("/api/dataset/data", { ...t, spec: wireSpec() });
    if (target !== t || read.key !== key) return;
    read = { key, res };
    shape = { all: res.allColumns || res.columns || [], columns: res.columns || [], profiles: res.profiles || [],
      operators: res.operators || {}, queryable: !!res.queryable, queryNote: res.queryNote || "" };
  } catch (err) {
    if (target !== t || read.key !== key) return;
    read = { key, error: err.hint ? `${err.message} — ${err.hint}` : err.message };
  }
  render();
}

// ---- drawing ----

function render() {
  if (!box || !read) return;
  const bar = barHTML();
  if (read.loading) {
    box.innerHTML = bar + `<div class="ed-note">${escapeHTML(loadingText())}</div>` + skeleton("table");
    focusForm();
    return;
  }
  if (read.error) {
    box.innerHTML = bar + `<div class="ed-note warn">${escapeHTML(read.error)}</div>`;
    setNote(spec.filter.length || spec.random || spec.sort ? tr("Reading impossible: remove or fix what is asked.", "Lecture impossible : retirer ou corriger ce qui est demandé.") : tr("Reading impossible.", "Lecture impossible."), "warn");
    focusForm();
    return;
  }
  const res = read.res;
  const f = res.filter;
  // A filter that was not applied, or a read that could not go where it
  // should have, is said above the rows, not in the notes under them: these
  // rows are not the ones the chips describe.
  const warn = [];
  if (f && f.ignored) warn.push(res.notes[0]);
  if (res.source && res.source.fallback && (spec.filter.length || spec.sort || spec.random)) {
    warn.push(tr(`Read through DSS rather than in the database: ${res.source.fallback}.`, `Lu par DSS plutôt que dans la base : ${res.source.fallback}.`));
  }
  const shown = f && f.ignored ? { ...res, notes: res.notes.slice(1) } : res;
  const sort = serverSort(res) || localSort;
  box.innerHTML = bar +
    warn.map((w) => `<div class="ed-note warn">${escapeHTML(w)}</div>`).join("") +
    sampleHTML(shown, { head: headText(res), sort, tools: toolsHTML(), pinned, tail: countText() }) +
    sentHTML(res.source);
  wireSample(box, shown, {
    openMenu,
    sort,
    pinned,
    notify: setNote,
    onSort: (s) => { localSort = s; },
    onFilter: addTerm,
    onCompose: (column) => openForm("filter", column),
    onServerSort: shape && shape.queryable ? setServerSort : null,
    onHide: hideColumn,
    onPin: (column) => { pinned = column; render(); },
  });
  if (f && f.ignored) setNote(tr("Filter not applied by this instance.", "Filtre non appliqué par cette instance."), "warn");
  else setNote(res.source && res.source.kind === "sql"
    ? (res.source.direct
      ? tr(`Read-only · read by ${res.source.direct}, instead of ${res.source.connection} in DSS.`, `Lecture seule · lu par ${res.source.direct}, à la place de ${res.source.connection} dans DSS.`)
      : tr(`Read-only · read in the database, on ${res.source.connection}.`, `Lecture seule · lu dans la base, sur ${res.source.connection}.`))
    : tr(`Read-only · read through DSS${res.source && res.source.why ? ` (not directly: ${res.source.why})` : ""}.`, `Lecture seule · lu par DSS${res.source && res.source.why ? ` (pas en direct : ${res.source.why})` : ""}.`), "");
  focusForm();
}

function loadingText() {
  const name = target.name;
  if (spec.random) return tr(`Drawing rows of ${name} at random…`, `Tirage de lignes de ${name} au hasard…`);
  if (spec.filter.length) return tr(`Reading the first rows of ${name} that pass the filter…`, `Lecture des premières lignes de ${name} qui passent le filtre…`);
  if (spec.sort) return tr(`Reading ${name} sorted by ${colName(spec.sort.column)}…`, `Lecture de ${name} trié par ${colName(spec.sort.column)}…`);
  return tr(`Reading the first rows of ${name}…`, `Lecture des premières lignes de ${name}…`);
}

// serverSort is the order the database applied, as the table marks it.
function serverSort(res) {
  if (!res.sorted) return null;
  const col = (res.columns || []).findIndex((c) => c.name === res.sorted.column);
  return col < 0 ? null : { col, dir: res.sorted.desc ? "desc" : "asc", server: true };
}

function headText(res) {
  if (res.random) return tr("At random", "Au hasard");
  if (res.filter) return res.filter.ignored ? tr("Not filtered", "Non filtrées") : res.source.kind === "sql" ? tr("Filtered by the database", "Filtrées par la base") : tr("Filtered by DSS", "Filtrées par DSS");
  return "";
}

// countText is the count asked for, after the rows' own: it is a statement
// about the whole dataset, and only about the filter it was asked with.
function countText() {
  if (!count || count.key !== JSON.stringify(spec.filter)) return "";
  if (count.loading) return tr("counting…", "comptage…");
  if (count.error) return tr("count impossible", "comptage impossible");
  return `${count.n.toLocaleString("fr-FR")} ${spec.filter.length ? tr("pass the filter", "passent le filtre") : tr("in all", "au total")}`;
}

function toolsHTML() {
  if (!shape) return "";
  return `<span class="smp-tools">` +
    `<form class="smp-search" data-rows-search><input class="input" data-rows-search-val placeholder="${tr("Search…", "Chercher…")}"
      spellcheck="false" autocomplete="off" title="${tr("In every text column, over the whole dataset (Enter)", "Dans toutes les colonnes texte, sur tout le dataset (Entrée)")}"></form>` +
    `<button class="btn btn-tiny" type="button" data-rows="filter" title="${tr("A filter evaluated on the whole dataset", "Un filtre évalué sur tout le dataset")}">${tr("+ Filter", "+ Filtre")}</button>` +
    `<button class="btn btn-tiny smp-more" type="button" data-rows="more" aria-label="${tr("More actions on the rows", "Plus d'actions sur les lignes")}">⋯</button>` +
    `</span>`;
}

// sentHTML is what went to the source, folded under the rows: what to read
// when the rows are not the ones expected.
function sentHTML(src) {
  if (!src) return "";
  if (src.kind === "sql") {
    return tr(`<details class="smp-sent"><summary>Query sent to ${escapeHTML(src.direct || `${src.connection} (${src.type})`)}</summary>`, `<details class="smp-sent"><summary>Requête envoyée à ${escapeHTML(src.direct || `${src.connection} (${src.type})`)}</summary>`) +
      `<pre>${escapeHTML(src.sql)}</pre></details>`;
  }
  const parts = [];
  if (src.formula) parts.push(`filter = ${src.formula}`);
  if (src.sampling) parts.push(`sampling = ${src.sampling}`);
  if (!parts.length) return "";
  return tr(`<details class="smp-sent"><summary>Parameters sent to DSS</summary><pre>${escapeHTML(parts.join("\n"))}</pre></details>`, `<details class="smp-sent"><summary>Paramètres envoyés à DSS</summary><pre>${escapeHTML(parts.join("\n"))}</pre></details>`);
}

// ---- the bar: what was asked, and the forms that change it ----

function opsFor(column) {
  const c = (shape?.all || []).find((x) => x.name === column);
  return (shape?.operators || {})[c && c.numeric ? "num" : "text"] || [];
}

function termLabel(t) {
  if (t.op === "search") return tr(`« ${t.value} » in the text`, `« ${t.value} » dans le texte`);
  const op = opsFor(t.column).find((o) => o.op === t.op);
  return `${colName(t.column)} ${op ? op.label : t.op}${op && op.noValue ? "" : ` ${t.value ?? ""}`}`;
}

function chip(label, act, title = "") {
  return `<span class="smp-chip"${title ? ` title="${escapeHTML(title)}"` : ""}><span class="smp-chip-text">${escapeHTML(label)}</span>` +
    `<button class="smp-chip-x" type="button" data-unset="${escapeHTML(act)}" aria-label="${tr("Remove", "Retirer")}">×</button></span>`;
}

function barHTML() {
  if (!shape) return `<div class="smp-filter"></div>`;
  const chips = spec.filter.map((t, i) => chip(termLabel(t), "filter:" + i));
  if (spec.sort) chips.push(chip(tr(`sorted by ${colName(spec.sort.column)} ${spec.sort.desc ? "↓" : "↑"}`, `trié par ${colName(spec.sort.column)} ${spec.sort.desc ? "↓" : "↑"}`), "sort", tr("Sorted by the database, on the whole dataset", "Trié par la base, sur tout le dataset")));
  if (spec.random) chips.push(chip(tr("at random", "au hasard"), "random"));
  if (spec.columns.length) {
    const hidden = shape.all.length - spec.columns.length;
    chips.push(chip(tr(`${hidden} column${hidden > 1 ? "s" : ""} hidden`, `${hidden} colonne${hidden > 1 ? "s" : ""} masquée${hidden > 1 ? "s" : ""}`), "columns"));
  }
  if (chips.length > 1) {
    chips.push(tr(`<button class="btn btn-tiny btn-quiet" type="button" data-unset="all">Remove all</button>`, `<button class="btn btn-tiny btn-quiet" type="button" data-unset="all">Tout retirer</button>`));
  }
  const body = formHTML();
  if (!chips.length && !body) return `<div class="smp-filter"></div>`;
  return `<div class="smp-filter">` + (chips.length ? `<div class="smp-chips">${chips.join("")}</div>` : "") + body + `</div>`;
}

function formHTML() {
  if (form === "filter") return filterFormHTML();
  if (form === "columns") return columnsFormHTML();
  if (form === "random") return randomFormHTML();
  return "";
}

function filterFormHTML() {
  const cols = shape.all;
  const column = formColumn || cols[0]?.name || "";
  const ops = opsFor(column);
  const j = shape.columns.findIndex((c) => c.name === column);
  // The column's frequent values, from the rows read, as suggestions: the
  // value most likely to be typed is one already seen.
  const top = ((shape.profiles || [])[j]?.top || [])
    .map((t) => `<option value="${escapeHTML(t.value)}"></option>`).join("");
  return `<form class="smp-compose" data-form="filter">` +
    `<select class="input smp-compose-col" data-filter-col aria-label="${tr("Column", "Colonne")}">` +
    cols.map((c) => `<option value="${escapeHTML(c.name)}"${c.name === column ? " selected" : ""}>${escapeHTML(colName(c.name))}</option>`).join("") +
    `</select>` +
    `<select class="input smp-compose-op" data-filter-op aria-label="${tr("Operator", "Opérateur")}">` +
    ops.map((o) => `<option value="${escapeHTML(o.op)}" data-novalue="${o.noValue ? 1 : ""}">${escapeHTML(o.label)}</option>`).join("") +
    `</select>` +
    `<input class="input mono smp-compose-val" data-filter-val list="smp-compose-top" spellcheck="false" autocomplete="off" placeholder="valeur">` +
    `<datalist id="smp-compose-top">${top}</datalist>` +
    tr(`<button class="btn btn-tiny btn-primary" type="submit">Filter</button>`, `<button class="btn btn-tiny btn-primary" type="submit">Filtrer</button>`) +
    tr(`<button class="btn btn-tiny btn-quiet" type="button" data-rows="cancel">Cancel</button>`, `<button class="btn btn-tiny btn-quiet" type="button" data-rows="cancel">Annuler</button>`) +
    `</form>`;
}

function columnsFormHTML() {
  const shown = new Set(spec.columns.length ? spec.columns : shape.all.map((c) => c.name));
  const boxes = shape.all.map((c) =>
    `<label class="smp-pick"><input type="checkbox" value="${escapeHTML(c.name)}"${shown.has(c.name) ? " checked" : ""}>` +
    `<span>${escapeHTML(colName(c.name))}</span><span class="smp-type">${escapeHTML(c.type || "")}</span></label>`).join("");
  return `<form class="smp-columns" data-form="columns">` +
    `<div class="smp-picks">${boxes}</div>` +
    `<div class="smp-form-actions">` +
    tr(`<button class="btn btn-tiny btn-primary" type="submit">Read these columns</button>`, `<button class="btn btn-tiny btn-primary" type="submit">Lire ces colonnes</button>`) +
    tr(`<button class="btn btn-tiny btn-quiet" type="button" data-rows="all-columns">All</button>`, `<button class="btn btn-tiny btn-quiet" type="button" data-rows="all-columns">Toutes</button>`) +
    tr(`<button class="btn btn-tiny btn-quiet" type="button" data-rows="cancel">Cancel</button>`, `<button class="btn btn-tiny btn-quiet" type="button" data-rows="cancel">Annuler</button>`) +
    tr(`<span class="smp-form-note">Only the ticked columns are read: the reading is lighter.</span>`, `<span class="smp-form-note">Seules les colonnes cochées sont lues : la lecture est plus légère.</span>`) +
    `</div></form>`;
}

// The draw is armed, not sent: drawing at random means the source reads the
// whole dataset — or the whole filtered table — to pick a hundred rows.
function randomFormHTML() {
  const sql = shape.queryable;
  if (!sql && spec.filter.length) {
    return tr(`<div class="smp-arm warn">A random draw is impossible with a filter here: ${escapeHTML(shape.queryNote || "the database cannot be queried directly")}, `, `<div class="smp-arm warn">Tirage au hasard impossible avec un filtre ici : ${escapeHTML(shape.queryNote || "la base ne peut pas être interrogée directement")}, `) +
      tr(`and DSS does not say whether it draws before or after filtering. `, `et DSS ne dit pas s'il tire avant ou après avoir filtré. `) +
      tr(`<button class="btn btn-tiny btn-quiet" type="button" data-rows="cancel">Close</button></div>`, `<button class="btn btn-tiny btn-quiet" type="button" data-rows="cancel">Fermer</button></div>`);
  }
  const what = sql
    ? tr(`The database will sort ${spec.filter.length ? "every row that passes the filter" : "the whole table"} at random to keep a hundred.`, `La base va trier ${spec.filter.length ? "toutes les lignes qui passent le filtre" : "toute la table"} au hasard pour en garder cent.`)
    : tr("DSS will read the whole dataset to draw a hundred rows from it.", "DSS va lire tout le dataset pour en tirer cent lignes.");
  return tr(`<div class="smp-arm">${escapeHTML(what)} On a big table, it is long. `, `<div class="smp-arm">${escapeHTML(what)} Sur une grosse table, c'est long. `) +
    tr(`<button class="btn btn-tiny btn-primary" type="button" data-rows="draw">Draw at random</button>`, `<button class="btn btn-tiny btn-primary" type="button" data-rows="draw">Tirer au hasard</button>`) +
    tr(`<button class="btn btn-tiny btn-quiet" type="button" data-rows="cancel">Cancel</button></div>`, `<button class="btn btn-tiny btn-quiet" type="button" data-rows="cancel">Annuler</button></div>`);
}

function openForm(kind, column = "") {
  form = kind;
  formColumn = column;
  focusWanted = true;
  renderBar();
}

function closeForm() {
  form = null;
  renderBar();
}

// renderBar redraws the bar alone: opening a form must not throw away the
// table's scroll and the arrangement on it.
function renderBar() {
  const bar = box.querySelector(".smp-filter");
  if (!bar) return render();
  bar.outerHTML = barHTML();
  focusForm();
}

let focusWanted = false;
function focusForm() {
  if (!focusWanted) return;
  focusWanted = false;
  const target = box.querySelector("[data-filter-val]:not([hidden]), [data-filter-op], .smp-picks input, [data-rows='draw']");
  target?.focus();
}

// ---- changing the read ----

function addTerm(term) {
  const same = (t) => t.column === term.column && t.op === term.op && (t.value ?? "") === (term.value ?? "");
  if (!spec.filter.some(same)) spec = { ...spec, filter: [...spec.filter, term] };
  form = null;
  localSort = null;
  load();
}

function setServerSort(sort) {
  spec = { ...spec, sort, random: false };
  localSort = null;
  load();
}

function hideColumn(name) {
  const shown = spec.columns.length ? spec.columns : shape.all.map((c) => c.name);
  const next = shown.filter((c) => c !== name);
  if (!next.length) return;
  setColumns(next);
}

function setColumns(names) {
  // Every column is no column list at all: the read the server knows best.
  const all = names.length === shape.all.length;
  spec = { ...spec, columns: all ? [] : names };
  if (pinned && !names.includes(pinned)) pinned = "";
  localSort = null;
  form = null;
  load();
}

function unset(what) {
  if (what === "all") spec = emptySpec();
  else if (what === "sort") spec = { ...spec, sort: null };
  else if (what === "random") spec = { ...spec, random: false };
  else if (what === "columns") spec = { ...spec, columns: [] };
  else if (what.startsWith("filter:")) {
    const i = Number(what.slice(7));
    spec = { ...spec, filter: spec.filter.filter((_, k) => k !== i) };
  }
  localSort = null;
  load();
}

// ---- the ⋯ menu ----

function moreItems(x, y) {
  const res = read && read.res;
  const all = shape ? shape.all.length : 0;
  const shownCols = spec.columns.length || all;
  const targets = instancesToCompare();
  const items = [
    { head: tr("This dataset's rows", "Lignes de ce dataset") },
    { label: tr("Columns shown…", "Colonnes affichées…"), hint: `${shownCols}/${all}`, run: () => openForm("columns") },
    { label: spec.random ? tr("New random draw", "Nouveau tirage au hasard") : tr("Draw at random…", "Tirer au hasard…"),
      run: () => (spec.random ? load({ again: true }) : openForm("random")) },
    { label: tr("Count the rows", "Compter les lignes"), disabled: !shape || !shape.queryable,
      title: shape && shape.queryable ? tr("COUNT(*) in the database, with the filter", "COUNT(*) dans la base, avec le filtre") : `Comptage impossible : ${shape?.queryNote || ""}`,
      run: runCount },
    { label: tr("Copy the rows (TSV)", "Copier les lignes (TSV)"), disabled: !res || !(res.rows || []).length,
      title: tr("The rows and columns shown, in the order shown, to paste into a spreadsheet", "Les lignes et colonnes affichées, dans l'ordre affiché, à coller dans un tableur"),
      run: copyRows },
  ];
  if (targets.length === 1) {
    items.push({ sep: true }, { label: tr(`Compare the data with ${targets[0].name}`, `Comparer les données à ${targets[0].name}`), run: () => compareTo(targets[0].name) });
  } else if (targets.length > 1) {
    items.push({ sep: true }, { label: tr("Compare the data with…", "Comparer les données à…"), run: () => openMenu({ x, y, items: [
      { head: tr("Compare the rows with", "Comparer les lignes à") },
      ...targets.map((inst) => ({ label: inst.name, title: inst.url, run: () => compareTo(inst.name) })),
    ] }) });
  }
  return items;
}

async function runCount() {
  const key = JSON.stringify(spec.filter);
  const t = target;
  count = { key, loading: true };
  refreshHead();
  try {
    const res = await api("/api/dataset/count", { ...t, spec: spec.filter.length ? JSON.stringify({ filter: spec.filter }) : "" });
    if (target !== t || !count || count.key !== key) return;
    count = { key, n: res.count, sql: res.sql };
  } catch (err) {
    if (target !== t || !count || count.key !== key) return;
    count = { key, error: err.message };
    setNote(`Comptage impossible : ${err.message}`, "warn");
  }
  refreshHead();
}

function refreshHead() {
  const el = box.querySelector(".smp-count");
  if (!el || !read || !read.res) return;
  const res = read.res;
  const rows = res.rows || [];
  const n = rows.length
    ? `${rows.length} ${tr("row", "ligne")}${rows.length > 1 ? "s" : ""}${res.more ? tr(", and more after", ", et d'autres après") : ""}`
    : tr("No rows", "Aucune ligne");
  el.textContent = [headText(res), n, countText()].filter(Boolean).join(" · ");
}

function copyRows() {
  const res = read.res;
  const sort = serverSort(res) || localSort;
  const n = (res.rows || []).length;
  const cut = (res.cut || []).length;
  copy(rowsAsTSV(res, sort), setNote,
    tr(`${n} row${n > 1 ? "s" : ""} copied${cut ? ` — ${cut} value${cut > 1 ? "s" : ""} cut for display, copied as is` : ""}.`, `${n} ligne${n > 1 ? "s" : ""} copiée${n > 1 ? "s" : ""}${cut ? ` — ${cut} valeur${cut > 1 ? "s" : ""} coupée${cut > 1 ? "s" : ""} à l'affichage, copiée${cut > 1 ? "s" : ""} telle${cut > 1 ? "s" : ""} quelle${cut > 1 ? "s" : ""}` : ""}.`));
}

// ---- the same rows on another instance ----

async function compareTo(instance, key = "") {
  const t = target;
  diff = { instance, key, loading: true };
  renderDiff();
  try {
    const res = await api("/api/diff/data", {
      ...t, against: instance, key,
      spec: spec.filter.length ? JSON.stringify({ filter: spec.filter }) : "",
    });
    if (target !== t || !diff || diff.instance !== instance) return;
    diff = { instance, key: res.key, res };
  } catch (err) {
    if (target !== t || !diff || diff.instance !== instance) return;
    diff = { instance, key, error: err.hint ? `${err.message} — ${err.hint}` : err.message };
  }
  renderDiff();
}

const KIND = {
  changed: ["≠", tr("changed", "modifiée")],
  here: [tr("here", "ici"), tr("only here", "seulement ici")],
  there: [tr("there", "là-bas"), tr("only there", "seulement là-bas")],
  unknown: ["?", tr("unchecked", "non vérifiée")],
};

function renderDiff() {
  if (!diff) return;
  const back = tr(`<button class="btn btn-tiny" type="button" data-rows="leave-diff">← Rows</button>`, `<button class="btn btn-tiny" type="button" data-rows="leave-diff">← Lignes</button>`);
  if (diff.loading) {
    box.innerHTML = tr(`<div class="smp-head"><span class="smp-count">Comparison with ${escapeHTML(diff.instance)}…</span>${back}</div>`, `<div class="smp-head"><span class="smp-count">Comparaison à ${escapeHTML(diff.instance)}…</span>${back}</div>`) +
      tr(`<div class="ed-note">Reading the same rows on both sides, then looking on the other side for those read on one side only.</div>`, `<div class="ed-note">Lecture des mêmes lignes des deux côtés, puis recherche de l'autre côté de celles qui ne sont lues que d'un seul.</div>`);
    return;
  }
  const keys = (shape?.all || []).map((c) =>
    `<option value="${escapeHTML(c.name)}"${c.name === diff.key ? " selected" : ""}>${escapeHTML(colName(c.name))}</option>`).join("");
  const keyPick = tr(`<label class="dd-key">key <select class="input" data-diff-key>${diff.key ? "" : "<option value=''>—</option>"}${keys}</select></label>`, `<label class="dd-key">clé <select class="input" data-diff-key>${diff.key ? "" : "<option value=''>—</option>"}${keys}</select></label>`);
  if (diff.error) {
    box.innerHTML = tr(`<div class="smp-head"><span class="smp-count">Comparison with ${escapeHTML(diff.instance)}</span><span class="smp-tools">${keyPick}${back}</span></div>`, `<div class="smp-head"><span class="smp-count">Comparaison à ${escapeHTML(diff.instance)}</span><span class="smp-tools">${keyPick}${back}</span></div>`) +
      `<div class="ed-note warn">${escapeHTML(diff.error)}</div>`;
    setNote("Comparaison impossible.", "warn");
    return;
  }
  const d = diff.res;
  const cols = d.columns || [];
  const kj = cols.indexOf(d.key);
  const rows = (d.rows || []).map((r) => {
    const [mark, label] = KIND[r.kind] || ["", r.kind];
    const changed = new Set(r.changed || []);
    const cells = cols.map((_, j) => {
      if (r.kind === "changed" && changed.has(j)) {
        return `<td class="dd-chg"><span class="dd-a">${escapeHTML(r.here[j])}</span><span class="dd-b">${escapeHTML(r.there[j])}</span></td>`;
      }
      const v = (r.here || r.there || [])[j] ?? "";
      return `<td class="${j === kj ? "dd-k" : ""}${v === "" ? " empty" : ""}">${escapeHTML(v)}</td>`;
    }).join("");
    return `<tr class="dd-${r.kind}"><td class="dd-mark" title="${escapeHTML(label)}">${escapeHTML(mark)}</td>${cells}</tr>`;
  }).join("");
  const notes = [...(d.notes || [])];
  if ((d.onlyHere || []).length) notes.push(tr(`Columns only on ${d.here}, not compared: ${d.onlyHere.map(colName).join(", ")}.`, `Colonnes seulement sur ${d.here}, non comparées : ${d.onlyHere.map(colName).join(", ")}.`));
  if ((d.onlyThere || []).length) notes.push(tr(`Columns only on ${d.there}, not compared: ${d.onlyThere.map(colName).join(", ")}.`, `Colonnes seulement sur ${d.there}, non comparées : ${d.onlyThere.map(colName).join(", ")}.`));
  for (const [who, src] of [[d.here, d.sources[0]], [d.there, d.sources[1]]]) {
    if (src && src.fallback) notes.push(tr(`${who}: read through DSS — ${src.fallback}.`, `${who} : lu par DSS — ${src.fallback}.`));
  }
  box.innerHTML =
    `<div class="smp-head"><span class="smp-count">${escapeHTML(d.here)} ↔ ${escapeHTML(d.there)} · ${escapeHTML(d.summary)}</span>` +
    `<span class="smp-tools">${keyPick}${back}</span></div>` +
    (rows
      ? `<div class="smp-scroll"><table class="smp dd"><thead><tr><th class="dd-mark"></th>` +
        cols.map((c) => `<th${c === d.key ? ` class="dd-k"` : ""}>${escapeHTML(colName(c))}</th>`).join("") +
        `</tr></thead><tbody>${rows}</tbody></table></div>`
      : tr(`<div class="ed-note">The rows read are identical on both sides.</div>`, `<div class="ed-note">Les lignes lues sont identiques des deux côtés.</div>`)) +
    `<div class="dd-legend"><span class="dd-a">${escapeHTML(d.here)}</span><span class="dd-b">${escapeHTML(d.there)}</span>` +
    tr(`<span>≠ changed · here / there: only on one side · ? unchecked</span></div>`, `<span>≠ modifiée · ici / là-bas : seulement d'un côté · ? non vérifiée</span></div>`) +
    (notes.length ? `<ul class="smp-notes">${notes.map((n) => `<li>${escapeHTML(n)}</li>`).join("")}</ul>` : "");
  setNote(tr(`Read-only · ${d.summary}.`, `Lecture seule · ${d.summary}.`), d.changed || d.hereOnly || d.thereOnly ? "warn" : "");
}

// ---- events ----

function onClick(e) {
  if (!(e.target instanceof Element)) return;
  const un = e.target.closest("[data-unset]");
  if (un) {
    unset(un.dataset.unset);
    return;
  }
  const act = e.target.closest("[data-rows]")?.dataset.rows;
  if (!act) return;
  if (act === "filter") openForm("filter");
  else if (act === "cancel") closeForm();
  else if (act === "more") {
    const r = e.target.closest("[data-rows]").getBoundingClientRect();
    openMenu({ x: r.left, y: r.bottom + 6, items: moreItems(r.left, r.bottom + 6) });
  } else if (act === "draw") {
    spec = { ...spec, random: true, sort: null };
    form = null;
    localSort = null;
    load({ again: true });
  } else if (act === "all-columns") {
    setColumns(shape.all.map((c) => c.name));
  } else if (act === "leave-diff") {
    diff = null;
    render();
  }
}

function onChange(e) {
  if (e.target.matches?.("[data-filter-col]")) {
    formColumn = e.target.value;
    focusWanted = true;
    renderBar();
  } else if (e.target.matches?.("[data-filter-op]")) {
    const f = e.target.closest("form");
    f.querySelector("[data-filter-val]").hidden = !!e.target.selectedOptions[0]?.dataset.novalue;
  } else if (e.target.matches?.("[data-diff-key]") && diff) {
    compareTo(diff.instance, e.target.value);
  }
}

function onSubmit(e) {
  const f = e.target;
  if (f.matches("[data-rows-search]")) {
    e.preventDefault();
    const v = f.querySelector("input").value.trim();
    if (v) addTerm({ op: "search", value: v });
    return;
  }
  const kind = f.dataset?.form;
  if (!kind) return;
  e.preventDefault();
  if (kind === "filter") {
    const column = f.querySelector("[data-filter-col]").value;
    const op = f.querySelector("[data-filter-op]");
    const val = f.querySelector("[data-filter-val]");
    const noValue = !!op.selectedOptions[0]?.dataset.novalue;
    if (!noValue && val.value === "") {
      val.focus();
      return;
    }
    addTerm(noValue ? { column, op: op.value } : { column, op: op.value, value: val.value });
  } else if (kind === "columns") {
    const names = [...f.querySelectorAll("input[type=checkbox]:checked")].map((i) => i.value);
    if (!names.length) {
      setNote(tr("At least one column.", "Au moins une colonne."), "warn");
      return;
    }
    setColumns(names);
  }
}

function onKeydown(e) {
  if (e.key === "Escape" && form && e.target.closest?.(".smp-filter")) {
    // The form's own Escape: the panel stays open.
    e.stopPropagation();
    closeForm();
  } else if (e.key === "Escape" && diff && !diff.loading) {
    e.stopPropagation();
    diff = null;
    render();
  }
}
