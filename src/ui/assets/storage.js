// Changing where several datasets live, at once.
//
// A migration is the day this is for: a connection renamed by the platform
// team, a study moved from the sandbox schema to the shared one. The panel opens
// on what the set carries now — each address field, with the values it takes —
// and every keystroke asks the server what the edits would do, dataset by
// dataset. The button then writes what the plan named, and nothing else; the
// server checks each dataset still holds what the plan saw.
//
// Two kinds of field, as the server has them. A connection, a catalog, a schema
// is set whole. A table or a path is each dataset's own, so it is changed by
// replacing a part of it — "/sandbox/" by "/shared/" — and never set: forty
// datasets given one table name would be one table.
//
// Nothing arms. The plan on screen is already the confirmation, as it is for a
// zone change, and what it does is undone by the same panel.

import { tr } from "./i18n.js";
import { api, apiPost, escapeHTML, softBreak } from "./api.js";
import { morph } from "./motion.js";

const $ = (id) => document.getElementById(id);

const el = {
  panel: $("storage"),
  title: $("st-title"),
  status: $("st-status"),
  close: $("st-close"),
  summary: $("st-summary"),
  fields: $("st-fields"),
  connections: $("st-connections"),
  planSec: $("st-plan-sec"),
  plan: $("st-plan"),
  count: $("st-count"),
  leftSec: $("st-left-sec"),
  left: $("st-left"),
  leftCount: $("st-left-count"),
  notesSec: $("st-notes-sec"),
  notes: $("st-notes"),
  note: $("st-note"),
  go: $("st-go"),
};

// A pause in the typing, not every keystroke: each plan reads the project's
// listing and asks the instance for its connections.
const PLAN_DELAY = 280;

let ctx = { instance: null, project: null };
let hooks = {
  onApplied: async () => {},
  onDismissed: () => {},
};

let state = { refs: [], plan: null, seq: 0, busy: false, built: false, keys: "", failed: [] };
let planTimer = null;

export function initStoragePanel(options = {}) {
  hooks = { ...hooks, ...options };
}

export function setStorageContext({ instance, project }) {
  ctx.instance = instance;
  ctx.project = project;
}

export function isStorageOpen() {
  return !el.panel.hidden;
}

export function closeStoragePanel() {
  el.panel.hidden = true;
  clearTimeout(planTimer);
  state = { refs: [], plan: null, seq: state.seq + 1, busy: false, built: false, keys: "", failed: [] };
}

// openStorageFor opens the panel on a set of objects of the flow. The fields
// are built from the first answer, so they are the ones the set carries.
export async function openStorageFor(nodes) {
  const local = (nodes || []).filter((n) => !n.foreign);
  if (!local.length) return;
  el.panel.hidden = false;
  state.refs = local.map((n) => n.id);
  state.built = false;
  state.failed = [];
  el.fields.innerHTML = "";
  el.title.textContent = tr(`${local.length} objects`, `${local.length} objets`);
  await replan();
}

// toggleStorageTarget is the shift-click gesture while this panel is open, as
// it is for the removal panel: the set is changed on the flow, where the
// datasets are.
export function toggleStorageTarget(node) {
  if (!isStorageOpen() || !node || node.foreign) return false;
  const i = state.refs.indexOf(node.id);
  if (i >= 0) state.refs.splice(i, 1);
  else state.refs.push(node.id);
  if (!state.refs.length) {
    closeStoragePanel();
    hooks.onDismissed();
    return true;
  }
  replan();
  return true;
}

export function addStorageTargets(nodes) {
  if (!isStorageOpen()) return false;
  let added = false;
  for (const n of nodes || []) {
    if (n.foreign || state.refs.includes(n.id)) continue;
    state.refs.push(n.id);
    added = true;
  }
  if (added) replan();
  return true;
}

