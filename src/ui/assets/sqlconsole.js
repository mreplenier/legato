// The SQL console: a query written by hand and sent to Snowflake.
//
// A panel of the bottom, opened from the dock row. What it sends and what comes
// back are the recipe editor's — the same variables replaced, the same limit on
// the last statement, the same two questions asked before sending (the text
// that writes, the query that cannot be limited) — so the answer is drawn by the
// same code (runresult.js) and the button armed by the same one (runner.js).
// This module is the part that is not shared: where the text comes from, which
// connection scopes the completion, and what is kept between two openings.
//
// What the text runs as is said in the header and not assumed: the rows come
// with the token's rights, from the account the settings name, and every
// execution is a session of its own — a USE does not survive to the next press.

import { tr } from "./i18n.js";
import { api, apiPost, escapeHTML } from "./api.js";
import { getPref, setPref } from "./prefs.js";
import { wireCompletion } from "./complete.js";
import { wireCodeField } from "./codefield.js";
import { wireLint } from "./lint.js";
import { wireFind } from "./find.js";
import { wireMultiCaret } from "./multicaret.js";
import { insertText } from "./codekeys.js";
import { createRunner } from "./runner.js";
import { renderRun } from "./runresult.js";
import {
  pullHeight, pullWidth, wireLayout, dismissSheet, hideSheetNow, isSheetShown, revealSheet,
} from "./sheet.js";
import { closeOnOutside } from "./dismiss.js";
import { watchSlot } from "./slot.js";

const $ = (id) => document.getElementById(id);

const el = {
  panel: $("console"),
  grip: $("console-grip"),
  close: $("console-close"),
  connWrap: $("console-conn-wrap"),
  conn: $("console-conn"),
  who: $("console-who"),
  off: $("console-off"),
  offText: $("console-off-text"),
  offSettings: $("console-off-settings"),
  body: $("console-body"),
  code: $("console-code"),
  hl: $("console-highlight"),
  gutter: $("console-gutter"),
  mark: $("console-mark"),
  sheet: $("console-dock"),
  sheetGrip: $("console-sheet-grip"),
  sheetGripV: $("console-sheet-grip-v"),
  layout: $("console-layout"),
  sheetClose: $("console-sheet-close"),
  stale: $("console-stale"),
  result: $("console-result"),
  note: $("console-note"),
  histBtn: $("console-hist-btn"),
  hist: $("console-hist-pop"),
  format: $("console-format"),
  resultBtn: $("console-result-btn"),
  run: $("console-run"),
  button: $("console-btn"),
};

// What is kept between two openings: the text being written, and the queries
// that were run. In the interface's own prefs, on the server, so that a restart
// of the window does not take them.
const DRAFT_KEY = "legato.consoleDraft";
const HISTORY_KEY = "legato.consoleHistory";
// Bounds, because prefs are stamped into every page: a history of fifty
// screens of SQL would be shipped with each load. A text over the bound is not
// cut — a query with its tail missing is a different query — it is not kept,
// and that is said.
const MAX_ENTRIES = 25;
const MAX_ENTRY = 8000;
const MAX_DRAFT = 50000;

let ctx = { instance: null, project: null };
let info = null; // what /api/console last said, for this project and connection
let ticket = 0;
let result = null;
let running = false;
let pinned = ""; // the text the last press sent, and the one an armed press sends again
// Where pinned was taken from: the field as it was, and the offset in it. A
// refused run's marks are about pinned alone — a statement, or a selection.
let pinnedIn = { value: "", from: 0 };
let history = readHistory();
let openSettings = () => {};
let openMenu = null;

export function initConsole(options = {}) {
  openSettings = options.openSettings || openSettings;
  openMenu = options.openMenu || openMenu;
  // It stops where the right-hand panel starts: ten pixels of ground between
  // the two, as everywhere else on the canvas.
  watchSlot((covered) => el.panel.style.setProperty("--console-r", `${Math.max(10, covered)}px`));
}

export function setConsoleContext({ instance, project }) {
  const changed = ctx.instance !== instance || ctx.project !== project;
  ctx = { instance, project };
  if (!changed) return;
  // A result is about one project's variables and one instance's rights.
  info = null;
  result = null;
  runner.disarm();
  hideSheetNow(el.sheet);
  renderFooter();
  if (!el.panel.hidden) refresh();
}

export function isConsoleOpen() {
  return !el.panel.hidden && !closing;
}

