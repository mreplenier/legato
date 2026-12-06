// A scenario as read, in the inspector.
//
// A scenario is an ordered sequence: step 3 means nothing without the two
// before it. That is why the list is a numbered rail and not a form — DSS
// shows folded lines to open one by one to know what they touch, and the
// question one asks when opening a scenario is precisely « what does it do,
// in which order ».
//
// What is shown is what could be read, and what could not carries its own
// mark: on the measured instance, one step in ten is code whose writes nobody
// declares. A Python step shown as a neutral one would read as « touches
// nothing », which is false and would be believed.

import { tr } from "./i18n.js";
import { api, apiPost, apiPut, escapeHTML, softBreak } from "./api.js";
import { highlight, isHighlightable } from "./highlight.js";
import { syncGutter, moveGutter, markActive } from "./gutter.js";
import { morph } from "./motion.js";
import { showHistory } from "./history.js";

const $ = (id) => document.getElementById(id);

const el = {
  aside: $("inspector"),
  node: $("insp-node"),
  scen: $("insp-scen"),
  kind: $("insp-kind"),
  name: $("insp-name"),
  run: $("insp-run"),
  open: $("insp-open"),
  head: $("scen-head"),
  when: $("scen-when"),
  steps: $("scen-steps"),
  runs: $("scen-runs"),
  note: $("scen-note"),
  grip: $("insp-grip"),
  compare: $("scen-compare"),
  modeRead: $("scen-mode-read"),
  modeDiff: $("scen-mode-diff"),
  modeHistory: $("scen-mode-history"),
  diff: $("scen-diff"),
  history: $("scen-history"),
  back: $("insp-back"),
  deps: $("scen-deps"),
};

let ctx = { instance: null, project: null, dssURL: () => "#" };
let hooks = {
  onLight: () => {},
  onClosed: () => {},
  // Supplied by app.js, which owns the instance list and the menu — the same
  // arrangement as the recipe editor's and the dataset panel's.
  instancesToCompare: () => [],
  openInstanceMenu: null,
  loadMap: async () => null,
  openMap: () => {},
};
let current = null;
// The request token: opening a scenario then another before the first
// answers would show the first over the second.
let token = 0;
// The comparison asked on this scenario: which instance, and what came back.
// Dropped whenever another scenario is opened — it is an answer about one
// scenario on one pair of instances.
let compare = null;
// The steps and triggers whose fields are folded away, as "steps:3". Kept
// outside the markup so that going back and forth between the scenario and its
// comparison does not unfold what was folded; dropped with the comparison.
let folded = new Set();
// The scenarios walked through to get here, by following steps that run
// another: on a real instance most scenarios are subroutines, and one of them
// fires fifty-seven others. Following a chain has to be a walk back as much as
// forward, or every click down it is a click that loses the way up. Each entry
// keeps where the rail was scrolled, so that going back lands on the step that
// was followed.
let trail = [];
// The code open for editing — a step's query or script, or the script of a
// script-bodied scenario. One at a time: two editors saving by themselves in
// one panel is two state pills to watch.
let editing = null;
// Which scenario the history pane was last filled for: going back and forth
// between the scenario and its history does not read it twice. Dropped on
// every save, which is a new commit.
let historyOf = null;

const UNSAVED = tr("Not saved", "Non enregistré");

// The one way to lose work: the tab closes with code DSS has not seen.
window.addEventListener("beforeunload", (e) => {
  if (editing?.dirty) e.preventDefault();
});

export function initScenario(options = {}) {
  hooks = { ...hooks, ...options };
  el.run.addEventListener("click", runScenario);
  el.back.addEventListener("click", () => morph(goBack));
  el.deps.addEventListener("click", (e) => {
    const map = e.target.closest("[data-map]");
    if (map) {
      hooks.openMap(current?.id);
      return;
    }
    const chain = e.target.closest("[data-scenario]");
    if (chain) {
      morph(() => follow(chain.dataset.scenario));
      return;
    }
    const chip = e.target.closest("[data-ref]");
    if (chip) hooks.onLight({ kind: "step", name: chip.dataset.ref, refs: [chip.dataset.ref] });
  });
  el.modeRead.addEventListener("click", () => morph(showRead));
  el.modeHistory.addEventListener("click", () => morph(showHistoryPane));
  el.modeDiff.addEventListener("click", () => morph(() => {
    // Already read against the one instance there is: show it again rather
    // than read it twice.
    if (compare && !compare.loading && hooks.instancesToCompare().length === 1) {
      showDiff();
      return;
    }
    askForComparison();
  }));
  // Folding is laid out on the markup already there rather than by rendering
  // again: a re-render would put the panel back at the top of a long list,
  // under the step that was just folded.
  el.diff.addEventListener("click", (e) => {
    const all = e.target.closest("[data-fold-all]");
    if (all) {
      const list = all.closest(".scen-sec").querySelectorAll("[data-fold]");
      const fold = [...list].some((b) => b.getAttribute("aria-expanded") === "true");
      for (const b of list) setFolded(b, fold);
      syncFoldAll(all.closest(".scen-sec"));
      return;
    }
    const toggle = e.target.closest("[data-fold]");
    if (!toggle) return;
    setFolded(toggle, toggle.getAttribute("aria-expanded") === "true");
    syncFoldAll(toggle.closest(".scen-sec"));
  });
  // A click on an object named in a step lights it on the flow: the bridge
  // between what the scenario says and what is in front of one's eyes.
  el.steps.addEventListener("click", (e) => {
    // Inside an open editor a click is a caret, not a request to light anything.
    if (e.target.closest(".scen-code")) return;
    const open = e.target.closest("[data-code]");
    if (open) {
      toggleCode(open.dataset.code);
      return;
    }
    // A called scenario opens: it is the only place a chain can be walked back,
    // and on a real instance most scenarios are subroutines another one calls.
    const chain = e.target.closest("[data-scenario]");
    if (chain) {
      morph(() => follow(chain.dataset.scenario));
      return;
    }
    const chip = e.target.closest("[data-ref]");
    if (chip) {
      hooks.onLight({ kind: "step", name: chip.dataset.ref, refs: [chip.dataset.ref] });
      return;
    }
    const step = e.target.closest("[data-step-refs]");
    if (step) {
      const refs = JSON.parse(step.dataset.stepRefs);
      if (refs.length) hooks.onLight({ kind: "step", name: tr(`step ${step.dataset.stepN}`, `étape ${step.dataset.stepN}`), refs });
    }
  });
}

