// The landing page: what the window shows when no flow is open.
//
// It replaces a modal that said "Choisir un projet" over an empty canvas, which
// was a worse home screen wearing an error state's clothes. The job here is to
// answer, without a click, the three questions you have on opening the tool:
// which instance am I on, what was I last working on, and what else is there.
//
// Recents live in the server's interface state (prefs.js) rather than in
// config.json. They are per-machine
// interface state, not configuration: putting them in the config file would make
// a file meant to be shareable churn on every project you open. They are also
// keyed per instance, because a project key from dev means nothing on prod, and
// intersected with the live project list on every render — a project you have
// lost access to should quietly disappear from the list rather than wait to fail
// when you click it.

import { tr } from "./i18n.js";
import { escapeHTML } from "./api.js";
import { getPref, setPref } from "./prefs.js";
import { WAVE, WAVE_EASE } from "./flow.js";

const $ = (id) => document.getElementById(id);

const MAX_RECENT = 6;
// Three tiles fill the row at the page's width. The other recents are still
// kept, so that one project lost to a permission does not shorten the row.
const RECENT_TILES = 3;
const WEEK = 7 * 24 * 3600 * 1000;

const el = {
  root: $("home"),
  title: $("home-title"),
  sub: $("home-sub"),
  search: $("home-search"),
  recentSection: $("home-recent-section"),
  recentNote: $("home-recent-note"),
  recent: $("home-recent"),
  projects: $("home-projects"),
  count: $("home-count"),
  sort: $("home-sort"),
  homeBtn: $("home-btn"),
  mark: $("home-mark"),
};

let hooks = { onOpen: () => {}, onShow: () => {} };
// The mark's idle loop, which runs only while the page is on screen.
let markLoop = { start() {}, stop() {} };
let projects = [];
// True from the landing page's first paint until the listing has come back:
// "aucun projet" said in that gap would be a claim the instance never made.
let loading = false;
let instance = "";
// me is who the API key acts as ({login, name}), or null when /auth/info would
// not say. It is a greeting and the "vous" of the owner column, never a
// requirement.
let me = null;
// visible is the filtered list currently on screen, and cursor indexes into it.
// Both are kept so that Enter and the arrow keys act on what the user can see.
let visible = [];
// -1 is no row: nothing is marked until there is a query to answer or an
// arrow key is pressed, so the landing page does not open on a selection the
// person never made.
let cursor = -1;
// "name" is DSS's own order; "modified" puts what was touched last first. The
// choice is kept: someone who sorts by activity once does not want to say so on
// every opening.
let sortBy = getPref("legato.home.sort") === "modified" ? "modified" : "name";

export function initHome(h = {}) {
  hooks = {
    onOpen: h.onOpen || (() => {}),
    onShow: h.onShow || (() => {}),
  };

  el.search.addEventListener("input", () => {
    renderProjects();
  });

  el.search.addEventListener("keydown", (e) => {
    switch (e.key) {
      case "ArrowDown": e.preventDefault(); moveCursor(1); break;
      case "ArrowUp":   e.preventDefault(); moveCursor(-1); break;
      case "Enter":     e.preventDefault(); openCursor(); break;
      case "Escape":
        // Escape clears the filter first and only then gives up focus, so that a
        // mistyped query does not also cost you your place.
        if (el.search.value) {
          e.preventDefault();
          el.search.value = "";
          renderProjects();
        }
        break;
    }
  });

  // Delegated: both lists are rebuilt on every filter keystroke.
  for (const list of [el.recent, el.projects]) {
    list.addEventListener("click", (e) => {
      const item = e.target.closest("[data-key]");
      if (item) open(item.dataset.key);
    });
  }

  el.sort.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-sort]");
    if (!btn || btn.dataset.sort === sortBy) return;
    sortBy = btn.dataset.sort;
    setPref("legato.home.sort", sortBy);
    renderProjects();
  });

  el.homeBtn.addEventListener("click", () => show());

  markLoop = mark(el.mark);

  return { show, hide, isOpen, setContext, remember };
}

export function isHomeOpen() {
  return !el.root.hidden;
}
const isOpen = isHomeOpen;

