// The palette — the one search this window has.
//
// Everything this window can do is reachable from a keyboard shortcut, and that
// is exactly the problem: a shortcut is only reachable by someone who already
// knows it exists. Fourteen of them have accumulated, and the menu that could
// have listed them is deliberately short. So here is the other door — one key,
// type what you want, press Enter — and it is the door that teaches the
// shortcuts rather than replacing them, because each entry carries its own.
//
// It used to share the window with a second field, the filter in the top bar,
// and the two answered the same question — "where is sinistres_scores" — with
// different keys, different results and a mode switch for columns that only
// one of them had. There is one field now. It searches every kind of thing at
// once, which is the point rather than a convenience: `sinistres_scores` is a
// dataset, `construire` is a command and `RISQUE` is a project, and someone
// reaching for the palette has one of them in mind and no interest in saying
// which. A sigil narrows to one kind, for when the one you want is buried
// under a hundred of the others — and the row of chips under the field is what
// makes the sigils findable, since a prefix nobody has seen is a prefix nobody
// types.
//
// The ranking is the whole of whether this is pleasant. Typed prefixes beat word
// starts, word starts beat scattered letters, and a short label beats a long one
// on an equal match — so `sc` finds `scores` before `sinistres_collecte`.

import { tr } from "./i18n.js";
import { escapeHTML } from "./api.js";
import { morph, morphPop } from "./motion.js";
import { match, NONE } from "./fuzzy.js";

const $ = (id) => document.getElementById(id);

const el = {
  panel: $("palette"),
  inner: $("palette").querySelector(".palette-inner"),
  input: $("palette-input"),
  kinds: $("palette-kinds"),
  list: $("palette-list"),
  foot: $("palette-foot"),
};

// One sigil per kind, and the sigils are the ones two other tools already
// taught: `>` for commands and `@` for the thing you name most (VS Code, Slack),
// `#` for the container (Slack). `!`, `:` and `*` are the three that need no
// modifier on an AZERTY keyboard.
export const KINDS = [
  { kind: "command", sigil: ">", label: tr("Commands", "Commandes"), empty: tr("No command matches", "Aucune commande ne correspond") },
  { kind: "dataset", sigil: "@", label: "Datasets", empty: tr("No dataset matches", "Aucun dataset ne correspond") },
  { kind: "recipe", sigil: "!", label: "Recipes", empty: tr("No recipe matches", "Aucune recipe ne correspond") },
  { kind: "column", sigil: ":", label: tr("Columns", "Colonnes"), empty: tr("No column matches", "Aucune colonne ne correspond") },
  { kind: "project", sigil: "#", label: tr("Projects", "Projets"), empty: tr("No project matches", "Aucun projet ne correspond") },
  { kind: "scenario", sigil: "*", label: tr("Scenarios", "Scénarios"), empty: tr("No scenario matches", "Aucun scénario ne correspond") },
  { kind: "code", sigil: "$", label: "Code", empty: tr("No recipe contains that", "Aucune recipe ne contient ça") },
];
const BY_SIGIL = new Map(KINDS.map((k) => [k.sigil, k]));
const BY_KIND = new Map(KINDS.map((k) => [k.kind, k]));

let source = () => [];
let rows = [];
let index = 0;
// The source's own answer to the query — "light everything that matches" —
// shown in the footer rather than as a row, so that Enter still picks the
// best object and the offer is still on screen under two hundred of them.
let pinned = null;

export function initPalette(options = {}) {
  source = options.source || source;
  renderKinds(null);
}

// ---- the width ----
//
// The row of chips decides the palette's width, because that is where the
// sigils are learnt, and a chip cut down to « Comma… » teaches nothing.
//
// Only the browser knows how wide it is: a label's width depends on the font
// really loaded, and Inter is not always that one. A hard-coded number tuned on
// one machine — 640 px, measured headless — put the eight labels in ellipses
// on another, down to « A… » for « All ». So it is measured, here, where it can
// be.
//
// It is the only thing in this window the browser computes rather than paints,
// because it cannot be computed elsewhere: the server does not know which font
// the person has.

// MIN_WIDTH is the floor: under it, the results suffer — a line of code found
// must fit on one line.
const MIN_WIDTH = 560;

function fitToKinds() {
  // A `display: none` subtree measures zero: this only makes sense open.
  if (el.panel.hidden) return;
  // offsetWidth and not getBoundingClientRect: the latter answers the
  // *transformed* rectangle, and the panel opens on an animation starting from
  // `scale(0.99)`. Measured there, everything came back 1 % too small — six
  // pixels in six hundred, less than a pixel per chip, exactly enough for six
  // labels out of eight to show with ellipses.
  const shown = el.kinds.offsetWidth;
  // The panel's paddings and borders around the row, measured rather than
  // copied from the stylesheet, where they would change without warning.
  const chrome = el.inner.offsetWidth - shown;
  // At `max-content`, no chip shrinks: that is the width needed.
  el.kinds.style.width = "max-content";
  const need = el.kinds.offsetWidth;
  el.kinds.style.width = "";
  if (!need) return;
  // A pixel per chip: offsetWidth rounds to the integer and each chip can lose a
  // fraction there that the rendering does not.
  const want = Math.max(MIN_WIDTH, need + chrome + el.kinds.children.length);
  // The `min` stays in CSS: a window too narrow to show everything cuts the
  // labels rather than overflowing, and that is the right degradation.
  el.inner.style.width = `min(${want}px, calc(100vw - 32px))`;
}