// consoleInset is how much of the canvas's bottom the console covers, for
// framing: see FlowView.setInsetBottomSource.
export function consoleInset() {
  if (el.panel.hidden || closing) return 0;
  return Math.max(0, el.panel.parentElement.clientHeight - el.panel.offsetTop + 6);
}

export function toggleConsole() {
  if (el.panel.hidden || closing) openConsole();
  else closeConsole();
}

// openConsole raises the panel. With `sql` the text is replaced — and what was
// there, if it was never run, goes to the history first rather than being lost.
export function openConsole({ sql, connection, note } = {}) {
  if (!ctx.project) return;
  if (sql !== undefined) setText(sql, { keep: true });
  const wasHidden = el.panel.hidden || closing;
  finishClose(false);
  el.panel.hidden = false;
  el.button.setAttribute("aria-pressed", "true");
  if (wasHidden) lint.refresh();
  if (wasHidden || connection) refresh(connection);
  if (note) setNote(note.text, note.kind || "");
  el.code.focus();
}

// The panel leaves the way it came, and is hidden once that is over. The timer
// is the fallback for when no animation runs (reduced motion), which would
// never fire animationend; `closing` makes everything else read it as closed.
let closing = false;
let closeTimer = 0;

function finishClose(hide) {
  clearTimeout(closeTimer);
  el.panel.removeEventListener("animationend", onCloseEnd);
  el.panel.classList.remove("closing");
  closing = false;
  if (hide) {
    el.panel.hidden = true;
    lint.clear();
    find.close();
  }
}

function onCloseEnd(e) {
  if (e.target === el.panel) finishClose(true);
}

export function closeConsole() {
  if (el.panel.hidden || closing) return;
  closing = true;
  el.panel.classList.add("closing");
  el.panel.addEventListener("animationend", onCloseEnd);
  closeTimer = setTimeout(() => finishClose(true), 600);
  el.button.setAttribute("aria-pressed", "false");
  setHistoryOpen(false);
  flushDraft();
}

// queryTable opens the console on a dataset's table. The name of the table is
// worked out in Go, and when it cannot be — a dataset defined by a query, a
// table that needs a variable not readable here, a connection not read
// directly — the console opens all the same and says why, rather than the
// gesture doing nothing.
export async function queryTable(name) {
  if (!ctx.project) return;
  try {
    const res = await api("/api/console/table", { instance: ctx.instance, project: ctx.project, name });
    openConsole({ sql: res.sql, connection: res.connection, note: { text: tr(`The table of ${name}.`, `Table de ${name}.`) } });
  } catch (err) {
    openConsole({ note: { text: err.message, kind: "warn" } });
  }
}

// ---- what the server says the console can do ----

async function refresh(connection) {
  const mine = ++ticket;
  const params = { instance: ctx.instance, project: ctx.project };
  const want = connection || el.conn.value;
  if (want) params.connection = want;
  try {
    const res = await api("/api/console", params);
    if (mine !== ticket) return;
    info = res;
  } catch (err) {
    if (mine !== ticket) return;
    info = { ready: false, why: err.message };
  }
  renderInfo();
}

function renderInfo() {
  const ready = !!info?.ready;
  el.off.hidden = ready || !info;
  el.body.hidden = !ready && !!info;
  el.offText.textContent = info?.why || "";
  // Without a Snowflake there is nothing to run or to format for: the buttons
  // are not there rather than there and dead. The history is: it is a list of
  // text, and worth reading wherever it can be copied from.
  el.run.hidden = !ready && !!info;
  el.format.hidden = !ready && !!info;
  if (!ready) {
    el.connWrap.hidden = true;
    el.who.textContent = "";
    return;
  }
  const conns = info.connections || [];
  el.conn.innerHTML = conns.map((c) =>
    `<option value="${escapeHTML(c)}"${c === info.connection ? " selected" : ""}>${escapeHTML(c)}</option>`).join("");
  // One connection is not a choice, and a control that offers no choice is
  // noise: it is named in the line beside it instead.
  el.connWrap.hidden = conns.length < 2;
  const bits = [conns.length < 2 ? info.connection : "", info.role, info.warehouse].filter(Boolean);
  el.who.textContent = bits.join(" · ") || info.account;
  el.who.title = [
    `Compte ${info.account}`,
    tr(`role ${info.role || "the token's default"}`, `rôle ${info.role || "par défaut du jeton"}`),
    tr(`warehouse ${info.warehouse || "default"}`, `entrepôt ${info.warehouse || "par défaut"}`),
    info.database ? `base ${info.database}${info.schema ? "." + info.schema : ""}` : "",
  ].filter(Boolean).join(" · ") +
    tr("\nRows are read with the token's rights, not the DSS connection's.", "\nLes lignes sont lues avec les droits du jeton, pas ceux de la connexion DSS.") +
    tr("\nEach run opens its own session: a USE does not survive to the next.", "\nChaque exécution ouvre sa propre session : un USE ne survit pas à la suivante.");
  // What could not be read is said where the person is looking, not folded.
  if (info.notes?.length && !result) setNote(info.notes.join(" "), "warn");
}

