// A dataset's settings.
//
// The flow view answers what a project is made of and how it fits together. This
// answers what one object of it actually *is*: which connection it lives on,
// which table it writes, what it is called — the questions that used to mean
// leaving for DSS and finding the same object again there.
//
// Two rules shape it.
//
//   It saves on demand. The recipe editor saves by itself, and that is right for
//   code: a keystroke is small, a version is cheap, and the undo is another
//   keystroke. A connection is not small. Half a connection name is a dataset
//   pointing at nothing, so nothing here leaves the window until someone says so.
//
//   Renaming is its own action, with its own button. DSS rewrites every recipe
//   that reads or writes the dataset when a name changes; a text field that did
//   that on blur would be a text field that reorganises a project.

import { tr } from "./i18n.js";
import { addressOf } from "./flow.js";
import { api, apiPost, apiPut, colName, escapeHTML, softBreak } from "./api.js";
import { morph } from "./motion.js";
import { initRows, resetRows, showRows } from "./datarows.js";
import { showHistory } from "./history.js";
import { wireInlineRename } from "./rename.js";

const $ = (id) => document.getElementById(id);

const el = {
  panel: $("dsettings"),
  type: $("ds-type"),
  title: $("ds-title"),
  status: $("ds-status"),
  close: $("ds-close"),
  name: $("ds-name"),
  rename: $("ds-rename"),
  connections: $("ds-connections"),
  storage: $("ds-storage"),
  managed: $("ds-managed"),
  desc: $("ds-desc"),
  tags: $("ds-tags"),
  chips: $("ds-tag-chips"),
  columns: $("ds-columns"),
  body: $("ds-body"),
  compare: $("ds-compare"),
  modeSettings: $("ds-mode-settings"),
  modeDiff: $("ds-mode-diff"),
  modeData: $("ds-mode-data"),
  data: $("ds-data"),
  modeHistory: $("ds-mode-history"),
  history: $("ds-history"),
  diff: $("ds-diff"),
  diffHead: $("ds-diff-head"),
  colCount: $("ds-col-count"),
  infer: $("ds-infer"),
  inferCancel: $("ds-infer-cancel"),
  colHint: $("ds-col-hint"),
  note: $("ds-note"),
  save: $("ds-save"),
};

let ctx = { instance: null, project: null };
let current = null; // the settings as the server last confirmed them
// The project this panel is talking to. Usually the window's, but in the
// instance view every object on screen belongs to some other one, so it is
// read off the node and kept for as long as the panel is open.
let owner = null;
let onRenamed = () => {};
let onSaved = () => {};
// Closing with the panel's own cross, which app.js answers by giving the seat
// back to what the panel was opened from.
let onDismissed = () => {};
// The comparison, when one has been asked for on this dataset: which instance it
// was read against and what came back. Dropped whenever the panel changes
// dataset — it is an answer about one schema on one pair of instances.
let compare = null;
// Supplied by app.js, which owns the instance list and the menu primitive — the
// same arrangement as the recipe editor's, and for the same reason: this panel
// knows a dataset, not a configuration.
let instancesToCompare = () => [];
let openInstanceMenu = null;
// Which dataset the history view was read for; see the editor's.
let historyOf = null;
// The declared schema read against the table, while the panel waits for the
// press that writes it: what the server compared, and the token that press
// sends back.
let refresh = null;

export function initDatasetPanel(options = {}) {
  onRenamed = options.onRenamed || onRenamed;
  onSaved = options.onSaved || onSaved;
  instancesToCompare = options.instancesToCompare || instancesToCompare;
  openInstanceMenu = options.openInstanceMenu || openInstanceMenu;
  onDismissed = options.onDismissed || onDismissed;
  // The rows have their own module: what this panel knows is which dataset,
  // and where the room is.
  initRows({ box: el.data, openMenu: openInstanceMenu, instancesToCompare, setNote });
  // Only the names are redrawn: refilling the form would drop what is being typed.
  document.addEventListener("legato:names", () => {
    if (!current) return;
    renderColumns();
    if (compare && !el.diff.hidden) renderDiff();
  });
}

export function setDatasetContext({ instance, project }) {
  ctx.instance = instance;
  ctx.project = project;
}

