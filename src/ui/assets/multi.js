// Several objects, acted on at once.
//
// A real project is reorganised in batches: twelve tables moved into the zone
// that has just been created for them, the eight datasets of an abandoned study
// deleted together, a whole branch rebuilt after a source was fixed. One object
// at a time, each of those is twelve round trips through the same three
// controls — and the one after the fifth is where the mistake happens.
//
// The selection is made on the canvas — shift-click adds or removes a card,
// shift-drag boxes several — or taken whole from what the flow has lit, and it
// is shown in the inspector, in place of the one object it would otherwise
// describe. Each action keeps the rule it has for one object, scaled up:
//
//   - A zone change is shown as a plan before it happens, computed in Go: what
//     moves, from where, what is already there, what stays and why. The button
//     then moves exactly what the plan named.
//   - A build of several objects arms, whatever its mode. One object rebuilt
//     "de force" arms because it can cost an hour; twenty objects rebuilt "ce
//     qui manque" can cost the same.
//   - Deleting opens the removal panel on the whole set, which already plans and
//     arms: nothing is reinvented for the batch.

import { tr } from "./i18n.js";
import { api, apiPost, escapeHTML, softBreak } from "./api.js";

const $ = (id) => document.getElementById(id);

const el = {
  aside: $("inspector"),
  node: $("insp-node"),
  scen: $("insp-scen"),
  kind: $("insp-kind"),
  name: $("insp-name"),
  panel: $("insp-multi"),
  summary: $("multi-summary"),
  list: $("multi-list"),
  zone: $("multi-zone"),
  zoneNewRow: $("multi-zone-new-row"),
  zoneNew: $("multi-zone-new"),
  plan: $("multi-plan"),
  zoneGo: $("multi-zone-go"),
  zoneNote: $("multi-zone-note"),
  build: $("multi-build"),
  buildNote: $("multi-build-note"),
  del: $("multi-delete"),
  storageBox: $("multi-storage-box"),
  composeBox: $("multi-compose-box"),
  compose: $("multi-compose"),
  storage: $("multi-storage"),
};

const BUILD_WORDS = {
  NON_RECURSIVE_FORCED_BUILD: tr("these objects alone", "ces objets seuls"),
  RECURSIVE_BUILD: tr("what is missing upstream", "ce qui manque en amont"),
  RECURSIVE_FORCED_BUILD: tr("all of their upstream", "tout leur amont"),
};

// Long enough to read the sentence under the button, short enough that an armed
// build cannot still be armed when you come back from somewhere else — the
// removal panel's and the single build's value.
const ARM_TIMEOUT = 6000;

let ctx = { instance: null, project: null };
let hooks = {
  nodeById: () => null,
  zones: () => [],
  colorOf: () => "var(--text-faint)",
  // The selection changed from inside the panel — an object dropped from it.
  onChange: () => {},
  onFocus: () => {},
  onBuild: async () => {},
  onDelete: () => {},
  onStorage: () => {},
  onCompose: () => {},
  onMoved: async () => {},
  // Whether this instance takes writes, and why not: [bool, reason].
  writable: () => [true, ""],
};

let ids = [];
// The zone plan on screen, and the target it was asked for. Dropped whenever
// the selection changes: it is an answer about one set.
let plan = null;
let planSeq = 0;
let armTimer = null;

export function initMulti(options = {}) {
  hooks = { ...hooks, ...options };
}

export function setMultiContext({ instance, project }) {
  ctx.instance = instance;
  ctx.project = project;
}

export function isMultiOpen() {
  return !el.panel.hidden;
}

export function multiIds() {
  return isMultiOpen() ? [...ids] : [];
}

// showMulti puts the selection in the inspector, in place of the object body.
export function showMulti(next) {
  const changed = next.length !== ids.length || next.some((id, i) => id !== ids[i]);
  ids = [...next];
  el.aside.hidden = false;
  el.node.hidden = true;
  el.scen.hidden = true;
  el.panel.hidden = false;
  el.aside.classList.add("inspector-multi");
  el.kind.textContent = tr("selection", "sélection");
  el.kind.style.setProperty("--badge-color", "var(--accent)");
  el.name.textContent = tr(`${ids.length} objects`, `${ids.length} objets`);
  if (changed) {
    plan = null;
    planSeq++;
    disarm();
    setNote(el.buildNote, "", "");
    setNote(el.zoneNote, "", "");
  }
  render();
}