// setContext is called whenever the instance or its project list changes. The
// home screen holds no opinion of its own about either; the instance is only
// the key its recents are filed under.
function setContext({ instance: name, projects: list, me: who, loading: busy }) {
  if (name !== undefined) instance = name;
  if (list !== undefined) projects = list;
  if (who !== undefined) me = who;
  const arrived = loading && busy === false;
  if (busy !== undefined) loading = busy;
  if (arrived && list !== undefined) keepSeen();
  if (isOpen()) {
    const title = el.title.textContent;
    render();
    if (arrived) fill(el.title.textContent !== title);
  }
}

// What the listing brings fills a page that is already laid out: the lines it
// adds fade in where their room was kept, and what the last session already
// knew stays put, since showing it again would be a blink and not news.
function fill(titleChanged) {
  el.root.classList.remove("filling");
  el.title.classList.toggle("fills", titleChanged);
  void el.root.offsetWidth;
  el.root.classList.add("filling");
  setTimeout(() => el.root.classList.remove("filling"), 600);
}

// ---- what the last listing said ----

// The greeting and the names of the recent projects, as the last listing gave
// them, so the page can show them before this one is back. Both are what DSS
// said, and the listing corrects them when it arrives; the dates and owners,
// which move, wait for it.
function seenStorageKey() {
  return `legato.home.seen.${instance || "?"}`;
}

function readSeen() {
  try {
    const raw = JSON.parse(getPref(seenStorageKey()));
    return raw && typeof raw === "object" ? raw : {};
  } catch {
    return {};
  }
}

function keepSeen() {
  const byKey = new Map(projects.map((p) => [p.projectKey, p]));
  const names = {};
  for (const k of readRecents()) {
    const p = byKey.get(k);
    if (p) names[k] = p.name || k;
  }
  const next = JSON.stringify({ greet: greeting(), names });
  if (next !== getPref(seenStorageKey())) setPref(seenStorageKey(), next);
}

function greeting() {
  // The name DSS shows for the key's owner, as DSS writes it. It is not cut
  // down to a first name: on an instance that writes "SILVA Jessica", the
  // first word is the surname, and a greeting that guesses wrong is worse
  // than a formal one.
  const who = me && (me.name || me.login);
  return who ? tr(`Hello, ${who}`, `Bonjour, ${who}`) : "";
}

function show() {
  hooks.onShow();
  el.root.hidden = false;
  document.body.classList.add("on-home");
  render();
  markLoop.start();
  el.search.focus();
  el.search.select();
}

function hide() {
  el.root.hidden = true;
  document.body.classList.remove("on-home");
  markLoop.stop();
}

function open(key) {
  if (!key) return;
  hide();
  hooks.onOpen(key);
}

// ---- the mark ----

// The flow over the greeting: blank cards, a dot of their kind's colour and a
// bar where a name would be. It is a picture of the tool and not of a project,
// so it never needs a read. Left alone, it draws one card's lineage after
// another; pointing at a card draws that card's instead, the way the canvas
// does — the same hops, the same curve, the rest stepped back — so the first
// thing the page shows is how the flow answers.
//
// Layers alternate datasets and recipes, as a flow does; each card is the
// width of its pretend name. Seven layers, so that the mark spans the page
// rather than sitting in the middle of it as a logo would.
const MARK = [
  ["dataset", [0.7, 0.5, 0.62]],
  ["recipe", [0.45, 0.55]],
  ["dataset", [0.6, 0.72, 0.5, 0.66]],
  ["recipe", [0.5, 0.42, 0.56]],
  ["dataset", [0.66, 0.54, 0.7]],
  ["recipe", [0.48, 0.4]],
  ["dataset", [0.62, 0.74]],
];
// Pairs of [from, to] row indexes between one layer and the next.
const MARK_LINKS = [
  [[0, 0], [1, 0], [1, 1], [2, 1]],
  [[0, 0], [0, 1], [1, 2], [1, 3]],
  [[0, 0], [1, 0], [1, 1], [2, 1], [3, 2]],
  [[0, 0], [1, 1], [2, 1], [2, 2]],
  [[0, 0], [1, 0], [2, 1]],
  [[0, 0], [1, 1]],
];
const CARD_W = 108, CARD_H = 30, COL = 164, ROW = 46;
// The room left around the drawing inside the SVG's own box, which clips it
// (contain: paint, app.css): a card's border and its pop-in from 5 px lower
// reach a little past the cards' extent.
const MARK_PAD = 6;
const reduceMotion = matchMedia("(prefers-reduced-motion: reduce)");
// The canvas's wave, slowed down. There it answers a question and should be
// over quickly; here it is the thing to watch, and at the canvas's pace it
// read as a flicker. The shape — hops, overlap, curve — stays the canvas's.
const PACE = 2.5;
const HOP_MS = WAVE.HOP_MS * PACE, DRAW_MS = WAVE.DRAW_MS * PACE;

