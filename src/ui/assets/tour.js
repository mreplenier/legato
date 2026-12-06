// The guided tour: a card that walks someone new through the window, one step
// at a time, on a project of their own.
//
// Not a slideshow over a dimmed page. Each step points at the real thing — a
// card of the flow, a button, a panel — and most ask for the gesture itself:
// press L, open the code, open the palette. The step moves on when the window
// sees it done, however it was done (a key, the menu, the palette), so the tour
// teaches the gesture rather than its own Next button.
//
// The steps come from the server (/api/tour), which picks the examples on the
// project — the dataset with a lineage worth lighting, the recipe with code —
// and says which steps this project has nothing for. Here is only where the
// card goes and when it moves on.
//
// Nothing here lights the flow: the graph has one foreground, and the tour is
// a pointer laid over it, not a channel competing with the lineage it is
// teaching.

import { tr } from "./i18n.js";
import { api, escapeHTML, softBreak } from "./api.js";
import { kbd } from "./shortcuts.js";
import { getPref, setPref } from "./prefs.js";

const $ = (id) => document.getElementById(id);

const el = {
  card: $("tour"),
  ring: $("tour-ring"),
  count: $("tour-count"),
  bar: $("tour-bar"),
  title: $("tour-title"),
  body: $("tour-body"),
  missing: $("tour-missing"),
  missingText: $("tour-missing-text"),
  wait: $("tour-wait"),
  skip: $("tour-skip"),
  next: $("tour-next"),
  quit: $("tour-quit"),
  invite: $("home-tour"),
  inviteGo: $("home-tour-go"),
  inviteLater: $("home-tour-later"),
};

// What the landing page's invitation reads: absent until the tour has been
// started or declined once, after which it is never offered again — the
// shortcut list and the palette both still open it.
const PREF = "legato.tour";

// The space kept between the card and what it points at, and between the
// card and the window's edge.
const GAP = 12;
const EDGE = 12;
// How long the card says "done" before moving on: long enough to be read as
// the window having seen the gesture, short enough not to be waited for.
const DONE_MS = 750;
// A panel opened by a step reshapes on a morph (motion.js); the card is placed
// again once it has settled, against the panel's final box.
const SETTLE_MS = 460;

let hooks = {
  view: null,
  project: () => null,
  instance: () => null,
  isHome: () => false,
  // Whether the flow is what the canvas shows: not under the column lineage.
  onFlow: () => true,
};

// The tour in progress, or null: { project, steps, i, resume, done }. resume is
// the step to go back to once a project is open again, after the landing page
// interrupted the tour; done is set between the gesture and the next step.
let tour = null;
let doneTimer = null;
let settleTimer = null;
// The card's size, measured once per step rather than on every placement: a
// pan places the card on each paint, and reading a layout there would force one.
let cardSize = { w: 0, h: 0 };

// The tour's own card and ring are left out: placing them sets `hidden`, and
// setting it — even to what it already is — is a mutation, which would place
// them again, forever.
const observer = new MutationObserver((records) => {
  if (records.every((r) => r.target === el.ring || el.card.contains(r.target))) return;
  check();
  place();
});

export function initTour(h) {
  hooks = { ...hooks, ...h };
  hooks.view.on("select", (node) => { if (node) signal("select"); });
  hooks.view.on("painted", () => { if (tour && pointsAtNode(step())) place(); });
  window.addEventListener("resize", () => { if (tour) { measure(); place(); } });

  el.next.addEventListener("click", () => advance());
  el.skip.addEventListener("click", () => advance());
  el.quit.addEventListener("click", () => endTour());
  el.inviteGo.addEventListener("click", () => startTour());
  el.inviteLater.addEventListener("click", () => {
    setPref(PREF, "later");
    syncInvite();
  });
  syncInvite();
}

export function isTourOn() {
  return !!tour;
}

// startTour opens the tour where the window is: on the project on screen, or
// at its first step, choosing one, from the landing page.
export async function startTour() {
  if (getPref(PREF) !== "done") setPref(PREF, "seen");
  syncInvite();
  const project = hooks.isHome() ? null : hooks.project();
  try {
    await load(project, null);
  } catch (err) {
    stop();
    throw err;
  }
}

