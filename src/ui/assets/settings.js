// The settings panel: DSS instances and their API keys, GitLab, and a plain
// statement of where all of that is stored — in tabs down the left, one pane
// at a time. Every field stays in the DOM whichever tab is showing, so the dirty
// flags and the save read the whole form, not just the pane in view.
//
// Two rules shape the whole file. The server never sends a secret back, so a key
// input always starts empty and is only submitted once the user types in it —
// which is why every field carries a dirty flag rather than being read
// unconditionally. And the effective source of each secret is spelled out under
// the field, because a key overridden by an environment variable looks exactly
// like a key that saved correctly until you try to use it.

import { tr } from "./i18n.js";
import { api, apiPost, escapeHTML, setNameCase, softBreak } from "./api.js";
import { morphPop } from "./motion.js";

const $ = (id) => document.getElementById(id);

const el = {
  sheet: $("settings"),
  openBtn: $("settings-btn"),
  closeBtn: $("sheet-close"),
  cancelBtn: $("sheet-cancel"),
  saveBtn: $("sheet-save"),
  status: $("sheet-status"),
  list: $("instance-list"),
  addBtn: $("instance-add"),
  defaultSelect: $("set-default"),
  gitlabURL: $("set-gitlab-url"),
  gitlabGroup: $("set-gitlab-group"),
  gitlabToken: $("set-gitlab-token"),
  gitlabTokenState: $("gitlab-token-state"),
  ignoreRunAs: $("set-ignore-runas"),
  theme: $("set-theme"),
  sqlKeywords: $("set-sql-keywords"),
  sqlNames: $("set-sql-names"),
  sqlFormat: $("set-sql-format"),
  sqlLint: $("set-sql-lint"),
  lintAll: $("set-lint-all"),
  lintNone: $("set-lint-none"),
  sfAccount: $("set-sf-account"),
  sfWarehouse: $("set-sf-warehouse"),
  sfRole: $("set-sf-role"),
  sfDatabase: $("set-sf-database"),
  sfSchema: $("set-sf-schema"),
  sfConnections: $("set-sf-connections"),
  sfToken: $("set-sf-token"),
  sfTest: $("set-sf-test"),
  sfTokenState: $("sf-token-state"),
  storage: $("storage-info"),
};

let current = null;   // last snapshot from the server
let tab = "instances";   // survives closing, so the sheet reopens where it was left

const tabs = () => [...el.sheet.querySelectorAll(".sheet-tab")];
let onSaved = () => {};