export function setScenarioContext({ instance, project, dssURL }) {
  if (dssURL) ctx.dssURL = dssURL;
  if (ctx.instance !== instance || (project !== undefined && ctx.project !== project)) {
    current = null;
    token++;
  }
  ctx.instance = instance;
  if (project !== undefined) ctx.project = project;
}

export function isScenarioOpen() {
  return !el.scen.hidden;
}

export function openedScenario() {
  return current?.id || null;
}

// closeScenario gives the inspector back to its other content, and closes. The
// aside is shared: leaving it open on the body of a flow object that was not
// filled would show the fields of the last object selected.
export function closeScenario() {
  if (el.scen.hidden) return;
  dropCode();
  trail = [];
  el.back.hidden = true;
  el.compare.hidden = true;
  el.scen.hidden = true;
  el.node.hidden = false;
  el.aside.classList.remove("inspector-wide", "inspector-code");
  el.grip.hidden = true;
  compare = null;
  historyOf = null;
  el.run.hidden = true;
  el.aside.hidden = true;
  current = null;
  token++;
  hooks.onClosed();
}

// openScenarioId shows one scenario. compareWith opens it straight on its
// comparison with that instance — the way in from the flow comparison's list,
// where the question being asked is already "what differs".
//
// via says how it was reached: "chain" and "back" walk the trail, anything else
// — the list, the palette, the comparison — starts a new one.
//
// history opens it on its history — the way in from the recent changes, where
// the question is what a save changed.
export async function openScenarioId(id, { compareWith = null, via = null, scroll = 0, history = false } = {}) {
  const mine = ++token;
  if (!via) trail = [];
  renderBack();
  dropCode();
  compare = null;
  historyOf = null;
  showRead();
  el.aside.hidden = false;
  el.node.hidden = true;
  el.scen.hidden = false;
  el.aside.classList.add("inspector-wide");

  el.kind.textContent = tr("scenario", "scénario");
  el.kind.style.setProperty("--badge-color", "var(--accent)");
  el.name.innerHTML = softBreak(id);
  el.open.href = `${ctx.dssURL()}/projects/${ctx.project}/scenarios/${encodeURIComponent(id)}/`;
  el.head.innerHTML = "";
  el.when.innerHTML = "";
  el.runs.innerHTML = "";
  el.deps.innerHTML = "";
  el.note.hidden = true;
  el.run.hidden = true;
  el.steps.innerHTML = `<p class="scen-empty">Lecture…</p>`;

  let res;
  try {
    res = await api("/api/scenario", { instance: ctx.instance, project: ctx.project, id });
  } catch (err) {
    if (mine !== token) return;
    el.steps.innerHTML = `<p class="scen-empty">${escapeHTML(err.message)}</p>`;
    return;
  }
  if (mine !== token) return;
  current = res;
  render(res);
  el.scen.scrollTop = scroll;
  renderDeps(id, mine);
  if (compareWith) compareAgainst(compareWith);
  else if (history) showHistoryPane();
}

// follow opens a scenario reached from this one, and remembers the way back.
function follow(id) {
  if (current) {
    trail.push({ id: current.id, name: current.view?.name || current.id, scroll: el.scen.scrollTop });
  }
  openScenarioId(id, { via: "chain" });
}

// ---- dependencies ----
//
// The rail says what this scenario runs. What it cannot say is who runs *it*,
// and what its builds set off: on the instance measured, nineteen scenarios in
// twenty have no trigger, and the answer to "when does this run" is another
// scenario. Read from the project's listing, so the first scenario opened pays
// for reading the others; the panel and the palette share that read.

async function renderDeps(id, mine) {
  el.deps.innerHTML = tr(`<div class="scen-sec-head">Dependencies</div><p class="scen-empty">Reading the other scenarios…</p>`, `<div class="scen-sec-head">Dépendances</div><p class="scen-empty">Lecture des autres scénarios…</p>`);
  let map;
  try {
    map = await hooks.loadMap();
  } catch (err) {
    if (mine !== token) return;
    el.deps.innerHTML = tr(`<div class="scen-sec-head">Dependencies</div>
      <p class="scen-why-line">${escapeHTML(err.message)}</p>`, `<div class="scen-sec-head">Dépendances</div>
      <p class="scen-why-line">${escapeHTML(err.message)}</p>`);
    return;
  }
  if (mine !== token) return;
  const d = map?.deps?.[id];
  const head = tr(`<div class="scen-sec-head">Dependencies
      <button class="btn btn-quiet btn-tiny scen-deps-map" type="button" data-map="1">Map</button></div>`, `<div class="scen-sec-head">Dépendances
      <button class="btn btn-quiet btn-tiny scen-deps-map" type="button" data-map="1">Carte</button></div>`);
  if (!d) {
    el.deps.innerHTML = head + tr(`<p class="scen-empty">This scenario is not in the project's list as read.</p>`, `<p class="scen-empty">Ce scénario n'est pas dans la liste lue du projet.</p>`);
    return;
  }
  const rows = [];
  const row = (label, items) => {
    if (items.length) rows.push(`<div class="scen-dep"><span class="scen-dep-label">${label}</span><div class="scen-chips">${items.join("")}</div></div>`);
  };
  const scen = (dep) => `<button class="scen-chip scen-chip-scenario${dep.off ? " off" : ""}" type="button"
      data-scenario="${escapeHTML(dep.scenario)}"
      title="${tr("Open", "Ouvrir")} ${escapeHTML(dep.name)}${dep.via ? ` — via ${escapeHTML(dep.via)}` : ""}${dep.off ? tr(" — link declared but off", " — lien déclaré mais éteint") : ""}">${softBreak(dep.name)}</button>`;
  const via = (dep) => `<span class="scen-dep-via">${scen(dep)}<span class="scen-dep-by">via</span>
      <button class="scen-chip" type="button" data-ref="${escapeHTML(dep.via)}"
              title="${escapeHTML(tr(`Light ${dep.via} on the flow`, `Allumer ${dep.via} sur le flow`))}">${softBreak(dep.via)}</button></span>`;
  row(tr("Run by", "Lancé par"), d.calledBy.map(scen));
  row(tr("Triggered by", "Déclenché par"), d.triggeredBy.map(via));
  row(tr("Watches", "Surveille"), d.sources.map((ref) => `<button class="scen-chip" type="button" data-ref="${escapeHTML(ref)}"
      title="${tr("No scenario of the project builds it: a load, another project or a hand changes it", "Aucun scénario du projet ne le construit : un chargement, un autre projet ou une main le change")}">${softBreak(ref)}</button>`));
  row(tr("Triggers", "Déclenche"), d.triggers.map(via));
  row(tr("Not found", "Introuvable"), d.missing.map((m) => `<span class="scen-chip scen-chip-missing"
      title="${tr("Run by a step, absent from this project", "Lancé par une étape, absent de ce projet")}">${softBreak(m)}</span>`));
  const why = d.partial
    ? tr(`<p class="scen-why-line">A code step can run other scenarios without declaring it: these links may
        be incomplete.</p>`, `<p class="scen-why-line">Une étape en code peut lancer d'autres scénarios sans le déclarer : ces liens sont
        peut-être incomplets.</p>`)
    : "";
  el.deps.innerHTML = head + (rows.length
    ? rows.join("")
    : tr(`<p class="scen-empty">No other scenario runs it or is triggered by what it builds.</p>`, `<p class="scen-empty">Aucun autre scénario ne le lance ni n'est déclenché par ce qu'il construit.</p>`)) + why;
}