// renameInDatasetPanel turns the title into its field, for F2 and the menu.
export function renameInDatasetPanel() {
  titleRename.start();
}

export function isDatasetPanelOpen() {
  return !el.panel.hidden;
}

export function closeDatasetPanel() {
  el.panel.hidden = true;
  current = null;
  compare = null;
  refresh = null;
  resetData();
  showSettings();
}

// The rows are asked for, never read ahead — a dataset is streamed whole
// unless the reader hangs up, and nobody should pay for rows they did not ask
// to see — and kept while the panel stays on this dataset.
function resetData() {
  resetRows();
}

// openDatasetPanel shows one dataset's settings. Only a dataset this project
// owns: a foreign one is another project's object, and the place to change it is
// there — the same rule the build and the editor already follow.
export async function openDatasetPanel(node, { data = false, history = false, rename = false } = {}) {
  if (!node || node.kind !== "dataset") return;
  if (node.foreign) {
    setNote(tr(`${node.name} belongs to project ${node.foreign}: change it from there.`, `${node.name} appartient au projet ${node.foreign} : à modifier depuis là.`), "warn");
    return;
  }

  const address = addressOf(node, ctx.project);
  owner = address.project;

  el.panel.hidden = false;
  el.title.innerHTML = softBreak(node.name);
  el.type.textContent = node.subType || "dataset";
  current = null;
  titleRename.refresh();
  compare = null;
  refresh = null;
  resetData();
  historyOf = null;
  showSettings();
  setStatus("", tr("Loading…", "Chargement…"));
  setNote("", "");
  el.save.disabled = true;
  el.rename.disabled = true;

  try {
    const res = await api("/api/dataset", {
      instance: ctx.instance,
      project: owner,
      name: address.name,
    });
    if (el.panel.hidden || el.title.textContent !== node.name) return;
    fill(res);
    if (data) readSample();
    else if (history) showHistoryView();
    if (rename) titleRename.start();
  } catch (err) {
    setStatus("error", tr("Failed", "Échec"));
    setNote(err.hint ? `${err.message} — ${err.hint}` : err.message, "warn");
  }
}

function fill(res) {
  // A read or a save: either way, a history read before is not to be reused.
  historyOf = null;
  const s = res.settings || {};
  current = { ...s, editable: res.editable, savedName: s.name };

  el.type.textContent = s.type || "dataset";
  el.title.innerHTML = softBreak(s.name || "");
  titleRename.refresh();
  el.name.value = s.name || "";
  renderStorage(s.storage || []);
  el.desc.value = s.shortDesc || "";
  el.tags.value = (s.tags || []).join(", ");
  renderChips();

  el.managed.hidden = !s.managed;
  el.managed.textContent = s.managed
    ? tr("Managed dataset: DSS owns the data as much as the definition. Changing its connection does not move what is already written.", "Dataset managé : DSS possède les données autant que la définition. Changer sa connexion ne déplace pas ce qui est déjà écrit.")
    : "";

  el.connections.innerHTML = (res.connections || [])
    .map((c) => `<option value="${escapeHTML(c)}"></option>`)
    .join("");

  renderCompareControl();

  refresh = null;
  renderColumns();
  renderSchemaActions();

  for (const input of [el.name, el.desc, el.tags, ...storageInputs()]) {
    input.disabled = !res.editable;
  }
  if (res.editable) {
    setStatus("saved", tr("Up to date", "À jour"));
    setNote("", "");
  } else {
    setStatus("", tr("Read-only", "Lecture seule"));
    setNote(res.reason || tr("Read-only.", "Lecture seule."), "warn");
  }
  el.save.disabled = true;
  el.rename.disabled = true;
}

// renderStorage writes the address fields the dataset actually has, in the order
// the server put them: the widest container first, the object itself last. A
// field with no value still appears — it is part of this dataset's address and
// leaving it out would hide that it is empty — but one the dataset does not have
// at all never does.
function renderColumns() {
  const columns = current?.columns || [];
  el.colCount.textContent = columns.length ? String(columns.length) : "";
  el.columns.classList.toggle("ds-refresh", !!refresh);
  if (refresh) {
    el.columns.innerHTML = refresh.columns.map(refreshRow).join("");
    return;
  }
  el.columns.innerHTML = columns.length
    ? columns
        .map(
          (c) =>
            `<li><span>${escapeHTML(colName(c.name))}</span>` +
            `<span class="ds-col-type">${escapeHTML(c.type || "")}</span></li>`,
        )
        .join("")
    : tr(`<li class="ds-empty">No column declared.</li>`, `<li class="ds-empty">Aucune colonne déclarée.</li>`);
}

