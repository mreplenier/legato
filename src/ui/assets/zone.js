// Flow zones, edited — one, or several selected on the map.
//
// A zone is the one piece of a flow's structure that people made rather than
// the dependency graph, and the whole layout follows it — so its name and its
// colour are what the flow is read by, and a zone that outlived its purpose is
// a box that splits a flow for nothing. This panel renames a zone, recolours
// it, selects what it holds (to move it elsewhere, build it, delete it — the
// selection panel does the rest) and deletes it.
//
// Several zones are one selection, as several cards are: selected on the map
// with shift-click or shift-drag, recoloured together, their objects selected
// together, deleted together. A name is the one thing given to a single zone
// only — two zones of the same name are two boxes nobody can tell apart.
//
// Two rules shape it, both borrowed. It saves on demand, as the dataset panel
// does: half a name is not a name, and a zone renamed on every keystroke would
// relayout the flow on every keystroke. And deleting arms before it goes, as
// every destructive action here does — with the consequence written out: the
// objects are not deleted, they go back to the default zone.

import { tr } from "./i18n.js";
import { apiDelete, apiPut, escapeHTML, softBreak } from "./api.js";

const $ = (id) => document.getElementById(id);

const el = {
  aside: $("inspector"),
  node: $("insp-node"),
  scen: $("insp-scen"),
  multi: $("insp-multi"),
  kind: $("insp-kind"),
  headName: $("insp-name"),
  panel: $("insp-zone"),
  summary: $("zn-summary"),
  list: $("zn-list"),
  nameField: $("zn-name-field"),
  name: $("zn-name"),
  colors: $("zn-colors"),
  save: $("zn-save"),
  note: $("zn-note"),
  select: $("zn-select"),
  del: $("zn-delete"),
  delNote: $("zn-delete-note"),
};

const ARM_TIMEOUT = 6000;

let ctx = { instance: null, project: null };
let hooks = {
  palette: () => [],
  // The objects a zone holds, by flow id.
  members: () => [],
  // Whether the instance knows this zone — the box of objects DSS lists in no
  // zone is drawn like one, and has nothing to rename or delete.
  editable: () => true,
  onSaved: async () => {},
  onDeleted: async () => {},
  onSelect: () => {},
  // The zone selection changed from inside the panel — a zone dropped from it.
  onChange: () => {},
  writable: () => [true, ""],
};

let zones = []; // [{id, name, color}] as the flow last had them
let color = "";
let armTimer = null;

export function initZonePanel(options = {}) {
  hooks = { ...hooks, ...options };
}

export function setZoneContext({ instance, project }) {
  ctx.instance = instance;
  ctx.project = project;
}

export function isZonePanelOpen() {
  return !el.panel.hidden;
}

export function openedZones() {
  return isZonePanelOpen() ? zones.map((z) => z.id) : [];
}

// openZonePanel shows one zone or several in the inspector, in place of the
// object body.
export function openZonePanel(list) {
  const next = (Array.isArray(list) ? list : [list]).filter(Boolean)
    .map((z) => ({ id: z.id || "", name: z.name || z.id || tr("Default zone", "Zone par défaut"), color: z.color || "" }));
  if (!next.length) return;
  const same = next.length === zones.length && next.every((z, i) => z.id === zones[i].id);
  zones = next;
  el.aside.hidden = false;
  el.node.hidden = true;
  el.scen.hidden = true;
  el.multi.hidden = true;
  el.panel.hidden = false;
  el.aside.classList.add("inspector-multi");
  const one = zones.length === 1 ? zones[0] : null;
  el.kind.textContent = one ? "zone" : "zones";
  el.kind.style.setProperty("--badge-color", one?.color || "var(--accent)");
  el.headName.textContent = one ? one.name : `${zones.length} zones`;
  if (!same) {
    el.name.value = one ? one.name : "";
    // Several zones start with the colour they share, if they share one.
    const colours = new Set(zones.map((z) => z.color.toLowerCase()));
    color = colours.size === 1 ? zones[0].color : "";
    disarm();
    setNote(el.note, "", "");
  }
  render();
}

export function closeZonePanel() {
  if (el.panel.hidden) return;
  el.panel.hidden = true;
  el.node.hidden = false;
  el.aside.classList.remove("inspector-multi");
  zones = [];
  disarm();
}

// editableIds are the zones an edit can reach: the instance's own.
function editableIds() {
  return zones.filter((z) => z.id && hooks.editable(z.id)).map((z) => z.id);
}

