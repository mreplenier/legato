// The composer: how a dataset and a recipe come into being.
//
// Creating a recipe in DSS is four dialogs — pick a type, pick an input, pick an
// output, pick a connection — and at the end of them an empty editor, which is
// where the work actually starts. Every one of those four answers is already
// knowable from the flow that is on screen when someone asks for a new recipe.
//
// So this asks none of them. It opens with the selection as its input, with the
// output named, addressed on the connection this project computes onto, and with
// a query over the inputs' real columns already written. All of it is a
// proposal, all of it is editable, and the panel's job is to be corrected rather
// than filled in.
//
// Two things follow from that, and they are what the code below is mostly about.
//
//   Re-drafting must never destroy typing. Adding a second input rewrites the
//   query — that is the point — but not if the query has been edited. A field
//   someone has touched is theirs from then on.
//
//   Nothing exists until "Create". The editor saves as you type because a recipe
//   is already in DSS and a version is cheap; here there is no object yet, and
//   half of one is worse than none.

import { tr } from "./i18n.js";
import { api, apiPost, escapeHTML } from "./api.js";
import { highlight, isHighlightable } from "./highlight.js";
import { wireCodeKeys } from "./codekeys.js";
import { syncGutter, moveGutter, markActive } from "./gutter.js";
import { morph } from "./motion.js";

const $ = (id) => document.getElementById(id);

const el = {
  panel: $("compose"),
  badge: $("cp-badge"),
  title: $("cp-title"),
  status: $("cp-status"),
  close: $("cp-close"),
  kind: $("cp-kind"),
  inputsSec: $("cp-inputs-sec"),
  inputs: $("cp-inputs"),
  inCount: $("cp-in-count"),
  name: $("cp-name"),
  datasets: $("cp-datasets"),
  outState: $("cp-out-state"),
  storage: $("cp-storage"),
  connections: $("cp-connections"),
  addrHint: $("cp-addr-hint"),
  codeSec: $("cp-code-sec"),
  code: $("cp-code"),
  hl: $("cp-highlight"),
  gutter: $("cp-gutter"),
  rtype: $("cp-rtype"),
  note: $("cp-note"),
  create: $("cp-create"),
};

let ctx = { instance: null, project: null };
let onCreated = () => {};
let onChanged = () => {};
// Closing with the panel's own cross, which app.js answers by giving the seat
// back to what the panel was opened from.
let onDismissed = () => {};
// Where the inputs live, supplied by app.js: the composer knows object names,
// the flow knows which zone each one is in.
let zoneOf = () => null;

// What is being composed. `touched` is the whole of the re-drafting rule: a key
// in it is a field the user has made their own, and no draft overwrites it.
let state = {
  kind: "recipe",
  inputs: [],
  draft: null,
  recipeType: "",
  touched: {},
  creating: false,
  seq: 0,

  // The project's datasets, as {name -> {writtenBy}}. What makes the output
  // field able to name one that already exists rather than only one that does
  // not, and what lets the panel say, before anything is written, that the one
  // just named is already being written by something else.
  existing: new Map(),
};

export function initComposer(options = {}) {
  onCreated = options.onCreated || onCreated;
  onChanged = options.onChanged || onChanged;
  zoneOf = options.zoneOf || zoneOf;
  onDismissed = options.onDismissed || onDismissed;
}

export function setComposerContext({ instance, project }) {
  ctx.instance = instance;
  ctx.project = project;
}

export function isComposerOpen() {
  return !el.panel.hidden;
}

// composerPreview is what the flow should draw: the objects about to exist, and
// what they will read. Null when there is nothing to show yet.
export function composerPreview() {
  if (!isComposerOpen()) return null;
  const name = el.name.value.trim();
  if (!name) return null;
  // A source dataset gets none. It has no place in the flow yet — nothing reads
  // it and nothing writes it — so there is nowhere to draw it that would mean
  // anything, and a card floating past the left edge of the project would be a
  // worse answer than the toast that follows the creation.
  if (state.kind === "dataset") return null;
  if (!state.inputs.length) return null;
  return {
    dataset: name,
    recipe: recipeName(),
    inputs: state.inputs.slice(),
    // An existing output is already on the flow. Drawing a ghost of it would put
    // a second copy of the same card beside the real one, so the preview points
    // at the one that is there instead.
    existingOutput: reusing(),
  };
}