// hideMulti gives the inspector back to its object body. It does not close the
// inspector: whoever ends the selection decides what is shown next.
export function hideMulti() {
  if (el.panel.hidden) return;
  el.panel.hidden = true;
  el.node.hidden = false;
  el.aside.classList.remove("inspector-multi");
  ids = [];
  plan = null;
  planSeq++;
  disarm();
}

// buildMulti is the keyboard's way in: the same button, armed or fired.
export function buildMulti(mode) {
  const btn = el.build.querySelector(`.build-btn[data-mode="${mode}"]`);
  if (btn && !btn.disabled) btn.click();
}

export function focusMultiZone() {
  el.zone.scrollIntoView({ block: "nearest" });
  el.zone.focus();
}

export function deleteMulti() {
  el.del.click();
}

export function storageMulti() {
  el.storage.click();
}

function nodes() {
  return ids.map((id) => hooks.nodeById(id)).filter(Boolean);
}

function render() {
  const list = nodes();
  const zones = hooks.zones();
  const zoneName = (id) => (id ? (zones.find((z) => z.id === id)?.name || id) : tr("Default zone", "Zone par défaut"));

  // What the set is made of, in one line: the kinds, and how many zones it
  // spans — the second is what a zone change is about to collapse.
  const kinds = new Map();
  for (const n of list) kinds.set(n.kind, (kinds.get(n.kind) || 0) + 1);
  const parts = [...kinds].sort((a, b) => b[1] - a[1])
    .map(([k, n]) => `${n} ${k.replace(/_/g, " ")}${n > 1 ? "s" : ""}`);
  const spanned = new Set(list.map((n) => n.zone || "")).size;
  const foreign = list.filter((n) => n.foreign).length;
  el.summary.innerHTML = [
    parts.join(" · "),
    zones.length ? `${spanned} zone${spanned > 1 ? "s" : ""}` : "",
    foreign ? tr(`<span class="multi-warn">${foreign} from another project</span>`, `<span class="multi-warn">${foreign} d'un autre projet</span>`) : "",
  ].filter(Boolean).join(" · ");

  el.list.innerHTML = list.map((n) => `
    <li class="multi-item" data-id="${escapeHTML(n.id)}">
      <span class="multi-dot" style="background:${hooks.colorOf(n.kind)}" aria-hidden="true"></span>
      <button class="multi-name" type="button" title="${tr("Center on", "Centrer sur")} ${escapeHTML(n.name)}">${softBreak(n.name)}</button>
      <span class="multi-zone">${escapeHTML(n.foreign ? n.foreign : zoneName(n.zone))}</span>
      <button class="btn-icon multi-drop" type="button" aria-label="${escapeHTML(tr(`Remove ${n.name} from the selection`, `Retirer ${n.name} de la sélection`))}">
        <svg width="10" height="10" viewBox="0 0 12 12" aria-hidden="true">
          <path d="M3 3l6 6M9 3l-6 6" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>
        </svg>
      </button>
    </li>`).join("");

  // A project with no zones still offers the control, as the single one does:
  // the first zone has to be creatable from somewhere.
  const current = el.zone.value;
  el.zone.innerHTML = tr(`<option value="">Pick a zone…</option>`, `<option value="">Choisir une zone…</option>`) +
    zones.map((z) => `<option value="${escapeHTML(z.id)}">${escapeHTML(z.name || z.id)}</option>`).join("") +
    tr(`<option value="__new__">New zone…</option>`, `<option value="__new__">Nouvelle zone…</option>`);
  if ([...el.zone.options].some((o) => o.value === current)) el.zone.value = current;
  renderPlan();

  const [can, why] = hooks.writable();
  const buildable = list.filter((n) => !n.foreign && n.kind !== "streaming_endpoint");
  for (const btn of el.build.querySelectorAll(".build-btn")) btn.disabled = !can || !buildable.length;
  if (!can) setNote(el.buildNote, why, "");
  el.zone.disabled = !can;
  const deletable = list.filter((n) => !n.foreign).length;
  el.del.disabled = !can || !deletable;
  el.del.textContent = tr(`Delete ${deletable > 1 ? `the ${deletable} objects` : "the object"}…`, `Supprimer ${deletable > 1 ? `les ${deletable} objets` : "l'objet"}…`);

  // Only where there is a dataset of this project to re-point: a selection of
  // recipes has no storage, and the control would open on an empty plan.
  const datasets = list.filter((n) => !n.foreign && n.kind === "dataset").length;
  el.storageBox.hidden = !datasets;
  el.storage.disabled = !can;
  el.storage.textContent = tr(`Change the storage of ${datasets > 1 ? `the ${datasets} datasets` : "the dataset"}…`, `Changer le stockage ${datasets > 1 ? `des ${datasets} datasets` : "du dataset"}…`);
  el.composeBox.hidden = !datasets;
  el.compose.disabled = !can;
  el.compose.textContent = tr(`New recipe on ${datasets > 1 ? `these ${datasets} datasets` : "this dataset"}…`, `Nouvelle recipe sur ${datasets > 1 ? `ces ${datasets} datasets` : "ce dataset"}…`);
}