const REFRESH_KIND = { "+": "ed-add", "-": "ed-del", "~": "ed-changed" };

// refreshRow is one column of the comparison: here is the table, there the
// schema as declared, so a changed type reads from there to here.
function refreshRow(c) {
  const type = c.kind === "~"
    ? `${c.thereType || "?"} → ${c.hereType || "?"}`
    : c.hereType || c.thereType || "";
  const moved = c.moved ? tr(`<span class="ds-diff-moved">moved</span>`, `<span class="ds-diff-moved">déplacée</span>`) : "";
  return `<li class="${REFRESH_KIND[c.kind] || ""}">` +
    `<span class="ed-mark">${escapeHTML(c.kind.trim())}</span>` +
    `<span class="ds-col-name">${escapeHTML(colName(c.name))}</span>${moved}` +
    `<span class="ds-col-type">${escapeHTML(type)}</span></li>`;
}

// renderSchemaActions sets the button under the columns for what the panel
// knows of the dataset. A table someone else fills has no recipe to declare its
// columns, so they are read from the table — once when there are none, and
// again, in two presses, when the table has changed under them. A managed
// dataset's schema is its recipe's, and is read on every build.
function renderSchemaActions() {
  const s = current || {};
  const declared = (s.columns || []).length > 0;
  const fromTable = !s.managed && (s.readsTable || !declared);
  el.colHint.textContent = !s.managed && s.readsTable
    ? refresh
      ? tr("Replacing writes the table's columns, in its order; those the schema already declared keep their comment.", "Remplacer écrit les colonnes de la table, dans son ordre ; celles que le schéma déclarait déjà gardent leur commentaire.")
      : tr("This dataset reads a table nothing in the flow writes: its schema is read again from the table.", "Ce dataset lit une table que rien dans le flow n'écrit : son schéma se relit depuis la table.")
    : tr("The schema is written by the recipe that produces this dataset.", "Le schéma est écrit par la recipe qui produit ce dataset.");
  el.infer.hidden = !s.editable || !fromTable;
  el.infer.disabled = false;
  el.infer.classList.toggle("armed", !!refresh);
  el.infer.textContent = refresh
    ? tr("Replace the schema", "Remplacer le schéma")
    : declared ? tr("Read again from the table", "Relire depuis la table") : tr("Read the schema from the table", "Lire le schéma depuis la table");
  el.inferCancel.hidden = !refresh;
}

// takeColumns keeps the columns a schema write answered with, and nothing else
// of the answer: refilling the form would drop what is being typed in it.
function takeColumns(res) {
  current = { ...current, columns: res.settings?.columns || [] };
  refresh = null;
  renderColumns();
  renderSchemaActions();
  if (compare) compare = { ...compare, stale: true };
  onSaved(current.savedName);
}

function renderStorage(fields) {
  el.storage.innerHTML = fields
    .map((f) => {
      // The connection is the only field with suggestions: they are the
      // connections this project's own datasets already sit on.
      const list = f.key === "connection" ? ` list="ds-connections"` : "";
      return `<div class="field${f.wide ? " field-wide" : ""}">
        <label class="field-label" for="ds-p-${escapeHTML(f.key)}">${escapeHTML(f.label)}</label>
        <input id="ds-p-${escapeHTML(f.key)}" class="input mono" data-key="${escapeHTML(f.key)}"${list}
               spellcheck="false" autocomplete="off" value="${escapeHTML(f.value || "")}">
      </div>`;
    })
    .join("");
  for (const input of storageInputs()) input.addEventListener("input", refreshButtons);
}

function storageInputs() {
  return [...el.storage.querySelectorAll("input[data-key]")];
}

