// The recipe editor.
//
// A save is a decision, not a pause. Every save DSS accepts is a commit in the
// project's Git history, so one per pause in typing drowned the history of a
// recipe in "updated by DSS" lines — thirty of them in a few minutes of
// editing one query. The buffer is sent when asked (Ctrl+S, a click on the
// pill), and at the three moments where DSS has to hold what is on screen:
// before a run, before a comparison, and when the panel closes.
//
// Two rules keep that from losing work:
//
//   A save that would change nothing is dropped by the server, so a keystroke
//   and its undo leave no trace at all.
//
//   The state pill never goes quiet, and an unsent buffer is said to be unsent
//   ("Not saved"), in the warning colour; leaving the page with one asks
//   first. An editor that does not save by itself has to say what is not in DSS.
//
// Only code recipes are editable. The visual ones carry a JSON settings blob in
// the same payload field, and a text box over that is a way to corrupt a recipe
// with a stray comma; they open read-only, with the reason on screen.
//
// The panel also answers the question the flow comparison cannot: *is this
// recipe the same on the other instance?* Two listings see a recipe's name, type
// and schema, never a line of its code — so a query edited here and never
// deployed reads as identical over there. It is asked here rather than in the
// comparison panel because that is where the recipe is being read, it costs two
// requests instead of two per recipe of the project, and it needs no comparison
// running: the panel knows the project and the name, which is all it takes.

import { tr } from "./i18n.js";
import { addressOf } from "./flow.js";
import { getPref, setPref } from "./prefs.js";
import { api, apiPost, apiPut, colName, escapeHTML, softBreak } from "./api.js";
import { highlight, isHighlightable } from "./highlight.js";
import { wireCodeKeys, insertText } from "./codekeys.js";
import { wireCompletion } from "./complete.js";
import { syncGutter, moveGutter, markActive } from "./gutter.js";
import { wireLint } from "./lint.js";
import { wireFind } from "./find.js";
import { wireMultiCaret } from "./multicaret.js";
import { morph, guardMorph } from "./motion.js";
import { varRowHTML } from "./variables.js";
import { renderRun } from "./runresult.js";
import { createRunner } from "./runner.js";
import {
  pullHeight, pullWidth, wireLayout, dismissSheet, hideSheetNow, isSheetShown, revealSheet,
} from "./sheet.js";
import { showHistory } from "./history.js";
import { wireInlineRename } from "./rename.js";

const UNSAVED = tr("Not saved", "Non enregistré");
const CONFLICT = tr("Changed elsewhere — Ctrl+S overwrites", "Modifiée ailleurs — Ctrl+S écrase");

const $ = (id) => document.getElementById(id);

const el = {
  panel: $("editor"),
  type: $("editor-type"),
  name: $("editor-name"),
  modeSettings: $("editor-mode-settings"),
  settings: $("editor-settings"),
  rsName: $("rs-name"),
  rsRename: $("rs-rename"),
  rsDesc: $("rs-desc"),
  rsTags: $("rs-tags"),
  rsChips: $("rs-tag-chips"),
  rsSave: $("rs-save"),
  status: $("editor-status"),
  close: $("editor-close"),
  code: $("editor-code"),
  hl: $("editor-highlight"),
  gutter: $("editor-gutter"),
  compare: $("editor-compare"),
  modeCode: $("editor-mode-code"),
  modeDiff: $("editor-mode-diff"),
  modeResult: $("editor-mode-result"),
  modeHistory: $("editor-mode-history"),
  history: $("editor-history"),
  result: $("editor-result"),
  dock: $("run-dock"),
  dockClose: $("run-close"),
  dockGrip: $("run-grip"),
  dockGripV: $("run-grip-v"),
  layout: $("editor-layout"),
  run: $("editor-run"),
  diff: $("editor-diff"),
  diffHead: $("editor-diff-head"),
  note: $("editor-note"),
  open: $("editor-open"),
  schema: $("editor-schema"),
  schemaBody: $("schema-ask-body"),
  schemaNote: $("schema-ask-note"),
  schemaApply: $("schema-apply"),
  schemaRecreate: $("schema-recreate"),
  schemaDismiss: $("schema-dismiss"),
  vars: $("editor-vars"),
  format: $("editor-format"),
  columns: $("editor-columns"),
  aside: $("editor-aside"),
  varsList: $("editor-vars-list"),
  varsOpen: $("editor-vars-open"),
};

const leave = {
  root: $("editor-leave"),
  note: $("leave-note"),
  stay: $("leave-stay"),
  discard: $("leave-discard"),
  save: $("leave-save"),
};

let ctx = { instance: null, project: null, dssURL: () => "#" };
let current = null; // the recipe on screen, as the server last knew it
let dirty = false;
let saving = false;
// A save that found the code in DSS changed since it was read: who touched it
// and the code it found. A second save on top of that code is the overwrite;
// until then the pill and the note say what is going on.
let conflict = null;
let onClosed = () => {};
let onRenamed = () => {};
// The flow's node the panel was opened on: what "Ouvrir dans DSS" and the
// shell are told about, and what a rename gives a new id.
let shownNode = null;
let pendingSchema = null; // the outputs DSS says no longer match the code
// The comparison, when one has been asked for on this recipe: which instance it
// was read against and what came back. Dropped whenever the panel changes
// recipe — it is an answer about one recipe on one pair of instances.
let compare = null;
// Supplied by app.js, which owns the instance list and the menu primitive. The
// editor knows neither, and should not: it knows a recipe.
let instancesToCompare = () => [];
let openInstanceMenu = null;
let onOpenVariables = () => {};
let onOpenColumns = () => {};
let onKeepBeside = () => {};
let onSaved = () => {};
// The last run of this recipe's query: what came back, or why nothing did, and
// the text it was run on — so that a result about code that has since changed
// says so. Dropped with the recipe.
let result = null;
// Which recipe the history view was read for: it is read once per recipe, on
// the first press, and kept while the recipe stays open.
let historyOf = null;

export function initEditor(options = {}) {
  ctx = { ...ctx, ...options };
  onClosed = options.onClosed || onClosed;
  onRenamed = options.onRenamed || onRenamed;
  onOpenVariables = options.onOpenVariables || onOpenVariables;
  onOpenColumns = options.onOpenColumns || onOpenColumns;
  onKeepBeside = options.onKeepBeside || onKeepBeside;
  onSaved = options.onSaved || onSaved;
  instancesToCompare = options.instancesToCompare || instancesToCompare;
  openInstanceMenu = options.openInstanceMenu || openInstanceMenu;
}

export function setEditorContext({ instance, project }) {
  ctx.instance = instance;
  ctx.project = project;
}

export function isEditorOpen() {
  return !el.panel.hidden;
}

// The result sheet is a layer of its own: Escape takes it before the panel it
// belongs to.
export function isEditorResultOpen() {
  return !el.panel.hidden && isSheetShown(el.dock);
}

export function closeEditorResult() {
  hideResult();
  el.code.focus();
}

