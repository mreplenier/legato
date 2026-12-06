// A project's documentation, written to disk.
//
// The server reads the project, composes the document and writes the files;
// this panel picks the format and says where they went. It cannot be a
// download: none of the three native windows lets a page save a file, so the
// file is the server's to write and the desktop's to open.

import { tr } from "./i18n.js";
import { apiPost, escapeHTML, softBreak } from "./api.js";
import { getPref, setPref } from "./prefs.js";
import { morph } from "./motion.js";

const $ = (id) => document.getElementById(id);

const el = {
  panel: $("docs"),
  title: $("docs-title"),
  status: $("docs-status"),
  close: $("docs-close"),
  formats: $("docs-formats"),
  hint: $("docs-format-hint"),
  contents: $("docs-contents"),
  result: $("docs-result"),
  where: $("docs-where"),
  notes: $("docs-notes"),
  open: $("docs-open"),
  folder: $("docs-folder"),
  note: $("docs-note"),
  export: $("docs-export"),
};

// What each format is for, and what it holds. Said before exporting, so that
// the choice is made knowing what comes out.
const FORMATS = {
  html: {
    hint: tr("A single page, fonts and images included: to send, archive or print.", "Une seule page, polices et images comprises : à envoyer, archiver ou imprimer."),
    contents: [
      [tr("Overview", "Vue d'ensemble"), tr("what the project holds, the map of zones and the whole flow", "ce que le projet contient, la carte des zones et le flow complet")],
      ["Zones", tr("one per zone: its flow, what it receives, what it feeds", "une par zone : son flow, ce qu'elle reçoit, ce qu'elle alimente")],
      ["Recipes", tr("each with what it reads and what it writes", "chacune avec ce qu'elle lit et ce qu'elle écrit")],
      [tr("Data dictionary", "Dictionnaire de données"), tr("every dataset: storage, description, columns and their comments", "chaque dataset : stockage, description, colonnes et leurs commentaires")],
    ],
  },
  markdown: {
    hint: tr("A README.md and its images in img/: what a Git repository shows as is, and a wiki takes up.", "Un README.md et ses images dans img/ : ce qu'un dépôt Git affiche tel quel, et qu'un wiki reprend."),
    contents: null, // the same document as the page
  },
};
FORMATS.markdown.contents = FORMATS.html.contents;

const PREF = "legato.docs.format";

let ctx = { instance: null, project: null };
let format = FORMATS[getPref(PREF)] ? getPref(PREF) : "html";
let written = null; // the last export's answer
let busy = false;
let onDismissed = () => {};

export function initDocs(options = {}) {
  onDismissed = options.onDismissed || onDismissed;
}

export function setDocsContext({ instance, project }) {
  if (ctx.project !== project || ctx.instance !== instance) written = null;
  ctx.instance = instance;
  ctx.project = project;
}

export function isDocsOpen() {
  return !el.panel.hidden;
}

export function closeDocsPanel() {
  el.panel.hidden = true;
}

export function dismissDocsPanel() {
  closeDocsPanel();
  onDismissed();
}

export function openDocsPanel() {
  if (!ctx.project) return;
  el.panel.hidden = false;
  el.title.textContent = ctx.project;
  render();
}

function render() {
  for (const b of el.formats.querySelectorAll(".seg-btn")) {
    b.setAttribute("aria-pressed", String(b.dataset.format === format));
  }
  const f = FORMATS[format];
  el.hint.textContent = f.hint;
  el.contents.innerHTML = f.contents
    .map(([name, what]) => `<li>${escapeHTML(name)}<span>${escapeHTML(what)}</span></li>`)
    .join("");
  const shown = written && written.format === format ? written : null;
  el.result.hidden = !shown;
  if (shown) {
    el.where.innerHTML = softBreak(shown.res.dir);
    el.notes.innerHTML = (shown.res.notes || []).map((n) => `<li>${escapeHTML(n)}</li>`).join("");
    el.open.hidden = el.folder.hidden = !shown.res.canOpen;
  }
  el.export.disabled = busy;
  el.export.textContent = shown ? tr("Export again", "Exporter à nouveau") : tr("Export", "Exporter");
}

async function runExport() {
  if (busy || !ctx.project) return;
  const project = ctx.project;
  const asked = format;
  busy = true;
  setStatus("", tr("Reading the project…", "Lecture du projet…"));
  setNote("", "");
  render();
  try {
    const res = await apiPost("/api/doc/export", { instance: ctx.instance, project, format: asked });
    if (ctx.project !== project) return;
    written = { format: asked, res };
    const n = res.files.length;
    setStatus("saved", n > 1 ? tr(`${n} files written`, `${n} fichiers écrits`) : tr("Written", "Écrit"));
  } catch (err) {
    setStatus("error", tr("Failed", "Échec"));
    setNote(err.hint ? `${err.message} — ${err.hint}` : err.message, "warn");
  } finally {
    busy = false;
    render();
  }
}

async function openPath(path) {
  try {
    await apiPost("/api/doc/open", { path });
  } catch (err) {
    setNote(err.message, "warn");
  }
}

function setStatus(kind, text) {
  el.status.className = "save-state" + (kind ? " " + kind : "");
  el.status.textContent = text;
}

function setNote(text, kind) {
  el.note.className = "editor-note" + (kind ? " " + kind : "");
  el.note.textContent = text;
}

el.formats.addEventListener("click", (e) => {
  const b = e.target.closest(".seg-btn");
  if (!b || busy) return;
  format = b.dataset.format;
  setPref(PREF, format);
  setStatus("", "");
  setNote("", "");
  render();
});
el.close.addEventListener("click", () => morph(dismissDocsPanel));
el.export.addEventListener("click", runExport);
el.open.addEventListener("click", () => written && openPath(written.res.main));
el.folder.addEventListener("click", () => written && openPath(written.res.dir));