export function endTour({ finished = false } = {}) {
  if (finished) setPref(PREF, "done");
  stop();
}

function stop() {
  tour = null;
  clearTimeout(doneTimer);
  clearTimeout(settleTimer);
  observer.disconnect();
  el.card.hidden = true;
  el.ring.hidden = true;
  syncInvite();
}

// signal is the window telling the tour what just happened. Most gestures are
// read off the page (a panel shown or hidden); these are the ones that leave
// nothing there to read: a flow loaded, a fit, the landing page, a lineage
// framed.
export function signal(name) {
  if (!tour) return;
  if (name === "home") {
    // The landing page between two steps: the tour waits there for a project,
    // and picks up where it was once one is open.
    const s = step();
    if (s && s.id !== "open") {
      tour.resume = s.id;
      load(null, tour.resume).catch(() => stop());
    }
    return;
  }
  if (name === "flow") {
    const project = hooks.project();
    if (step()?.id === "open" || project !== tour.project) {
      load(project, tour.resume || step()?.id).catch(() => stop());
      return;
    }
  }
  const s = step();
  if (s && !tour.done && s.await === name) done();
}

async function load(project, at) {
  const res = await api("/api/tour", project ? { instance: hooks.instance(), project } : {});
  const steps = res.steps || [];
  if (!steps.length) return stop();
  const i = Math.max(0, steps.findIndex((s) => s.id === at));
  tour = { project, steps, i, resume: project ? null : at, done: false };
  observer.observe(document.body, { attributes: true, attributeFilter: ["hidden"], subtree: true });
  show();
}

function step() {
  return tour ? tour.steps[tour.i] : null;
}

function advance() {
  if (!tour) return;
  clearTimeout(doneTimer);
  if (tour.i >= tour.steps.length - 1) {
    endTour({ finished: true });
    return;
  }
  tour.i++;
  tour.done = false;
  show();
}

// done marks the gesture seen, says so, and moves on.
function done() {
  tour.done = true;
  el.wait.textContent = tr("That's it.", "C'est ça.");
  el.wait.classList.add("ok");
  el.skip.hidden = true;
  doneTimer = setTimeout(advance, DONE_MS);
}

// check reads, off the page, whether the step's gesture has been made: a panel
// that had to appear, or go.
function check() {
  const s = step();
  if (!s || tour.done || !s.await) return;
  const [how, sel] = s.await.split(/:(.*)/s);
  if (how !== "shown" && how !== "hidden") return;
  const node = document.querySelector(sel);
  if (!node) return;
  if ((how === "shown") === !node.hidden) done();
}

function show() {
  let s = step();
  // The way back from a panel that is not open — its opening step was
  // passed over — is no step at all.
  while (s.await?.startsWith("hidden:") && document.querySelector(s.await.slice(7))?.hidden &&
         tour.i < tour.steps.length - 1) {
    s = tour.steps[++tour.i];
  }
  const counted = tour.steps.filter((x) => x.id !== "open");
  const at = counted.indexOf(s);

  // The opening step is before the count: until a project is chosen, the tour
  // does not know how many steps that project has.
  el.count.textContent = at < 0 ? tr("To begin", "Pour commencer") : tr(`${at + 1} of ${counted.length}`, `${at + 1} sur ${counted.length}`);
  el.bar.hidden = at < 0;
  el.bar.innerHTML = counted.map((x, k) =>
    `<li class="${k < at ? "past" : k === at ? "now" : ""}${x.missing ? " missing" : ""}"></li>`).join("");

  el.title.textContent = s.title;
  el.body.innerHTML = marks(s.body);
  el.missing.hidden = !s.missing;
  el.missingText.textContent = s.missing || "";

  // A step that waits for a gesture has no Next: the gesture is the next. It
  // can be passed over, quietly; a step the project has nothing for, or one
  // that only shows, moves on with the button.
  const waits = !!s.await && !s.missing;
  el.wait.classList.remove("ok");
  el.wait.textContent = waits ? tr("Your turn.", "À vous.") : "";
  // Choosing a project is the one gesture there is no tour without.
  el.skip.hidden = !waits || s.id === "open";
  el.next.hidden = waits;
  el.next.textContent = tour.i === tour.steps.length - 1 ? "Terminer" : tr("Next", "Suivant");

  const appearing = el.card.hidden;
  el.card.hidden = false;
  // Restarted on each step, so the ring draws the eye once per target and is
  // then still.
  el.ring.classList.remove("pulse");
  void el.ring.offsetWidth;
  el.ring.classList.add("pulse");

  frame(s);
  measure();
  place({ glide: !appearing });
  clearTimeout(settleTimer);
  settleTimer = setTimeout(() => place({ glide: true }), SETTLE_MS);
  check();
}

