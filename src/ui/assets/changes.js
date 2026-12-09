// What changed in the project lately, and who changed it.
//
// Opening a shared project, the first question is what moved since last time.
// DSS answers it in a timeline, one action per line, to be scrolled back by
// hand. The server reads it and tells it three ways: by object, which paints
// the cards — born in green, changed in amber; by session, one person's run of
// work, which is the timeline listed here under its days; and by hour or day,
// the bars above it that give the shape of the period at a glance.
//
// It shares the flow's comparison channel: the two are the same kind of
// statement about a card, and only one of them can own the picture at a time.

import { tr } from "./i18n.js";
import { api, escapeHTML } from "./api.js";
import { closeOnOutside } from "./dismiss.js";
import { morphPop, openOnAnswer } from "./motion.js";

const $ = (id) => document.getElementById(id);

const el = {
  btn: $("changes-btn"),
  panel: $("changes-panel"),
  title: $("changes-title"),
  days: $("changes-days"),
  strip: $("changes-strip"),
  people: $("changes-people"),
  note: $("changes-note"),
  list: $("changes-list"),
  clear: $("changes-clear"),
};

const KIND_WORDS = { created: tr("created", "créé"), changed: tr("changed", "modifié"), deleted: tr("deleted", "supprimé") };
const TYPE_WORDS = {
  DATASET: "dataset", RECIPE: "script", SCENARIO: tr("scenario", "scénario"), PROJECT: tr("project", "projet"),
  MANAGED_FOLDER: "dossier", SAVED_MODEL: tr("model", "modèle"), JUPYTER_NOTEBOOK: "notebook",
};

let ctx = { instance: null, project: null };
let onPainted = () => {};
let onPick = () => {};
let onHistory = () => {};
let current = null;
// Which read is the live one: a period changed twice in a row, or a view
// cleared while its read was out, must not be repainted by the older answer.
let seq = 0;
let days = 7;
// The logins left out. Kept across periods, dropped with the project: a login
// means nothing on another instance.
let hide = new Set();
// The sessions opened past their first objects, by index; a new read forgets
// them, its indices are not the same sessions.
let expanded = new Set();

// An afternoon on a big project can touch fifty objects: past this many, a
// session shows its first ones and says how many more.
const SESSION_ROWS = 5;

export function initChanges(options = {}) {
  onPainted = options.onPainted || onPainted;
  onPick = options.onPick || onPick;
  onHistory = options.onHistory || onHistory;
}

export function setChangesContext({ instance, project }) {
  if (instance !== ctx.instance || project !== ctx.project) hide = new Set();
  ctx.instance = instance;
  ctx.project = project;
}

export function isChangesOn() {
  return !!current;
}

// changeStates is what the flow paints: ref → created | changed, for the
// objects that have a card.
export function changeStates() {
  if (!current) return null;
  const out = new Map();
  for (const o of current.objects || []) {
    if (o.ref && o.kind !== "deleted") out.set(o.ref, o.kind);
  }
  return out;
}

export function clearChanges() {
  seq++;
  const was = !!current;
  current = null;
  el.btn.setAttribute("aria-pressed", "false");
  closeChangesPanel();
  if (was) onPainted();
}

export function isChangesPanelOpen() {
  return !el.panel.hidden;
}

export function openChangesPanel() {
  morphPop(el.btn, el.panel, true, () => {
    el.panel.hidden = false;
    el.btn.setAttribute("aria-expanded", "true");
  });
}

export function closeChangesPanel() {
  morphPop(el.btn, el.panel, false, () => {
    el.panel.hidden = true;
    el.btn.setAttribute("aria-expanded", "false");
  });
}