export async function openEditor(node, { history = false, rename = false, settings = false } = {}) {
  if (!node || node.kind !== "recipe") return;
  // Opening another recipe replaces the buffer, which is leaving this one.
  if (!el.panel.hidden && dirty && !(await settleUnsaved(false))) return;
  // A recipe in another project is read from that project, not this one — and
  // in the instance view that is every recipe on screen.
  const { project, name } = addressOf(node, ctx.project);

  el.panel.hidden = false;
  shownNode = node;
  current = null;
  titleRename.refresh();
  result = null;
  historyOf = null;
  conflict = null;
  hideSheetNow(el.dock);
  completion.close();
  disarmRun();
  showCode();
  compare = null;
  renderCompareControl();
  el.name.innerHTML = softBreak(node.name || name);
  // The flow already knows the type, and the badge is where the inspector's
  // travels to (motion.js): a placeholder filled when the read lands left the
  // morph heading for a box the size of "…" — Firefox, which fixes the end of
  // the way when it starts, landed there and jumped; Chrome followed the badge
  // only because the read beat the morph, which a real instance does not.
  el.type.textContent = node.subType || "…";
  el.code.value = "";
  el.code.readOnly = true;
  paint();
  el.note.textContent = "";
  el.note.className = "editor-note";
  el.open.href = ctx.dssURL(node);
  el.run.hidden = true;
  renderVariables(null);
  lint.clear();
  find.close();
  setStatus("", tr("Loading…", "Chargement…"));

  try {
    const recipe = await api("/api/recipe", { instance: ctx.instance, project, name });
    // A second recipe opened while the first was loading wins; drop this one.
    if (el.panel.hidden || el.name.textContent !== (node.name || name)) return;

    current = { ...recipe, project, instance: ctx.instance };
    titleRename.refresh();
    fillSettings();
    el.run.hidden = recipe.type !== "sql_query";
    el.format.hidden = !recipe.editable || !/sql|hive|impala/i.test(recipe.type || "");
    renderCompareControl();
    clearSchemaAsk();
    renderVariables(recipe.variables);
    el.type.textContent = recipe.type || "recipe";
    el.code.value = recipe.payload || "";
    el.code.readOnly = !recipe.editable;
    // Setting a text area's value leaves the caret at the end of it, and
    // focusing then scrolls there — so a recipe used to open on its last line.
    // A recipe is read from the top, and that is where it opens.
    el.code.setSelectionRange(0, 0);
    el.code.scrollTop = 0;
    el.code.scrollLeft = 0;
    paint();
    lint.refresh();
    dirty = false;

    if (recipe.editable) {
      el.note.textContent = tr("Ctrl+S saves. : columns · :: tables.", "Ctrl+S enregistre. : colonnes · :: tables.");
      el.note.className = "editor-note";
      setStatus("saved", tr("Up to date", "À jour"));
      el.code.focus();
      // A recipe someone left with the question unanswered still has it: the
      // schema is out of step whether or not this window was open when it
      // happened, and only DSS knows.
      askSchema(recipe.name, project);
      if (history) showHistoryView();
    } else {
      if (history) showHistoryView();
      el.note.textContent = recipe.reason || tr("Read-only.", "Lecture seule.");
      el.note.className = "editor-note warn";
      setStatus("", tr("Read-only", "Lecture seule"));
    }
    if (settings) showSettings();
    if (rename) titleRename.start();
  } catch (err) {
    current = null;
    el.code.value = "";
    paint();
    lint.clear();
    el.note.textContent = err.hint ? `${err.message} — ${err.hint}` : err.message;
    el.note.className = "editor-note warn";
    setStatus("error", tr("Failed", "Échec"));
  }
}

// closeEditor asks first: the buffer holds keystrokes that are not in DSS yet,
// and a save is a commit, so whether to make one is not for the panel to decide
// by closing. Whatever closes it comes through here — Escape, the cross, a
// click on the canvas, another panel, another project.
//
// Changes of the seat that go through morph() are asked by guardMorph before
// they start, and can be called off. What reaches this point unasked — a
// reload, another project — has already started on what comes next, so
// "stay" is only offered when `cancellable`.
export async function closeEditor({ cancellable = false } = {}) {
  if (el.panel.hidden) return;
  if (dirty && !(await settleUnsaved(cancellable))) return;
  // A second close that was waiting on the same answer finds it done.
  if (el.panel.hidden) return;
  el.panel.hidden = true;
  titleRename.end();
  current = null;
  shownNode = null;
  dirty = false;
  compare = null;
  result = null;
  historyOf = null;
  disarmRun();
  showCode();
  clearSchemaAsk();
  renderVariables(null);
  onClosed();
}

// renameInEditor turns the title into its field, for F2 and the menu.
export function renameInEditor() {
  titleRename.start();
}

// currentRecipe is the recipe on screen, for whoever has to come back to it.
export function currentRecipe() {
  return current ? { project: current.project, name: current.name } : null;
}

// ---- the name ----
//
// Renamed where it is written — the title turns into a field (rename.js) — or
// from the settings view, as a dataset is. DSS moves the recipe, its files and
// its history under the new name, and the code on screen goes with it: a
// buffer not yet saved is saved first, as before a run, so that what DSS
// renames is what the panel shows.

const titleRename = wireInlineRename(el.name, {
  allowed: () => !!current?.settingsEditable,
  name: () => current?.name || "",
  commit: (next) => renameRecipe(next),
  label: tr("New name of the recipe", "Nouveau nom de la recipe"),
});

async function renameRecipe(newName) {
  const recipe = current;
  if (!recipe) return;
  const oldName = recipe.name;
  if (!newName || newName === oldName) return;
  if (dirty && !(await save())) {
    el.note.textContent = tr(`Rename cancelled: the code could not be saved first.`, `Renommage annulé : le code n'a pas pu être enregistré avant.`);
    el.note.className = "editor-note warn";
    return;
  }
  if (current !== recipe) return;
  setStatus("saving", tr("Renaming…", "Renommage…"));
  try {
    await apiPost("/api/recipe/rename", {
      instance: recipe.instance,
      project: recipe.project,
      name: oldName,
      newName,
    });
  } catch (err) {
    if (current !== recipe) return;
    setStatus("error", tr("Failed", "Échec"));
    el.note.textContent = err.hint ? `${err.message} — ${err.hint}` : err.message;
    el.note.className = "editor-note warn";
    return;
  }
  if (current !== recipe) return;
  // Mutated rather than replaced: a save in flight holds this object, and
  // must land under the name DSS now knows.
  recipe.name = newName;
  // The id ends with the name; a recipe of another project keeps its prefix.
  const node = shownNode;
  shownNode = { ...node, id: node.id.slice(0, node.id.length - oldName.length) + newName, name: newName };
  el.name.innerHTML = softBreak(newName);
  el.rsName.value = newName;
  refreshSettings();
  el.open.href = ctx.dssURL(shownNode);
  // The history is read on the new file names next time; a comparison was
  // made by name, and the other instance still has the old one.
  historyOf = null;
  if (compare) {
    compare = null;
    showCode();
    renderCompareControl();
  }
  if (el.settings.hidden) unsavedStatus();
  if (!dirty && !settingsChanged()) setStatus("saved", tr("Renamed", "Renommée"));
  el.note.textContent = tr(`${oldName} is now ${newName}.`, `${oldName} est désormais ${newName}.`);
  el.note.className = "editor-note";
  onRenamed(shownNode, node);
}