// marks renders a step's text: [Ctrl+K] is a chord, {NAME} an object.
function marks(text) {
  return String(text || "").split(/(\[[^\]]+\]|\{[^}]+\})/).map((part) => {
    if (/^\[.+\]$/.test(part)) return `<span class="tour-keys">${kbd(part.slice(1, -1))}</span>`;
    if (/^\{.+\}$/.test(part)) return `<span class="tour-name">${softBreak(part.slice(1, -1))}</span>`;
    return escapeHTML(part);
  }).join("");
}

function pointsAtNode(s) {
  return !!s && (!!s.node || s.onSelection);
}

function nodeOf(s) {
  const view = hooks.view;
  if (s.onSelection && view.selected) return view.selected;
  return s.node ? view.byId.get(s.node) : null;
}

// frame brings the step's object on screen, at a size its name can be read
// at, when it is not already there — the card would otherwise point at a card
// off the edge, or at a dot. The selection is held to less: it is on screen
// because the person put it there, and the lineage L just fitted around it is
// theirs, which the next step must not undo — so it is moved only when it
// cannot even be clicked.
const LEGIBLE = 120;
const CLICKABLE = 40;

function frame(s) {
  if (!pointsAtNode(s) || !hooks.onFlow() || hooks.isHome()) return;
  const node = nodeOf(s);
  if (!node) return;
  const view = hooks.view;
  const r = view.screenRect(node);
  const inside = r.x >= 0 && r.y >= view.topInset && r.x + r.w <= view.usableW && r.y + r.h <= view.topInset + view.usableH;
  const enough = node === view.selected ? CLICKABLE : LEGIBLE;
  if (inside && r.w >= enough && !view.zoneMode) return;
  view.centerOn(node, Math.max(view.scale, 1));
}

// target is the rectangle the step points at, in window coordinates, or null
// when it is not on screen — the card then waits at the bottom of the window,
// still saying what to do.
function target(s) {
  if (pointsAtNode(s)) {
    // On the map the cards are not drawn, and a ring there would circle a
    // stretch of zone: the card waits, naming the object, until it is.
    if (!hooks.onFlow() || hooks.isHome() || hooks.view.zoneMode) return null;
    const node = nodeOf(s);
    if (!node) return null;
    const r = hooks.view.screenRect(node);
    const c = hooks.view.canvas.getBoundingClientRect();
    const box = { x: r.x + c.left, y: r.y + c.top, w: r.w, h: r.h };
    return onScreen(box) ? box : null;
  }
  if (!s.target) return null;
  let box = null;
  for (const node of document.querySelectorAll(s.target)) {
    if (node.closest("[hidden]")) continue;
    const r = node.getBoundingClientRect();
    if (!r.width || !r.height) continue;
    box = box ? union(box, r) : { x: r.left, y: r.top, w: r.width, h: r.height };
  }
  return box && onScreen(box) ? box : null;
}

function union(a, r) {
  const x = Math.min(a.x, r.left), y = Math.min(a.y, r.top);
  return { x, y, w: Math.max(a.x + a.w, r.right) - x, h: Math.max(a.y + a.h, r.bottom) - y };
}

function onScreen(b) {
  return b.x + b.w > 0 && b.y + b.h > 0 && b.x < innerWidth && b.y < innerHeight;
}

// measure takes the card's layout size: offsetWidth, not the bounding box,
// which is the transformed one and would be read mid-glide.
function measure() {
  cardSize = { w: el.card.offsetWidth, h: el.card.offsetHeight };
}