// loadChanges reads the history and opens the list on it. A new period keeps
// the old picture on the flow until its answer is in, so the cards do not
// flash back to their ordinary colours between two reads.
export async function loadChanges() {
  if (!ctx.project) return;
  // A second press while the first read is out would start it again; the
  // answer is already on its way.
  if (el.btn.getAttribute("aria-busy") === "true") return;
  const project = ctx.project;
  const mine = ++seq;
  const reading = api("/api/changes", {
    instance: ctx.instance, project, days, hide: [...hide].join(","),
  });
  await openOnAnswer({
    mine: () => mine === seq && ctx.project === project,
    reading, label: tr("Changes", "Changements"), btn: el.btn, panel: el.panel,
    waiting: () => {
      el.title.textContent = tr(`Changes · ${period()}`, `Changements · ${period()}`);
      el.note.hidden = true;
      el.list.innerHTML = tr(`<li class="diff-empty">Reading the history…</li>`, `<li class="diff-empty">Lecture de l'historique…</li>`);
    },
    open: openChangesPanel,
    fill: (res) => {
      current = res;
      el.btn.setAttribute("aria-pressed", "true");
      render();
    },
    fail: (err) => {
      current = null;
      el.btn.setAttribute("aria-pressed", "false");
      el.list.innerHTML = `<li class="diff-empty">Historique illisible : ${escapeHTML(err.message)}</li>`;
    },
  });
  onPainted();
}

// pressDays lights the period asked for, at once on a press: the list under it
// keeps the previous answer, dimmed, until the read is in.
function pressDays() {
  for (const b of el.days.querySelectorAll(".seg-btn")) {
    b.setAttribute("aria-pressed", String(Number(b.dataset.days) === days));
  }
}

function period() {
  return days === 1 ? "24 h" : tr(`${days} days`, `${days} jours`);
}