// renderBack names the scenario a click would go back to.
function renderBack() {
  const prev = trail[trail.length - 1];
  el.back.hidden = !prev;
  if (!prev) return;
  const depth = trail.length > 1 ? ` <span class="insp-back-depth">· ${trail.length} niveaux</span>` : "";
  el.back.innerHTML = `<span aria-hidden="true">←</span><span class="insp-back-name">${escapeHTML(prev.name)}</span>${depth}`;
  el.back.title = tr(`Back to ${prev.name}`, `Revenir à ${prev.name}`);
}

function goBack() {
  const prev = trail.pop();
  if (prev) openScenarioId(prev.id, { via: "back", scroll: prev.scroll });
}

function render(res) {
  const v = res.view || {};
  el.name.innerHTML = softBreak(v.name || res.id);
  el.run.hidden = !res.editable;
  el.run.textContent = tr("Run", "Lancer");
  el.run.disabled = false;

  el.head.innerHTML = [
    `<span class="scen-state ${v.active ? "on" : "off"}">`,
    `<span class="scen-dot${v.active ? "" : " off"}" aria-hidden="true"></span>`,
    `${v.active ? tr("Active", "Actif") : tr("Inactive", "Inactif")}</span>`,
    `<span class="scen-id" title="${tr("Identifier in DSS", "Identifiant dans DSS")}">${escapeHTML(res.id)}</span>`,
  ].join("");

  renderWhen(v.triggers || [], v.active);
  renderSteps(v.steps || []);
  renderRuns(res.runs || [], res.runsNote);
  renderCompareControl();

  const note = v.note || (res.editable ? "" : res.reason);
  el.note.hidden = !note;
  el.note.textContent = note || "";
}

// renderWhen: a scenario without a trigger is not a broken scenario. On the
// measured instance, the great majority have none — they are subroutines
// another scenario calls. Saying so is information, not a lack, hence a
// sentence rather than an empty list.
function renderWhen(triggers, active) {
  const rows = triggers.map((t) => {
    const why = t.reason
      ? tr(`<span class="scen-why" title="${escapeHTML(t.reason)}">period not read</span>`, `<span class="scen-why" title="${escapeHTML(t.reason)}">période non lue</span>`)
      : "";
    return `<li class="scen-trigger${t.active ? "" : " off"}">
        <span class="scen-trigger-text">${escapeHTML(t.summary || t.type)}</span>${why}
      </li>`;
  });
  let body;
  if (!rows.length) {
    body = tr(`<p class="scen-empty">No trigger: this scenario only starts when run by
      hand, or called by another.</p>`, `<p class="scen-empty">Aucun déclencheur : ce scénario ne part que lancé à la
      main, ou appelé par un autre.</p>`);
  } else {
    body = `<ul class="scen-triggers">${rows.join("")}</ul>`;
    // A trigger shown on a scenario that is off states an hour at which nothing
    // happens. It can be read, so it is said.
    if (!active) {
      body += tr(`<p class="scen-empty">The scenario is inactive: these triggers do not fire.</p>`, `<p class="scen-empty">Le scénario est inactif : ces déclencheurs ne partent pas.</p>`);
    }
  }
  el.when.innerHTML = tr(`<div class="scen-sec-head">When</div>${body}`, `<div class="scen-sec-head">Quand</div>${body}`);
}

function renderSteps(steps) {
  if (!steps.length && isScript(current)) {
    el.steps.innerHTML = `<div class="scen-sec-head">Script</div>` + scriptEntry(current);
    return;
  }
  const head = tr(`<div class="scen-sec-head">Steps<span class="scen-count">${steps.length}</span></div>`, `<div class="scen-sec-head">Étapes<span class="scen-count">${steps.length}</span></div>`);
  if (!steps.length) {
    el.steps.innerHTML = head +
      tr(`<p class="scen-empty">No readable step: this scenario may be written as code.</p>`, `<p class="scen-empty">Aucune étape lisible : ce scénario est peut-être écrit en code.</p>`);
    return;
  }
  el.steps.innerHTML = head + `<ol class="scen-rail">${steps.map(renderStep).join("")}</ol>`;
}