// readStorage is what the panel would save, in the shape the server reads: the
// same fields it was given, with whatever was typed into them.
function readStorage() {
  return storageInputs().map((input) => ({
    key: input.dataset.key,
    label: "",
    value: input.value.trim(),
  }));
}

function storageChanged() {
  const was = new Map((current.storage || []).map((f) => [f.key, f.value || ""]));
  return readStorage().some((f) => f.value !== (was.get(f.key) ?? ""));
}

function setStatus(kind, text) {
  el.status.className = "save-state" + (kind ? " " + kind : "");
  el.status.textContent = text;
}

function setNote(text, kind) {
  el.note.textContent = text;
  el.note.className = "editor-note" + (kind ? " " + kind : "");
}

function renderChips() {
  el.chips.innerHTML = readTags()
    .map((t) => `<span class="ds-chip">${escapeHTML(t)}</span>`)
    .join("");
}

function readTags() {
  return el.tags.value
    .split(",")
    .map((t) => t.trim())
    .filter(Boolean);
}

// dirty is what the two buttons are enabled by, and they are not enabled by the
// same thing: the name belongs to the rename, everything else to the save.
function refreshButtons() {
  if (!current || !current.editable) return;
  const renamed = el.name.value.trim() !== current.savedName;
  el.rename.disabled = !renamed || !el.name.value.trim();
  el.save.disabled = !(
    storageChanged() ||
    el.desc.value !== (current.shortDesc || "") ||
    readTags().join(",") !== (current.tags || []).join(",")
  );
  setStatus(el.save.disabled && el.rename.disabled ? "saved" : "dirty",
    el.save.disabled && el.rename.disabled ? tr("Up to date", "À jour") : tr("Changed", "Modifié"));
}

el.desc.addEventListener("input", refreshButtons);
el.name.addEventListener("input", refreshButtons);
el.tags.addEventListener("input", () => {
  renderChips();
  refreshButtons();
});

el.save.addEventListener("click", async () => {
  if (!current) return;
  el.save.disabled = true;
  setStatus("saving", tr("Saving…", "Enregistrement…"));
  try {
    const res = await apiPut("/api/dataset", {
      instance: ctx.instance,
      project: owner,
      name: current.savedName,
      settings: {
        name: current.savedName,
        storage: readStorage(),
        shortDesc: el.desc.value,
        tags: readTags(),
      },
    });
    fill(res);
    // The comparison on hand was about the schema as it was: the next click
    // reads again rather than showing an answer about a dataset that has since
    // moved connection.
    if (compare) compare = { ...compare, stale: true };
    setStatus("saved", tr("Saved", "Enregistré"));
    // The connection is what a dataset's card is drawn from, so the flow has to
    // be told rather than left showing what it was.
    onSaved(current.savedName);
  } catch (err) {
    setStatus("error", tr("Failed", "Échec"));
    setNote(err.hint ? `${err.message} — ${err.hint}` : err.message, "warn");
    el.save.disabled = false;
  }
});

el.infer.addEventListener("click", () => {
  if (!current) return;
  if (refresh) replaceSchema();
  else if ((current.columns || []).length) previewSchema();
  else declareSchema();
});

el.inferCancel.addEventListener("click", () => {
  refresh = null;
  renderColumns();
  renderSchemaActions();
  setNote("", "");
  refreshButtons();
});

function schemaFailed(err) {
  setStatus("error", tr("Failed", "Échec"));
  setNote(err.hint ? `${err.message} — ${err.hint}` : err.message, "warn");
  refresh = null;
  renderColumns();
  renderSchemaActions();
}

async function declareSchema() {
  el.infer.disabled = true;
  setStatus("saving", tr("Reading the table…", "Lecture de la table…"));
  try {
    const res = await apiPost("/api/dataset/schema", {
      instance: ctx.instance,
      project: owner,
      name: current.savedName,
    });
    takeColumns(res);
    setStatus("saved", tr("Schema declared", "Schéma déclaré"));
    setNote(tr(`${current.columns.length} columns read from the table.`, `${current.columns.length} colonnes lues dans la table.`), "");
  } catch (err) {
    schemaFailed(err);
  }
}