export function initSettings(hooks = {}) {
  onSaved = hooks.onSaved || (() => {});

  el.openBtn.addEventListener("click", () => open());
  el.closeBtn.addEventListener("click", () => requestClose());
  el.cancelBtn.addEventListener("click", () => requestClose());
  el.saveBtn.addEventListener("click", () => save());
  el.addBtn.addEventListener("click", addInstance);

  // Roving tabindex: the tab list is one stop in the focus order, and the
  // arrows move inside it.
  el.sheet.querySelector(".sheet-nav").addEventListener("click", (e) => {
    const t = e.target.closest(".sheet-tab");
    if (t) showTab(t.dataset.tab);
  });
  el.sheet.querySelector(".sheet-nav").addEventListener("keydown", (e) => {
    const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[e.key];
    const all = tabs();
    const to = e.key === "Home" ? 0 : e.key === "End" ? all.length - 1
      : step ? (all.findIndex((t) => t.dataset.tab === tab) + step + all.length) % all.length : -1;
    if (to < 0) return;
    e.preventDefault();
    showTab(all[to].dataset.tab, true);
  });
  showTab(tab);

  // Clicking the scrim closes, but only the scrim: a stray click inside a form
  // this long should never discard it.
  el.sheet.addEventListener("click", (e) => {
    if (e.target === el.sheet) requestClose();
  });

  // Escape is handled here rather than globally, because the global handler steps
  // aside while the sheet is up so that typing in these fields stays typing.
  el.sheet.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      requestClose();
    } else if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
      e.preventDefault();
      save();
    }
  });

  // Delegated so the handlers survive every re-render of the instance list.
  el.list.addEventListener("input", (e) => {
    const field = e.target;
    field.dataset.dirty = "1";
    if (field.classList.contains("f-role")) syncRole(field);
    if (field.classList.contains("f-name")) refreshDefaultOptions();
    markDirty();
  });
  el.list.addEventListener("change", (e) => {
    e.target.dataset.dirty = "1";
    if (e.target.classList.contains("f-role")) syncRole(e.target);
    markDirty();
  });
  el.list.addEventListener("click", (e) => {
    const remove = e.target.closest(".f-remove");
    if (remove) { removeInstance(remove.closest(".instance-card")); return; }
    const test = e.target.closest(".f-test");
    if (test) testInstance(test.closest(".instance-card"));
  });

  el.sfTest.addEventListener("click", testSnowflake);
  for (const field of [el.gitlabURL, el.gitlabGroup, el.gitlabToken,
    el.sfAccount, el.sfWarehouse, el.sfRole, el.sfDatabase, el.sfSchema, el.sfConnections, el.sfToken]) {
    field.addEventListener("input", () => { field.dataset.dirty = "1"; markDirty(); });
  }
  el.defaultSelect.addEventListener("change", markDirty);
  el.ignoreRunAs.addEventListener("change", () => { el.ignoreRunAs.dataset.dirty = "1"; markDirty(); });
  el.theme.addEventListener("change", () => { el.theme.dataset.dirty = "1"; markDirty(); });
  el.sqlKeywords.addEventListener("change", () => { el.sqlKeywords.dataset.dirty = "1"; markDirty(); });
  el.sqlNames.addEventListener("change", () => { el.sqlNames.dataset.dirty = "1"; markDirty(); });
  // The rows are drawn again at every render, so the one listener is on the
  // list; a changed box says so on the list, which is what dirty() reads.
  for (const list of [el.sqlFormat, el.sqlLint]) {
    list.addEventListener("change", () => { list.dataset.dirty = "1"; markDirty(); });
  }
  for (const [btn, on] of [[el.lintAll, true], [el.lintNone, false]]) {
    btn.addEventListener("click", () => {
      for (const box of el.sqlLint.querySelectorAll("input")) box.checked = on;
      el.sqlLint.dataset.dirty = "1";
      markDirty();
    });
  }

  return { open, close, isOpen: () => !el.sheet.hidden };
}

export function isSettingsOpen() {
  return !el.sheet.hidden;
}

// ---- tabs ----

function showTab(name, focus = false) {
  tab = name;
  for (const t of tabs()) {
    const on = t.dataset.tab === name;
    t.setAttribute("aria-selected", on ? "true" : "false");
    t.tabIndex = on ? 0 : -1;
    if (on && focus) t.focus();
  }
  for (const pane of el.sheet.querySelectorAll(".sheet-pane")) pane.hidden = pane.dataset.pane !== name;
  el.sheet.querySelector(".sheet-body").scrollTop = 0;
}

// ---- open / close ----

export async function open() {
  // Out of the button that asks for it, and back into it on close.
  const shown = morphPop(el.openBtn, card(), true, () => { el.sheet.hidden = false; });
  setStatus(tr("Loading…", "Chargement…"));
  try {
    current = await api("/api/settings");
    render(current);
    setStatus("");
  } catch (err) {
    setStatus(err.message, "error");
  }
  await shown;
  if (tab === "instances") el.list.querySelector(".f-name")?.focus();
}

function close() {
  morphPop(el.openBtn, card(), false, () => { el.sheet.hidden = true; });
}

const card = () => el.sheet.querySelector(".sheet-card");

// requestClose exists so an accidental Escape does not throw away a key the user
// has just typed and cannot retrieve from anywhere.
function requestClose() {
  if (dirty() && !confirm(tr("Unsaved changes will be lost. Close anyway?", "Des modifications non enregistrées seront perdues. Fermer quand même ?"))) return;
  close();
}

function dirty() {
  if (el.sheet.querySelector('[data-dirty="1"]')) return true;
  if (el.list.querySelector(".instance-card[data-new]")) return true;
  if (el.list.dataset.removed === "1") return true;
  return el.defaultSelect.value !== (current?.defaultInstance || "");
}