function renderStep(s) {
  const scens = new Set(s.scenarios || []);
  const onFlow = [...(s.builds || []), ...(s.clears || [])];
  const refs = [...onFlow, ...(s.scenarios || [])];
  const chips = refs.map((r) => {
    if (scens.has(r)) {
      return `<button class="scen-chip scen-chip-scenario" type="button"
                data-scenario="${escapeHTML(r)}"
                title="${tr("Open", "Ouvrir")} ${escapeHTML(r)}">${softBreak(r)}</button>`;
    }
    return `<button class="scen-chip" type="button" data-ref="${escapeHTML(r)}"
              title="${escapeHTML(tr(`Light ${r} on the flow`, `Allumer ${r} sur le flow`))}">${softBreak(r)}</button>`;
  }).join("");

  const tags = [];
  if (s.mode) tags.push(`<span class="scen-tag">${escapeHTML(s.mode)}</span>`);
  // A query means nothing without the database it runs against.
  if (s.code?.connection) {
    tags.push(`<span class="scen-tag scen-tag-mono" title="Connexion">${escapeHTML(s.code.connection)}</span>`);
  }
  if (!s.enabled) tags.push(tr(`<span class="scen-tag scen-tag-off">disabled</span>`, `<span class="scen-tag scen-tag-off">désactivée</span>`));
  // An unreadable step carries its reason in plain sight, not in a tooltip:
  // folded, it would read as « nothing to report ».
  const why = s.reason ? `<p class="scen-why-line">${escapeHTML(s.reason)}</p>` : "";

  return `<li class="scen-step ${s.effect}${s.enabled ? "" : " off"}"
      data-step-refs="${escapeHTML(JSON.stringify(onFlow))}" data-step-n="${s.index}">
      <span class="scen-n" aria-hidden="true">${s.index}</span>
      <div class="scen-step-body">
        <div class="scen-step-head">
          <span class="scen-action">${escapeHTML(s.action || s.summary || s.type)}</span>
          ${tags.join("")}
        </div>
        ${chips ? `<div class="scen-chips">${chips}</div>` : ""}
        ${why}
        ${s.code ? codeEntry(s.code, String(s.index)) : ""}
      </div>
    </li>`;
}

// ---- editing a step's code ----
//
// The recipe editor's contract, in the rail: the text is the query DSS holds,
// Ctrl+S (or a click on the pill) saves it, and the state pill says where the
// last keystroke got to. Each save is a commit in DSS's history, so none is
// made by itself. What is sent is the text alone, with the text it replaces; the server
// re-reads the scenario and puts it under the field its own reading found —
// never a settings blob this page has been holding.

const LANG_WORDS = { sql: "SQL", python: "Python" };

// codeEntry is the way into a step's code: a button that says what it holds,
// and the room the editor opens in. A code step whose text was not found says
// so where it stopped, instead of offering an empty editor.
function codeEntry(c, key) {
  if (!c.field) return `<p class="scen-why-line">${escapeHTML(c.note || "code introuvable")}</p>`;
  return entryHTML(key, c.language, lineCount(c.text));
}

function scriptEntry(res) {
  if (!res.payloadRead) {
    // Where the reading stopped, in the instance's own terms when it gave any.
    const why = res.payloadNote ? ` (${res.payloadNote})` : "";
    return tr(`<p class="scen-why-line">This scenario's script could not be read${escapeHTML(why)}: it can
      be neither shown nor changed from here.</p>`, `<p class="scen-why-line">Le script de ce scénario n'a pas pu être lu${escapeHTML(why)} : il ne peut
      être ni montré ni modifié d'ici.</p>`);
  }
  return entryHTML("script", "python", lineCount(res.payload || ""));
}

function entryHTML(key, lang, lines) {
  return `<button class="btn btn-quiet btn-tiny scen-code-btn" type="button" data-code="${key}"
            aria-expanded="false"><span class="scen-code-label">${entryWords(key, lang)}</span>
            <span class="scen-code-lines">${lines} ligne${lines > 1 ? "s" : ""}</span></button>
          <div class="scen-code" data-code-box="${key}" hidden></div>`;
}

function lineCount(text) {
  return (text.match(/\n/g) || []).length + 1;
}

function isScript(res) {
  return !!res && (res.payloadRead || /python|custom/i.test(res.view?.type || ""));
}

// codeSource is what a key names in the scenario as last read: the text, its
// language, and the step it belongs to (none for the script).
function codeSource(key) {
  if (!current) return null;
  if (key === "script") {
    if (!current.payloadRead) return null;
    return { index: 0, lang: "python", text: current.payload || "" };
  }
  const step = (current.view?.steps || []).find((st) => String(st.index) === key);
  if (!step?.code?.field) return null;
  return { index: step.index, lang: step.code.language, text: step.code.text };
}

function toggleCode(key) {
  if (editing?.key === key) {
    dropCode();
    return;
  }
  dropCode();
  openCode(key);
}

function openCode(key) {
  const src = codeSource(key);
  const box = el.steps.querySelector(`[data-code-box="${key}"]`);
  if (!src || !box) return;
  const editable = !!current.editable;
  box.innerHTML = `
    <div class="scen-code-bar">
      <span class="save-state"></span>
      <span class="scen-code-note"></span>
    </div>
    <div class="editor-code-wrap scen-code-wrap">
      <div class="editor-gutter" aria-hidden="true"><div></div></div>
      <pre class="editor-code editor-highlight" aria-hidden="true"><code></code></pre>
      <textarea class="editor-code" spellcheck="false" autocomplete="off" autocapitalize="off"
                wrap="off" aria-label="${tr("Code of the step", "Code de l'étape")}"></textarea>
    </div>`;
  box.hidden = false;
  const c = {
    key,
    index: src.index,
    lang: src.lang,
    scenario: current.id,
    project: ctx.project,
    instance: ctx.instance,
    // What DSS holds, as far as this page knows: sent with every save so that
    // a change made in DSS meanwhile is refused rather than overwritten.
    was: src.text,
    editable,
    dirty: false,
    saving: false,
    box,
    ta: box.querySelector("textarea"),
    hl: box.querySelector(".editor-highlight"),
    gutter: box.querySelector(".editor-gutter"),
    state: box.querySelector(".save-state"),
    note: box.querySelector(".scen-code-note"),
  };
  editing = c;
  c.ta.value = src.text;
  c.ta.readOnly = !editable;
  setCodeState(c, editable ? "saved" : "", editable ? tr("Up to date", "À jour") : tr("Read-only", "Lecture seule"));
  // Read-only says why once, at the foot of the scenario, not again here.
  setCodeNote(c, editable ? "Ctrl+S enregistre." : "", false);
  wireCode(c);
  paintCode(c);
  setEntryOpen(key, true);

  // Code wants the width the recipe editor has, grip included — the same move
  // the comparison makes, and undone by dropCode.
  el.aside.classList.add("inspector-code");
  el.grip.hidden = false;
  c.ta.setSelectionRange(0, 0);
  if (editable) c.ta.focus({ preventScroll: true });
  box.scrollIntoView({ block: "nearest" });
}