// previewSchema is the first press: the table is read and compared, and
// nothing is written.
async function previewSchema() {
  const name = current.savedName;
  el.infer.disabled = true;
  setStatus("saving", tr("Reading the table…", "Lecture de la table…"));
  try {
    const res = await apiPost("/api/dataset/schema", {
      instance: ctx.instance,
      project: owner,
      name,
      preview: true,
    });
    if (!current || current.savedName !== name) return;
    if (res.identical) {
      renderSchemaActions();
      refreshButtons();
      setNote(tr(`The declared schema is table ${res.table}'s.`, `Le schéma déclaré est celui de la table ${res.table}.`), "");
      return;
    }
    refresh = res;
    renderColumns();
    renderSchemaActions();
    // The second press is under the list it is about, often below the fold.
    el.inferCancel.scrollIntoView({ block: "nearest" });
    setStatus("dirty", tr("To replace", "À remplacer"));
    setNote(`${res.table} : ${res.summary}.`, "warn");
  } catch (err) {
    if (current?.savedName === name) schemaFailed(err);
  }
}

// replaceSchema is the second: the comparison on screen is sent back by its
// token, and the server writes only if it still holds.
async function replaceSchema() {
  const { token, summary } = refresh;
  el.infer.disabled = true;
  el.inferCancel.hidden = true;
  setStatus("saving", tr("Replacing…", "Remplacement…"));
  try {
    const res = await apiPost("/api/dataset/schema", {
      instance: ctx.instance,
      project: owner,
      name: current.savedName,
      token,
    });
    takeColumns(res);
    setStatus("saved", tr("Schema replaced", "Schéma remplacé"));
    setNote(tr(`Schema read again from the table: ${summary}.`, `Schéma relu depuis la table : ${summary}.`), "");
  } catch (err) {
    schemaFailed(err);
  }
}

// The title renames as the Nom field does — the same request, the same reload.
const titleRename = wireInlineRename(el.title, {
  allowed: () => !!current?.editable,
  name: () => current?.savedName || "",
  commit: (next) => renameDataset(next),
  label: tr("New name of the dataset", "Nouveau nom du dataset"),
});

el.rename.addEventListener("click", () => renameDataset(el.name.value.trim()));

async function renameDataset(newName) {
  if (!current || !newName || newName === current.savedName) return;
  const oldName = current.savedName;
  el.rename.disabled = true;
  setStatus("saving", tr("Renaming…", "Renommage…"));
  try {
    const res = await apiPost("/api/dataset/rename", {
      instance: ctx.instance,
      project: owner,
      name: oldName,
      newName,
    });
    fill(res);
    if (compare) compare = { ...compare, stale: true };
    setStatus("saved", tr("Renamed", "Renommé"));
    setNote(tr(`${oldName} is now ${newName}. The recipes that read it followed.`, `${oldName} est désormais ${newName}. Les recipes qui le lisent ont suivi.`), "");
    // Every id in the flow that named this dataset has just changed, so the
    // view is reloaded rather than patched: a graph half-renamed is worse than
    // one second of reloading.
    onRenamed(oldName, newName);
  } catch (err) {
    setStatus("error", tr("Failed", "Échec"));
    setNote(err.hint ? `${err.message} — ${err.hint}` : err.message, "warn");
    el.rename.disabled = false;
  }
}

// ---- the same schema, on another instance ----
//
// What a recipe's editor does for code, on what a dataset has that is worth
// comparing: its columns, their types, their order, and the table they live in.
// Asked here rather than in the flow comparison for the same three reasons — the
// question is about the object on screen, it costs two reads, and it needs no
// comparison to be running.

function renderCompareControl() {
  const targets = current ? instancesToCompare() : [];
  // Settings and Data are always there once the dataset is read; Compare
  // only where there is another instance to compare to.
  el.compare.hidden = !current;
  el.modeDiff.hidden = !targets.length;
  if (!current) return;
  const diffOn = !el.diff.hidden;
  const dataOn = !el.data.hidden;
  const historyOn = !el.history.hidden;
  el.modeHistory.setAttribute("aria-pressed", String(historyOn));
  el.modeSettings.setAttribute("aria-pressed", String(!diffOn && !dataOn && !historyOn));
  el.modeDiff.setAttribute("aria-pressed", String(diffOn));
  el.modeData.setAttribute("aria-pressed", String(dataOn));
  el.modeDiff.textContent = compare ? compare.instance : tr("Compare", "Comparer");
}