// edits is what the fields ask for, in the shape the server reads. An empty
// field asks nothing.
function edits() {
  const out = [];
  for (const row of el.fields.querySelectorAll(".st-field")) {
    const key = row.dataset.key;
    if (row.dataset.wide === "1") {
      const find = row.querySelector('[data-role="find"]').value;
      const value = row.querySelector('[data-role="value"]').value;
      if (find) out.push({ key, find, value });
    } else {
      const value = row.querySelector('[data-role="value"]').value.trim();
      if (value) out.push({ key, value });
    }
  }
  return out;
}

function schedule() {
  clearTimeout(planTimer);
  setStatus("", "…");
  el.go.disabled = true;
  planTimer = setTimeout(replan, PLAN_DELAY);
}

async function replan() {
  clearTimeout(planTimer);
  const seq = ++state.seq;
  setStatus("", "Analyse…");
  el.go.disabled = true;
  const asked = edits();
  try {
    const plan = await api("/api/storage/plan", {
      instance: ctx.instance,
      project: ctx.project,
      objects: state.refs.join(","),
      edits: asked.length ? JSON.stringify(asked) : "",
    });
    if (seq !== state.seq || el.panel.hidden) return;
    state.plan = plan;
    renderFields(plan);
    render(plan);
    setStatus("", "");
  } catch (err) {
    if (seq !== state.seq) return;
    state.plan = null;
    setStatus("error", tr("Error", "Erreur"));
    setNote(err.message, "warn");
    el.planSec.hidden = true;
    el.go.disabled = true;
  }
}

// summarize says in one line what values a field takes across the set: the
// value itself when they agree, the most frequent few when they do not, and a
// count past that — forty table names are not a summary.
function summarize(f, total) {
  const values = f.values || [];
  const shown = values.slice(0, 3).map((v) =>
    `<span class="mono">${softBreak(v.value || "(vide)")}</span>${values.length > 1 ? ` <span class="st-n">×${v.count}</span>` : ""}`);
  let line = shown.join(" · ");
  const more = values.length - 3;
  if (more > 0) line += tr(` · <span class="st-n">${more > 1 ? `${more} other values` : "one other value"}</span>`, ` · <span class="st-n">${more > 1 ? `${more} autres valeurs` : "une autre valeur"}</span>`);
  if (f.carried < total) line += tr(` <span class="st-n">— on ${f.carried} of the ${total} datasets</span>`, ` <span class="st-n">— sur ${f.carried} des ${total} datasets</span>`);
  return line;
}

// renderFields builds a field per address part the set carries. It is rebuilt
// only when that list changes — a shift-click bringing an S3 dataset adds a
// bucket — and what was typed survives it; the line of current values under
// each is refreshed every time.
function renderFields(plan) {
  const total = plan.datasets;
  const keys = (plan.fields || []).map((f) => f.key).join(",");
  if (state.built && keys === state.keys) {
    for (const f of plan.fields || []) {
      const now = el.fields.querySelector(`.st-field[data-key="${f.key}"] .st-now`);
      if (now) now.innerHTML = summarize(f, total);
    }
    return;
  }
  const typed = new Map([...el.fields.querySelectorAll("input[data-role]")]
    .map((i) => [`${i.closest(".st-field").dataset.key}/${i.dataset.role}`, i.value]));
  const first = !state.built;
  state.built = true;
  state.keys = keys;
  el.fields.innerHTML = (plan.fields || []).map((f) => {
    const key = escapeHTML(f.key);
    const list = f.key === "connection" ? ` list="st-connections"` : "";
    const inputs = f.wide && f.key !== "connection"
      ? `<div class="st-replace">
           <input id="st-p-${key}" class="input mono" data-role="find" aria-label="${escapeHTML(f.label)}${tr(": piece to replace", " : morceau à remplacer")}"
                  placeholder="${tr("replace…", "remplacer…")}" spellcheck="false" autocomplete="off">
           <span class="st-by">${tr("with", "par")}</span>
           <input class="input mono" data-role="value" aria-label="${escapeHTML(f.label)}${tr(": replacement", " : remplacement")}"
                  placeholder="…" spellcheck="false" autocomplete="off">
         </div>`
      : `<input id="st-p-${key}" class="input mono" data-role="value"${list}
                placeholder="${tr("unchanged", "inchangé")}" spellcheck="false" autocomplete="off">`;
    return `<div class="field st-field${f.wide ? " field-wide" : ""}" data-key="${key}" data-wide="${f.wide && f.key !== "connection" ? "1" : "0"}">
      <label class="field-label" for="st-p-${key}">${escapeHTML(f.label)}</label>
      <p class="st-now">${summarize(f, total)}</p>
      ${inputs}
    </div>`;
  }).join("") || tr(`<p class="ds-empty">No address field to change on these datasets.</p>`, `<p class="ds-empty">Aucun champ d'adresse à modifier sur ces datasets.</p>`);
  for (const input of el.fields.querySelectorAll("input[data-role]")) {
    input.value = typed.get(`${input.closest(".st-field").dataset.key}/${input.dataset.role}`) || "";
  }
  if (first) el.fields.querySelector("input")?.focus();
}