// dropCode closes the editor, and sends what it holds first: closing a panel,
// or opening another scenario, is not a reason to lose keystrokes that are not
// in DSS yet. The save is not awaited — it carries its own scenario and step,
// and a failure is still said, in the note of whatever is on screen.
function dropCode() {
  const c = editing;
  if (!c) return;
  editing = null;
  if (c.dirty) saveCode(c);
  c.box.hidden = true;
  c.box.innerHTML = "";
  setEntryOpen(c.key, false, c.ta.value);
  if (el.diff.hidden && el.history.hidden) {
    el.aside.classList.remove("inspector-code");
    el.grip.hidden = true;
  }
}

// setEntryOpen puts the button in step with the editor under it. The text is
// passed on closing: the reading it would otherwise count is the one from before
// the save that closing has just sent.
function setEntryOpen(key, open, text) {
  const btn = el.steps.querySelector(`[data-code="${key}"]`);
  if (!btn) return;
  const src = codeSource(key);
  btn.setAttribute("aria-expanded", String(open));
  btn.querySelector(".scen-code-label").textContent = open ? tr("Close", "Fermer") : entryWords(key, src?.lang);
  // Open, the count is the gutter's job.
  const count = btn.querySelector(".scen-code-lines");
  count.hidden = open;
  const n = lineCount(text ?? src?.text ?? "");
  count.textContent = `${n} ligne${n > 1 ? "s" : ""}`;
}

function entryWords(key, lang) {
  const what = key === "script" ? "script" : LANG_WORDS[lang] || "code";
  return tr(`${current?.editable ? "Edit" : "See"} the ${what}`, `${current?.editable ? "Modifier" : "Voir"} le ${what}`);
}

function wireCode(c) {
  c.ta.addEventListener("input", () => {
    paintCode(c);
    if (!c.editable) return;
    c.dirty = c.ta.value !== c.was;
    setCodeState(c, c.dirty ? "dirty" : "saved", c.dirty ? UNSAVED : tr("Up to date", "À jour"));
  });
  c.state.addEventListener("click", () => {
    if (c.dirty) saveCode(c);
  });
  c.ta.addEventListener("keydown", (e) => {
    if (e.key === "Tab" && c.editable) {
      e.preventDefault();
      const { selectionStart: start, selectionEnd: end, value } = c.ta;
      c.ta.value = value.slice(0, start) + "    " + value.slice(end);
      c.ta.selectionStart = c.ta.selectionEnd = start + 4;
      c.ta.dispatchEvent(new Event("input"));
      return;
    }
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      saveCode(c);
    }
  });
  c.ta.addEventListener("scroll", () => scrollCode(c));
  c.ta.addEventListener("click", () => markActive(c.gutter, c.ta));
  c.ta.addEventListener("keyup", () => markActive(c.gutter, c.ta));
}

// paintCode is the recipe editor's paint: the coloured copy behind a
// transparent text area, with the trailing newline that keeps the two the same
// number of lines. The box grows with the code up to a ceiling, so that a
// three-line purge does not open in a half-screen of empty field.
function paintCode(c) {
  const text = c.ta.value;
  const coloured = isHighlightable(text);
  c.ta.classList.toggle("coloured", coloured);
  c.hl.firstElementChild.innerHTML = coloured ? highlight(text, c.lang) + "\n" : "";
  c.box.style.setProperty("--code-rows", String(Math.min(Math.max(lineCount(text), 4), 26)));
  syncGutter(c.gutter, c.ta);
  scrollCode(c);
}

function scrollCode(c) {
  c.hl.firstElementChild.style.transform = `translate(${-c.ta.scrollLeft}px, ${-c.ta.scrollTop}px)`;
  moveGutter(c.gutter, c.ta);
}

function setCodeState(c, kind, text) {
  c.state.className = "save-state" + (kind ? " " + kind : "");
  c.state.textContent = text;
}

function setCodeNote(c, text, warn) {
  c.note.textContent = text;
  c.note.classList.toggle("warn", !!warn);
}

async function saveCode(c) {
  if (!c.editable || !c.dirty) return;
  // One save in flight: the keystrokes since stay dirty, and the one in flight
  // sends them when it lands.
  if (c.saving) return;
  const sent = c.ta.value;
  const body = { instance: c.instance, project: c.project, id: c.scenario };
  if (c.index) body.code = { index: c.index, text: sent, was: c.was };
  else Object.assign(body, { payload: sent, payloadWas: c.was });

  c.saving = true;
  setCodeState(c, "saving", tr("Saving…", "Enregistrement…"));
  try {
    const res = await apiPut("/api/scenario", body);
    c.was = sent;
    historyOf = null;
    // The reading the rail is drawn from is the one just saved, so that closing
    // the editor and opening it again starts from this text.
    if (current && current.id === c.scenario && ctx.project === c.project) {
      current.view = res.view || current.view;
      current.settings = res.settings || current.settings;
      if (!c.index) current.payload = sent;
    }
    c.dirty = c.ta.value !== sent;
    if (c.dirty) {
      setCodeState(c, "dirty", UNSAVED);
    } else {
      setCodeState(c, "saved", tr(`Saved at ${new Date().toLocaleTimeString(FR ? "fr-FR" : "en-GB")}`, `Enregistré à ${new Date().toLocaleTimeString("fr-FR")}`));
      setCodeNote(c, "Ctrl+S enregistre.", false);
    }
  } catch (err) {
    setCodeState(c, "error", tr("Failed — Ctrl+S to retry", "Échec — Ctrl+S pour réessayer"));
    const text = err.hint ? `${err.message} — ${err.hint}` : err.message;
    // An editor already closed has no note of its own: the scenario's note,
    // which is on screen, says it instead.
    if (editing === c) setCodeNote(c, text, true);
    else {
      el.note.hidden = false;
      el.note.textContent = tr(`Code not saved: ${text}`, `Code non enregistré : ${text}`);
    }
  } finally {
    c.saving = false;
  }
}

const OUTCOME_WORDS = {
  SUCCESS: ["ok", tr("Succeeded", "Réussi")],
  WARNING: ["warn", tr("Warning", "Avertissement")],
  FAILED: ["fail", tr("Failed", "Échec")],
  ABORTED: ["fail", tr("Aborted", "Interrompu")],
};