// ---- the settings view ----
//
// What the recipe says about itself, on the model of a dataset's settings: the
// name has its own button, because a rename is not a save; the description
// and tags are saved together, on the definition as DSS returns it.

function readTags() {
  return el.rsTags.value.split(",").map((t) => t.trim()).filter(Boolean);
}

function settingsChanged() {
  if (!current) return false;
  return el.rsDesc.value.trim() !== (current.shortDesc || "") ||
    readTags().join(",") !== (current.tags || []).join(",");
}

function fillSettings() {
  if (!current) return;
  el.rsName.value = current.name;
  el.rsDesc.value = current.shortDesc || "";
  el.rsTags.value = (current.tags || []).join(", ");
  for (const f of [el.rsName, el.rsDesc, el.rsTags]) f.disabled = !current.settingsEditable;
  refreshSettings();
}

function refreshSettings() {
  if (!current) return;
  el.rsChips.innerHTML = readTags().map((t) => `<span class="ds-chip">${escapeHTML(t)}</span>`).join("");
  const name = el.rsName.value.trim();
  el.rsRename.disabled = !current.settingsEditable || !name || name === current.name;
  el.rsSave.disabled = !current.settingsEditable || !settingsChanged();
  if (el.settings.hidden) return;
  // The pill speaks for the code first: a buffer not in DSS is the bigger news.
  if (dirty) unsavedStatus();
  else if (!el.rsSave.disabled || !el.rsRename.disabled) setStatus("dirty", tr("Changed", "Modifié"));
  else setStatus(current.settingsEditable ? "saved" : "", current.settingsEditable ? tr("Up to date", "À jour") : tr("Read-only", "Lecture seule"));
}

function showSettings() {
  if (!current) return;
  el.diff.hidden = true;
  el.diffHead.hidden = true;
  el.history.hidden = true;
  el.code.hidden = true;
  el.hl.hidden = true;
  el.gutter.hidden = true;
  el.settings.hidden = false;
  el.panel.classList.add("settings-on");
  setDiffNote(current.settingsEditable ? tr("The name changes with Rename, the rest with Save.", "Le nom se change par Renommer, le reste par Enregistrer.") :
    tr(`Instance ${ctx.instance} is read-only.`, `L'instance ${ctx.instance} est en lecture seule.`), current.settingsEditable ? "" : "warn");
  refreshSettings();
  renderCompareControl();
}

function hideSettings() {
  el.settings.hidden = true;
  el.panel.classList.remove("settings-on");
}

for (const f of [el.rsName, el.rsDesc, el.rsTags]) f.addEventListener("input", refreshSettings);
el.rsName.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && !el.rsRename.disabled) {
    e.preventDefault();
    renameRecipe(el.rsName.value.trim());
  }
});
el.rsRename.addEventListener("click", () => renameRecipe(el.rsName.value.trim()));

el.rsSave.addEventListener("click", async () => {
  const recipe = current;
  if (!recipe || el.rsSave.disabled) return;
  el.rsSave.disabled = true;
  setStatus("saving", tr("Saving…", "Enregistrement…"));
  try {
    const res = await apiPost("/api/recipe/settings", {
      instance: recipe.instance,
      project: recipe.project,
      name: recipe.name,
      shortDesc: el.rsDesc.value,
      tags: readTags(),
    });
    if (current !== recipe) return;
    recipe.shortDesc = res.shortDesc || "";
    recipe.tags = res.tags || [];
    // A settings save is a commit too.
    historyOf = null;
    refreshSettings();
    if (!dirty && el.rsSave.disabled) {
      setStatus("saved", res.savedAt ? tr(`Saved at ${timeOf(res.savedAt)}`, `Enregistré à ${timeOf(res.savedAt)}`) : tr("Up to date", "À jour"));
    }
  } catch (err) {
    if (current !== recipe) return;
    setStatus("error", tr("Failed", "Échec"));
    setDiffNote(err.hint ? `${err.message} — ${err.hint}` : err.message, "warn");
    el.rsSave.disabled = false;
  }
});

el.modeSettings.addEventListener("click", () => morph(showSettings, { inPlace: true }));

// ---- bands that fold ----
//
// Variables, remarks and the schema question share the strip under the code, and
// together they crowd it. Each folds to its header, remembered per kind — not
// per recipe, so that shutting one stays shut from one recipe to the next, and
// across the changes of variables and schema that re-render them. What the
// header says (a count, in warn colour when something is a dead end) is how a
// folded band still cannot hide what needs a decision.

const FOLD_KEY = "editor.fold.";