// place puts the ring on the target and the card beside it. Between two
// steps both glide from where they were — unless they were not on screen, and
// are then put straight in place rather than flown in from the corner. The
// rest of the time — a pan, a resize — they follow at once: a ring gliding
// after a card being dragged reads as lagging, not as moving.
function place({ glide = false } = {}) {
  const s = step();
  if (!s || el.card.hidden) return;
  const t = target(s);
  const ringGlides = glide && !el.ring.hidden;

  if (t) {
    // A card of the flow at a small zoom is a few pixels: the ring keeps a
    // size that can be seen.
    const pad = 5;
    const w = Math.max(t.w + 2 * pad, 26), h = Math.max(t.h + 2 * pad, 26);
    const x = t.x + t.w / 2 - w / 2, y = t.y + t.h / 2 - h / 2;
    if (el.ring.hidden) el.ring.hidden = false;
    move(el.ring, ringGlides, () => {
      el.ring.style.width = `${w}px`;
      el.ring.style.height = `${h}px`;
      el.ring.style.transform = `translate(${x}px, ${y}px)`;
    });
  } else if (!el.ring.hidden) {
    el.ring.hidden = true;
  }

  const room = area(s);
  const { x, y } = t ? beside(t, room) : bottom(room);
  move(el.card, glide, () => {
    el.card.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`;
  });
}

function move(node, glide, set) {
  if (glide) return set();
  node.style.transition = "none";
  set();
  void node.offsetWidth;
  node.style.transition = "";
}

// The dock along the bottom of the canvas, which a card about the flow keeps
// clear of: its bottom margin and its row.
const DOCK = 48;

// area is where the card may go. For a step about the flow, the part of the
// canvas no panel covers: a card laid over the inspector would hide what the
// step that follows is about. For the rest, the window.
function area(s) {
  if (pointsAtNode(s) || !s.target) {
    const view = hooks.view;
    const c = view.canvas.getBoundingClientRect();
    return {
      x0: c.left + EDGE,
      y0: c.top + view.topInset + EDGE,
      x1: c.left + view.usableW - EDGE,
      y1: c.top + view.topInset + view.usableH - DOCK,
    };
  }
  return { x0: EDGE, y0: EDGE, x1: innerWidth - EDGE, y1: innerHeight - EDGE };
}

// beside finds a side of the target the card fits on whole. Above or below
// first for a card of the flow: a lineage runs left to right, and a card set
// beside the object would sit on the half of it the step has just lit. Below
// for what lines the top of the window, above for what lines its bottom; and
// beside the panels, which are tall.
function beside(t, a) {
  const { w, h } = cardSize;
  const cy = clamp(t.y + t.h / 2 - h / 2, a.y0, a.y1 - h);
  const cx = clamp(t.x + t.w / 2 - w / 2, a.x0, a.x1 - w);
  const sides = {
    right: { x: t.x + t.w + GAP, y: cy, fits: t.x + t.w + GAP + w <= a.x1 },
    left: { x: t.x - GAP - w, y: cy, fits: t.x - GAP - w >= a.x0 },
    below: { x: cx, y: t.y + t.h + GAP, fits: t.y + t.h + GAP + h <= a.y1 },
    above: { x: cx, y: t.y - GAP - h, fits: t.y - GAP - h >= a.y0 },
  };
  const H = innerHeight;
  const order = t.y + t.h < H * 0.3 ? ["below", "right", "left", "above"]
    : t.y > H * 0.75 ? ["above", "right", "left", "below"]
    : pointsAtNode(step()) ? ["below", "above", "right", "left"]
    : ["right", "left", "below", "above"];
  const pick = order.find((k) => sides[k].fits);
  return pick ? sides[pick] : bottom(a);
}

// bottom is where the card waits with nothing to point at: centred, at the
// bottom of where it may go.
function bottom(a) {
  return { x: (a.x0 + a.x1 - cardSize.w) / 2, y: a.y1 - cardSize.h };
}

function clamp(v, lo, hi) {
  return Math.max(lo, Math.min(hi, v));
}

// syncInvite shows the landing page's offer until the tour has been started
// or declined once, and never during one.
export function syncInvite() {
  el.invite.hidden = !!tour || getPref(PREF) !== null;
}