function renderRuns(runs, note) {
  const head = tr(`<div class="scen-sec-head">Runs</div>`, `<div class="scen-sec-head">Exécutions</div>`);
  if (!runs.length) {
    // An empty list and an unreadable history are not the same thing.
    el.runs.innerHTML = head +
      `<p class="scen-empty">${escapeHTML(note || tr("No known run.", "Aucune exécution connue."))}</p>`;
    return;
  }
  const rows = runs.slice(0, 6).map((r) => {
    const [cls, word] = OUTCOME_WORDS[r.outcome] || ["unknown", r.outcome || tr("unknown outcome", "issue inconnue")];
    const when = r.start ? since(r.start) : tr("unknown date", "date inconnue");
    const how = r.start && r.end ? humanMS(r.end - r.start) : (r.start ? tr("running", "en cours") : "");
    return `<li class="scen-run">
        <span class="scen-run-dot ${cls}" aria-hidden="true"></span>
        <span class="scen-run-when">${escapeHTML(when)}</span>
        <span class="scen-run-how">${escapeHTML(word)}${how ? " · " + how : ""}</span>
      </li>`;
  });
  el.runs.innerHTML = head + `<ul class="scen-runs-list">${rows.join("")}</ul>`;
}

async function runScenario() {
  if (!current) return;
  el.run.disabled = true;
  el.run.textContent = tr("Starting…", "Lancement…");
  try {
    const res = await apiPost("/api/scenario/run", {
      instance: ctx.instance, project: ctx.project, id: current.id,
    });
    el.run.textContent = tr("Started", "Lancé");
    if (res?.note) {
      el.note.hidden = false;
      el.note.textContent = res.note;
    }
  } catch (err) {
    el.run.disabled = false;
    el.run.textContent = tr("Run", "Lancer");
    el.note.hidden = false;
    el.note.textContent = err.message;
  }
}

function since(ms) {
  const d = Date.now() - ms;
  if (d < 0) return tr("upcoming", "à venir");
  const min = Math.round(d / 60000);
  if (min < 1) return tr("just now", "à l'instant");
  if (min < 60) return tr(`${min} min ago`, `il y a ${min} min`);
  const h = Math.round(min / 60);
  if (h < 24) return tr(`${h} h ago`, `il y a ${h} h`);
  return tr(`${Math.round(h / 24)} d ago`, `il y a ${Math.round(h / 24)} j`);
}

function humanMS(ms) {
  if (!ms || ms <= 0) return "";
  if (ms < 60_000) return `${(ms / 1000).toFixed(0)} s`;
  if (ms < 3_600_000) return `${Math.floor(ms / 60_000)} min`;
  return `${Math.floor(ms / 3_600_000)} h ${String(Math.floor((ms % 3_600_000) / 60_000)).padStart(2, "0")}`;
}

// ---- the same scenario, on another instance ----
//
// What the recipe editor does for code and the dataset panel for columns: the
// flow comparison says a scenario differs, this says how — its state, its
// triggers, its steps down to the field, its script. Everything is computed in
// Go; this lays it out.

// The history is always offered; the comparison only when there is another
// instance to compare with.
function renderCompareControl() {
  el.compare.hidden = !current;
  if (!current) return;
  const targets = hooks.instancesToCompare();
  el.modeDiff.hidden = !targets.length;
  const diff = !el.diff.hidden, history = !el.history.hidden;
  el.modeRead.setAttribute("aria-pressed", String(!diff && !history));
  el.modeDiff.setAttribute("aria-pressed", String(diff));
  el.modeHistory.setAttribute("aria-pressed", String(history));
  el.modeDiff.textContent = compare ? compare.instance : tr("Compare", "Comparer");
}