function markDirty() {
  if (el.status.classList.contains("ok")) setStatus("");
}

function setStatus(text, kind = "") {
  el.status.textContent = text;
  el.status.className = "sheet-status" + (kind ? " " + kind : "");
}

// ---- render ----

function render(data) {
  el.list.innerHTML = data.instances.map(instanceCard).join("");
  el.list.dataset.removed = "0";
  // Select values are assigned rather than serialised into the markup: it keeps
  // the template free of conditional attributes, which is where these things
  // usually go wrong.
  data.instances.forEach((inst, i) => {
    const card = el.list.querySelector(`.instance-card[data-i="${i}"]`);
    card.querySelector(".f-role").value = inst.role || "design";
  });

  refreshDefaultOptions(data.defaultInstance);

  el.gitlabURL.value = data.gitlab.url || "";
  el.gitlabGroup.value = data.gitlab.group || "";
  el.gitlabToken.value = "";
  el.gitlabToken.placeholder = data.gitlab.token.configured ? "••••••••••••••••" : "glpat-…";
  el.gitlabToken.disabled = data.gitlab.token.fromEnv;
  applySecretState(el.gitlabTokenState, data.gitlab.token, TOKEN_WORDS);

  el.ignoreRunAs.checked = !!data.ignoreRunAs;
  el.theme.value = data.theme || "";
  el.sqlKeywords.value = data.sqlKeywords || "";
  el.sqlNames.value = data.sqlNames || "";
  el.sqlFormat.innerHTML = (data.sqlFormat || []).map(ruleRow).join("");
  el.sqlLint.innerHTML = (data.sqlLint || []).map(ruleRow).join("");

  const sf = data.snowflake || { connections: [], token: { envVar: "LEGATO_SNOWFLAKE_TOKEN" } };
  el.sfAccount.value = sf.account || "";
  el.sfWarehouse.value = sf.warehouse || "";
  el.sfRole.value = sf.role || "";
  el.sfDatabase.value = sf.database || "";
  el.sfSchema.value = sf.schema || "";
  el.sfConnections.value = (sf.connections || []).join(", ");
  el.sfToken.value = "";
  el.sfToken.placeholder = sf.token.configured ? "••••••••••••••••" : "";
  el.sfToken.disabled = !!sf.token.fromEnv;
  applySecretState(el.sfTokenState, sf.token, TOKEN_WORDS);

  renderStorage(data.storage);

  for (const field of el.sheet.querySelectorAll("[data-dirty]")) delete field.dataset.dirty;
}

// ruleRow is one switch of the SQL editor. What the rules are, and what each is
// worth, comes from Go (dss/sqlrules.go): this only draws them.
function ruleRow(r) {
  const badge = !r.level ? "" : r.level === "warn"
    ? tr(`<span class="badge" style="--badge-color: var(--warn)">likely error</span>`, `<span class="badge" style="--badge-color: var(--warn)">erreur probable</span>`)
    : tr(`<span class="badge badge-quiet">to weigh</span>`, `<span class="badge badge-quiet">à peser</span>`);
  const where = r.recipe ? tr(" Recipes only, not in the console.", " Recettes seulement, pas dans la console.") : "";
  return `<label class="rule">
  <input type="checkbox" data-id="${escapeHTML(r.id)}"${r.on ? " checked" : ""}>
  <span class="rule-text">
    <span class="rule-title">${escapeHTML(r.title)}${badge}</span>
    <span class="rule-detail">${escapeHTML(r.detail)}${where}</span>
  </span>
</label>`;
}

// switchedOff is the ids left unchecked in a list, which is what the config
// keeps: a rule added later is on until someone says otherwise.
const switchedOff = (list) =>
  [...list.querySelectorAll("input:not(:checked)")].map((box) => box.dataset.id);