export function closeComposer() {
  el.panel.hidden = true;
  state.inputs = [];
  state.draft = null;
  state.touched = {};
  onChanged();
}

// openComposer starts a composition. A dataset selected on the flow is the first
// input, because that is what asking for a new recipe from a selected dataset
// means; anything else opens with no inputs rather than with a wrong one.
export async function openComposer({ kind = "recipe", from = null, existing = [], pending = null } = {}) {
  const inputs = inputsFrom(kind, from);

  state.existing = new Map(existing.map((d) => [d.name, d]));
  el.datasets.innerHTML = existing
    .map((d) => `<option value="${escapeHTML(d.name)}"></option>`)
    .join("");

  el.panel.hidden = false;
  state.kind = kind;
  state.inputs = inputs;
  state.touched = {};
  state.connection = "";
  state.draft = null;
  el.code.value = "";
  el.name.value = "";
  el.storage.innerHTML = "";
  setNote("", "");
  paint();
  renderKind();
  renderInputs();
  renderOutputState();
  await redraft(pending);
  // The name is the one field nearly everyone changes, so that is where the
  // caret goes — selected, so that typing replaces it rather than appending.
  el.name.focus();
  el.name.select();
}

// recipeName is DSS's own convention, kept true as the output is renamed: a
// recipe called compute_quittances_prepared writing a dataset called ref_tarifs
// is the kind of mismatch that makes a flow unreadable a year later. The draft's
// name is a starting point, not a decision, so it is recomputed rather than
// carried.
function recipeName() {
  const name = el.name.value.trim();
  return name ? "compute_" + name : "";
}

// reusing is the whole of the new behaviour: the name in the field is a dataset
// that already exists, so the recipe will write into it rather than create it.
function reusing() {
  return state.kind === "recipe" && state.existing.has(el.name.value.trim());
}

// renderOutputState shows which of the two the panel is doing, and hides the
// address when there is nothing to decide about it — an existing dataset already
// has an address, and a form offering to change it here would be offering to
// re-point someone else's table as a side effect of writing into it.
function renderOutputState() {
  const name = el.name.value.trim();
  const found = state.kind === "recipe" ? state.existing.get(name) : null;
  const storageSection = el.storage.closest(".ds-section");

  for (const input of el.storage.querySelectorAll("input[data-key]")) input.disabled = !!found;
  el.storage.hidden = !!found;
  if (storageSection) storageSection.classList.toggle("cp-reusing", !!found);

  if (!found) {
    el.outState.hidden = state.kind !== "recipe" || !name;
    el.outState.className = "ds-hint";
    const zone = zoneOf(state.inputs);
    el.outState.textContent = name
      ? zone
        ? tr(`${name} will be created in zone ${zone.name}`, `${name} sera créé dans la zone ${zone.name}`) +
          (zone.mixed ? tr(` — the inputs come from several zones, this one has the most.`, ` — les entrées viennent de plusieurs zones, celle-ci est la plus représentée.`) : `.`)
        : tr(`${name} will be created.`, `${name} sera créé.`)
      : "";
    return;
  }
  el.outState.hidden = false;
  // Already written by something else is the one case worth stopping on: DSS
  // gives a dataset exactly one producer, so this will be refused — better said
  // here than as an error after the recipe's code has been typed.
  if (found.writtenBy) {
    el.outState.className = "ds-hint warn";
    el.outState.textContent =
      tr(`${name} already exists and is written by ${found.writtenBy} — DSS accepts only one recipe per dataset. `, `${name} existe déjà et est écrit par ${found.writtenBy} — DSS n'accepte qu'une recipe par dataset. `) +
      tr(`Delete ${found.writtenBy} first, or pick another name.`, `Supprimez ${found.writtenBy} d'abord, ou choisissez un autre nom.`);
    return;
  }
  el.outState.className = "ds-hint";
  el.outState.textContent =
    tr(`${name} already exists: this recipe will write it, and its address is not touched.`, `${name} existe déjà : cette recipe l'écrira, et son adresse n'est pas touchée.`);
}