function render(plan) {
  const n = plan.datasets;
  el.title.textContent = n === 1 ? "1 dataset" : `${n} datasets`;
  el.summary.textContent = plan.others
    ? tr(`${plan.others} object${plan.others > 1 ? "s" : ""} of the selection ${plan.others > 1 ? "have" : "has"} no storage and ${plan.others > 1 ? "are" : "is"} left aside.`, `${plan.others} objet${plan.others > 1 ? "s" : ""} de la sélection n'${plan.others > 1 ? "ont" : "a"} pas de stockage et ${plan.others > 1 ? "sont laissés" : "est laissé"} de côté.`)
    : "";
  el.summary.hidden = !plan.others;

  // The connection field suggests what the project uses, then what the
  // instance lists for these types — with the type, because a connection of
  // another type is the one mistake this panel refuses.
  el.connections.innerHTML = (plan.connections || []).map((c) => {
    const label = [c.type, c.used ? tr(`${c.used} dataset${c.used > 1 ? "s" : ""} of the project`, `${c.used} dataset${c.used > 1 ? "s" : ""} du projet`) : ""].filter(Boolean).join(" · ");
    return `<option value="${escapeHTML(c.name)}" label="${escapeHTML(label)}"></option>`;
  }).join("");

  const asked = (plan.edits || []).length > 0;
  const changing = plan.changing || [];
  el.planSec.hidden = !asked;
  el.count.textContent = changing.length ? String(changing.length) : "";
  el.plan.innerHTML = changing.length
    ? changing.map((c) => `<li class="st-item">
        <span class="rm-name">${softBreak(c.name)}</span>
        ${c.fields.map((f) => `<span class="st-change"><span class="st-label">${escapeHTML(f.label.toLowerCase())}</span>
          <span class="st-from mono">${softBreak(f.from || "(vide)")}</span>
          <span class="st-arrow" aria-label="devient">→</span>
          <span class="st-to mono">${softBreak(f.to || "(vide)")}</span></span>`).join("")}
        ${(c.skipped || []).map((s) => `<span class="st-skip">${escapeHTML(s)}</span>`).join("")}
      </li>`).join("")
    : tr(`<li class="ds-empty">Nothing changes with these values.</li>`, `<li class="ds-empty">Rien ne change avec ces valeurs.</li>`);

  // What stays, and why. The datasets already at the asked address are one
  // line; the ones a refusal or a missing field leaves behind are each named,
  // because each is a dataset someone thought was moving.
  const unchanged = plan.unchanged || [];
  const already = unchanged.filter((u) => u.already);
  const rows = [];
  if (already.length) {
    rows.push(tr(`<li class="st-item"><span class="multi-quiet">${already.length} ${already.length > 1 ? "are" : "is"} already there</span></li>`, `<li class="st-item"><span class="multi-quiet">${already.length} ${already.length > 1 ? "y sont" : "y est"} déjà</span></li>`));
  }
  // Grouped by reason: five Snowflake datasets refused a PostgreSQL connection
  // are one sentence about five names, not the sentence five times.
  const groups = new Map();
  const group = (reason, warn, name) => {
    const k = (warn ? "!" : " ") + reason;
    if (!groups.has(k)) groups.set(k, { reason, warn, names: [] });
    groups.get(k).names.push(name);
  };
  for (const r of plan.refused || []) group(r.reason, true, r.name);
  for (const u of unchanged.filter((u) => !u.already)) group(u.reason, false, u.name);
  for (const f of state.failed) group(tr(`not written: ${f.error}`, `non écrit : ${f.error}`), true, f.name);
  for (const g of groups.values()) {
    rows.push(`<li class="st-item">
      <span class="rm-name">${g.names.map((n) => softBreak(n)).join(", ")}</span>
      <span class="st-why${g.warn ? " multi-warn" : ""}">${escapeHTML(g.reason)}</span>
    </li>`);
  }
  el.leftSec.hidden = !asked || !rows.length;
  el.leftCount.textContent = String((plan.refused || []).length + unchanged.length + state.failed.length);
  el.left.innerHTML = rows.join("");

  const notes = plan.notes || [];
  el.notesSec.hidden = !notes.length;
  el.notes.innerHTML = notes.map((t) => `<li>${escapeHTML(t)}</li>`).join("");

  if (!plan.editable) {
    setNote(plan.reason || tr("Read-only.", "Lecture seule."), "warn");
    el.go.disabled = true;
    el.go.textContent = tr("Apply", "Appliquer");
    return;
  }
  el.go.disabled = !changing.length || state.busy;
  el.go.textContent = changing.length
    ? tr(`Change ${changing.length > 1 ? `the ${changing.length} datasets` : "the dataset"}`, `Modifier ${changing.length > 1 ? `les ${changing.length} datasets` : "le dataset"}`)
    : tr("Apply", "Appliquer");
  setNote(asked ? "" : tr("Give a new value to see what will change.", "Indiquez une nouvelle valeur pour voir ce qui changera."), "");
}