function instanceCard(inst, i) {
  return `<div class="instance-card" data-i="${i}" data-role="${escapeHTML(inst.role || "")}">
  <div class="instance-head">
    <input class="input f-name" type="text" value="${escapeHTML(inst.name || "")}"
           placeholder="dev" aria-label="${tr("Instance name", "Nom de l'instance")}" autocomplete="off" spellcheck="false">
    <input class="input f-url" type="url" value="${escapeHTML(inst.url || "")}"
           placeholder="https://dss-dev.example.com" aria-label="URL" autocomplete="off" spellcheck="false">
    <span class="select-wrap">
      <select class="select f-role" aria-label="${tr("Role", "Rôle")}">
        <option value="design">design</option>
        <option value="automation">automation</option>
      </select>
    </span>
    <button class="btn-icon f-remove" type="button" aria-label="${tr("Remove this instance", "Retirer cette instance")}">×</button>
  </div>

  <div class="instance-key field">
    <span class="field-label">${tr("API key", "Clé d'API")}</span>
    <div class="instance-key-row">
      <input class="input f-key" type="password" autocomplete="new-password" spellcheck="false"
             placeholder="${inst.key.configured ? "••••••••••••••••" : "dkuapi-…"}"
             aria-label="${tr("API key", "Clé d'API")}"${inst.key.fromEnv ? " disabled" : ""}>
      <button class="btn f-test" type="button">${tr("Test", "Tester")}</button>
    </div>
    <span class="field-state${stateClass(inst.key)}">${secretStateHTML(inst.key, KEY_WORDS)}</span>
  </div>

  <div class="instance-vars field">
    <span class="field-label">${tr("Declared instance variables", "Variables d'instance déclarées")}</span>
    <textarea class="input f-vars" rows="2" spellcheck="false" autocomplete="off"
              placeholder="snowflake_env = DEV" aria-label="${tr("Declared instance variables", "Variables d'instance déclarées")}">${escapeHTML(inst.variables || "")}</textarea>
    <span class="field-state">${tr("One per line, <code>name = value</code>. For what the key cannot read (reserved to administrators). Never written to DSS.", "Une par ligne, <code>nom = valeur</code>. Pour ce que la clé ne peut pas lire (réservé aux administrateurs). Jamais écrit dans DSS.")}</span>
  </div>

  <label class="check">
    <input type="checkbox" class="f-insecure"${inst.insecureSkipVerify ? " checked" : ""}>
    ${tr("Skip TLS certificate verification", "Ignorer la vérification du certificat TLS")}
  </label>
</div>`;
}

// The two secrets this panel handles do not share a gender in French — une clé,
// un jeton — and every one of the sentences below agrees with its subject. Passing
// the noun alone was not enough: it produced "Aucune jeton" and "Configurée" under
// the GitLab field. Each secret carries its own agreement forms instead, and
// its noun in English.
const KEY_WORDS = { en: "key", noun: "clé", none: "Aucune", given: "Fournie", set: "Configurée", it: "la" };
const TOKEN_WORDS = { en: "token", noun: "jeton", none: "Aucun", given: "Fourni", set: "Configuré", it: "le" };

// secretStateHTML explains where the effective value comes from, and what the
// next save will do about it.
function secretStateHTML(state, w) {
  const env = `<code>${escapeHTML(state.envVar)}</code>`;
  if (state.fromEnv) {
    return tr(`Given by ${env}: this field has no effect while the variable is set.`, `${w.given} par ${env} : ce champ reste sans effet tant que la variable est définie.`);
  }
  if (state.configured && state.inFile) {
    return tr("In plain text in <code>config.json</code> — the next save will move it into the keychain.", `En clair dans <code>config.json</code> — le prochain enregistrement ${w.it} déplacera dans le trousseau.`);
  }
  if (state.configured) {
    return `${tr("Configured", w.set)} (${escapeHTML(state.source || "")}).`;
  }
  return tr(`No ${w.en}. Enter it here, or export ${env} to keep it off the disk.`, `${w.none} ${w.noun}. Saisissez-${w.it} ici, ou exportez ${env} pour ${w.it} garder hors du disque.`);
}