el.conn.addEventListener("change", () => refresh(el.conn.value));
el.offSettings.addEventListener("click", () => openSettings());

// ---- the text ----

// Before the completion: with several carets the keys are theirs.
const carets = wireMultiCaret({ code: el.code, hl: el.hl });
wireCompletion(el.code, {
  paused: carets.active,
  sources: () => info?.inputs || [],
  variables: () => info?.known || [],
  type: () => "sql_query",
});
const field = wireCodeField({ code: el.code, hl: el.hl, gutter: el.gutter, type: () => "sql_query" });
// Read as the typing settles, with the rules of a query that is read once on
// screen: what warns about a recipe's output table does not apply here.
const lint = wireLint({
  code: el.code,
  hl: el.hl,
  gutter: el.gutter,
  context: "console",
  inputs: () => info?.inputs || [],
  enabled: () => !el.panel.hidden && !closing,
});
const find = wireFind({ code: el.code, hl: el.hl, selectAll: carets.set });

el.code.value = getPref(DRAFT_KEY) || "";
field.paint();

let draftTimer = 0;
el.code.addEventListener("input", () => {
  // New text is a new question: what an armed press was about no longer is.
  runner.disarm();
  clearTimeout(draftTimer);
  draftTimer = setTimeout(flushDraft, 600);
  markStale();
});
function flushDraft() {
  clearTimeout(draftTimer);
  const text = el.code.value;
  if (!text.trim()) setPref(DRAFT_KEY, null);
  else if (text.length <= MAX_DRAFT) setPref(DRAFT_KEY, text);
  else setNote(tr(`This text is too long to be kept between two openings (${MAX_DRAFT} characters at most).`, `Ce texte est trop long pour être gardé entre deux ouvertures (${MAX_DRAFT} caractères au plus).`), "warn");
}
window.addEventListener("pagehide", flushDraft);

// setText replaces the text through the field's own undo stack when it can, so
// that Ctrl+Z brings back what was there. `keep` puts what was there, if it was
// not already in the history, into it: a gesture from the flow must not cost
// what was being typed.
function setText(text, { keep = false } = {}) {
  const before = el.code.value;
  if (keep && before.trim() && before !== text) remember(before, "", false);
  el.code.focus();
  el.code.setSelectionRange(0, before.length);
  if (!insertText(el.code, text)) {
    el.code.value = text;
    el.code.dispatchEvent(new Event("input"));
  }
  el.code.setSelectionRange(text.length, text.length);
  el.code.scrollTop = 0;
}

// statementAt returns the statement the caret is in, the way Snowflake's
// worksheet does: the text between the ";" before it and the one after. A ";"
// inside a string, a quoted identifier or a comment does not end anything.
// A caret in the blanks after the last ";" means the last statement, and a
// text without any ";" is one statement whole. `alone` says there was no
// choice to make, which is when there is nothing worth pointing at.
function statementSpan(value, caret) {
  const spans = [];
  let from = 0;
  for (let i = 0; i < value.length; i++) {
    const c = value[i];
    if ((c === "-" && value[i + 1] === "-") || (c === "/" && value[i + 1] === "/")) {
      const nl = value.indexOf("\n", i);
      i = nl < 0 ? value.length : nl;
    } else if (c === "/" && value[i + 1] === "*") {
      const end = value.indexOf("*/", i + 2);
      i = end < 0 ? value.length : end + 1;
    } else if (c === "'" || c === '"' || c === "`") {
      for (i++; i < value.length; i++) {
        if (value[i] === "\\" && c === "'") i++;
        else if (value[i] === c) {
          if (value[i + 1] === c) i++;
          else break;
        }
      }
    } else if (c === ";") {
      spans.push([from, i + 1]);
      from = i + 1;
    }
  }
  spans.push([from, value.length]);
  const whole = { from: 0, to: value.length, alone: true };
  if (spans.length === 1) return whole;
  const real = spans.filter(([a, b]) => value.slice(a, b).replace(/;/g, "").trim());
  if (!real.length) return whole;
  const [lo, hi] = real.find(([a, b]) => caret >= a && caret <= b)
    || real.filter(([, b]) => b <= caret).pop()
    || real[0];
  return { from: lo, to: hi, alone: real.length < 2 };
}

