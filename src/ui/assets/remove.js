// Deleting objects.
//
// This is the only action in this window that cannot be undone, and the only one
// whose consequences reach objects nobody named — so it is the only one that
// gets a panel of its own before it happens.
//
// A modal asking "are you sure?" would be the wrong shape here, and not
// because modals are wrong: because the honest answer to it needs
// three lists nobody has seen yet. What actually goes — a dataset drags the
// recipe that writes it, or that recipe cannot be opened again. What breaks and
// is *not* deleted — the recipes reading it, which is how a deletion in one
// corner of a project stops a build in another. And what the data should do,
// which is a separate question from the definition and only answerable where
// this project owns the table.
//
// The button arms rather than firing, exactly as the full rebuild's does. Same
// reason, one step further: there, a mistake costs an hour of cluster time; here
// it costs a table.

import { tr } from "./i18n.js";
import { api, apiPost, escapeHTML } from "./api.js";
import { morph } from "./motion.js";

const $ = (id) => document.getElementById(id);

const el = {
  panel: $("remove"),
  title: $("rm-title"),
  status: $("rm-status"),
  close: $("rm-close"),
  objects: $("rm-objects"),
  count: $("rm-count"),
  breaksSec: $("rm-breaks-sec"),
  breaks: $("rm-breaks"),
  breaksCount: $("rm-breaks-count"),
  orphansSec: $("rm-orphans-sec"),
  orphans: $("rm-orphans"),
  dataSec: $("rm-data-sec"),
  tables: $("rm-tables"),
  note: $("rm-note"),
  go: $("rm-go"),
};

// Long enough to read the sentence under the button, short enough that an armed
// delete cannot still be armed when you come back from somewhere else.
const ARM_TIMEOUT = 6000;

let ctx = { instance: null, project: null };
let onRemoved = () => {};
let onChanged = () => {};
// Closing with the panel's own cross, which app.js answers by giving the seat
// back to what the panel was opened from.
let onDismissed = () => {};

let state = { refs: [], plan: null, seq: 0, busy: false };
let armTimer = null;

export function initRemovePanel(options = {}) {
  onRemoved = options.onRemoved || onRemoved;
  onChanged = options.onChanged || onChanged;
  onDismissed = options.onDismissed || onDismissed;
}

export function setRemoveContext({ instance, project }) {
  ctx.instance = instance;
  ctx.project = project;
}

export function isRemoveOpen() {
  return !el.panel.hidden;
}

// removePreview is what the flow should mark: everything this deletion would
// take. The panel lists it, but the list is names, and the flow is where those
// names mean something.
export function removePreview() {
  if (!isRemoveOpen() || !state.plan) return null;
  return {
    going: state.plan.objects.map((o) => o.ref),
    breaking: (state.plan.breaks || []).map((b) => b.ref),
  };
}

export function closeRemovePanel() {
  el.panel.hidden = true;
  disarm();
  state.refs = [];
  state.plan = null;
  onChanged();
}

export async function openRemovePanel(node) {
  if (!node) return;
  if (node.foreign) {
    setNote(tr(`${node.name} belongs to project ${node.foreign}: it is deleted from there.`, `${node.name} appartient au projet ${node.foreign} : il se supprime depuis là-bas.`), "warn");
    return;
  }
  el.panel.hidden = false;
  state.refs = [node.id];
  disarm();
  await replan();
}

// openRemoveFor opens the panel on several objects at once — a selection made
// on the flow. The plan is the same plan: the consequences of deleting a set
// are asked about the set.
export async function openRemoveFor(nodes) {
  const local = (nodes || []).filter((n) => !n.foreign);
  if (!local.length) return;
  el.panel.hidden = false;
  state.refs = local.map((n) => n.id);
  disarm();
  await replan();
}

// addTargets is the shift-drag gesture while this panel is open: every boxed
// object joins what is about to go.
export function addTargets(nodes) {
  if (!isRemoveOpen()) return false;
  let added = false;
  for (const n of nodes || []) {
    if (n.foreign || state.refs.includes(n.id)) continue;
    state.refs.push(n.id);
    added = true;
  }
  if (added) {
    disarm();
    replan();
  }
  return true;
}

// toggleTarget is the shift-click gesture, shared with the composer: while this
// panel is open, a modified click on the flow adds or removes an object from
// what is about to go.
export function toggleTarget(node) {
  if (!isRemoveOpen() || !node || node.foreign) return false;
  const i = state.refs.indexOf(node.id);
  if (i >= 0) state.refs.splice(i, 1);
  else state.refs.push(node.id);
  disarm();
  if (!state.refs.length) {
    closeRemovePanel();
    return true;
  }
  replan();
  return true;
}

// replan re-asks the server what deleting this set would mean. Every change of
// the set goes through here: the consequences of deleting two objects are not
// the consequences of deleting each of them, since one can be what the other
// would have broken.
async function replan() {
  const seq = ++state.seq;
  setStatus("", "Analyse…");
  el.go.disabled = true;
  try {
    const resp = await api("/api/delete/plan", {
      instance: ctx.instance,
      project: ctx.project,
      objects: state.refs.join(","),
    });
    if (seq !== state.seq || el.panel.hidden) return;
    state.plan = resp.plan;
    render(resp);
    setStatus("", "");
  } catch (err) {
    if (seq !== state.seq) return;
    state.plan = null;
    setStatus("error", tr("Error", "Erreur"));
    setNote(err.message, "error");
    el.go.disabled = true;
  }
  onChanged();
}