function allMembers() {
  return zones.flatMap((z) => hooks.members(z.id));
}

function render() {
  const one = zones.length === 1 ? zones[0] : null;
  const members = allMembers();
  const kinds = new Map();
  for (const n of members) kinds.set(n.kind, (kinds.get(n.kind) || 0) + 1);
  const parts = [...kinds].sort((a, b) => b[1] - a[1])
    .map(([k, n]) => `${n} ${k.replace(/_/g, " ")}${n > 1 ? "s" : ""}`);
  const held = members.length ? parts.join(" · ") : tr("No object.", "Aucun objet.");
  const fixed = zones.length - editableIds().length;
  el.summary.textContent = one && !editableIds().length
    ? tr(`${held} — the zone of objects put nowhere: it is neither renamed nor deleted.`, `${held} — la zone des objets rangés nulle part : elle ne se renomme ni ne se supprime.`)
    : fixed && !one
    ? tr(`${held} — including the default zone, which nothing here changes.`, `${held} — dont la zone par défaut, que rien ici ne modifie.`)
    : held;

  el.list.hidden = !!one;
  el.list.innerHTML = one ? "" : zones.map((z) => {
    const n = hooks.members(z.id).length;
    return `<li class="multi-item" data-id="${escapeHTML(z.id)}">
      <span class="multi-dot" style="background:${escapeHTML(z.color || "var(--text-faint)")}" aria-hidden="true"></span>
      <span class="multi-name zn-name">${softBreak(z.name)}</span>
      <span class="multi-zone">${tr(`${n} object${n > 1 ? "s" : ""}`, `${n} objet${n > 1 ? "s" : ""}`)}</span>
      <button class="btn-icon multi-drop" type="button" aria-label="${tr(`Remove ${escapeHTML(z.name)} from the selection`, `Retirer ${escapeHTML(z.name)} de la sélection`)}">
        <svg width="10" height="10" viewBox="0 0 12 12" aria-hidden="true">
          <path d="M3 3l6 6M9 3l-6 6" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>
        </svg>
      </button>
    </li>`;
  }).join("");

  el.nameField.hidden = !one;

  // The palette, plus a colour the selection already wears when it is not in
  // it: a zone made in DSS with a colour of its own keeps showing it as chosen.
  const palette = hooks.palette();
  const offered = !color || palette.some((c) => c.toLowerCase() === color.toLowerCase())
    ? palette : [color, ...palette];
  el.colors.innerHTML = offered.map((c) => `
    <button class="zn-swatch" type="button" role="radio" data-color="${escapeHTML(c)}"
      aria-checked="${c.toLowerCase() === color.toLowerCase()}" title="${escapeHTML(c)}"
      style="background-color:${escapeHTML(c)}"></button>`).join("") +
    `<label class="zn-swatch zn-custom" title="${tr("Other colour", "Autre couleur")}">
       <input type="color" value="${escapeHTML(color || "#8a8f98")}" aria-label="${tr("Other colour", "Autre couleur")}">
     </label>`;

  const [can, why] = hooks.writable();
  const reachable = editableIds().length;
  el.name.disabled = !can || !reachable;
  for (const b of el.colors.querySelectorAll("button, input")) b.disabled = !can || !reachable;
  el.save.textContent = one ? tr("Save", "Enregistrer") : tr(`Apply the colour to the ${reachable} zones`, `Appliquer la couleur aux ${reachable} zones`);
  el.save.disabled = !can || !dirty();
  if (!can) setNote(el.note, why, "");
  el.select.textContent = members.length
    ? tr(`Select ${one ? "its" : "their"} ${members.length} object${members.length > 1 ? "s" : ""}`, `Sélectionner ${one ? "ses" : "leurs"} ${members.length} objet${members.length > 1 ? "s" : ""}`)
    : tr("No object to select", "Aucun objet à sélectionner");
  el.select.disabled = members.length < 1;
  el.del.disabled = !can || !reachable || zones.some((z) => z.id === "default");
  el.del.title = zones.some((z) => z.id === "default")
    ? tr("The default zone cannot be deleted: its objects would have nowhere to go.", "La zone par défaut ne se supprime pas : ses objets n'auraient nulle part où aller.") : "";
  if (el.del.dataset.armed !== "true") el.del.textContent = deleteWord();
}

function deleteWord() {
  const n = editableIds().length;
  return n > 1 ? tr(`Delete the ${n} zones…`, `Supprimer les ${n} zones…`) : tr("Delete the zone…", "Supprimer la zone…");
}