// glide eases a band from the height it had to the one it has now. The folded
// state is display:none, which CSS cannot transition, so the height is
// animated by hand and clipped for the duration.
function glide(band, from) {
  const to = band.offsetHeight;
  if (from === to || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  const css = getComputedStyle(document.documentElement);
  band.style.overflow = "hidden";
  band.animate([{ height: from + "px" }, { height: to + "px" }], {
    duration: parseFloat(css.getPropertyValue("--dur")) * 1.6 || 200,
    easing: css.getPropertyValue("--ease").trim() || "ease",
  }).finished.catch(() => {}).finally(() => { band.style.overflow = ""; });
}

function wireFold(band) {
  const key = FOLD_KEY + band.dataset.fold;
  const toggle = band.querySelector(".fold-toggle");
  const apply = (folded) => {
    band.classList.toggle("folded", folded);
    toggle.setAttribute("aria-expanded", String(!folded));
  };
  apply(getPref(key) === "1");
  toggle.addEventListener("click", () => {
    const folded = !band.classList.contains("folded");
    const from = band.offsetHeight;
    apply(folded);
    glide(band, from);
    setPref(key, folded ? "1" : null);
  });
}

function setChip(band, text, warn) {
  const chip = band.querySelector(".fold-chip");
  chip.textContent = text;
  chip.classList.toggle("warn", !!warn);
}

[el.vars, el.schema].forEach(wireFold);

// The strip's height is the one number the stylesheet cannot know: the result
// is laid between the code and the strip, so both give way by exactly that much.
// Observed rather than read after each change, since a band folding eases its
// height over several frames (glide) and the code must follow each of them.
const strip = el.vars.parentElement;
new ResizeObserver(() => {
  strip.parentElement.style.setProperty("--strip-h", strip.offsetHeight + "px");
}).observe(strip);

// ---- the variables the code uses ----

// renderVariables lists each `${…}` of the code with what DSS will put there.
// The list comes from the server with each read and each save, so it describes
// the text DSS holds, never a half-typed one.
function renderVariables(vars) {
  const list = vars || [];
  el.vars.hidden = !list.length;
  const unknown = list.filter((v) => v.unknown).length;
  setChip(el.vars, unknown ? `${list.length} · ${unknown} inconnue${unknown > 1 ? "s" : ""}` : String(list.length), unknown);
  el.varsList.innerHTML = list.map(varRowHTML).join("");
}

// refreshVariables asks again after the variables themselves were edited: the
// code has not changed, what it resolves to has.
export async function refreshVariables() {
  if (!current) return;
  const recipe = current;
  try {
    const res = await api("/api/recipe", { instance: ctx.instance, project: recipe.project, name: recipe.name });
    if (current === recipe) renderVariables(res.variables);
  } catch {
    // The band keeps what it had: the recipe is still open and editable.
  }
}

el.varsOpen.addEventListener("click", () => onOpenVariables());
el.columns.addEventListener("click", () => onOpenColumns());
el.aside.addEventListener("click", () => onKeepBeside());

// ---- remarks and formatting ----
//
// Both computed in Go (dss/sqllint.go, dss/sqlformat.go). The remarks are marks
// in the code itself (lint.js), read from the buffer as the typing settles; the
// formatting is put in the field as typing would be — through insertText, so
// Ctrl+Z takes it back — and saved like typing.

const SQL_TYPE = /sql|hive|impala/i;
const lint = wireLint({
  code: el.code,
  hl: el.hl,
  gutter: el.gutter,
  context: "recipe",
  type: () => current?.type || "",
  inputs: () => current?.inputs || [],
  enabled: () => !!current && SQL_TYPE.test(current.type || ""),
});
// Ctrl+F and Ctrl+H, in any recipe's code: finding is not only for SQL.
const find = wireFind({ code: el.code, hl: el.hl, selectAll: (m) => carets.set(m) });

// replaceCode puts text in the field as typing would, so that Ctrl+Z gives the
// old text back.
function replaceCode(text, caret) {
  el.code.focus();
  el.code.setSelectionRange(0, el.code.value.length);
  if (!insertText(el.code, text)) {
    el.code.value = text;
    el.code.dispatchEvent(new Event("input"));
  }
  el.code.setSelectionRange(caret, caret);
}

async function formatCode() {
  if (!current || !current.editable || el.format.hidden) return;
  const recipe = current;
  const before = el.code.value;
  try {
    const res = await apiPost("/api/recipe/format", { type: recipe.type, code: before });
    if (current !== recipe || el.code.value !== before) return; // typed meanwhile
    if (!res.changes) {
      setDiffNote(tr("Already formatted: nothing to change.", "Déjà formaté : rien à changer."), "");
      return;
    }
    replaceCode(res.code, Math.min(el.code.selectionStart, res.code.length));
    setDiffNote(tr(`${res.changes} change${res.changes > 1 ? "s" : ""} of form. Ctrl+Z to go back.`, `${res.changes} changement${res.changes > 1 ? "s" : ""} de forme. Ctrl+Z pour revenir.`), "");
  } catch (err) {
    setDiffNote(err.message, "warn");
  }
}

el.format.addEventListener("click", () => formatCode());

// paint redraws the coloured copy behind the text area and lines it back up.
// Scroll has to be mirrored by hand: the two elements are stacked, not nested,
// so only one of them receives the wheel.
function paint() {
  const code = el.code.value;
  const coloured = current && isHighlightable(code);
  el.code.classList.toggle("coloured", !!coloured);
  // The trailing newline is not decoration. A text area counts a final newline
  // as one more line and a <pre> does not, so without it the coloured copy is
  // exactly one line shorter than the text it sits behind — which nothing shows
  // until the end of a long recipe, where the text area can scroll a line
  // further than the colours and every glyph lands on the wrong colour.
  el.hl.firstElementChild.innerHTML = coloured ? highlight(code, current.type, pairsAt()) + "\n" : "";
  syncGutter(el.gutter, el.code);
  syncScroll();
}

// pairsAt is what the highlight needs to light the caret's bracket pair: the
// caret, when the field has it and nothing is selected.
let litCaret = null;
function pairsAt() {
  const focused = document.activeElement === el.code && el.code.selectionStart === el.code.selectionEnd;
  litCaret = focused ? el.code.selectionStart : null;
  return { pairs: true, caret: litCaret };
}

// The caret moved without the text changing: the pair it lights may have. Only
// the colours are redrawn, and only when a bracket is near either caret.
function repaintPairs() {
  if (!current || !isHighlightable(el.code.value)) return;
  const v = el.code.value;
  const near = (at) => at !== null && /[()[\]{}]/.test((v[at - 1] || "") + (v[at] || ""));
  const caret = document.activeElement === el.code && el.code.selectionStart === el.code.selectionEnd
    ? el.code.selectionStart : null;
  if (caret === litCaret || (!near(caret) && !near(litCaret))) {
    litCaret = caret;
    return;
  }
  el.hl.firstElementChild.innerHTML = highlight(v, current.type, pairsAt()) + "\n";
}

// syncScroll puts the coloured copy where the text is.
//
// It moves the copy rather than scrolling it, and the difference is the whole
// bug: the text area carries scrollbars and the <pre> behind it does not, so the
// two have different client heights — ten pixels, the width this page gives a
// scrollbar — and therefore different maximum scroll offsets. At the bottom of a
// long recipe the browser clamped the copy ten pixels short of the text, and
// every glyph sat on the colour of the line above it. Nothing clamps a
// transform.
function syncScroll() {
  el.hl.firstElementChild.style.transform =
    `translate(${-el.code.scrollLeft}px, ${-el.code.scrollTop}px)`;
  // The numbers follow the lines up and down and stay put sideways: a gutter
  // that scrolled with the text would leave the window on a long line.
  moveGutter(el.gutter, el.code);
}

// One question at a time: a close that arrives while the answer is awaited
// shares it instead of asking again.
let leaving = null;

// Any change of the seat asks first while there is unsent code, and can be
// called off: that is why the question has its third button for all of them.
guardMorph(() => (!el.panel.hidden && dirty ? settleUnsaved(true) : null));

export function isLeaving() {
  return leaving !== null;
}

function settleUnsaved(cancellable) {
  leaving ??= askLeave(cancellable).finally(() => { leaving = null; });
  return leaving;
}

// askLeave resolves to whether the buffer is settled: saved, or given up on.
// A save that fails leaves the panel open with the error on its pill.
async function askLeave(cancellable) {
  const choice = await promptLeave(cancellable);
  if (choice === "stay") return false;
  if (choice === "discard") {
    dirty = false;
    return true;
  }
  while (saving) await new Promise((r) => setTimeout(r, 50));
  if (dirty) await save();
  return !dirty;
}

function promptLeave(cancellable) {
  return new Promise((resolve) => {
    const { root, note, stay, discard, save: saveBtn } = leave;
    note.textContent = tr(`The code of ${current?.name || "this recipe"} is not saved in DSS. `, `Le code de ${current?.name || "cette recipe"} n'est pas enregistré dans DSS. `) +
      tr("Saving creates a version in the project's history.", "Enregistrer crée une version dans l'historique du projet.");
    stay.hidden = !cancellable;
    root.hidden = false;
    saveBtn.focus();

    const done = (choice) => {
      root.hidden = true;
      stay.onclick = discard.onclick = saveBtn.onclick = null;
      window.removeEventListener("keydown", onKey, true);
      resolve(choice);
    };
    // The shortcuts behind the sheet must not fire while it is up: Escape here
    // is "stay", or nothing when staying would leave the panel under its
    // replacement.
    const onKey = (e) => {
      if (e.code === "Tab" || e.key === "Enter" || e.key === " ") return;
      e.stopImmediatePropagation();
      if (e.key === "Escape") {
        e.preventDefault();
        if (cancellable) done("stay");
      }
    };
    window.addEventListener("keydown", onKey, true);
    stay.onclick = () => done("stay");
    discard.onclick = () => done("discard");
    saveBtn.onclick = () => done("save");
  });
}

function setStatus(kind, text) {
  el.status.className = "save-state" + (kind ? " " + kind : "");
  el.status.textContent = text;
}

// save resolves to whether DSS holds what is on screen — false when the save
// was refused or failed, which is what a run waits on.
async function save() {
  if (!current || !current.editable || !dirty) return true;
  // A save is already in flight. The keystrokes since stay marked dirty, and
  // the pill says so when it lands.
  if (saving) return false;

  const sent = el.code.value;
  const recipe = current;
  saving = true;
  setStatus("saving", tr("Saving…", "Enregistrement…"));
  try {
    const res = await apiPut("/api/recipe", {
      // The instance the recipe was read from, not the one on screen now: a
      // save that is asked for while the panel is being left may land after the
      // instance has changed.
      instance: recipe.instance,
      project: recipe.project,
      name: recipe.name,
      payload: sent,
      // What this text was written on: the code as read or saved, or the code
      // a refusal showed and the person chose to go over.
      base: conflict?.recipe === recipe ? conflict.code : recipe.payload,
    });
    if (current !== recipe) return true; // another recipe took the panel meanwhile
    current.payload = sent;
    conflict = null;
    // Typing continued while the request was in flight, so what is on screen is
    // not what DSS now holds.
    dirty = el.code.value !== sent;
    if (dirty) {
      setStatus("dirty", UNSAVED);
      return false;
    }
    clearConflictNote();
    setStatus("saved", res.savedAt ? tr(`Saved at ${timeOf(res.savedAt)}`, `Enregistré à ${timeOf(res.savedAt)}`) : tr("Up to date", "À jour"));
    renderVariables(res.variables);
    // The save is a new commit: the history read before it is one short.
    historyOf = null;
    // The other half of what a save changes: a comparison open on this recipe
    // is now about a text that no longer exists.
    refreshComparison();
    // The same, for the recipe laid beside the editor when it is this one.
    onSaved(recipe);
    // What DSS's own editor puts on screen at this point: the recipe now writes
    // something its output does not declare, and someone has to say what to do
    // about it. It waits for the typing to stop — a decision put under a caret
    // that is still moving is a decision made by accident.
    showSchemaAsk(recipe, res.schema || []);
    return true;
  } catch (err) {
    if (current !== recipe) return false;
    if (err.data?.conflict) {
      conflict = { recipe, code: err.data.payload ?? "" };
      historyOf = null;
      setStatus("error", CONFLICT);
      el.note.textContent = tr(`${err.message} History: what they changed. Ctrl+S again overwrites their version.`, `${err.message} Historique : ce qu'ils ont changé. Ctrl+S de nouveau écrase leur version.`);
      el.note.className = "editor-note warn";
      return false;
    }
    setStatus("error", tr("Failed — Ctrl+S to retry", "Échec — Ctrl+S pour réessayer"));
    el.note.textContent = err.hint ? `${err.message} — ${err.hint}` : err.message;
    el.note.className = "editor-note warn";
    return false;
  } finally {
    saving = false;
  }
}

// The pill for a buffer that is not in DSS: the ordinary one, or the refusal
// that is still waiting for an answer.
function unsavedStatus() {
  if (dirty && conflict?.recipe === current) setStatus("error", CONFLICT);
  else setStatus(dirty ? "dirty" : "saved", dirty ? UNSAVED : tr("Up to date", "À jour"));
}

// Back to the usual hint once what the refusal said is no longer true.
function clearConflictNote() {
  if (el.note.className.includes("warn") && el.note.textContent.includes(tr("changed in DSS", "a changé dans DSS"))) {
    el.note.textContent = tr("Ctrl+S saves. : columns · :: tables.", "Ctrl+S enregistre. : colonnes · :: tables.");
    el.note.className = "editor-note";
  }
}

function timeOf(iso) {
  const d = new Date(iso);
  return isNaN(d) ? "" : d.toLocaleTimeString("fr-FR");
}

el.code.addEventListener("input", () => {
  paint();
  if (!current || !current.editable) return;
  dirty = el.code.value !== current.payload;
  unsavedStatus();
  if (!dirty) clearConflictNote();
});

// The pill is the save button when there is something to save.
el.status.addEventListener("click", () => {
  if (dirty) save();
});

// The one way to lose work now: the tab closes with a buffer DSS has not seen.
window.addEventListener("beforeunload", (e) => {
  if (dirty) e.preventDefault();
});

el.code.addEventListener("keydown", (e) => {
  if (e.key === "F2" && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey) {
    e.preventDefault();
    titleRename.start();
    return;
  }
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
    e.preventDefault();
    save();
    return;
  }
  if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.code === "KeyF") {
    e.preventDefault();
    formatCode();
    return;
  }
  if ((e.ctrlKey || e.metaKey) && e.key === "Enter" && !el.run.hidden) {
    e.preventDefault();
    runQuery();
  }
});