function render(resp) {
  const plan = resp.plan;
  const objects = plan.objects || [];
  el.title.textContent =
    objects.length === 1 ? objects[0].name : tr(`${objects.length} objects`, `${objects.length} objets`);
  el.count.textContent = String(objects.length);
  el.objects.innerHTML = objects
    .map(
      (o) => `<li class="rm-item">
        <span class="rm-kind rm-kind-${escapeHTML(o.kind)}">${escapeHTML(o.kind)}</span>
        <span class="rm-name">${escapeHTML(o.name)}</span>
        ${o.why ? `<span class="rm-why">${escapeHTML(o.why)}</span>` : ""}
      </li>`
    )
    .join("");

  const breaks = plan.breaks || [];
  el.breaksSec.hidden = !breaks.length;
  el.breaksCount.textContent = breaks.length ? String(breaks.length) : "";
  el.breaks.innerHTML = breaks
    .map(
      (b) => `<li class="rm-item">
        <span class="rm-name">${escapeHTML(b.name)}</span>
        <span class="rm-why">lit ${escapeHTML(b.reads.join(", "))}</span>
      </li>`
    )
    .join("");

  const orphans = plan.orphans || [];
  el.orphansSec.hidden = !orphans.length;
  el.orphans.innerHTML = orphans
    .map((name) => `<li class="rm-item"><span class="rm-name">${escapeHTML(name)}</span></li>`)
    .join("");

  // The data question, asked only where there is data this project owns.
  const data = plan.data || [];
  el.dataSec.hidden = !data.length;
  el.tables.innerHTML = data
    .map((t) => `<li class="rm-item"><span class="rm-name mono">${escapeHTML(t)}</span></li>`)
    .join("");
  if (!data.length) keepData();

  if (!resp.editable) {
    setNote(resp.reason || tr("Read-only.", "Lecture seule."), "warn");
    el.go.disabled = true;
    return;
  }
  el.go.disabled = false;
  setNote(breaks.length
    ? breaks.length > 1
      ? tr(`${breaks.length} scripts will keep reading what goes.`, `${breaks.length} scripts continueront de lire ce qui part.`)
      : tr("1 script will keep reading what goes.", "1 script continuera de lire ce qui part.")
    : "", breaks.length ? "warn" : "");
}

function dropData() {
  const chosen = el.panel.querySelector('input[name="rm-data"]:checked');
  return !!chosen && chosen.value === "drop";
}

function keepData() {
  const keep = el.panel.querySelector('input[name="rm-data"][value="keep"]');
  if (keep) keep.checked = true;
}

// ---- arming ----
//
// The first press says what is about to happen; the second does it. It is the
// same control the full rebuild uses, and it is here for the same reason: a
// confirmation that is one click away from the action it guards is not a
// confirmation, and a modal over a panel that is already a confirmation would be
// asking the same question twice.

function armed() {
  return el.go.dataset.armed === "1";
}

function arm() {
  if (!state.plan) return;
  el.go.dataset.armed = "1";
  const n = state.plan.objects.length;
  el.go.textContent = tr("Confirm", "Confirmer");
  setNote(
    dropData()
      ? tr(`${n} object${n > 1 ? "s" : ""} and their tables. This is final.`, `${n} objet${n > 1 ? "s" : ""} et leurs tables. C'est définitif.`)
      : tr(`${n} object${n > 1 ? "s" : ""}. The tables stay.`, `${n} objet${n > 1 ? "s" : ""}. Les tables restent.`),
    "danger"
  );
  clearTimeout(armTimer);
  armTimer = setTimeout(disarm, ARM_TIMEOUT);
}

function disarm() {
  clearTimeout(armTimer);
  el.go.dataset.armed = "";
  el.go.textContent = tr("Delete", "Supprimer");
  if (el.note.classList.contains("danger")) setNote("", "");
}

async function run() {
  if (state.busy || !state.plan) return;
  if (!armed()) {
    arm();
    return;
  }
  disarm();
  state.busy = true;
  el.go.disabled = true;
  setStatus("saving", "Suppression…");
  try {
    const res = await apiPost("/api/delete", {
      instance: ctx.instance,
      project: ctx.project,
      objects: state.plan.objects,
      dropData: dropData(),
    });
    setStatus("saved", tr("Deleted", "Supprimé"));
    closeRemovePanel();
    onRemoved(res);
  } catch (err) {
    setStatus("error", tr("Failed", "Échec"));
    setNote(err.message, "error");
    el.go.disabled = false;
    // Whatever went is gone even when the call failed halfway, so the panel
    // re-reads rather than keeping a plan that describes objects that may no
    // longer exist.
    replan();
  } finally {
    state.busy = false;
  }
}

function setStatus(kind, text) {
  el.status.className = "save-state" + (kind ? " " + kind : "");
  el.status.textContent = text;
}

function setNote(text, kind) {
  el.note.textContent = text;
  el.note.className = "editor-note" + (kind ? " " + kind : "");
}

el.close.addEventListener("click", () => morph(() => {
  closeRemovePanel();
  onDismissed();
}));
el.go.addEventListener("click", run);
// Changing the answer about the data disarms: the sentence under the button was
// written about the other answer.
el.panel.addEventListener("change", (e) => {
  if (e.target instanceof HTMLInputElement && e.target.name === "rm-data") disarm();
});