async function apply() {
  const plan = state.plan;
  if (state.busy || !plan || !(plan.changing || []).length) return;
  state.busy = true;
  el.go.disabled = true;
  setStatus("saving", tr("Writing…", "Écriture…"));
  try {
    const res = await apiPost("/api/storage", {
      instance: ctx.instance,
      project: ctx.project,
      writes: plan.changing.map((c) => ({ name: c.name, fields: c.fields })),
    });
    state.failed = (res.results || []).filter((r) => r.error);
    setStatus(state.failed.length ? "error" : "saved", state.failed.length ? "Incomplet" : tr("Saved", "Enregistré"));
    // Whatever went through has changed: the flow is read again either way,
    // and the panel stays only to say what did not go.
    await hooks.onApplied(res, !state.failed.length);
    // The fields stay as typed: asked again, the plan shows what went through
    // as already done, and what did not as still to do, under its reason.
    if (!el.panel.hidden) {
      await replan();
      setNote(tr(`${res.done} written, ${state.failed.length} refused.`, `${res.done} écrit${res.done > 1 ? "s" : ""}, ${state.failed.length} refusé${state.failed.length > 1 ? "s" : ""}.`), "warn");
    }
  } catch (err) {
    setStatus("error", tr("Failed", "Échec"));
    setNote(err.message, "warn");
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

el.fields.addEventListener("input", () => {
  state.failed = [];
  schedule();
});
el.fields.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
    e.preventDefault();
    apply();
  }
});
el.go.addEventListener("click", apply);
el.close.addEventListener("click", () => morph(() => {
  closeStoragePanel();
  hooks.onDismissed();
}));