// At every opening, and not once for all: the font can arrive after the first
// render, the window can change size or zoom, and a cached measure would be
// that of a state that is gone. Eight elements measured as a panel opens,
// which renders whole at the same moment, are not seen.

export function isPaletteOpen() {
  return !el.panel.hidden;
}

// The palette opens out of the search field in the bar, and folds back into it
// when it is dismissed. A choice closes it without the fold: the entry that was
// picked is about to change what is on screen, and one transition at a time.
export function openPalette(prefill = "") {
  morphPop(document.getElementById("search-btn"), el.panel.querySelector(".palette-inner"), true, () => {
    el.panel.hidden = false;
    fitToKinds();
    el.input.value = prefill;
    render(prefill);
    el.input.focus();
    // The caret goes after a sigil rather than over it: opening with `:` means
    // "now type a column", not "now replace the colon".
    const n = el.input.value.length;
    el.input.setSelectionRange(prefill && BY_SIGIL.has(prefill[0]) ? n : 0, n);
  });
}

export function closePalette(animate = true) {
  const hide = () => { el.panel.hidden = true; };
  if (animate) {
    morphPop(document.getElementById("search-btn"), el.panel.querySelector(".palette-inner"), false, hide);
  } else {
    hide();
    document.getElementById("search-btn").classList.remove("pop-open");
  }
}

export function togglePalette() {
  if (isPaletteOpen()) closePalette();
  else openPalette();
}

// refreshPalette re-reads the source without touching the query. It is for the
// source that had to go and fetch something — the column index, the scenarios,
// the code search — and now has more to say about the same characters.
export function refreshPalette() {
  if (isPaletteOpen()) render(el.input.value);
}

// ---- the query ----

// parse splits the query into what kind it asks for and what it asks. The
// sigil is only a sigil at the very start: `@` in the middle of a name is a
// character of the name.
function parse(raw) {
  const text = raw.trim();
  const k = BY_SIGIL.get(text[0]);
  if (!k) return { kind: null, q: text.toLowerCase() };
  return { kind: k.kind, q: text.slice(1).trim().toLowerCase() };
}

// setKind rewrites the prefix and keeps what was typed after it, so that
// clicking a chip mid-word narrows the same word rather than starting over.
function setKind(kind) {
  const { q } = parse(el.input.value);
  const k = BY_KIND.get(kind);
  el.input.value = k ? k.sigil + q : q;
  render(el.input.value);
  el.input.focus();
}

function render(query) {
  const { kind, q } = parse(query);
  renderKinds(kind);

  const got = source({ kind, q });
  // A source that has gone to fetch something says so instead of returning an
  // empty list: "nothing matches" and "not read yet" are different answers,
  // and the second one changes by itself a moment later.
  if (got && !Array.isArray(got)) {
    rows = [];
    index = 0;
    renderFoot(null);
    el.list.innerHTML = `<li class="palette-empty">${escapeHTML(got.notice || "")}</li>`;
    return;
  }

  renderFoot(got.find((e) => e.pinned) || null);
  const entries = got.filter((e) => !e.pinned && (!kind || e.kind === kind));
  rows = entries
    .map((e) => {
      // The subtitle is searched too, at a discount: a project is found by its
      // name as readily as by its key, and an object by its type.
      // A source that did its own matching says so with a rank of its own, and
      // keeps its order. The code search is the case: it matched inside a
      // recipe's source, which is not on the row, so scoring the row's text
      // against the query would rank an answer by a string it never searched —
      // and drop the ones whose name happens not to contain the query at all.
      if (e.rank != null) {
        return { entry: e, rank: e.rank, span: null, subSpan: null };
      }
      const onLabel = match(e.label, q);
      const onSub = e.sub ? match(e.sub, q) : NONE;
      const best = Math.max(onLabel.score, onSub.score * 0.6);
      return {
        entry: e,
        rank: best * (e.weight || 1),
        span: onLabel.score > 0 ? onLabel.span : null,
        subSpan: onSub.score > 0 ? onSub.span : null,
      };
    })
    .filter((r) => r.rank > 0)
    .sort((a, b) => b.rank - a.rank)
    .slice(0, 200);
  // Grouped by kind, the groups in the order their best row earned, so that a
  // heading appears once: ranked alone, datasets and recipes interleave and
  // the list reads "Datasets, Recipes, Datasets" — three lists of things that
  // are only two kinds.
  const order = [];
  for (const r of rows) if (!order.includes(r.entry.kind)) order.push(r.entry.kind);
  rows.sort((a, b) => order.indexOf(a.entry.kind) - order.indexOf(b.entry.kind));
  index = 0;

  if (!rows.length) {
    const k = BY_KIND.get(kind);
    el.list.innerHTML = `<li class="palette-empty">${escapeHTML(k ? k.empty : tr("Nothing matches", "Rien ne correspond"))}</li>`;
    return;
  }

  let group = null;
  const html = [];
  for (const [i, r] of rows.entries()) {
    const e = r.entry;
    if (e.kind !== group) {
      group = e.kind;
      html.push(`<li class="palette-group">${escapeHTML(BY_KIND.get(group)?.label || "")}</li>`);
    }
    html.push(`<li role="option" aria-selected="${i === index}" data-i="${i}" data-kind="${escapeHTML(e.kind)}">
      <span class="key">${mark(e.label, r.span)}</span>
      <span class="name">${mark(e.sub || "", r.subSpan)}</span>
      ${e.hint ? `<kbd class="kbd-hint">${escapeHTML(e.hint)}</kbd>` : ""}
    </li>`);
  }
  el.list.innerHTML = html.join("");
}