el.code.addEventListener("scroll", syncScroll);

// The caret moves for more reasons than typing — a click, an arrow key, a drag —
// and only the document hears about all of them.
document.addEventListener("selectionchange", () => {
  if (document.activeElement === el.code) {
    markActive(el.gutter, el.code);
    repaintPairs();
  }
});
el.code.addEventListener("blur", repaintPairs);
// The carets first, then the completion: when there are several carets the
// keys are theirs, and the completion's before the field's own.
const carets = wireMultiCaret({ code: el.code, hl: el.hl });
const completion = wireCompletion(el.code, {
  paused: carets.active,
  sources: () => current?.inputs || [],
  variables: () => current?.known || [],
  type: () => current?.type || "",
});
wireCodeKeys(el.code);
el.code.addEventListener("click", () => markActive(el.gutter, el.code));

el.close.addEventListener("click", () => morph(() => closeEditor({ cancellable: true })));

// ---- the same recipe, on another instance ----

// renderCompareControl shows the toggle only where it means something: a recipe
// is loaded, and there is another instance with a usable key to compare it to.
function renderCompareControl() {
  const targets = current ? instancesToCompare() : [];
  // The same control carries the result once there is one: three views of one
  // recipe, of which the code is always one.
  // History is always there for a loaded recipe; the comparison only where
  // there is another instance.
  el.compare.hidden = !current;
  // Columns need a recipe the flow knows: what it writes is where they start.
  el.columns.hidden = !current;
  el.aside.hidden = !current;
  el.modeDiff.hidden = !targets.length;
  // The result has its own sheet at the bottom; the button brings it back once
  // closed.
  el.modeResult.hidden = !result || isSheetShown(el.dock);
  if (el.compare.hidden) return;
  const diffOn = !el.diff.hidden;
  const resultOn = false;
  const historyOn = !el.history.hidden;
  const settingsOn = !el.settings.hidden;
  el.modeHistory.setAttribute("aria-pressed", String(historyOn));
  el.modeSettings.setAttribute("aria-pressed", String(settingsOn));
  el.modeCode.setAttribute("aria-pressed", String(!diffOn && !historyOn && !settingsOn));
  el.modeDiff.setAttribute("aria-pressed", String(diffOn));
  el.modeResult.setAttribute("aria-pressed", String(resultOn));
  // The second segment names the instance once one is chosen, because from then
  // on "Compare" is no longer what it does — it shows a comparison to prod.
  el.modeDiff.textContent = compare ? compare.instance : tr("Compare", "Comparer");
}