function mark(svg) {
  const tall = Math.max(...MARK.map(([, rows]) => rows.length));
  const height = (tall - 1) * ROW + CARD_H;
  const width = (MARK.length - 1) * COL + CARD_W;
  const y = (layer, row) => (height - (MARK[layer][1].length - 1) * ROW - CARD_H) / 2 + row * ROW;
  svg.setAttribute("viewBox", `${-MARK_PAD} ${-MARK_PAD} ${width + 2 * MARK_PAD} ${height + 2 * MARK_PAD}`);
  svg.style.setProperty("--w", `${width + 2 * MARK_PAD}px`);

  // Every piece carries its layer as --h, which times the drawing in (app.css).
  let lines = "", cards = "";
  const links = [];
  MARK_LINKS.forEach((pairs, i) => {
    const x1 = i * COL + CARD_W, x2 = (i + 1) * COL, mx = (x1 + x2) / 2;
    for (const [a, b] of pairs) {
      const y1 = y(i, a) + CARD_H / 2, y2 = y(i + 1, b) + CARD_H / 2;
      const d = `M${x1} ${y1}C${mx} ${y1} ${mx} ${y2} ${x2} ${y2}`;
      lines += `<path class="hm-edge" pathLength="1" style="--h:${i + 1}" d="${d}"/>` +
        `<path class="hm-lit" pathLength="1" d="${d}"/>`;
      links.push({ from: `${i}:${a}`, to: `${i + 1}:${b}` });
    }
  });
  MARK.forEach(([kind, rows], i) => rows.forEach((name, j) => {
    const x = i * COL, top = y(i, j);
    cards += `<g class="hm-card hm-${kind}" data-id="${i}:${j}" style="--h:${i}">
      <rect x="${x}" y="${top}" width="${CARD_W}" height="${CARD_H}" rx="7"/>
      <circle cx="${x + 14}" cy="${top + CARD_H / 2}" r="4"/>
      <rect class="hm-name" x="${x + 26}" y="${top + CARD_H / 2 - 3}" width="${Math.round(name * (CARD_W - 38))}" height="6" rx="3"/></g>`;
  }));
  svg.innerHTML = lines + cards;

  const lit = [...svg.querySelectorAll(".hm-lit")];
  const edges = [...svg.querySelectorAll(".hm-edge")];
  links.forEach((l, k) => { l.line = edges[k]; l.lit = lit[k]; });
  const cardEls = new Map([...svg.querySelectorAll(".hm-card")].map((g) => [g.dataset.id, g]));

  // A card's lineage as the canvas plans it (_planWave in flow.js): each
  // route starts HOP_MS after the ones a hop nearer, downstream drawn from its
  // source and upstream from its target, so both halves grow away from the
  // card; a card lights as the first route to reach it gets there.
  // shown is the card whose lineage is on screen, whoever asked for it.
  let shown = null;
  const light = (origin) => {
    shown = origin;
    const motion = !reduceMotion.matches;
    const hops = (forward) => {
      const seen = new Map([[origin, 0]]);
      for (let queue = [origin]; queue.length;) {
        const id = queue.shift();
        for (const l of links) {
          const [at, next] = forward ? [l.from, l.to] : [l.to, l.from];
          if (at === id && !seen.has(next)) { seen.set(next, seen.get(id) + 1); queue.push(next); }
        }
      }
      return seen;
    };
    const down = hops(true), up = hops(false);
    const arrive = new Map([[origin, 0]]);
    const reach = (id, ms) => arrive.set(id, Math.min(arrive.get(id) ?? Infinity, ms));

    for (const l of links) {
      const onDown = down.has(l.from) && down.has(l.to);
      const onUp = up.has(l.to) && up.has(l.from);
      l.on = onDown || onUp;
      for (const a of l.lit.getAnimations()) a.cancel();
      l.line.classList.toggle("on", l.on);
      l.lit.classList.toggle("on", l.on);
      if (!l.on) continue;
      const back = onUp;
      const start = (back ? up.get(l.to) : down.get(l.from)) * HOP_MS;
      reach(back ? l.from : l.to, start + DRAW_MS * 0.6);
      if (motion) {
        l.lit.animate([{ strokeDashoffset: back ? -1 : 1 }, { strokeDashoffset: 0 }], {
          duration: DRAW_MS, delay: start, fill: "backwards",
          easing: `cubic-bezier(${WAVE_EASE.join(",")})`,
        });
      }
    }
    for (const [id, g] of cardEls) {
      const ms = arrive.get(id);
      g.classList.toggle("on", ms !== undefined);
      g.classList.toggle("origin", id === origin);
      g.style.setProperty("--d", `${motion ? ms ?? 0 : 0}ms`);
    }
    svg.classList.add("lineage");
  };
  const clear = () => {
    shown = null;
    svg.classList.remove("lineage");
    for (const g of cardEls.values()) g.classList.remove("on", "origin");
    for (const l of links) { l.line.classList.remove("on"); l.lit.classList.remove("on"); }
  };

  // The loop goes round the cards in an order that jumps across the flow, so
  // that two lineages in a row never look alike. It holds each long enough to
  // be read, lets go, and gives way the moment the pointer is on a card.
  const TOUR = ["2:1", "0:0", "6:1", "3:2", "1:0", "4:1", "2:3", "5:0", "0:2", "3:0", "4:2", "2:0", "6:0", "1:1"];
  // REST outlasts the fade out (--hm-fade), so one lineage is gone before the
  // next starts.
  const HOLD_MS = 4200, REST_MS = 1100, FIRST_MS = 1600;
  let step = 0, idle = 0, running = false;
  const tick = () => {
    light(TOUR[step++ % TOUR.length]);
    idle = setTimeout(() => {
      clear();
      idle = setTimeout(tick, REST_MS);
    }, HOLD_MS);
  };
  const loop = {
    // Not under reduced motion: a lineage that comes and goes on its own is
    // exactly the movement nobody asked for.
    start(delay = FIRST_MS) {
      clearTimeout(idle);
      running = !reduceMotion.matches;
      if (running) idle = setTimeout(tick, delay);
    },
    stop() {
      clearTimeout(idle);
      running = false;
      clear();
    },
  };

  // Crossing the gap between two cards would otherwise drop the lineage and
  // start it over, a flash between two answers. Pointing at the card the tour
  // is already showing keeps its lineage rather than drawing it again.
  let leaving = 0;
  svg.addEventListener("pointerover", (e) => {
    const g = e.target.closest(".hm-card");
    if (!g) return;
    clearTimeout(leaving);
    clearTimeout(idle);
    if (g.dataset.id !== shown) light(g.dataset.id);
  });
  svg.addEventListener("pointerout", (e) => {
    if (!e.target.closest(".hm-card") || e.relatedTarget?.closest?.(".hm-card")) return;
    clearTimeout(leaving);
    leaving = setTimeout(() => {
      clear();
      if (running) loop.start(REST_MS);
    }, 160);
  });
  return loop;
}