function statementAt(value, caret) {
  const { from, to } = statementSpan(value, caret);
  return value.slice(from, to);
}

// The bar beside the lines that Ctrl+Enter would send. A selection is its own
// cue, and a text with a single statement has nothing to tell apart, so both
// leave it away; what remains is the case where the caret decides.
function markStatement() {
  const { selectionStart: s, selectionEnd: e, value } = el.code;
  const { from, to, alone } = statementSpan(value, s);
  if (s !== e || alone || !value.slice(from, to).trim()) {
    el.mark.hidden = true;
    return;
  }
  const text = value.slice(from, to);
  const a = from + text.length - text.trimStart().length;
  const b = to - (text.length - text.trimEnd().length);
  let first = 0, last = 0;
  for (let i = 0; i < b; i++) {
    if (value.charCodeAt(i) !== 10) continue;
    if (i < a) first++;
    last++;
  }
  const lh = parseFloat(getComputedStyle(el.code).lineHeight);
  const bar = el.mark.firstElementChild;
  bar.style.top = `${12 + first * lh}px`;
  bar.style.height = `${(last - first + 1) * lh}px`;
  el.mark.hidden = false;
  moveMark();
}

function moveMark() {
  el.mark.firstElementChild.style.transform = `translateY(${-el.code.scrollTop}px)`;
}

// textToRun is the selection when there is one, else the statement under the
// caret: running one query out of a page of drafts is what a console is for.
function textToRun() {
  const { selectionStart: s, selectionEnd: e, value } = el.code;
  if (s !== e && value.slice(s, e).trim()) return { text: value.slice(s, e), from: s };
  const { from, to } = statementSpan(value, s);
  return { text: value.slice(from, to), from };
}

el.code.addEventListener("input", markStatement);
el.code.addEventListener("scroll", moveMark);
el.code.addEventListener("blur", () => { el.mark.hidden = true; });
el.code.addEventListener("focus", markStatement);
document.addEventListener("selectionchange", () => {
  if (document.activeElement === el.code) markStatement();
});

el.code.addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
    e.preventDefault();
    press();
    return;
  }
  if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.code === "KeyF") {
    e.preventDefault();
    formatCode();
    return;
  }
});

// Escape in the console is for the console, and takes what was opened last in
// it: the history, then the result, then the panel itself. It listens on the
// panel rather than the field so that it also works from the result table and
// the buttons; the completion, the cell card and the like have taken their own
// Escape before it gets here. The document's handlers, which would close
// whichever panel is on the right, are not for a keystroke typed here.
el.panel.addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || e.defaultPrevented) return;
  e.stopPropagation();
  e.preventDefault();
  if (!el.hist.hidden) {
    setHistoryOpen(false);
    el.code.focus();
  } else if (isConsoleResultOpen()) {
    closeConsoleResult();
    el.code.focus();
  } else {
    document.activeElement?.blur?.();
    closeConsole();
  }
});

async function formatCode() {
  const before = el.code.value;
  if (!before.trim() || el.format.hidden) return;
  try {
    const res = await apiPost("/api/recipe/format", { type: "sql_query", code: before });
    if (el.code.value !== before) return; // typed meanwhile
    if (!res.changes) {
      setNote(tr("Already formatted: nothing to change.", "Déjà formaté : rien à changer."), "");
      return;
    }
    const { selectionStart } = el.code;
    setText(res.code);
    const at = Math.min(selectionStart, res.code.length);
    el.code.setSelectionRange(at, at);
    setNote(tr(`${res.changes} change${res.changes > 1 ? "s" : ""} of form. Ctrl+Z to go back.`, `${res.changes} changement${res.changes > 1 ? "s" : ""} de forme. Ctrl+Z pour revenir.`), "");
  } catch (err) {
    setNote(err.message, "warn");
  }
}
el.format.addEventListener("click", formatCode);