function dirty() {
  if (!editableIds().length) return false;
  const one = zones.length === 1 ? zones[0] : null;
  if (one) {
    return el.name.value.trim() !== one.name ||
      (!!color && color.toLowerCase() !== (one.color || "").toLowerCase());
  }
  return !!color && zones.some((z) => z.id && color.toLowerCase() !== (z.color || "").toLowerCase());
}

async function save() {
  if (!dirty()) return;
  const one = zones.length === 1 ? zones[0] : null;
  const name = one ? el.name.value.trim() : "";
  if (one && !name) {
    setNote(el.note, tr("A zone needs a name.", "Une zone a besoin d'un nom."), "failed");
    el.name.focus();
    return;
  }
  el.save.disabled = true;
  setNote(el.note, tr("Saving…", "Enregistrement…"), "running");
  try {
    const res = await apiPut("/api/zone", {
      instance: ctx.instance, project: ctx.project, zones: editableIds(), name, color,
    });
    setNote(el.note, "", "");
    await hooks.onSaved(res, editableIds());
  } catch (err) {
    setNote(el.note, err.message, "failed");
    el.save.disabled = false;
  }
}

// ---- deleting ----

function arm() {
  const ids = editableIds();
  const n = ids.reduce((sum, id) => sum + hooks.members(id).length, 0);
  const what = ids.length > 1 ? tr(`The ${ids.length} zones go`, `Les ${ids.length} zones disparaissent`) : tr("The zone goes", "La zone disparaît");
  el.del.dataset.armed = "true";
  el.del.textContent = tr("Confirm the deletion", "Confirmer la suppression");
  setNote(el.delNote, n
    ? tr(`${what}; their ${n} object${n > 1 ? "s" : ""} join the default zone, without being deleted.`, `${what} ; leurs ${n} objet${n > 1 ? "s" : ""} rejoignent la zone par défaut, sans être supprimé${n > 1 ? "s" : ""}.`)
    : tr(`${what}: ${ids.length > 1 ? "they are empty" : "it is empty"}, nothing else changes.`, `${what} : ${ids.length > 1 ? "elles sont vides" : "elle est vide"}, rien d'autre ne change.`), "failed");
  clearTimeout(armTimer);
  armTimer = setTimeout(disarm, ARM_TIMEOUT);
}

function disarm() {
  clearTimeout(armTimer);
  armTimer = null;
  el.del.removeAttribute("data-armed");
  el.del.textContent = deleteWord();
  setNote(el.delNote, "", "");
}

async function remove() {
  if (!zones.length) return;
  if (el.del.dataset.armed !== "true") {
    arm();
    return;
  }
  const ids = editableIds();
  const names = zones.filter((z) => ids.includes(z.id)).map((z) => z.name);
  disarm();
  el.del.disabled = true;
  setNote(el.delNote, tr("Deleting…", "Suppression…"), "running");
  try {
    await apiDelete("/api/zone", { instance: ctx.instance, project: ctx.project, zones: ids });
    await hooks.onDeleted(names);
  } catch (err) {
    setNote(el.delNote, err.message, "failed");
    el.del.disabled = false;
    // Whatever went is gone even when the batch stopped halfway.
    await hooks.onDeleted(null);
  }
}

function setNote(node, text, kind) {
  node.hidden = !text;
  node.textContent = text;
  node.className = "build-note" + (kind ? " " + kind : "");
}

// ---- wiring ----

el.name.addEventListener("input", () => { el.save.disabled = !dirty(); });
el.name.addEventListener("keydown", (e) => {
  if (e.key === "Enter") {
    e.preventDefault();
    save();
  }
});
el.colors.addEventListener("click", (e) => {
  const sw = e.target.closest("[data-color]");
  if (!sw || sw.disabled) return;
  color = sw.dataset.color;
  render();
});
el.colors.addEventListener("input", (e) => {
  if (!(e.target instanceof HTMLInputElement)) return;
  color = e.target.value;
  for (const sw of el.colors.querySelectorAll("[data-color]")) sw.setAttribute("aria-checked", "false");
  el.save.disabled = !dirty();
});
el.save.addEventListener("click", save);
el.select.addEventListener("click", () => {
  hooks.onSelect(allMembers().map((n) => n.id));
});
el.del.addEventListener("click", remove);
el.list.addEventListener("click", (e) => {
  const item = e.target.closest(".multi-item");
  if (item && e.target.closest(".multi-drop")) {
    hooks.onChange(zones.map((z) => z.id).filter((id) => id !== item.dataset.id));
  }
});