function askForComparison() {
  const targets = instancesToCompare();
  if (!targets.length) return;
  if (targets.length === 1) {
    compareAgainst(targets[0].name);
    return;
  }
  if (!openInstanceMenu) return;
  const box = el.modeDiff.getBoundingClientRect();
  openInstanceMenu({
    x: box.left,
    y: box.bottom + 6,
    items: [
      { head: tr("Compare this schema with", "Comparer ce schéma à") },
      ...targets.map((inst) => ({
        label: inst.name,
        title: inst.url,
        run: () => compareAgainst(inst.name),
      })),
    ],
  });
}

async function compareAgainst(instance) {
  if (!current) return;
  const name = current.savedName;
  compare = { instance, loading: true };
  el.diffHead.innerHTML = "";
  showDiff();
  renderCompareControl();
  el.diff.innerHTML = tr(`<div class="ed-note">Reading ${escapeHTML(name)} on ${escapeHTML(instance)}…</div>`, `<div class="ed-note">Lecture de ${escapeHTML(name)} sur ${escapeHTML(instance)}…</div>`);
  try {
    const answer = await api("/api/diff/dataset", {
      instance: ctx.instance,
      project: owner,
      name,
      against: instance,
    });
    if (!current || current.savedName !== name || !compare || compare.instance !== instance) return;
    compare = { instance, ...answer };
  } catch (err) {
    if (!current || current.savedName !== name || !compare || compare.instance !== instance) return;
    compare = { instance, error: err.hint ? `${err.message} — ${err.hint}` : err.message };
  }
  renderDiff();
}

const COL_KIND = { "+": "ed-add", "-": "ed-del", "~": "ed-changed" };

function renderDiff() {
  if (!compare) return;
  el.diffHead.innerHTML = "";
  el.diffHead.hidden = true;
  if (compare.error) {
    el.diff.innerHTML = `<div class="ed-note warn">${escapeHTML(compare.error)}</div>`;
    setNote(tr(`Comparison with ${compare.instance} impossible.`, `Comparaison à ${compare.instance} impossible.`), "warn");
    return;
  }

  // What is true of the dataset as a whole goes above the columns: a schema that
  // matches on a table that is not the same table is not a match, and reading
  // the columns alone would say it was.
  const head = [];
  if (compare.hereType !== compare.thereType) {
    head.push(tr(`type ${compare.hereType || "?"} here, ${compare.thereType || "?"} on ${compare.instance}`, `type ${compare.hereType || "?"} ici, ${compare.thereType || "?"} sur ${compare.instance}`));
  }
  if (compare.hereAddress !== compare.thereAddress) {
    head.push(tr(`address ${compare.hereAddress || "?"} here, ${compare.thereAddress || "?"} on ${compare.instance}`, `adresse ${compare.hereAddress || "?"} ici, ${compare.thereAddress || "?"} sur ${compare.instance}`));
  }
  if (compare.note) head.push(compare.note);

  const columns = compare.columns || [];
  const widest = columns.reduce((n, c) => Math.max(n, c.herePos || 0, c.therePos || 0), 0);
  el.diff.style.setProperty("--gut-w", String(Math.max(widest, 1)).length + "ch");

  const rows = columns
    .map((c) => {
      const kind = COL_KIND[c.kind] || "ed-keep";
      const mark = c.kind.trim() || (c.moved ? "" : "");
      const type =
        c.kind === "~"
          ? `<span class="ds-diff-type">${escapeHTML(c.hereType || "?")} → ${escapeHTML(c.thereType || "?")}</span>`
          : `<span class="ds-diff-type">${escapeHTML(c.hereType || c.thereType || "")}</span>`;
      // A column both sides have, somewhere else: not an addition, not a
      // removal, and the difference a reader is least likely to spot alone.
      const moved = c.moved ? tr(`<span class="ds-diff-moved">moved</span>`, `<span class="ds-diff-moved">déplacée</span>`) : "";
      return (
        `<div class="ed-line ${kind}">` +
        `<span class="ed-side">` +
        `<span class="ed-num ed-num-here">${c.herePos || ""}</span>` +
        `<span class="ed-num ed-num-there">${c.therePos || ""}</span>` +
        `<span class="ed-mark">${escapeHTML(mark)}</span></span>` +
        `<span class="ds-diff-name">${escapeHTML(colName(c.name))}</span>${moved}${type}</div>`
      );
    })
    .join("");

  el.diff.innerHTML =
    (head.length
      ? `<div class="ed-note warn">${head.map(escapeHTML).join("<br>")}</div>`
      : "") +
    (columns.length
      ? `<div class="ed-rows">${rows}</div>`
      : tr(`<div class="ed-note">No column declared on either side.</div>`, `<div class="ed-note">Aucune colonne déclarée d'un côté comme de l'autre.</div>`));

  if (columns.length) {
    el.diffHead.innerHTML =
      tr(`Column position: <b>${escapeHTML(compare.here || ctx.instance)}</b>, then <b>${escapeHTML(compare.there || compare.instance)}</b>`, `Position de la colonne : <b>${escapeHTML(compare.here || ctx.instance)}</b>, puis <b>${escapeHTML(compare.there || compare.instance)}</b>`);
    el.diffHead.hidden = el.diff.hidden;
  }
  setNote(tr(`${compare.summary} · read-only.`, `${compare.summary} · lecture seule.`), compare.identical ? "" : "warn");
}

