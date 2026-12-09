// Comparing this project to another instance.
//
// The question is asked before every deployment — *is what is running over there
// the project I have in front of me?* — and until now it was answered by opening
// two tabs and reading two flows side by side. That finds the missing dataset
// and misses the one whose schema quietly gained a column.
//
// Two surfaces, and the split matters. The **flow** is painted by the verdict:
// what only exists here, what only exists there, what differs, and — dimmed —
// everything that matches, which on a healthy project is almost all of it. The
// **list** is the part you act on, ordered with the differences first, and it is
// the only place the objects that exist *only on the other instance* can appear
// at all: they have no card on this flow, because they are not in it.
//
// Everything is computed in Go. This file renders.
//
// What is deliberately not here: the line-by-line comparison of a recipe's code.
// It lives in the editor, on the recipe itself, where the code it is about is —
// and it is asked for one recipe at a time, so that reading a diff never costs a
// request per recipe of the project.

import { tr } from "./i18n.js";
import { api, escapeHTML } from "./api.js";
import { closeOnOutside } from "./dismiss.js";
import { morphPop, openOnAnswer } from "./motion.js";

const $ = (id) => document.getElementById(id);

const el = {
  btn: $("compare-btn"),
  panel: $("diff-panel"),
  title: $("diff-title"),
  note: $("diff-note"),
  list: $("diff-list"),
  kinds: $("diff-kinds"),
  clear: $("diff-clear"),
};

const WORDS = {
  changed: tr("changed", "modifié"),
  only_here: tr("only here", "seulement ici"),
  only_there: tr("only there", "seulement là-bas"),
  same: tr("identical", "identique"),
};

// What each kind of object is called in the filter. Only the kinds that turn up
// in a real flow are named; anything else keeps the word DSS gave it rather than
// being filed under a category this window made up.
const KINDS = {
  dataset: "Datasets",
  recipe: "Scripts",
  managed_folder: "Dossiers",
  saved_model: tr("Models", "Modèles"),
  streaming_endpoint: "Flux",
  model_evaluation_store: tr("Evaluations", "Évaluations"),
  scenario: tr("Scenarios", "Scénarios"),
};

let ctx = { instance: null, project: null };
let onPainted = () => {};
let onPick = () => {};
let current = null; // the diff as the server last computed it
let kind = "all"; // the type being read, when the list is filtered down to one
// Which comparison is the live one: a second instance picked while the first
// was still being read, or a view cleared meanwhile, must not be repainted by
// the older answer.
let seq = 0;

export function initDiff(options = {}) {
  onPainted = options.onPainted || onPainted;
  onPick = options.onPick || onPick;
}

export function setDiffContext({ instance, project }) {
  ctx.instance = instance;
  ctx.project = project;
}

export function isDiffOn() {
  return !!current;
}

// diffAgainst is the instance the running comparison is with, for the panels
// that open an object straight on its own comparison.
export function diffAgainst() {
  return current?.there || null;
}

// diffStates is what the flow paints itself with: ref → status, and only for the
// objects that differ. Everything else is left alone rather than marked
// "identical" — a flow where every card carries a verdict says nothing, and the
// point of the view is that the few that differ stand out.
export function diffStates() {
  if (!current) return null;
  const out = new Map();
  for (const o of current.objects) {
    if (o.status !== "same") out.set(o.ref, o.status);
  }
  return out;
}

export function clearDiff() {
  seq++;
  current = null;
  kind = "all";
  el.btn.setAttribute("aria-pressed", "false");
  closeDiffPanel();
  onPainted();
}

export function isDiffPanelOpen() {
  return !el.panel.hidden;
}

export function openDiffPanel() {
  morphPop(el.btn, el.panel, true, () => {
    el.panel.hidden = false;
    el.btn.setAttribute("aria-expanded", "true");
  });
}

export function closeDiffPanel() {
  morphPop(el.btn, el.panel, false, () => {
    el.panel.hidden = true;
    el.btn.setAttribute("aria-expanded", "false");
  });
}

// compareWith runs the comparison against one instance and opens the list on
// it. A failure is said in the list, where the eye already is.
export async function compareWith(instance) {
  if (!ctx.project) return;
  const mine = ++seq;
  current = null;
  kind = "all";
  const reading = api("/api/diff", {
    instance: ctx.instance,
    project: ctx.project,
    against: instance,
  });
  await openOnAnswer({
    mine: () => mine === seq,
    reading, label: tr("Comparison", "Comparaison"), btn: el.btn, panel: el.panel,
    waiting: () => {
      el.title.textContent = `${ctx.instance} → ${instance}`;
      el.title.title = "";
      el.note.hidden = true;
      el.kinds.hidden = true;
      el.list.innerHTML = tr(`<li class="diff-empty">Reading both instances…</li>`, `<li class="diff-empty">Lecture des deux instances…</li>`);
    },
    open: openDiffPanel,
    fill: (diff) => {
      current = diff;
      el.btn.setAttribute("aria-pressed", "true");
      render();
    },
    fail: (err) => {
      el.btn.setAttribute("aria-pressed", "false");
      el.list.innerHTML = `<li class="diff-empty">Comparaison impossible : ${escapeHTML(err.message)}</li>`;
    },
  });
  onPainted();
}