// ---- running ----

const runner = createRunner({
  button: el.run,
  snapshot: () => pinned,
  request: ({ unbounded, writes }) => apiPost("/api/console/run", {
    instance: ctx.instance,
    project: ctx.project,
    connection: info?.connection || el.conn.value,
    sql: pinned,
    unbounded,
    writes,
  }),
  show,
});

function press() {
  if (running || el.run.hidden || !ctx.project) return;
  if (!info) {
    setNote(tr("The console is getting ready: a moment.", "La console se prépare : un instant."), "");
    return;
  }
  // A question was asked of one text and is answered for that text, whatever
  // was selected or typed since.
  if (!runner.armed()) {
    const { text, from } = textToRun();
    pinned = text;
    pinnedIn = { value: el.code.value, from };
  }
  if (!pinned.trim()) {
    setNote(tr("Nothing to run: the text is empty.", "Rien à exécuter : le texte est vide."), "warn");
    return;
  }
  const project = ctx.project, instance = ctx.instance;
  runner.run(0, { alive: () => ctx.project === project && ctx.instance === instance });
}
el.run.addEventListener("click", press);

let tick = 0;
function show(r) {
  result = r;
  // A new run is a new answer: the last refusal's marks go when it starts.
  if (r.loading) lint.setError();
  else if (r.place?.marks) placeError(r);
  if (r.loading) {
    running = true;
    showSheet();
    const started = Date.now();
    const say = () => {
      const s = Math.round((Date.now() - started) / 1000);
      el.result.innerHTML = tr(`<div class="ed-note">Running on ${escapeHTML(info?.connection || "")}…${s >= 2 ? ` ${s} s` : ""}</div>`, `<div class="ed-note">Exécution sur ${escapeHTML(info?.connection || "")}…${s >= 2 ? ` ${s} s` : ""}</div>`);
    };
    say();
    clearInterval(tick);
    tick = setInterval(say, 1000);
    return;
  }
  running = false;
  clearInterval(tick);
  // It ran — rows or a failure — so it is worth finding again. A question that
  // was asked instead of running is not: nothing was sent.
  if (r.data || r.error) remember(r.of, info?.connection || "", true);
  showSheet();
  renderResult();
}

// placeError puts the marks of a refused run in the field: they are about the
// text sent, which started `from` into the field as it was then.
function placeError(r) {
  const { value, from } = pinnedIn;
  const lines = (value.slice(0, from).match(/\n/g) || []).length;
  const marks = r.place.marks.map((m) => ({ line: m.line + lines, from: m.from + from, to: m.to + from }));
  lint.setError(marks, r.error, value);
}

function renderResult() {
  if (!result || result.loading) return;
  const note = renderRun(el.result, result, { openMenu, notify: setNote, onPlace: () => lint.revealError() });
  setNote(note.text, note.kind);
  markStale();
}

// A band over the rows rather than a line inside them: the text changes with
// every keystroke, and a table redrawn each time would lose its sort and its
// scroll for a notice.
function markStale() {
  el.stale.hidden = !result || result.loading || !result.of || el.code.value.includes(result.of);
}

function showSheet() {
  revealSheet(el.sheet);
  renderFooter();
}

function renderFooter() {
  el.resultBtn.hidden = !result || isSheetShown(el.sheet);
}

export function isConsoleResultOpen() {
  return isConsoleOpen() && isSheetShown(el.sheet);
}

export function closeConsoleResult() {
  dismissSheet(el.sheet);
  renderFooter();
}

el.sheetClose.addEventListener("click", () => {
  closeConsoleResult();
  el.code.focus();
});
el.resultBtn.addEventListener("click", () => {
  showSheet();
  renderResult();
});

function setNote(text, kind) {
  el.note.textContent = text;
  el.note.className = "editor-note" + (kind ? " " + kind : "");
}

// ---- the history ----

function readHistory() {
  try {
    const list = JSON.parse(getPref(HISTORY_KEY) || "[]");
    return Array.isArray(list) ? list.filter((h) => h && typeof h.sql === "string") : [];
  } catch {
    return [];
  }
}