function renderFoot(entry) {
  pinned = entry;
  el.foot.hidden = !entry;
  if (!entry) return;
  el.foot.innerHTML = tr(`<span class="key">${escapeHTML(entry.label)}</span>
    <span class="name">${escapeHTML(entry.sub || "")}</span>
    <kbd class="kbd-hint">⇧ Enter</kbd>`, `<span class="key">${escapeHTML(entry.label)}</span>
    <span class="name">${escapeHTML(entry.sub || "")}</span>
    <kbd class="kbd-hint">⇧ Entrée</kbd>`);
}

// The chips say which kind is in force and how to ask for each one. The sigil
// is on the chip because the chip is where someone learns it.
function renderKinds(active) {
  el.kinds.innerHTML =
    `<button class="seg-btn" type="button" data-kind="" aria-pressed="${active === null}"><span>${tr("All", "Tout")}</span></button>` +
    KINDS.map((k) =>
      `<button class="seg-btn" type="button" data-kind="${k.kind}" aria-pressed="${active === k.kind}"
        title="${escapeHTML(tr(`Type ${k.sigil} at the start of the search`, `Taper ${k.sigil} en tête de la recherche`))}">
        <kbd class="palette-sigil">${escapeHTML(k.sigil)}</kbd><span>${escapeHTML(k.label)}</span></button>`
    ).join("");
}

// mark underlines the part that matched, when the match said which part: a
// run of the text, typo included, so that it is obvious why a row is in the
// list — and it matters most for the rows that are there despite a mistake.
function mark(text, span) {
  if (!span) return escapeHTML(text);
  const [a, b] = span;
  return (
    escapeHTML(text.slice(0, a)) +
    "<mark>" +
    escapeHTML(text.slice(a, b)) +
    "</mark>" +
    escapeHTML(text.slice(b))
  );
}

function move(delta) {
  if (!rows.length) return;
  index = (index + delta + rows.length) % rows.length;
  const items = el.list.querySelectorAll("li[data-i]");
  items.forEach((li, i) => li.setAttribute("aria-selected", String(i === index)));
  items[index]?.scrollIntoView({ block: "nearest" });
}

// Tab walks the kinds in the order the chips show them, and back with Shift.
// It is the key that does nothing useful in a field of its own, and a hand
// that is typing should not have to leave the keyboard to narrow.
function cycleKind(delta) {
  const { kind } = parse(el.input.value);
  const order = [null, ...KINDS.map((k) => k.kind)];
  const at = order.indexOf(kind);
  setKind(order[(at + delta + order.length) % order.length]);
}

function choose(entry = rows[index]?.entry) {
  if (!entry) return;
  // Closed before the action runs, not after: half of these open a panel of
  // their own, and a palette still up over it would be a palette the next
  // keystroke belongs to.
  closePalette(false);
  // As a morph: an entry that opens a panel over the one on the right turns
  // it into that panel, as the button in the panel itself would.
  morph(() => entry.run());
}

// ---- wiring ----

el.input.addEventListener("input", () => render(el.input.value));
el.input.addEventListener("keydown", (e) => {
  // Tab by its code: WebKitGTK names Maj+Tab "Unidentified" (see codekeys.js).
  switch (e.code === "Tab" ? "Tab" : e.key) {
    case "ArrowDown": e.preventDefault(); move(1); break;
    case "ArrowUp": e.preventDefault(); move(-1); break;
    case "Tab": e.preventDefault(); cycleKind(e.shiftKey ? -1 : 1); break;
    case "Enter": e.preventDefault(); choose(e.shiftKey ? pinned : undefined); break;
    case "Escape": e.preventDefault(); e.stopPropagation(); closePalette(); break;
  }
});
el.kinds.addEventListener("click", (e) => {
  const btn = e.target.closest("button[data-kind]");
  if (btn) setKind(btn.dataset.kind || null);
});
el.foot.addEventListener("click", () => choose(pinned));
el.list.addEventListener("click", (e) => {
  const li = e.target.closest("li[data-i]");
  if (!li) return;
  index = Number(li.dataset.i);
  choose();
});
el.panel.addEventListener("click", (e) => {
  if (e.target === el.panel) closePalette();
});