function renderKind() {
  const recipe = state.kind === "recipe";
  el.title.textContent = recipe ? tr("New recipe", "Nouvelle recipe") : tr("New dataset", "Nouveau dataset");
  el.inputsSec.hidden = !recipe;
  el.codeSec.hidden = !recipe;
  el.create.textContent = recipe ? tr("Create the recipe", "Créer la recipe") : tr("Create the dataset", "Créer le dataset");
  for (const btn of el.kind.querySelectorAll(".seg-btn")) {
    btn.setAttribute("aria-pressed", String(btn.dataset.kind === state.kind));
  }
  el.addrHint.hidden = recipe;
  el.addrHint.textContent = recipe
    ? ""
    : tr("The table must already exist on the connection: this dataset declares it, it does not create it.", "La table doit déjà exister sur la connexion : ce dataset la déclare, il ne la crée pas.");
}

function renderInputs() {
  el.inCount.textContent = state.inputs.length ? String(state.inputs.length) : "";
  if (!state.inputs.length) {
    el.inputs.innerHTML = tr(`<span class="cp-empty">No input — Shift+click on a dataset of the flow.</span>`, `<span class="cp-empty">Aucune entrée — Maj+clic sur un dataset du flow.</span>`);
    return;
  }
  el.inputs.innerHTML = state.inputs
    .map(
      (name) => `<span class="cp-chip"><span class="cp-chip-name">${escapeHTML(name)}</span>
        <button class="cp-chip-x" type="button" data-name="${escapeHTML(name)}"
                aria-label="${tr("Remove", "Retirer")} ${escapeHTML(name)}">×</button></span>`
    )
    .join("");
}

// toggleInput is what a shift-click on the flow lands on. Adding and removing
// through the same gesture is what makes picking three inputs feel like picking
// rather than like filling in a list.
export function toggleInput(node) {
  if (!isComposerOpen() || state.kind !== "recipe") return false;
  if (!node || node.kind !== "dataset") return false;
  const i = state.inputs.indexOf(node.id);
  if (i >= 0) state.inputs.splice(i, 1);
  else state.inputs.push(node.id);
  renderInputs();
  redraft();
  return true;
}

// inputsFrom is what a composition starts reading: the dataset selected, or
// every dataset of a selection of several — a join is asked for by selecting
// what it joins. Recipes in the selection are not inputs and are left out.
function inputsFrom(kind, from) {
  if (kind !== "recipe" || !from) return [];
  const nodes = Array.isArray(from) ? from : [from];
  return nodes.filter((n) => n && n.kind === "dataset" && !n.foreign).map((n) => n.id);
}

function askDraft(kind, inputs) {
  return api("/api/create/draft", {
    instance: ctx.instance,
    project: ctx.project,
    kind,
    inputs: inputs.join(","),
    // A dataset's address follows the connection picked for it.
    connection: kind === "dataset" ? (state.connection || "") : "",
  });
}

// draftFor starts the draft of a composition before its panel opens, so that
// the panel can open on it. The form is fitted to what it holds and the draft
// fills it — the address alone is four fields — so a panel opened first and
// filled after morphed from the inspector to a short form, then jumped to its
// real height when the answer landed. Null when there is nothing to ask.
export function draftFor(kind, from) {
  const inputs = inputsFrom(kind, from);
  if (kind === "recipe" && !inputs.length) return null;
  return askDraft(kind, inputs);
}

// redraft asks the server what this composition should look like, and applies
// the answer to every field nobody has touched. `pending` is that question
// already asked, by draftFor.
async function redraft(pending = null) {
  const seq = ++state.seq;
  if (state.kind === "recipe" && !state.inputs.length) {
    state.draft = null;
    applyDraft(null);
    setStatus("", "");
    onChanged();
    return;
  }
  setStatus("", "Proposition…");
  try {
    const resp = await (pending || askDraft(state.kind, state.inputs));
    if (seq !== state.seq || el.panel.hidden) return; // a later edit won
    state.draft = resp.draft;
    renderConnections(resp.connections || []);
    applyDraft(resp.draft);
    if (!resp.editable) {
      setNote(resp.reason || tr("Read-only.", "Lecture seule."), "warn");
      el.create.disabled = true;
    } else {
      el.create.disabled = false;
      setNote(resp.draft?.note || "", resp.draft?.note ? "warn" : "");
    }
    setStatus("", "");
  } catch (err) {
    if (seq !== state.seq) return;
    setStatus("error", tr("Error", "Erreur"));
    setNote(err.message, "error");
  }
  onChanged();
}