// ---- zone ----

async function askPlan() {
  const value = el.zone.value;
  const newZone = value === "__new__" ? el.zoneNew.value.trim() : "";
  el.zoneNewRow.hidden = value !== "__new__";
  if (!value || (value === "__new__" && !newZone)) {
    plan = null;
    renderPlan();
    if (value === "__new__") el.zoneNew.focus();
    return;
  }
  const seq = ++planSeq;
  setNote(el.zoneNote, tr("Working out the move…", "Calcul du déplacement…"), "");
  try {
    const res = await api("/api/zone/plan", {
      instance: ctx.instance,
      project: ctx.project,
      zone: value === "__new__" ? "" : value,
      newZone,
      objects: ids.join(","),
    });
    if (seq !== planSeq) return;
    plan = res;
    setNote(el.zoneNote, res.note || "", "");
  } catch (err) {
    if (seq !== planSeq) return;
    plan = null;
    setNote(el.zoneNote, err.message, "failed");
  }
  renderPlan();
}

// renderPlan says what the move will do, grouped by the zone each object
// leaves: "5 depuis Ingestion" is what someone reorganising a flow checks, and
// forty names are not.
function renderPlan() {
  el.plan.hidden = !plan;
  el.zoneGo.hidden = !plan;
  if (!plan) return;
  const from = new Map();
  for (const m of plan.moving) from.set(m.fromName, (from.get(m.fromName) || 0) + 1);
  const rows = [];
  if (plan.moving.length) {
    const origins = [...from].map(([z, n]) => tr(`${n} from ${escapeHTML(z)}`, `${n} depuis ${escapeHTML(z)}`)).join(", ");
    rows.push(tr(`<li><b>${plan.moving.length}</b> go to ${escapeHTML(plan.zoneName)}${plan.create ? " (created)" : ""} — ${origins}</li>`, `<li><b>${plan.moving.length}</b> vont dans ${escapeHTML(plan.zoneName)}${plan.create ? " (créée)" : ""} — ${origins}</li>`));
  }
  if (plan.already.length) {
    rows.push(tr(`<li class="multi-quiet">${plan.already.length} are already there</li>`, `<li class="multi-quiet">${plan.already.length} y sont déjà</li>`));
  }
  // Never folded: an object the move leaves behind, and why, is the part of the
  // answer someone would otherwise discover by looking at the flow afterwards.
  for (const r of plan.refused) {
    rows.push(`<li class="multi-warn">${escapeHTML(r.reason)}</li>`);
  }
  el.plan.innerHTML = rows.join("");
  const n = plan.moving.length;
  el.zoneGo.disabled = !n;
  el.zoneGo.textContent = n ? tr(`Move ${n > 1 ? `the ${n} objects` : "the object"}`, `Déplacer ${n > 1 ? `les ${n} objets` : "l'objet"}`) : tr("Nothing to move", "Rien à déplacer");
}