// ---- recents ----

function recentStorageKey() {
  return `legato.recent.${instance || "?"}`;
}

function readRecents() {
  try {
    const raw = JSON.parse(getPref(recentStorageKey()));
    return Array.isArray(raw) ? raw.filter((k) => typeof k === "string") : [];
  } catch {
    // A corrupt or unavailable store is not worth an error: an empty recents
    // list is a perfectly good home screen.
    return [];
  }
}

// remember records a project as opened. Called on a successful load rather than
// on the click, so a project that failed to open does not become a suggestion.
function remember(key) {
  if (!key) return;
  const next = [key, ...readRecents().filter((k) => k !== key)].slice(0, MAX_RECENT);
  setPref(recentStorageKey(), JSON.stringify(next));
}

// ---- render ----

function render() {
  renderHead();
  renderRecents();
  renderProjects();
}

const isMine = (p) => !!me && p.ownerLogin === me.login;

function renderHead() {
  el.title.textContent = (loading ? readSeen().greet : greeting()) || tr("Projects", "Projets");

  if (loading && !projects.length) {
    el.sub.innerHTML = "";
    return;
  }
  if (!projects.length) {
    el.sub.innerHTML = instance
      ? tr(`No project on <span class="home-instance">${escapeHTML(instance)}</span>`, `Aucun projet sur <span class="home-instance">${escapeHTML(instance)}</span>`)
      : "";
    return;
  }
  const n = projects.length;
  const parts = [tr(`${n} project${n > 1 ? "s" : ""} on <span class="home-instance">${escapeHTML(instance)}</span>`, `${n} projet${n > 1 ? "s" : ""} sur <span class="home-instance">${escapeHTML(instance)}</span>`)];
  // Counted only when DSS gives dates at all: "0 changed" on an instance
  // that says nothing about modification would be a claim, not a count.
  if (projects.some((p) => p.modifiedOn)) {
    const since = Date.now() - WEEK;
    const week = projects.filter((p) => p.modifiedOn > since).length;
    parts.push(tr(`${week} changed in the last seven days`, `${week} modifié${week > 1 ? "s" : ""} ces sept derniers jours`));
  }
  el.sub.innerHTML = parts.join(`<span class="home-sep" aria-hidden="true">·</span>`);
}