// stateClass tints the line: amber when something needs attention (an override,
// or a key still sitting in the shareable config file), green when it is settled,
// neutral when there is simply nothing configured yet.
function stateClass(state) {
  if (state.fromEnv || (state.configured && state.inFile)) return " warn";
  return state.configured ? " ok" : "";
}

function applySecretState(node, state, w) {
  node.innerHTML = secretStateHTML(state, w);
  node.className = "field-state" + stateClass(state);
}

function renderStorage(storage) {
  const pill = storage.encrypted
    ? tr(`<span class="state-tag ok">encrypted · ${escapeHTML(storage.scheme)}</span>`, `<span class="state-tag ok">chiffré · ${escapeHTML(storage.scheme)}</span>`)
    : tr(`<span class="state-tag warn">not encrypted · ${escapeHTML(storage.scheme)}</span>`, `<span class="state-tag warn">non chiffré · ${escapeHTML(storage.scheme)}</span>`);
  el.storage.innerHTML = `
    <div class="storage-row"><dt>Configuration</dt><dd>${softBreak(storage.configPath)}</dd></div>
    <div class="storage-row"><dt>Secrets</dt><dd>${softBreak(storage.secretsPath)}</dd></div>
    <div class="storage-row"><dt>Protection</dt><dd>${pill}</dd></div>
    <div class="storage-note${storage.encrypted ? "" : " warn"}">${escapeHTML(storage.detail)}</div>`;
}

// refreshDefaultOptions rebuilds the default-instance picker from the names
// currently typed in the form, so it cannot offer an instance that no longer
// exists by the time the form is saved.
function refreshDefaultOptions(preferred) {
  const previous = preferred !== undefined ? preferred : el.defaultSelect.value;
  const names = readCards().map((c) => c.name).filter(Boolean);

  el.defaultSelect.innerHTML =
    tr(`<option value="">(first design instance)</option>`, `<option value="">(première instance design)</option>`) +
    names.map((n) => `<option value="${escapeHTML(n)}">${escapeHTML(n)}</option>`).join("");
  el.defaultSelect.value = names.includes(previous) ? previous : "";
}

// syncRole mirrors the role onto the card so the CSS accent stays truthful while
// the user is still editing.
function syncRole(select) {
  select.closest(".instance-card").dataset.role = select.value;
}

// ---- editing ----

function addInstance() {
  const card = document.createElement("div");
  card.innerHTML = instanceCard(
    { name: "", url: "", role: "design", insecureSkipVerify: false,
      key: { configured: false, envVar: "LEGATO_<NOM>_API_KEY" } },
    el.list.children.length
  );
  const node = card.firstElementChild;
  node.dataset.new = "1";
  el.list.append(node);
  node.querySelector(".f-role").value = "design";
  node.querySelector(".f-name").focus();
  refreshDefaultOptions();
  markDirty();
}

function removeInstance(card) {
  const name = card.querySelector(".f-name").value.trim() || tr("this instance", "cette instance");
  if (!confirm(tr(`Remove ${name}? Its API key will be deleted from the keychain on save.`, `Retirer ${name} ? Sa clé d'API sera supprimée du trousseau à l'enregistrement.`))) return;
  card.remove();
  el.list.dataset.removed = "1";
  refreshDefaultOptions();
  markDirty();
}

// readCards turns the DOM back into plain objects. A key is included only when
// its field was actually touched: null means "leave it alone", and an empty
// string means "delete it".
function readCards() {
  return [...el.list.querySelectorAll(".instance-card")].map((card) => {
    const keyField = card.querySelector(".f-key");
    return {
      card,
      name: card.querySelector(".f-name").value.trim(),
      url: card.querySelector(".f-url").value.trim(),
      role: card.querySelector(".f-role").value,
      insecureSkipVerify: card.querySelector(".f-insecure").checked,
      apiKey: keyField.dataset.dirty === "1" ? keyField.value : null,
      variables: card.querySelector(".f-vars").value,
    };
  });
}

// ---- save ----