async function move() {
  if (!plan || !plan.moving.length) return;
  const target = plan;
  el.zoneGo.disabled = true;
  el.zone.disabled = true;
  setNote(el.zoneNote, tr("Moving…", "Déplacement…"), "running");
  try {
    const res = await apiPost("/api/zone/move", {
      instance: ctx.instance,
      project: ctx.project,
      zone: target.create ? "" : target.zone,
      newZone: target.create ? target.zoneName : "",
      objects: target.moving.map((m) => m.ref),
    });
    plan = null;
    await hooks.onMoved(res, [...ids]);
  } catch (err) {
    setNote(el.zoneNote, err.message, "failed");
    // Whatever moved has moved even when the call failed halfway, so the plan
    // is asked again rather than kept describing a flow that has changed.
    await hooks.onMoved(null, [...ids]);
  } finally {
    el.zone.disabled = false;
  }
}

// ---- build ----

function arm(btn) {
  disarm();
  btn.dataset.armed = "true";
  btn.dataset.label = btn.textContent;
  btn.textContent = tr("Confirm", "Confirmer");
  const n = nodes().filter((x) => !x.foreign).length;
  setNote(el.buildNote,
    tr(`Will build ${BUILD_WORDS[btn.dataset.mode]} for ${n} object${n > 1 ? "s" : ""}, in a single job. Confirm to start.`, `Construira ${BUILD_WORDS[btn.dataset.mode]} pour ${n} objet${n > 1 ? "s" : ""}, en un seul job. Confirmez pour lancer.`),
    "failed");
  armTimer = setTimeout(() => {
    disarm();
    setNote(el.buildNote, "", "");
  }, ARM_TIMEOUT);
}

function disarm() {
  clearTimeout(armTimer);
  armTimer = null;
  for (const btn of el.build.querySelectorAll(".build-btn")) {
    if (btn.dataset.label) btn.textContent = btn.dataset.label;
    btn.removeAttribute("data-label");
    btn.removeAttribute("data-armed");
  }
}

async function build(mode) {
  // An object of another project is built from there, as a single one is; the
  // rest go, and the note says what was left out.
  const list = nodes();
  const local = list.filter((n) => !n.foreign).map((n) => n.id);
  const left = list.length - local.length;
  setNote(el.buildNote, tr("Starting the build…", "Démarrage du build…"), "running");
  try {
    await hooks.onBuild(mode, local);
    setNote(el.buildNote,
      tr(`Build of ${local.length} object${local.length > 1 ? "s" : ""} started${left ? ` — ${left} from another project left aside` : ""}.`, `Build de ${local.length} objet${local.length > 1 ? "s" : ""} lancé${left ? ` — ${left} d'un autre projet laissé${left > 1 ? "s" : ""} de côté` : ""}.`),
      "running");
  } catch (err) {
    setNote(el.buildNote, err.message, "failed");
  }
}

function setNote(node, text, kind) {
  node.hidden = !text;
  node.textContent = text;
  node.className = "build-note" + (kind ? " " + kind : "");
}

// ---- wiring ----

el.list.addEventListener("click", (e) => {
  const item = e.target.closest(".multi-item");
  if (!item) return;
  if (e.target.closest(".multi-drop")) {
    hooks.onChange(ids.filter((id) => id !== item.dataset.id));
    return;
  }
  if (e.target.closest(".multi-name")) hooks.onFocus(item.dataset.id);
});

el.zone.addEventListener("change", askPlan);
el.zoneNew.addEventListener("keydown", (e) => {
  if (e.key === "Enter") {
    e.preventDefault();
    askPlan();
  }
});
el.zoneGo.addEventListener("click", move);

el.build.addEventListener("click", (e) => {
  const btn = e.target.closest(".build-btn");
  if (!btn || btn.disabled) return;
  if (btn.dataset.armed !== "true") {
    arm(btn);
    return;
  }
  disarm();
  build(btn.dataset.mode);
});

el.storage.addEventListener("click", () => {
  const datasets = nodes().filter((n) => !n.foreign && n.kind === "dataset");
  if (datasets.length && !el.storage.disabled) hooks.onStorage(datasets);
});

el.compose.addEventListener("click", () => {
  if (!el.compose.disabled) hooks.onCompose();
});

el.del.addEventListener("click", () => {
  const local = nodes().filter((n) => !n.foreign);
  if (local.length) hooks.onDelete(local);
});