function renderRecents() {
  let recents;
  if (loading) {
    // The keys are this machine's own record, so the tiles are known before
    // the listing; only their names come from the last one.
    const names = readSeen().names || {};
    recents = readRecents().slice(0, RECENT_TILES).map((k) => ({ projectKey: k, name: names[k] }));
  } else {
    const byKey = new Map(projects.map((p) => [p.projectKey, p]));
    recents = readRecents().map((k) => byKey.get(k)).filter(Boolean).slice(0, RECENT_TILES);
  }

  el.recentSection.hidden = recents.length === 0;
  el.recentNote.textContent = recents.length === 1
    ? tr("Your last opened project", "Votre dernier projet ouvert")
    : tr(`Your last ${recents.length} opened projects`, `Vos ${recents.length} derniers projets ouverts`);
  el.recent.innerHTML = recents.map(tile).join("");
}

function matches(p, q) {
  // Only what the page shows: a row found by its hidden description would sit
  // in the results with nothing on it saying why.
  return [p.projectKey, p.name, p.ownerLogin, p.ownerDisplayName]
    .some((v) => (v || "").toLowerCase().includes(q));
}

function renderProjects() {
  const q = el.search.value.trim().toLowerCase();
  visible = projects.filter((p) => !q || matches(p, q));
  // Array.sort is stable, so projects without a date keep the alphabetical order
  // the server gave them, after every dated one.
  if (sortBy === "modified") visible.sort((a, b) => (b.modifiedOn || 0) - (a.modifiedOn || 0));
  // With a query, the first result is what Enter opens, and says so.
  cursor = q ? 0 : -1;

  el.count.textContent = projects.length
    ? (q ? `${visible.length} / ${projects.length}` : String(projects.length))
    : "";
  el.sort.querySelectorAll("[data-sort]").forEach((b) =>
    b.setAttribute("aria-pressed", String(b.dataset.sort === sortBy)));

  if (loading && !projects.length) {
    el.projects.innerHTML = "";
    return;
  }
  if (!projects.length) {
    el.projects.innerHTML = tr(`<li class="home-empty">No project reachable with this key.</li>`, `<li class="home-empty">Aucun projet accessible avec cette clé.</li>`);
    return;
  }
  if (!visible.length) {
    el.projects.innerHTML = tr(`<li class="home-empty">No project matches « ${escapeHTML(el.search.value.trim())} »</li>`, `<li class="home-empty">Aucun projet ne correspond à « ${escapeHTML(el.search.value.trim())} »</li>`);
    return;
  }
  // The cap is a rendering guard, not a filter: with several hundred projects the
  // list is no longer something you browse, it is something you search.
  el.projects.innerHTML = visible.slice(0, 120).map((p, i) => row(p, q, i === cursor)).join("");
}

// The name when DSS gives one, the login otherwise; the login stays in the
// tooltip, since it is what a colleague would search for. The key's own
// projects say "vous", which is the quickest way to spot them in a column of
// names.
function owner(p, q) {
  const who = p.ownerDisplayName || p.ownerLogin;
  if (!who) return "<span></span>";
  const label = isMine(p) ? tr("you", "vous") : highlight(who, q);
  return `<span class="home-owner${isMine(p) ? " is-me" : ""}" title="${escapeHTML(p.ownerLogin || "")}">${
    avatar(p.ownerLogin || who, who)}<span class="home-owner-name">${label}</span></span>`;
}