async function save() {
  const cards = readCards();
  if (!cards.length) {
    setStatus(tr("At least one instance is needed.", "Au moins une instance est nécessaire."), "error");
    return;
  }

  const body = {
    instances: cards.map(({ name, url, role, insecureSkipVerify, apiKey, variables }) =>
      ({ name, url, role, insecureSkipVerify, apiKey, variables })),
    gitlab: {
      url: el.gitlabURL.value.trim(),
      group: el.gitlabGroup.value.trim(),
      token: el.gitlabToken.dataset.dirty === "1" ? el.gitlabToken.value : null,
    },
    defaultInstance: el.defaultSelect.value,
    mirrorRoot: current?.mirrorRoot || "",
    ignoreRunAs: el.ignoreRunAs.checked,
    theme: el.theme.value,
    sqlKeywords: el.sqlKeywords.value,
    sqlNames: el.sqlNames.value,
    sqlFormatOff: switchedOff(el.sqlFormat),
    sqlLintOff: switchedOff(el.sqlLint),
    snowflake: snowflakeForm(),
  };

  el.saveBtn.disabled = true;
  setStatus(tr("Saving…", "Enregistrement…"));
  try {
    current = await apiPost("/api/settings", body);
    render(current);
    setStatus(tr("Saved.", "Enregistré."), "ok");
    // The marks in an editor that is still open were read with the old rules.
    document.dispatchEvent(new Event("legato:sql-prefs"));
    setNameCase(current.sqlNames);
    onSaved(current);
  } catch (err) {
    setStatus(err.hint ? `${err.message} — ${err.hint}` : err.message, "error");
  } finally {
    el.saveBtn.disabled = false;
  }
}

function snowflakeForm() {
  return {
    account: el.sfAccount.value.trim(),
    warehouse: el.sfWarehouse.value.trim(),
    role: el.sfRole.value.trim(),
    database: el.sfDatabase.value.trim(),
    schema: el.sfSchema.value.trim(),
    connections: el.sfConnections.value.split(",").map((c) => c.trim()).filter(Boolean),
    token: el.sfToken.dataset.dirty === "1" ? el.sfToken.value : null,
  };
}

// The form's values are tested, as for an instance: who Snowflake says the
// token is, with which role and warehouse.
async function testSnowflake() {
  el.sfTest.disabled = true;
  el.sfTokenState.className = "field-state";
  el.sfTokenState.textContent = tr("Connecting…", "Connexion en cours…");
  try {
    const res = await apiPost("/api/settings/snowflake-test", snowflakeForm());
    el.sfTokenState.className = "field-state ok";
    el.sfTokenState.textContent = tr(`Connected: ${res.user}, role ${res.role || "—"}, warehouse ${res.warehouse || "none"}.`, `Connecté : ${res.user}, rôle ${res.role || "—"}, entrepôt ${res.warehouse || "aucun"}.`);
  } catch (err) {
    el.sfTokenState.className = "field-state warn";
    el.sfTokenState.textContent = err.message;
  } finally {
    el.sfTest.disabled = false;
  }
}

// ---- connection test ----

async function testInstance(card) {
  const btn = card.querySelector(".f-test");
  const state = card.querySelector(".field-state");
  const keyField = card.querySelector(".f-key");

  btn.disabled = true;
  const label = btn.textContent;
  btn.textContent = "…";
  state.className = "field-state";
  state.textContent = tr("Connecting…", "Connexion en cours…");

  try {
    // The form's current values are tested, not the saved ones: making the user
    // persist a URL before they can check it gets the order backwards.
    const res = await apiPost("/api/settings/test", {
      name: card.querySelector(".f-name").value.trim(),
      url: card.querySelector(".f-url").value.trim(),
      role: card.querySelector(".f-role").value,
      insecureSkipVerify: card.querySelector(".f-insecure").checked,
      apiKey: keyField.dataset.dirty === "1" ? keyField.value : null,
    });

    const timing = res.latencyMs ? ` (${res.latencyMs} ms)` : "";
    state.className = "field-state" + (res.ok ? " ok" : " warn");
    state.textContent = res.message + timing + (res.hint ? " " + res.hint : "");
  } catch (err) {
    state.className = "field-state warn";
    state.textContent = err.message;
  } finally {
    btn.disabled = false;
    btn.textContent = label;
  }
}