// askForComparison: one other instance is not a choice, and a menu to make it
// would be a click in the way. More than one and the menu is the control.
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
      { head: tr("Compare this code with", "Comparer ce code à") },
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
  const recipe = current;
  // Against what DSS holds, not against a buffer: a pending keystroke would
  // otherwise show up as a difference with the other instance, which it is not.
  if (dirty) await save();
  if (current !== recipe) return;

  compare = { instance, loading: true };
  // Cleared before the read rather than after it: the band names the instance
  // the numbers belong to, and it must not name the previous one while the next
  // is being read.
  el.diffHead.innerHTML = "";
  showDiff();
  renderCompareControl();
  el.diff.innerHTML = tr(`<div class="ed-note">Reading ${escapeHTML(recipe.name)} on ${escapeHTML(instance)}…</div>`, `<div class="ed-note">Lecture de ${escapeHTML(recipe.name)} sur ${escapeHTML(instance)}…</div>`);
  await readComparison(recipe, instance);
  renderDiff();
}

// readComparison reads the recipe on both sides and keeps the answer, together
// with **the text it is an answer about**.
//
// That last part is what makes the comparison re-readable rather than a
// snapshot: `of` is compared to what is in the field, and a diff computed
// against a version of the code that no longer exists is never shown as though
// it were current.
async function readComparison(recipe, instance, { keepOnError = false } = {}) {
  const of = el.code.value;
  try {
    const answer = await api("/api/diff/recipe", {
      instance: ctx.instance,
      project: recipe.project,
      name: recipe.name,
      against: instance,
    });
    if (current !== recipe || !compare || compare.instance !== instance) return;
    compare = { instance, of, ...answer };
  } catch (err) {
    if (current !== recipe || !compare || compare.instance !== instance) return;
    // A read nobody asked for keeps the answer it already had rather than
    // replacing it with an error: that answer is still an answer, about an older
    // text, and its `of` is what makes the next click read again.
    if (keepOnError) return;
    compare = { instance, of, error: err.hint ? `${err.message} — ${err.hint}` : err.message };
  }
}

// refreshComparison re-reads the comparison after a save, when one is open on
// this recipe.
//
// The code that was compared is not the code that is there any more, and the
// panel used to keep showing the old answer until the recipe was closed and
// opened again. Read at the save rather than at the next click because the save
// is the moment the two texts stopped matching, and because the answer is then
// already there when the comparison is asked for.
//
// Quiet on purpose: nothing switches view, and a failure leaves the last answer
// alone rather than replacing a diff with an error under a panel nobody is
// looking at. The next click reads again anyway.
async function refreshComparison() {
  if (!compare || compare.loading || !current) return;
  const recipe = current;
  const instance = compare.instance;
  const wasShowing = !el.diff.hidden;
  await readComparison(recipe, instance, { keepOnError: true });
  if (current !== recipe || !compare || compare.instance !== instance) return;
  if (wasShowing && !el.diff.hidden) renderDiff();
}

function renderDiff() {
  if (!compare) return;
  // Nothing to head when there is no two-column gutter under it.
  el.diffHead.innerHTML = "";
  el.diffHead.hidden = true;
  const other = escapeHTML(compare.instance);
  if (compare.error) {
    el.diff.innerHTML = `<div class="ed-note warn">${escapeHTML(compare.error)}</div>`;
    setDiffNote(tr(`Comparison with ${compare.instance} impossible.`, `Comparaison à ${compare.instance} impossible.`), "warn");
    return;
  }
  if (compare.identical) {
    el.diff.innerHTML = tr(`<div class="ed-note">This code is the same on ${other}, line for line.</div>`, `<div class="ed-note">Ce code est le même sur ${other}, ligne pour ligne.</div>`);
    setDiffNote(tr(`Identical to ${compare.instance}.`, `Identique à ${compare.instance}.`), "");
    return;
  }
  if (compare.tooLong) {
    el.diff.innerHTML =
      tr(`<div class="ed-note warn">The code differs from ${other}'s, but both are too long
       to be compared line by line.</div>`, `<div class="ed-note warn">Le code diffère de celui de ${other}, mais les deux sont trop longs
       pour être comparés ligne à ligne.</div>`);
    setDiffNote(tr(`Different from ${compare.instance}.`, `Différent de ${compare.instance}.`), "warn");
    return;
  }
  // Each side's own language: a line that only exists over there is written in
  // the recipe that is over there, and painting it with this one's syntax is
  // painting Python as SQL. They are usually the same and the difference is
  // exactly the case worth getting right.
  const hereType = compare.hereType || (current ? current.type : "");
  const thereType = compare.thereType || hereType;
  const lines = compare.lines || [];
  let added = 0;
  let removed = 0;
  // The gutter is as wide as the highest line number on either side, in
  // characters of the code's own font — the same rule and the same custom
  // property as the editor's own gutter, so the two views read as one thing.
  let widest = 0;
  for (const l of lines) widest = Math.max(widest, l.here || 0, l.there || 0);
  el.diff.style.setProperty("--gut-w", String(Math.max(widest, 1)).length + "ch");

  // Two columns: this file first, the other instance second. That order is the
  // point — the first column is the very column that was under the code a click
  // ago, so a line number read in the editor is in the same place here, and the
  // second says where the same line sits over there. A line only one side has is
  // numbered on that side alone, which is what makes the drift readable.
  // The numbers and the mark travel together, in one box that stays against the
  // left edge while the code scrolls sideways under it. Three sticky cells would
  // each need to know the width of the ones before it; one does not.
  const gutter = (l, mark) =>
    `<span class="ed-side">` +
    `<span class="ed-num ed-num-here">${l.here || ""}</span>` +
    `<span class="ed-num ed-num-there">${l.there || ""}</span>` +
    `<span class="ed-mark">${mark}</span></span>`;

  // Which column is which, in the panel's own chrome rather than on the code:
  // an opaque label floating over the text is a sticker, and it covered the line
  // it sat on.
  el.diffHead.innerHTML =
    tr(`Line numbers: <b>${escapeHTML(ctx.instance)}</b>, then <b>${escapeHTML(compare.instance)}</b>`, `Numéros de ligne : <b>${escapeHTML(ctx.instance)}</b>, puis <b>${escapeHTML(compare.instance)}</b>`);
  el.diffHead.hidden = el.diff.hidden;

  // The rows live in a box as wide as the widest of them, so that every tint
  // runs the full width of the scroll rather than stopping where its own line
  // happens to end.
  el.diff.innerHTML = `<div class="ed-rows">` + lines
    .map((l) => {
      if (l.kind === "@") {
        return `<div class="ed-line ed-fold">${gutter(l, "")}<span>${escapeHTML(l.text)}</span></div>`;
      }
      const kind = l.kind === "+" ? "ed-add" : l.kind === "-" ? "ed-del" : "ed-keep";
      if (l.kind === "+") added++;
      if (l.kind === "-") removed++;
      // Coloured line by line rather than as one block: a diff is not a text, its
      // lines come from two files, and highlighting the concatenation would leak
      // an unterminated string from one side onto the other.
      const type = l.kind === "-" ? thereType : hereType;
      const code = isHighlightable(l.text) ? highlight(l.text, type) : escapeHTML(l.text);
      return `<div class="ed-line ${kind}">${gutter(l, escapeHTML(l.kind.trim()))}<code>${code}</code></div>`;
    })
    .join("") + `</div>`;
  setDiffNote(
    tr(`${ctx.instance} → ${compare.instance} · +${added} here, −${removed} there · read-only.`, `${ctx.instance} → ${compare.instance} · +${added} ici, −${removed} là-bas · lecture seule.`),
    ""
  );
}