function render() {
  expanded = new Set();
  const sessions = current.sessions || [];
  const actions = sessions.reduce((n, x) => n + x.count, 0);
  el.title.textContent = actions
    ? tr(`Changes · ${period()} · ${actions} action${actions > 1 ? "s" : ""}`, `Changements · ${period()} · ${actions} action${actions > 1 ? "s" : ""}`)
    : tr(`Changes · ${period()}`, `Changements · ${period()}`);
  const objs = current.objects || [];
  el.title.title = tr(`${objs.length} object${objs.length > 1 ? "s" : ""}, of which ${objs.filter((o) => o.ref).length} on the flow · ${current.read} actions read`, `${objs.length} objet${objs.length > 1 ? "s" : ""}, dont ${objs.filter((o) => o.ref).length} sur le flow · ${current.read} actions lues`);

  pressDays();
  renderStrip();
  renderPeople();

  const notes = [];
  if (current.note) notes.push(current.note);
  if (current.meUnread) notes.push(tr(`Impossible to know which ones are yours: ${current.meUnread}.`, `Impossible de savoir lesquels sont les vôtres : ${current.meUnread}.`));
  if (current.skipped) {
    notes.push(tr(`${current.skipped} action${current.skipped > 1 ? "s" : ""} without a named object, not counted.`, `${current.skipped} action${current.skipped > 1 ? "s" : ""} sans objet nommé, non comptée${current.skipped > 1 ? "s" : ""}.`));
  }
  el.note.hidden = !notes.length;
  el.note.textContent = notes.join(" ");
  el.note.classList.toggle("warn", !!current.partial);

  if (!sessions.length) {
    el.list.innerHTML = tr(`<li class="diff-empty">${hide.size && (current.contributors || []).length
      ? `Nothing from the people kept in ${period()}.`
      : `Nothing changed in ${period()}.`}</li>`, `<li class="diff-empty">${hide.size && (current.contributors || []).length
      ? `Rien de la part des personnes retenues en ${period()}.`
      : `Rien n'a changé en ${period()}.`}</li>`);
    return;
  }
  let day = null;
  const html = [];
  sessions.forEach((x, i) => {
    if (x.day !== day) {
      day = x.day;
      html.push(`<li class="tl-day">${escapeHTML(day)}</li>`);
    }
    html.push(session(x, i));
  });
  el.list.innerHTML = html.join("");
}

// renderStrip draws the period's activity as bars. A slice the history read
// does not reach is hatched rather than left empty: it was not quiet, it was
// not read.
function renderStrip() {
  const bs = current.buckets || [];
  el.strip.hidden = !bs.length;
  if (!bs.length) return;
  const max = Math.max(1, ...bs.map((b) => b.count));
  const bars = bs.map((b, i) => {
    const what = b.unread
      ? tr("not read: the history stops before", "non lu : l'historique s'arrête avant")
      : `${b.count} action${b.count > 1 ? "s" : ""}`;
    const cls = b.unread ? " unread" : b.count ? "" : " empty";
    // A bar is never shorter than a fifth of the strip: one action beside a
    // busy day must still be a bar, not a line taken for an empty one.
    const h = b.count ? Math.max(20, Math.round((b.count / max) * 100)) : 0;
    return `<button class="tl-bar${cls}" type="button" data-i="${i}" style="--h: ${h}%"
      title="${escapeHTML(`${b.label} · ${what}`)}"${b.count ? "" : " disabled"}></button>`;
  }).join("");
  el.strip.innerHTML = `<div class="tl-bars">${bars}</div>
    <div class="tl-axis"><span>${escapeHTML(stripLabel(bs[0]))}</span><span>${tr("now", "maintenant")}</span></div>`;
}

function stripLabel(b) {
  return days === 1
    ? new Date(b.start).toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit" })
    : b.label;
}

function renderPeople() {
  const people = current.contributors || [];
  el.people.hidden = !people.length;
  el.people.innerHTML = people.map((p) => {
    const mine = p.login === current.me;
    const name = mine ? tr("You", "Vous") : who(p.login);
    return `<button class="tl-person${mine ? " mine" : ""}" type="button" data-login="${escapeHTML(p.login)}"
        aria-pressed="${!hide.has(p.login)}" title="${escapeHTML(`${who(p.login)} (${p.login}) · ${p.count} action${p.count > 1 ? "s" : ""} — ${tr(`click to ${hide.has(p.login) ? "show" : "hide"}`, `cliquer pour ${hide.has(p.login) ? "réafficher" : "masquer"}`)}`)}">
        ${avatar(p.login)}<span class="tl-person-name">${escapeHTML(name)}</span><span class="tl-person-count">${p.count}</span>
      </button>`;
  }).join("");
}

function session(x, i) {
  const mine = x.user === current.me;
  const name = mine ? tr(`${who(x.user)} (you)`, `${who(x.user)} (vous)`) : who(x.user);
  return `<li class="tl-session${mine ? " mine" : ""}" data-i="${i}">
      <div class="tl-head">
        ${avatar(x.user)}
        <span class="tl-who">${escapeHTML(name)}</span>
        <span class="tl-when">${escapeHTML(span(x.start, x.end))}</span>
      </div>
      <ul class="tl-objs">${rows(x.objects || [], i)}</ul>
    </li>`;
}

function rows(objs, i) {
  if (objs.length <= SESSION_ROWS + 1 || expanded.has(i)) return objs.map(object).join("");
  const more = objs.length - SESSION_ROWS;
  return objs.slice(0, SESSION_ROWS).map(object).join("") +
    `<li class="tl-more"><button class="btn btn-quiet btn-tiny" type="button" data-act="more">
      + ${more} autre${more > 1 ? "s" : ""}</button></li>`;
}

function object(o) {
  const clickable = o.ref || (o.type === "SCENARIO" && o.kind !== "deleted");
  const type = TYPE_WORDS[o.type] || o.type.toLowerCase();
  const status = `${type} ${KIND_WORDS[o.kind] || o.kind}${o.count > 1 ? ` ×${o.count}` : ""}`;
  const where = o.gone ? tr(" · deleted since", " · supprimé depuis")
    : clickable || o.kind === "deleted" ? "" : tr(" · not on the flow", " · pas sur le flow");
  const history = (o.ref && (o.type === "RECIPE" || o.type === "DATASET")) || (o.type === "SCENARIO" && o.kind !== "deleted");
  return `<li class="tl-obj diff-${escapeHTML(o.kind)}${clickable ? "" : " off-flow"}"
      data-ref="${escapeHTML(o.ref || "")}" data-type="${escapeHTML(o.type)}" data-id="${escapeHTML(o.id)}"
      title="${escapeHTML((o.actions || []).join(", ") + where)}">
      <span class="diff-dot" aria-hidden="true"></span>
      <span class="diff-name">${escapeHTML(o.name)}</span>
      <span class="diff-status">${escapeHTML(status + where)}</span>
      ${history ? `<button class="btn btn-quiet btn-tiny tl-hist" type="button" data-act="history"
        title="${tr("See what changed", "Voir ce qui a changé")}">${tr("History", "Historique")}</button>` : ""}
    </li>`;
}

// avatar is a person's initials: a name has two words, a login has none.
function avatar(login) {
  const name = who(login);
  const words = name.split(/[\s._-]+/).filter(Boolean);
  const initials = words.length > 1 ? words[0][0] + words[1][0] : name.slice(0, 2);
  const mine = login === current.me ? " mine" : "";
  return `<span class="tl-avatar${mine}" aria-hidden="true">${escapeHTML(initials.toUpperCase())}</span>`;
}

// who is a person's name where the timeline gave one, the login otherwise.
function who(login) {
  return current?.people?.[login] || login;
}

// span says when a session ran, by the clock: its day is the heading above.
function span(start, end) {
  const hm = (ms) => new Date(ms).toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit" });
  const a = hm(start);
  const b = hm(end);
  return a === b ? a : `${a} – ${b}`;
}

// ---- wiring ----

el.clear.addEventListener("click", clearChanges);

el.days.addEventListener("click", (e) => {
  const b = e.target.closest(".seg-btn");
  if (!b || Number(b.dataset.days) === days) return;
  days = Number(b.dataset.days);
  pressDays();
  loadChanges();
});

el.people.addEventListener("click", (e) => {
  const b = e.target.closest(".tl-person");
  if (!b) return;
  const login = b.dataset.login;
  if (hide.has(login)) hide.delete(login);
  else hide.add(login);
  loadChanges();
});

// A bar brings the list to the most recent session that ended inside it.
el.strip.addEventListener("click", (e) => {
  const b = e.target.closest(".tl-bar");
  const bucket = b && current?.buckets?.[Number(b.dataset.i)];
  if (!bucket) return;
  const i = (current.sessions || []).findIndex((x) => x.end >= bucket.start && x.end < bucket.end);
  const item = i < 0 ? null : el.list.querySelector(`.tl-session[data-i="${i}"]`);
  if (!item) return;
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  item.scrollIntoView({ block: "start", behavior: still ? "auto" : "smooth" });
  item.classList.remove("flash");
  void item.offsetWidth;
  item.classList.add("flash");
});

el.list.addEventListener("click", (e) => {
  const more = e.target.closest('[data-act="more"]');
  if (more) {
    const i = Number(more.closest(".tl-session").dataset.i);
    expanded.add(i);
    more.closest(".tl-objs").innerHTML = rows(current.sessions[i].objects, i);
    return;
  }
  const item = e.target.closest(".tl-obj");
  if (!item || item.classList.contains("off-flow")) return;
  if (e.target.closest('[data-act="history"]')) {
    onHistory({ ref: item.dataset.ref, type: item.dataset.type, id: item.dataset.id });
    return;
  }
  onPick({ ref: item.dataset.ref, type: item.dataset.type, id: item.dataset.id });
});

closeOnOutside({
  isOpen: () => !el.panel.hidden,
  inside: "#changes-panel, #changes-btn",
  close: closeChangesPanel,
});