function render() {
  const c = current.counts;
  const total = c.changed + c.onlyHere + c.onlyThere;
  el.title.textContent = total
    ? tr(`${current.here} → ${current.there} · ${total} difference${total > 1 ? "s" : ""}`, `${current.here} → ${current.there} · ${total} écart${total > 1 ? "s" : ""}`)
    : `${current.here} → ${current.there} · identiques`;
  el.title.title = tr(`${c.same} identical, ${c.changed} changed, ${c.onlyHere} only here, ${c.onlyThere} only on ${current.there}`, `${c.same} identiques, ${c.changed} modifiés, ${c.onlyHere} seulement ici, ${c.onlyThere} seulement sur ${current.there}`);
  const note = [current.note, codeNote(), current.waived].filter(Boolean).join(" ");
  el.note.hidden = !note;
  el.note.textContent = note;

  const rows = current.objects.filter((o) => o.status !== "same");
  renderKinds(rows);
  if (!rows.length) {
    el.list.innerHTML = tr(`<li class="diff-empty">Both instances hold the same project, script code included.</li>`, `<li class="diff-empty">Les deux instances portent le même projet, code des scripts compris.</li>`);
    return;
  }
  const shown = rows.filter((o) => kind === "all" || o.kind === kind);
  if (!shown.length) {
    el.list.innerHTML = tr(`<li class="diff-empty">No difference of this kind.</li>`, `<li class="diff-empty">Aucun écart de ce type.</li>`);
    return;
  }
  el.list.innerHTML = shown.map(row).join("");
}

// codeNote says what the code pass did, because "no code difference" and "the
// code was never read" are the same silence in a list and only one of them is
// safe to deploy on.
function codeNote() {
  if (!current.codeRead && !current.codeUnread && !current.codeSkipped) return "";
  const out = [tr(`Code compared on ${current.codeRead} script${current.codeRead > 1 ? "s" : ""}.`, `Code comparé sur ${current.codeRead} script${current.codeRead > 1 ? "s" : ""}.`)];
  if (current.codeUnread) {
    out.push(tr(`${current.codeUnread} whose code could not be read on both sides — it is said on the object's line.`, `${current.codeUnread} dont le code n'a pas pu être lu des deux côtés — c'est dit sur la ligne de l'objet.`));
  }
  if (current.codeSkipped) {
    out.push(tr(`${current.codeSkipped} more were not opened: beyond that, reading is a volley of requests nobody asked for.`, `${current.codeSkipped} de plus n'ont pas été ouvertes : au-delà, la lecture est un tir de requêtes que personne n'a demandé.`));
  }
  return out.join(" ");
}

// renderKinds offers one filter per kind that actually has a difference, with
// what it holds. Not a fixed list of every kind DSS knows: a filter that would
// empty the list whatever you click is a control that does nothing, and three
// quarters of a fixed list is that.
function renderKinds(rows) {
  const counts = new Map();
  for (const o of rows) counts.set(o.kind, (counts.get(o.kind) || 0) + 1);
  // One kind is no choice, and the list already says which it is.
  el.kinds.hidden = counts.size < 2;
  if (el.kinds.hidden) {
    kind = "all";
    return;
  }
  if (kind !== "all" && !counts.has(kind)) kind = "all";

  const button = (value, label, n) =>
    `<button class="seg-btn" type="button" data-kind="${escapeHTML(value)}"
       aria-pressed="${value === kind}">${escapeHTML(label)} <span class="ds-count">${n}</span></button>`;
  el.kinds.innerHTML =
    button("all", tr("All", "Tout"), rows.length) +
    [...counts]
      .sort((a, b) => b[1] - a[1])
      .map(([k, n]) => button(k, KINDS[k] || k, n))
      .join("");
}

function row(o) {
  const reasons = (o.reasons || [])
    .map((r) => `<span class="diff-reason">${escapeHTML(r)}</span>`)
    .join("");
  return `<li class="diff-item diff-${escapeHTML(o.status)}" data-ref="${escapeHTML(o.ref)}">
      <div class="diff-row">
        <span class="diff-dot" aria-hidden="true"></span>
        <span class="diff-name">${escapeHTML(o.name)}</span>
        <span class="diff-status">${escapeHTML(WORDS[o.status] || o.status)}</span>
      </div>
      ${reasons}
    </li>`;
}

// ---- wiring ----

el.clear.addEventListener("click", clearDiff);

el.kinds.addEventListener("click", (e) => {
  const btn = e.target.closest(".seg-btn");
  if (!btn) return;
  kind = btn.dataset.kind;
  render();
});

el.list.addEventListener("click", (e) => {
  const item = e.target.closest(".diff-item");
  if (!item) return;
  // An object that only exists on the other instance has no card to go to, and
  // saying so beats a click that appears to do nothing.
  if (item.classList.contains("diff-only_there")) return;
  onPick(item.dataset.ref);
});

// A press outside closes it. Deliberately not the wheel, which is the rule the
// context menu has and which does not transfer: that menu is placed at a point
// on the canvas, so scrolling moves the world out from under it. This panel is
// anchored to its button in the topbar, which does not move — and it has its own
// scrollbar, so closing on the wheel would close it on the one gesture someone
// makes to read the bottom of the list.
closeOnOutside({
  isOpen: () => !el.panel.hidden,
  inside: "#diff-panel, #compare-btn",
  close: closeDiffPanel,
});