function applyDraft(draft) {
  if (!draft) {
    el.rtype.textContent = "";
    if (!state.touched.code) { el.code.value = ""; paint(); }
    return;
  }
  state.recipeType = draft.recipeType || "";
  el.rtype.textContent = draft.recipeType || "";
  if (!state.touched.name) el.name.value = draft.name || "";
  if (!state.touched.code) {
    el.code.value = draft.payload || "";
    el.code.setSelectionRange(0, 0);
    el.code.scrollTop = 0;
    paint();
  }
  renderStorage(draft.storage || []);
  renderOutputState();
}

// renderStorage builds the address out of the draft, exactly as the settings
// panel builds it out of a dataset: the fields shown are the fields this
// connector actually uses.
//
// A field the user has already typed into keeps what they typed. Re-drafting
// happens on every input change, and an address that reset itself each time
// would be unusable on the third input.
function renderStorage(fields) {
  const previous = readStorage();
  el.storage.innerHTML = fields
    .map((f) => {
      const id = "cp-f-" + f.key;
      const list = f.key === "connection" ? ` list="cp-connections"` : "";
      return `<label class="field${f.wide ? " field-wide" : ""}">
        <span class="field-label">${escapeHTML(f.label || f.key)}</span>
        <input id="${id}" class="input mono" data-key="${escapeHTML(f.key)}"${list}
               spellcheck="false" autocomplete="off" value="${escapeHTML(f.value || "")}">
      </label>`;
    })
    .join("");
  for (const input of el.storage.querySelectorAll("input[data-key]")) {
    const key = input.dataset.key;
    if (state.touched["storage:" + key] && previous[key] !== undefined) {
      input.value = previous[key];
    }
    input.addEventListener("input", () => {
      state.touched["storage:" + key] = true;
      onChanged();
    });
    // Another connection is another kind of address: a table's fields are
    // not a file's. The draft is asked again for the one picked, and the
    // other fields start over from it.
    if (key === "connection") {
      input.addEventListener("change", () => {
        const next = input.value.trim();
        if (state.kind !== "dataset" || !next || next === state.connection) return;
        state.connection = next;
        for (const k of Object.keys(state.touched)) {
          if (k.startsWith("storage:") && k !== "storage:connection") delete state.touched[k];
        }
        redraft();
      });
    }
  }
}

function renderConnections(names) {
  el.connections.innerHTML = names
    .map((n) => `<option value="${escapeHTML(n)}"></option>`)
    .join("");
}

function readStorage() {
  const out = {};
  for (const input of el.storage.querySelectorAll("input[data-key]")) {
    out[input.dataset.key] = input.value.trim();
  }
  return out;
}

function storageFields() {
  const values = readStorage();
  return Object.keys(values).map((key) => ({ key, value: values[key] }));
}

// ---- the table name follows the dataset name ----
//
// Until someone says otherwise. A dataset called clients_scores whose table is
// called SINISTRES_GARANTIES_JOINED because that is what the draft proposed
// before it was renamed is the kind of mismatch nobody notices for a year, and
// the only way to avoid it is to keep the two in step while both are still
// being proposed.
function followName() {
  const name = el.name.value.trim();
  for (const input of el.storage.querySelectorAll("input[data-key]")) {
    const key = input.dataset.key;
    if (key !== "table" && key !== "collection" && key !== "index" && key !== "topic") continue;
    if (state.touched["storage:" + key]) continue;
    input.value = sameCase(input.value, name);
  }
}

// sameCase spells name the way the proposed value was spelt — a warehouse in
// upper case keeps its upper case. The same rule the draft applies server-side,
// applied again here because the typing happens here.
function sameCase(model, name) {
  const letters = model.replace(/[^a-zA-Z]/g, "");
  if (letters && letters === letters.toUpperCase()) return name.toUpperCase();
  return name.toLowerCase();
}

// ---- code ----

function paint() {
  const code = el.code.value;
  const coloured = state.recipeType && isHighlightable(code);
  el.code.classList.toggle("coloured", !!coloured);
  // Same trailing newline as the editor: a text area counts a final newline as a
  // line and a <pre> does not, and without it every glyph past the end of a long
  // draft lands on the wrong colour.
  el.hl.firstElementChild.innerHTML = coloured ? highlight(code, state.recipeType, { pairs: true }) + "\n" : "";
  syncGutter(el.gutter, el.code);
  syncScroll();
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
  moveGutter(el.gutter, el.code);
}

function setStatus(kind, text) {
  el.status.className = "save-state" + (kind ? " " + kind : "");
  el.status.textContent = text;
}