// remember puts a text first, once. `ran` says it was sent; a text kept only
// because it was about to be replaced is marked as a draft.
function remember(sql, connection, ran) {
  if (!sql.trim()) return;
  // A draft already in the list is not worth more than what it already is.
  if (!ran && history.some((h) => h.sql === sql)) return;
  if (sql.length > MAX_ENTRY) {
    setNote(tr(`This query is too long for the history (${MAX_ENTRY} characters at most): it is not kept there.`, `Cette requête est trop longue pour l'historique (${MAX_ENTRY} caractères au plus) : elle n'y est pas gardée.`), "warn");
    return;
  }
  history = history.filter((h) => h.sql !== sql);
  history.unshift({ sql, connection, at: Date.now(), ran });
  history.length = Math.min(history.length, MAX_ENTRIES);
  setPref(HISTORY_KEY, JSON.stringify(history));
  if (!el.hist.hidden) renderHistory();
}

function setHistoryOpen(open) {
  el.hist.hidden = !open;
  el.histBtn.setAttribute("aria-expanded", String(open));
  if (open) {
    // The popup opens upward inside a panel that clips: it may not be taller
    // than the room above its button.
    el.hist.style.setProperty("--console-hist-h", `${Math.max(120, el.panel.offsetHeight - 70)}px`);
    renderHistory();
  }
}

function renderHistory() {
  if (!history.length) {
    el.hist.innerHTML = tr(`<div class="ch-empty">Nothing run yet.</div>`, `<div class="ch-empty">Rien d'exécuté pour l'instant.</div>`);
    return;
  }
  const when = (at) => new Date(at).toLocaleString("fr-FR", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
  el.hist.innerHTML = `<div class="jobs-head"><span>Historique</span>` +
    tr(`<button class="btn btn-quiet btn-tiny" type="button" data-clear>Clear</button></div>`, `<button class="btn btn-quiet btn-tiny" type="button" data-clear>Vider</button></div>`) +
    history.map((h, i) => {
      const first = h.sql.trim().split("\n").find((l) => l.trim()) || "";
      return `<button class="ch-item" type="button" data-i="${i}" title="${escapeHTML(h.sql.slice(0, 600))}">` +
        `<span class="ch-sql">${escapeHTML(first)}</span>` +
        `<span class="ch-meta${h.ran ? "" : " draft"}">${escapeHTML(when(h.at))}${h.connection ? " · " + escapeHTML(h.connection) : ""}${h.ran ? "" : tr(" · not run", " · pas exécutée")}</span>` +
        `</button>`;
    }).join("");
}

el.hist.addEventListener("click", (e) => {
  if (!(e.target instanceof Element)) return;
  if (e.target.closest("[data-clear]")) {
    history = [];
    setPref(HISTORY_KEY, null);
    renderHistory();
    return;
  }
  const item = e.target.closest(".ch-item");
  if (!item) return;
  const entry = history[Number(item.dataset.i)];
  if (!entry) return;
  setHistoryOpen(false);
  setText(entry.sql, { keep: true });
  setNote(tr("Query put back in the field; the text before is in the history.", "Requête remise dans le champ ; le texte d'avant est dans l'historique."), "");
});
el.histBtn.addEventListener("click", () => setHistoryOpen(el.hist.hidden));
closeOnOutside({ isOpen: () => !el.hist.hidden, inside: ".console-hist", close: () => setHistoryOpen(false) });

// ---- the panel ----

// Where the result goes: under the code, or beside it. A wide screen has the
// width for two columns, and a long query is read better against its rows than
// above them. Remembered, like the heights.
wireLayout({ panel: el.panel, button: el.layout, key: "legato.consoleLayout" });

const topbar = () => parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--topbar-h")) || 0;

el.close.addEventListener("click", closeConsole);
el.button.addEventListener("click", toggleConsole);

// Pulled from its top edge, and the result sheet from its own: what is
// remembered is the height each was left at.
pullHeight({
  grip: el.grip,
  sheet: el.panel,
  cssVar: "--console-h",
  key: "legato.consoleH",
  min: 200,
  max: () => el.panel.parentElement.clientHeight - topbar() - 70,
});
pullHeight({
  grip: el.sheetGrip,
  sheet: el.sheet,
  cssVar: "--console-run-h",
  key: "legato.consoleRunH",
  max: () => el.body.offsetHeight - 90,
});
pullWidth({
  grip: el.sheetGripV,
  sheet: el.sheet,
  cssVar: "--console-run-w",
  key: "legato.consoleRunW",
  max: () => el.body.offsetWidth - 240,
});