// setDiffNote writes in the footer where the save hint goes. What it replaced is
// put back by showCode, so leaving the comparison leaves the panel as it was.
function setDiffNote(text, kind) {
  el.note.textContent = text;
  el.note.className = "editor-note" + (kind ? " " + kind : "");
}

function showDiff() {
  hideSettings();
  el.history.hidden = true;
  el.diff.hidden = false;
  el.diffHead.hidden = !el.diffHead.innerHTML;
  el.code.hidden = true;
  el.hl.hidden = true;
  el.gutter.hidden = true;
  setStatus("", tr("Comparison", "Comparaison"));
  renderCompareControl();
}

function showCode() {
  hideSettings();
  el.diff.hidden = true;
  el.history.hidden = true;
  el.diffHead.hidden = true;
  el.code.hidden = false;
  el.hl.hidden = false;
  el.gutter.hidden = false;
  if (!current) return;
  if (current.editable) {
    // The refusal stays on screen until it is answered.
    if (!(dirty && conflict?.recipe === current)) {
      el.note.textContent = tr("Ctrl+S saves. : columns · :: tables.", "Ctrl+S enregistre. : colonnes · :: tables.");
      el.note.className = "editor-note";
    }
    unsavedStatus();
    el.code.focus();
  } else {
    el.note.textContent = current.reason || tr("Read-only.", "Lecture seule.");
    el.note.className = "editor-note warn";
    setStatus("", tr("Read-only", "Lecture seule"));
  }
  renderCompareControl();
}

el.modeCode.addEventListener("click", () => morph(showCode, { inPlace: true }));
el.modeDiff.addEventListener("click", () => morph(() => {
  // Already read against this instance, about the text that is still in the
  // field: show it again rather than read it twice. Anything else — the code
  // has changed since, or there are several instances and the menu is the
  // control — goes and reads.
  if (compare && !compare.loading && compare.of === el.code.value && instancesToCompare().length === 1) {
    showDiff();
    renderDiff();
    return;
  }
  askForComparison();
}, { inPlace: true }));

// ---- the output-schema question ----
//
// A SQL recipe writes whatever its SELECT returns. Change the SELECT and the
// output dataset's declared columns are out of step with it, which DSS's own
// editor raises on every save and this one used to pass over in silence — so a
// build started afterwards failed on a schema nobody had been asked about.
//
// The question is put where the code is, not in a modal: it is about what was
// just typed, and taking the keyboard away from the editor to ask it would cost
// more than it is worth. It is never answered on anyone's behalf. Updating a
// schema can drop and recreate a managed table, and that is a decision, not a
// detail — which is why the destructive form of it is a second button, spelled
// out, and never the primary one.

function clearSchemaAsk() {
  pendingSchema = null;
  el.schema.hidden = true;
  el.schemaBody.innerHTML = "";
  el.schemaRecreate.hidden = true;
  setSchemaNote("", "");
}

function setSchemaNote(text, kind) {
  el.schemaNote.textContent = text;
  el.schemaNote.className = "schema-ask-note" + (kind ? " " + kind : "");
}

// askSchema puts the question to DSS on its own, for a recipe that was opened
// rather than saved.
async function askSchema(name, project) {
  try {
    const res = await api("/api/recipe/schema", { instance: ctx.instance, project, name });
    if (!current || current.name !== name) return;
    showSchemaAsk(current, res.pending || []);
  } catch {
    // An instance that will not answer is not a problem to put on screen: the
    // recipe is open and editable either way.
  }
}

function showSchemaAsk(recipe, updates) {
  if (!updates.length) {
    clearSchemaAsk();
    return;
  }
  pendingSchema = { recipe, updates };
  el.schema.hidden = false;
  el.schemaApply.disabled = false;
  el.schemaRecreate.hidden = true;
  setSchemaNote("", "");
  el.schemaBody.innerHTML = updates.map(renderUpdate).join("");
  const n = (k) => updates.reduce((t, u) => t + (u[k] || []).length, 0);
  setChip(el.schema, [n("added") && `+${n("added")}`, n("removed") && `−${n("removed")}`, n("changed") && `~${n("changed")}`].filter(Boolean).join(" "), true);
}

// renderUpdate says what would change, column by column. A count would not be
// enough: "3 colonnes" is the same sentence whether the update adds three or
// drops three, and only one of those is worth hesitating over.
function renderUpdate(u) {
  const chips = [
    ...(u.added || []).map((c) => `<span class="schema-col add">+ ${escapeHTML(colName(c))}</span>`),
    ...(u.removed || []).map((c) => `<span class="schema-col del">− ${escapeHTML(colName(c))}</span>`),
    ...(u.changed || []).map((c) => `<span class="schema-col chg">${escapeHTML(changedName(c))}</span>`),
  ].join("");
  return `<div class="schema-obj"><span class="schema-obj-name">${escapeHTML(u.object)}</span>${chips}</div>`;
}

// changedName recases the column of a changed one, `name (old → new)`, and
// leaves the types as DSS spells them: the types are the last parentheses.
function changedName(c) {
  const at = c.lastIndexOf(" (");
  return at < 0 ? colName(c) : colName(c.slice(0, at)) + c.slice(at);
}