function askForComparison() {
  const targets = hooks.instancesToCompare();
  if (!targets.length) return;
  if (targets.length === 1 || !hooks.openInstanceMenu) {
    compareAgainst(targets[0].name);
    return;
  }
  const box = el.modeDiff.getBoundingClientRect();
  hooks.openInstanceMenu({
    x: box.left,
    y: box.bottom + 6,
    items: [
      { head: tr("Compare this scenario with", "Comparer ce scénario à") },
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
  const id = current.id;
  const mine = token;
  compare = { instance, loading: true };
  folded = new Set();
  showDiff();
  try {
    const answer = await api("/api/diff/scenario", {
      instance: ctx.instance,
      project: ctx.project,
      id,
      against: instance,
    });
    if (mine !== token || !compare || compare.instance !== instance) return;
    compare = { instance, ...answer };
  } catch (err) {
    if (mine !== token || !compare || compare.instance !== instance) return;
    compare = { instance, error: err.hint ? `${err.message} — ${err.hint}` : err.message };
  }
  renderDiff();
  renderCompareControl();
}

// The comparison carries code — a query, a script — so while it is shown the
// inspector takes the width of the panels that carry code, grip included.
function showDiff() {
  dropCode();
  for (const sec of [el.when, el.steps, el.deps, el.runs]) sec.hidden = true;
  el.note.hidden = true;
  el.history.hidden = true;
  el.diff.hidden = false;
  el.aside.classList.add("inspector-code");
  el.grip.hidden = false;
  renderDiff();
  renderCompareControl();
}

function showRead() {
  for (const sec of [el.when, el.steps, el.deps, el.runs]) sec.hidden = false;
  el.diff.hidden = true;
  el.history.hidden = true;
  el.aside.classList.remove("inspector-code");
  el.grip.hidden = true;
  if (current) {
    const note = current.view?.note || (current.editable ? "" : current.reason);
    el.note.hidden = !note;
  }
  renderCompareControl();
}

// showHistoryPane shows the scenario's saves, read from the project's Git
// repository: its settings, steps and triggers in one JSON file, and the
// script of a script-bodied scenario beside it. It carries patches, so the
// inspector takes the code width, as for the comparison.
function showHistoryPane() {
  if (!current) return;
  dropCode();
  for (const sec of [el.when, el.steps, el.deps, el.runs]) sec.hidden = true;
  el.note.hidden = true;
  el.diff.hidden = true;
  el.history.hidden = false;
  el.aside.classList.add("inspector-code");
  el.grip.hidden = false;
  renderCompareControl();
  const key = ctx.instance + "/" + ctx.project + "/" + current.id;
  if (historyOf === key) return;
  historyOf = key;
  showHistory(el.history, { instance: ctx.instance, project: ctx.project, kind: "scenario", name: current.id });
}

// Not the ed-* classes: a part holds field rows that carry those, and a tint
// rule written for a row would reach every row nested under the part.
const KIND_CLASS = { "+": "add", "-": "del", "~": "changed", " ": "same" };

function renderDiff() {
  if (!compare) return;
  const other = escapeHTML(compare.instance);
  if (compare.loading) {
    el.diff.innerHTML = tr(`<p class="scen-empty">Reading ${escapeHTML(current?.id || "")} on ${other}…</p>`, `<p class="scen-empty">Lecture de ${escapeHTML(current?.id || "")} sur ${other}…</p>`);
    return;
  }
  if (compare.error) {
    el.diff.innerHTML = `<p class="scen-diff-summary warn">${escapeHTML(compare.error)}</p>`;
    return;
  }
  const d = compare;
  const out = [
    `<p class="scen-diff-summary${d.identical ? "" : " warn"}">${escapeHTML(d.summary)}</p>`,
    // Which side is which, once: every mark below is read against it.
    tr(`<p class="scen-diff-legend"><span class="scen-lmark add">+</span> ${escapeHTML(d.here)}
       · <span class="scen-lmark del">−</span> ${escapeHTML(d.there)}
       · <span class="scen-lmark changed">~</span> on both, different</p>`, `<p class="scen-diff-legend"><span class="scen-lmark add">+</span> ${escapeHTML(d.here)}
       · <span class="scen-lmark del">−</span> ${escapeHTML(d.there)}
       · <span class="scen-lmark changed">~</span> sur les deux, différent</p>`),
  ];

  const state = [];
  const onOff = (on) => (on ? "actif" : tr("inactive", "inactif"));
  if (d.hereActive !== d.thereActive) {
    state.push(fieldBlock({ kind: "~", path: "active", here: onOff(d.hereActive), there: onOff(d.thereActive) }));
  }
  if (d.hereType !== d.thereType) {
    state.push(fieldBlock({ kind: "~", path: "type", here: d.hereType || "?", there: d.thereType || "?" }));
  }
  if (state.length) {
    out.push(section(tr("State", "État"), "", state.join("")));
  }

  out.push(section(tr("When", "Quand"), d.triggers.length,
    d.triggers.length
      ? `<ol class="scen-dparts">${d.triggers.map((p, i) => partRow(p, triggerWords, `triggers:${i}`)).join("")}</ol>`
      : tr(`<p class="scen-empty">No trigger on either side.</p>`, `<p class="scen-empty">Aucun déclencheur d'un côté comme de l'autre.</p>`)));

  if (d.steps.length || !d.script) {
    out.push(section(tr("Steps", "Étapes"), d.steps.length,
      d.steps.length
        ? `<ol class="scen-dparts">${d.steps.map((p, i) => partRow(p, stepWords, `steps:${i}`)).join("")}</ol>`
        : tr(`<p class="scen-empty">No step on either side.</p>`, `<p class="scen-empty">Aucune étape d'un côté comme de l'autre.</p>`)));
  }

  if (d.script) out.push(section("Script", "", scriptBlock(d.script)));

  if (d.settings.length) {
    out.push(section(tr("Settings", "Réglages"), d.settings.length,
      `<div class="scen-dfields">${d.settings.map(fieldBlock).join("")}</div>`));
  }

  // What "identiques" did not look at, said rather than implied.
  if (d.ignored?.length) {
    out.push(tr(`<p class="scen-empty">Not compared: ${d.ignored.map(escapeHTML).join(", ")} — the history
      each instance keeps of its own copy.</p>`, `<p class="scen-empty">Non comparé : ${d.ignored.map(escapeHTML).join(", ")} — l'historique
      que chaque instance tient de sa propre copie.</p>`));
  }
  // Set aside by a setting rather than by construction: said in those words,
  // since the two sides may well differ there.
  if (d.waived?.length) {
    out.push(tr(`<p class="scen-empty">Left out in the settings: ${d.waived.map(escapeHTML).join(", ")} — the user
      the scenario runs as.</p>`, `<p class="scen-empty">Écarté dans les réglages : ${d.waived.map(escapeHTML).join(", ")} — l'utilisateur
      sous lequel le scénario s'exécute.</p>`));
  }
  el.diff.innerHTML = out.join("");
}

// section lays out one part of the comparison. When it holds two or more
// foldable rows it offers to fold or unfold them all at once: on a scenario of
// twenty steps, folding them one by one is the chore the control is for.
function section(title, count, body) {
  const n = count === "" ? "" : `<span class="scen-count">${count}</span>`;
  const foldable = (body.match(/data-fold="/g) || []).length;
  const all = foldable >= 2
    ? `<button class="btn btn-quiet btn-tiny scen-fold-all" type="button" data-fold-all="1">${foldAllWord(body)}</button>`
    : "";
  return `<div class="scen-sec"><div class="scen-sec-head">${title}${n}${all}</div>${body}</div>`;
}

// Unfold all when every row is folded, fold all otherwise — the word says what
// a click will do.
function foldAllWord(html) {
  return /aria-expanded="true"/.test(html) ? tr("Collapse all", "Tout replier") : tr("Expand all", "Tout déplier");
}

function setFolded(toggle, fold) {
  toggle.setAttribute("aria-expanded", String(!fold));
  const fields = toggle.parentElement.querySelector(".scen-dfields");
  if (fields) fields.hidden = fold;
  if (fold) folded.add(toggle.dataset.fold);
  else folded.delete(toggle.dataset.fold);
}

function syncFoldAll(sec) {
  const all = sec?.querySelector("[data-fold-all]");
  if (!all) return;
  const open = [...sec.querySelectorAll("[data-fold]")].some((b) => b.getAttribute("aria-expanded") === "true");
  all.textContent = open ? tr("Collapse all", "Tout replier") : tr("Expand all", "Tout déplier");
}

function triggerWords(t) {
  return { title: t.summary || t.type, sub: t.active ? "" : tr("inactive", "inactif") };
}

function stepWords(s) {
  const sub = [s.summary && s.summary !== s.name ? s.summary : "", s.enabled ? "" : tr("disabled", "désactivée")]
    .filter(Boolean).join(" · ");
  return { title: s.name || s.summary || s.type, sub, index: s.index };
}

// partRow is one trigger or step of either side. A part both sides carry the
// same way is kept, dimmed: steps are an order, and the changed one is read
// between the two that frame it.
function partRow(p, words, key) {
  const v = words(p.here || p.there);
  let where = "";
  if (p.kind === "+") where = tr(`only on ${escapeHTML(compare.here)}`, `seulement sur ${escapeHTML(compare.here)}`);
  if (p.kind === "-") where = tr(`only on ${escapeHTML(compare.there)}`, `seulement sur ${escapeHTML(compare.there)}`);
  // A step's place on each side, when both have it and it moved.
  let num = "";
  if (v.index !== undefined) {
    const a = p.here?.index;
    const b = p.there?.index;
    num = a && b && a !== b ? `${a}→${b}` : String(a || b);
  }
  const n = (p.fields || []).length;
  const shut = folded.has(key);
  const fields = n
    ? `<div class="scen-dfields"${shut ? " hidden" : ""}>${p.fields.map(fieldBlock).join("")}</div>`
    : "";
  const inner = `
          ${num ? `<span class="scen-dnum">${num}</span>` : ""}
          <span class="scen-action">${softBreak(v.title)}</span>
          ${v.sub ? `<span class="scen-dsub">${escapeHTML(v.sub)}</span>` : ""}
          ${where ? `<span class="scen-dwhere">${where}</span>` : ""}`;
  // Only a row with fields folds, and its head is then the button: the whole
  // line is the target, and the count stays in it so a folded row still says
  // how much it hides.
  const head = n
    ? `<button class="scen-dhead scen-dtoggle" type="button" data-fold="${key}" aria-expanded="${!shut}">
          <svg class="scen-chevron" width="8" height="8" viewBox="0 0 8 8" aria-hidden="true">
            <path d="M2.5 1.5L5.5 4l-3 2.5" fill="none" stroke="currentColor" stroke-width="1.3"
                  stroke-linecap="round" stroke-linejoin="round"/>
          </svg>${inner}
          <span class="scen-dcount">${n} champ${n > 1 ? "s" : ""}</span>
        </button>`
    // The chevron's room is kept on a row that does not fold, or the step
    // numbers step in and out down the list.
    : `<div class="scen-dhead"><span class="scen-chevron" aria-hidden="true"></span>${inner}</div>`;
  return `<li class="scen-dpart ${KIND_CLASS[p.kind] || ""}">
      <span class="scen-dmark">${p.kind === " " ? "" : escapeHTML(p.kind === "-" ? "−" : p.kind)}</span>
      <div class="scen-dbody">
        ${head}
        ${fields}
      </div>
    </li>`;
}

// fieldBlock is one field that differs, under its path. A body of several lines
// — a query, a script — comes back from Go already compared line by line.
function fieldBlock(f) {
  const lang = languageOf(f.path);
  const block = f.lines?.length
    ? numberedBlock(f.lines, lang)
    : codeBlock(valueRows(f.kind, f.here, f.there, lang));
  return `<div class="scen-dfield"><div class="scen-dpath">${softBreak(f.path)}</div>${block}</div>`;
}

function scriptBlock(s) {
  if (s.note) return `<p class="scen-diff-summary warn">${escapeHTML(s.note)}</p>`;
  if (s.identical) return tr(`<p class="scen-empty">The same script on both sides, line for line.</p>`, `<p class="scen-empty">Le même script des deux côtés, ligne pour ligne.</p>`);
  if (s.tooLong) {
    return tr(`<p class="scen-diff-summary warn">The two scripts differ, but are too long to be
      compared line by line.</p>`, `<p class="scen-diff-summary warn">Les deux scripts diffèrent, mais sont trop longs pour être
      comparés ligne à ligne.</p>`);
  }
  return numberedBlock(s.lines || [], "python");
}

// A path ending in the name of a query or a script is coloured as one; anything
// else is a value, and a value painted as Python would claim to be code.
function languageOf(path) {
  const leaf = path.split(".").pop().toLowerCase();
  if (leaf.includes("sql")) return "sql_query";
  if (leaf === "script" || leaf === "code") return "python";
  return "";
}

function code(text, lang) {
  return lang && isHighlightable(text) ? highlight(text, lang) : escapeHTML(text);
}

function codeBlock(rows, style = "") {
  return `<div class="scen-dcode"${style}><div class="ed-rows">${rows}</div></div>`;
}

// numberedBlock is a line-by-line comparison with both sides' line numbers,
// its gutter as wide as the highest of them — the recipe diff's rule.
function numberedBlock(lines, lang) {
  let widest = 1;
  for (const l of lines) widest = Math.max(widest, l.here || 0, l.there || 0);
  const style = ` style="--gut-w: ${String(widest).length}ch"`;
  return codeBlock(lines.map((l) => lineRow(l, lang)).join(""), style);
}

function valueRows(kind, here, there, lang) {
  const rows = [];
  if (kind !== "-") rows.push(`<div class="ed-line ed-add"><span class="ed-side"><span class="ed-mark">+</span></span><code>${code(here ?? "", lang)}</code></div>`);
  if (kind !== "+") rows.push(`<div class="ed-line ed-del"><span class="ed-side"><span class="ed-mark">−</span></span><code>${code(there ?? "", lang)}</code></div>`);
  return rows.join("");
}

function lineRow(l, lang) {
  const side = (mark) =>
    `<span class="ed-side"><span class="ed-num ed-num-here">${l.here || ""}</span>` +
    `<span class="ed-num ed-num-there">${l.there || ""}</span><span class="ed-mark">${mark}</span></span>`;
  if (l.kind === "@") return `<div class="ed-line ed-fold">${side("")}<span>${escapeHTML(l.text)}</span></div>`;
  const kind = l.kind === "+" ? "ed-add" : l.kind === "-" ? "ed-del" : "ed-keep";
  const mark = l.kind === "-" ? "−" : l.kind.trim();
  return `<div class="ed-line ${kind}">${side(mark)}<code>${code(l.text, lang)}</code></div>`;
}