function setNote(text, kind) {
  el.note.textContent = text;
  el.note.className = "editor-note" + (kind ? " " + kind : "");
}

// ---- creating ----

async function create() {
  if (state.creating) return;
  const name = el.name.value.trim();
  if (!name) {
    setNote(tr("Give the output a name.", "Donnez un nom à la sortie."), "error");
    el.name.focus();
    return;
  }
  if (state.kind === "recipe" && !state.inputs.length) {
    setNote(tr("A recipe is created from what it reads: add at least one input.", "Une recipe se crée à partir de ce qu'elle lit : ajoutez au moins une entrée."), "error");
    return;
  }

  const found = state.existing.get(name);
  if (state.kind === "recipe" && found && found.writtenBy) {
    setNote(tr(`${name} is already written by ${found.writtenBy}: a dataset has only one producer.`, `${name} est déjà écrit par ${found.writtenBy} : un dataset n'a qu'un producteur.`), "error");
    return;
  }

  state.creating = true;
  el.create.disabled = true;
  setStatus("saving", tr("Creating…", "Création…"));
  setNote("", "");
  try {
    const resp = await apiPost("/api/create", {
      instance: ctx.instance,
      project: ctx.project,
      kind: state.kind,
      name,
      type: state.draft?.type || "",
      storage: storageFields(),
      inputs: state.inputs,
      recipeName: recipeName(),
      recipeType: state.recipeType,
      payload: state.kind === "recipe" ? el.code.value : "",
      reuseOutput: reusing(),
      // Created in the zone its inputs are in — which is what the flow has been
      // drawing since the name was typed, the ghosts inside that zone's box.
      zone: (zoneOf(state.inputs) || {}).id || "",
    });
    setStatus("saved", tr("Created", "Créé"));
    closeComposer();
    onCreated(resp);
  } catch (err) {
    setStatus("error", tr("Failed", "Échec"));
    setNote(err.message, "error");
    el.create.disabled = false;
  } finally {
    state.creating = false;
  }
}

// ---- wiring ----

el.close.addEventListener("click", () => morph(() => {
  closeComposer();
  onDismissed();
}));
el.create.addEventListener("click", create);

el.kind.addEventListener("click", (e) => {
  const btn = e.target.closest(".seg-btn");
  if (!btn || btn.dataset.kind === state.kind) return;
  state.kind = btn.dataset.kind;
  // The address and the code belong to the kind that was being composed, so
  // switching starts over rather than carrying half of one into the other.
  state.touched = {};
  state.connection = "";
  state.draft = null;
  el.name.value = "";
  el.code.value = "";
  renderKind();
  renderInputs();
  renderOutputState();
  paint();
  redraft();
});

el.inputs.addEventListener("click", (e) => {
  const btn = e.target.closest(".cp-chip-x");
  if (!btn) return;
  state.inputs = state.inputs.filter((n) => n !== btn.dataset.name);
  renderInputs();
  redraft();
});

el.name.addEventListener("input", () => {
  state.touched.name = true;
  // The table stops following the name once the name is an existing dataset:
  // there is no table of ours to name any more.
  if (!reusing()) followName();
  followHeader();
  renderOutputState();
  onChanged();
});

// The draft's first line names the recipe, and the recipe follows the output —
// so renaming the output has to carry the comment with it, or the code opens
// tomorrow introducing itself as something else. Only while the code is still
// the draft's: once it has been typed in, it is nobody's to rewrite.
function followHeader() {
  if (state.touched.code || !state.draft) return;
  const lines = el.code.value.split("\n");
  if (!lines.length || !lines[0].startsWith("-- compute_")) return;
  lines[0] = "-- " + (recipeName() || "compute_");
  el.code.value = lines.join("\n");
  paint();
}

wireCodeKeys(el.code);
el.code.addEventListener("input", () => {
  state.touched.code = true;
  paint();
});
el.code.addEventListener("scroll", syncScroll);

document.addEventListener("selectionchange", () => {
  if (document.activeElement === el.code) markActive(el.gutter, el.code);
});
el.code.addEventListener("click", () => markActive(el.gutter, el.code));

// Ctrl+Enter creates, from anywhere in the panel including the code area. It is
// the one shortcut here: everything else is a field, and a panel that committed
// on Enter would commit every time someone left the name field.
el.panel.addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
    e.preventDefault();
    create();
  }
});