async function applySchema(dropAndRecreate) {
  if (!pendingSchema) return;
  const { recipe, updates } = pendingSchema;
  el.schemaApply.disabled = true;
  el.schemaRecreate.disabled = true;
  setSchemaNote(dropAndRecreate ? tr("Recreating…", "Recréation…") : tr("Updating…", "Mise à jour…"), "");
  try {
    const res = await apiPost("/api/recipe/schema", {
      instance: ctx.instance,
      project: recipe.project,
      name: recipe.name,
      objects: updates.map((u) => u.object),
      dropAndRecreate,
    });
    if (current !== recipe) return;
    clearSchemaAsk();
    if (res.updated?.length) {
      el.note.textContent = tr(`Schema updated: ${res.updated.join(", ")}.`, `Schéma mis à jour : ${res.updated.join(", ")}.`);
      el.note.className = "editor-note";
    }
  } catch (err) {
    // The usual refusal is a table whose columns cannot be altered where they
    // are. DSS says so in its own words, which are kept, and the way out of it
    // is offered rather than taken.
    setSchemaNote(err.message, "warn");
    el.schemaRecreate.hidden = dropAndRecreate;
  } finally {
    el.schemaApply.disabled = false;
    el.schemaRecreate.disabled = false;
  }
}

el.schemaApply.addEventListener("click", () => applySchema(false));
el.schemaRecreate.addEventListener("click", () => applySchema(true));
el.schemaDismiss.addEventListener("click", () => {
  clearSchemaAsk();
  el.code.focus();
});

// ---- running the query ----
//
// What the recipe returns, without building it: the query DSS holds, with its
// variables replaced, sent to the connection its inputs share and limited in
// that database's own dialect. All of that is decided in Go; this asks, draws
// the rows (runresult.js), and arms the button when the database cannot be told
// to stop (runner.js).

const runner = createRunner({
  button: el.run,
  snapshot: () => el.code.value,
  request: ({ unbounded, writes, statement }) => apiPost("/api/recipe/run", {
    instance: ctx.instance,
    project: current.project,
    name: current.name,
    unbounded,
    writes,
    statement,
  }),
  show: (r) => {
    result = r;
    // A new run is a new answer: the last refusal's marks go when it starts.
    if (r.loading) lint.setError();
    else if (r.place?.marks) lint.setError(r.place.marks, r.error, r.of);
    if (r.loading) {
      showResult();
      el.result.innerHTML = tr(`<div class="ed-note">Running ${escapeHTML(current.name)}…</div>`, `<div class="ed-note">Exécution de ${escapeHTML(current.name)}…</div>`);
      return;
    }
    renderResult();
  },
});
const disarmRun = () => runner.disarm();

async function runQuery(statement = 0) {
  if (!current || el.run.hidden) return;
  const recipe = current;
  // What DSS holds is what runs: a pending keystroke is saved first, so the
  // rows are those of the code on screen.
  await runner.run(statement, {
    before: () => (dirty ? save() : null),
    alive: () => current === recipe,
  });
}

// showResult raises the sheet; the code stays where it is, above it.
function showResult() {
  revealSheet(el.dock);
  renderCompareControl();
}

function hideResult() {
  dismissSheet(el.dock);
  renderCompareControl();
}

el.dockClose.addEventListener("click", closeEditorResult);

// The sheet's height is pulled from its top edge and remembered for the next
// one; a double click puts it back.
pullHeight({
  grip: el.dockGrip,
  sheet: el.dock,
  cssVar: "--run-h",
  key: "legato.runDockH",
  max: () => el.dock.parentElement.offsetHeight - strip.offsetHeight - 160,
});

// Beside the code, the sheet is pulled from its left edge instead.
wireLayout({ panel: el.panel, button: el.layout, key: "legato.runLayout" });
pullWidth({
  grip: el.dockGripV,
  sheet: el.dock,
  cssVar: "--run-w",
  key: "legato.runDockW",
  max: () => el.dock.parentElement.offsetWidth - 240,
});

function renderResult() {
  if (!result || result.loading) return;
  const stale = result.of !== el.code.value
    ? tr(`<div class="ed-note warn">Result of the code as it was when run: it has changed since.</div>`, `<div class="ed-note warn">Résultat du code tel qu'il était à l'exécution : il a changé depuis.</div>`)
    : "";
  const note = renderRun(el.result, result, {
    stale,
    onStatement: (n) => runQuery(n),
    onPlace: () => lint.revealError(),
    openMenu: openInstanceMenu,
    notify: setDiffNote,
  });
  setDiffNote(note.text, note.kind);
}

el.run.addEventListener("click", () => runQuery());
el.modeResult.addEventListener("click", () => {
  if (!result) return;
  showResult();
  renderResult();
});

// ---- the recipe's history ----

function showHistoryView() {
  if (!current) return;
  hideSettings();
  el.diff.hidden = true;
  el.diffHead.hidden = true;
  el.code.hidden = true;
  el.hl.hidden = true;
  el.gutter.hidden = true;
  el.history.hidden = false;
  setStatus("", "");
  setDiffNote(tr("Read from the project's Git history · read-only.", "Lu dans l'historique Git du projet · lecture seule."), "");
  renderCompareControl();
  const key = current.project + "/" + current.name;
  if (historyOf === key) return;
  historyOf = key;
  showHistory(el.history, {
    instance: ctx.instance,
    project: current.project,
    kind: "recipe",
    name: current.name,
    type: current.type,
    // The code goes back into the field and nowhere else: saving it is the
    // person's Ctrl+S, like any other edit.
    restore: current.editable ? { dirty: () => dirty, run: restoreVersion } : null,
  });
}

// restoreVersion reads the recipe's code as an earlier save left it and puts it
// in the editor, unsaved. The settings are not part of it, and the note says so
// when the save changed them.
async function restoreVersion(version, label) {
  const recipe = current;
  try {
    const res = await api("/api/history/restore", {
      instance: ctx.instance, project: recipe.project, name: recipe.name, type: recipe.type, version,
    });
    if (current !== recipe) return;
    // Unchanged is about what DSS holds: the field may have been edited since,
    // and then the version is still worth putting back.
    if (res.unchanged && el.code.value === res.code) {
      setDiffNote(tr("This recipe's code is already this version's: nothing to restore.", "Le code de cette recipe est déjà celui de cette version : rien à restaurer."), "");
      return;
    }
    morph(() => {
      showCode();
      replaceCode(res.code, 0);
      el.code.scrollTop = 0;
      setDiffNote(
        tr(`Version of ${label} put back in the editor, `, `Version du ${label} remise dans l'éditeur, `) +
        (dirty ? tr("not saved yet: Ctrl+S saves it, Ctrl+Z goes back.", "pas encore enregistrée : Ctrl+S l'enregistre, Ctrl+Z revient.") : tr("it is the code saved in DSS.", "c'est le code enregistré dans DSS.")) +
        (res.settingsChanged ? tr(" The recipe's settings (inputs, outputs, parameters) have also changed since: they are not restored.", " Les réglages de la recipe (entrées, sorties, paramètres) ont aussi changé depuis : ils ne sont pas restaurés.") : ""),
        res.settingsChanged ? "warn" : "",
      );
    }, { inPlace: true });
  } catch (err) {
    if (current === recipe) setDiffNote(err.hint ? `${err.message} — ${err.hint}` : err.message, "warn");
  }
}

el.modeHistory.addEventListener("click", () => morph(showHistoryView, { inPlace: true }));