// The initials of the name as DSS writes it, in the order it writes them:
// "SILVA Jessica" is SJ, as it is on the instance's own screens.
function initials(name) {
  const words = name.split(/[\s._-]+/).filter(Boolean);
  return words.slice(0, 2).map((w) => w[0]).join("").toUpperCase();
}

// One hue per person, hashed from the login rather than the name, so that it
// does not change when DSS starts giving a display name. The hues are the node
// tokens, which already hold their contrast in both themes.
const AVATAR_HUES = ["--node-dataset", "--node-folder", "--node-model", "--node-streaming", "--accent"];

function avatar(login, name) {
  let h = 0;
  for (const c of login) h = (h * 31 + c.charCodeAt(0)) | 0;
  const hue = AVATAR_HUES[Math.abs(h) % AVATAR_HUES.length];
  return `<span class="home-avatar" style="--av: var(${hue})" aria-hidden="true">${escapeHTML(initials(name))}</span>`;
}

// No date when DSS did not give one: a blank is honest, "just now" is not.
function when(p) {
  return p.modifiedOn
    ? `<span class="home-when" title="${tr("modified on", "modifié le")} ${escapeHTML(new Date(p.modifiedOn).toLocaleString("fr-FR"))}">${ago(p.modifiedOn)}</span>`
    : `<span class="home-when"></span>`;
}

// The name only. The key under it repeated the name on most instances, and
// the descriptions DSS fills in on its own ("The project *X* was created by…")
// were a second line per project that said nothing.
function row(p, q, active = false) {
  return `<li class="home-row${active ? " active" : ""}" data-key="${escapeHTML(p.projectKey)}" tabindex="-1">
    <span class="home-row-name">${highlight(p.name || p.projectKey, q)}</span>
    ${owner(p, q)}
    ${when(p)}
  </li>`;
}

function tile(p) {
  return `<li class="home-tile" data-key="${escapeHTML(p.projectKey)}" tabindex="-1">
    <span class="home-tile-body">
      <span class="home-tile-name">${escapeHTML(p.name || p.projectKey)}</span>
      <span class="home-tile-foot">${owner(p, "")}${when(p)}</span>
    </span>
  </li>`;
}

function ago(ms) {
  const min = Math.max(0, (Date.now() - ms) / 60000);
  if (min < 1) return tr("just now", "à l'instant");
  if (min < 60) return tr(`${Math.round(min)} min ago`, `il y a ${Math.round(min)} min`);
  const h = min / 60;
  if (h < 24) return tr(`${Math.round(h)} h ago`, `il y a ${Math.round(h)} h`);
  const d = Math.round(h / 24);
  if (d === 1) return tr("yesterday", "hier");
  if (d < 31) return tr(`${d} d ago`, `il y a ${d} j`);
  if (d < 365) return tr(`${Math.round(d / 30)} month${Math.round(d / 30) > 1 ? "s" : ""} ago`, `il y a ${Math.round(d / 30)} mois`);
  return tr(`${Math.round(d / 365)} year${d >= 730 ? "s" : ""} ago`, `il y a ${Math.round(d / 365)} an${d >= 730 ? "s" : ""}`);
}

function highlight(text, q) {
  const s = String(text);
  if (!q) return escapeHTML(s);
  const i = s.toLowerCase().indexOf(q);
  if (i < 0) return escapeHTML(s);
  return escapeHTML(s.slice(0, i)) +
    "<mark>" + escapeHTML(s.slice(i, i + q.length)) + "</mark>" +
    escapeHTML(s.slice(i + q.length));
}

function moveCursor(delta) {
  const rows = el.projects.querySelectorAll(".home-row");
  if (!rows.length) return;
  cursor = cursor < 0
    ? (delta > 0 ? 0 : rows.length - 1)
    : (cursor + delta + rows.length) % rows.length;
  rows.forEach((c, i) => c.classList.toggle("active", i === cursor));
  rows[cursor].scrollIntoView({ block: "nearest" });
}

function openCursor() {
  const rows = el.projects.querySelectorAll(".home-row");
  const target = rows[cursor] || (el.search.value.trim() ? rows[0] : null);
  if (target) open(target.dataset.key);
}