function showDiff() {
  el.data.hidden = true;
  el.history.hidden = true;
  el.diff.hidden = false;
  el.body.hidden = true;
  el.save.hidden = true;
  el.diffHead.hidden = !el.diffHead.innerHTML;
  setStatus("", tr("Comparison", "Comparaison"));
  renderCompareControl();
}

function showSettings() {
  el.diff.hidden = true;
  el.data.hidden = true;
  el.history.hidden = true;
  el.diffHead.hidden = true;
  el.body.hidden = false;
  el.save.hidden = false;
  if (!current) return;
  // A comparison waiting for its second press does not outlive a look
  // elsewhere: coming back to it armed would be a write half-remembered.
  if (refresh) {
    refresh = null;
    renderColumns();
    renderSchemaActions();
  }
  setNote("", "");
  setStatus("", current.editable ? "" : tr("Read-only", "Lecture seule"));
  renderCompareControl();
}

el.modeSettings.addEventListener("click", () => morph(showSettings));
el.modeDiff.addEventListener("click", () => morph(() => {
  // Already read against this instance, and nothing has been saved since: show
  // it again rather than read it twice.
  if (compare && !compare.loading && !compare.stale && instancesToCompare().length === 1) {
    showDiff();
    renderDiff();
    return;
  }
  askForComparison();
}));

el.close.addEventListener("click", () => morph(() => {
  closeDatasetPanel();
  onDismissed();
}));

// ---- the first rows ----

function showData() {
  el.history.hidden = true;
  el.diff.hidden = true;
  el.diffHead.hidden = true;
  el.body.hidden = true;
  el.save.hidden = true;
  el.data.hidden = false;
  // The pressed segment already says which view this is; the room goes to
  // the name.
  setStatus("", "");
  renderCompareControl();
}

function readSample() {
  if (!current) return;
  showData();
  showRows({ instance: ctx.instance, project: owner, name: current.savedName });
}

// showDatasetData opens the rows of the dataset already on screen.
export function showDatasetData() {
  if (current) readSample();
}

el.modeData.addEventListener("click", () => morph(readSample));

// ---- the dataset's history ----

function showHistoryView() {
  if (!current) return;
  el.diff.hidden = true;
  el.diffHead.hidden = true;
  el.data.hidden = true;
  el.body.hidden = true;
  el.save.hidden = true;
  el.history.hidden = false;
  setStatus("", "");
  setNote(tr("Read from the project's Git history · read-only.", "Lu dans l'historique Git du projet · lecture seule."), "");
  renderCompareControl();
  const key = owner + "/" + current.savedName;
  if (historyOf === key) return;
  historyOf = key;
  showHistory(el.history, { instance: ctx.instance, project: owner, kind: "dataset", name: current.savedName });
}

el.modeHistory.addEventListener("click", () => morph(showHistoryView));
