// The marks the SQL linter puts in the code: an underline under the words a
// remark is about, a colour on the line's number, and the remark itself in a
// card when the pointer rests on the words or the caret is in them.
//
// What is read, and what it is worth, is computed in Go (dss/sqllint.go) and
// arrives as ranges of the text. This module only draws them and asks again
// when the typing stops. The recipe editor and the console share it; the two
// differ in what they pass as `context`, which the server uses to decide which
// rules apply.
//
// A run the database refused puts its marks on the same layer: where the
// message points, read back onto the text in Go (dss/sqlerror.go). They are
// kept apart from the remarks — a new reading does not replace them — and go
// as the remarks do, when an edit touches their words or the next run starts.
//
// The underline is its own layer, laid out like the coloured copy — same text,
// same metrics, a transparent ink — so that it lines up by construction. A
// text area cannot underline a part of its text, and putting the marks inside
// the coloured copy would mean cutting its tokens at every range.

import { tr } from "./i18n.js";
import { apiPost, escapeHTML } from "./api.js";
import { markGutter } from "./gutter.js";

// The wait after the last keystroke. Long enough that a word being typed is
// not read half-written, short enough that the marks are there when the eyes
// come back to the code.
const SETTLE_MS = 350;
// The pointer has to rest: a card that follows the mouse across the code would
// be a card on everything.
const HOVER_MS = 280;
// A caret that moves because of typing is not asking what is under it.
const TYPING_MS = 500;

let tip = null;

function tipElement() {
  if (tip) return tip;
  tip = document.createElement("div");
  tip.className = "lint-tip";
  tip.setAttribute("role", "tooltip");
  tip.hidden = true;
  document.body.appendChild(tip);
  return tip;
}

// wireLint returns { refresh, clear, setError, revealError }: refresh reads
// the text now, to call after it is set from code (typing is heard by itself);
// clear forgets the marks, for when the field is about to show something else;
// setError and revealError put a refused run's marks in the code and the
// caret on them.
export function wireLint({ code, hl, gutter, context, type = () => "", inputs = () => [], enabled = () => true }) {
  const layer = document.createElement("pre");
  layer.className = "editor-code editor-highlight editor-lint";
  layer.setAttribute("aria-hidden", "true");
  layer.appendChild(document.createElement("code"));
  hl.after(layer);

  let notes = [];
  // A refused run's marks, and what is painted: the two lists in one, in the
  // order of the text, which is what the spans' indexes are about.
  let errors = [];
  let painted = [];
  // The text the ranges are about. Typing shifts them against it, so that a
  // mark stays on its words between the keystroke and the next reading.
  let text = "";
  let ticket = 0;
  let timer = 0;
  let hoverTimer = 0;
  let hideTimer = 0;
  let typedAt = 0;
  let shown = null; // the note indexes the card is about

  function paint() {
    painted = errors.length ? [...notes, ...errors].sort((a, b) => a.from - b.from) : notes;
    const html = marksHTML(text, painted);
    if (layer.dataset.html !== html) {
      layer.dataset.html = html;
      layer.firstElementChild.innerHTML = html;
    }
    const levels = new Map();
    for (const n of painted) {
      if (RANK[n.level] > RANK[levels.get(n.line)] || !levels.has(n.line)) levels.set(n.line, n.level);
    }
    markGutter(gutter, levels);
    sync();
  }

  // Moved by what the text area reports, like the coloured copy.
  function sync() {
    layer.firstElementChild.style.transform = `translate(${-code.scrollLeft}px, ${-code.scrollTop}px)`;
  }

  async function refresh() {
    clearTimeout(timer);
    const mine = ++ticket;
    if (!enabled()) {
      clear();
      return;
    }
    const sent = code.value;
    try {
      const res = await apiPost("/api/sql/lint", { code: sent, type: type(), context, inputs: inputs() });
      // Typed since: the request that follows will say, and these ranges are
      // about text that is gone.
      if (mine !== ticket || code.value !== sent) return;
      notes = res.notes || [];
      text = sent;
    } catch {
      // A reading that fails leaves the marks as they were: they are advice.
      return;
    }
    paint();
    caretCard();
  }

  function clear() {
    ticket++;
    clearTimeout(timer);
    hideCard();
    if (!notes.length && !errors.length && !layer.dataset.html) return;
    notes = [];
    errors = [];
    text = code.value;
    paint();
  }

  // setError marks where a refused run points: `marks` are ranges of `of`,
  // the text as it was sent, moved onto the text as it is now. No marks
  // takes the last ones away.
  function setError(marks = [], message = "", of = code.value) {
    let next = marks.map((m) => ({ ...m, level: "error", rule: tr("refused by the database", "refusé par la base"), message }));
    if (of !== code.value) next = shift(next, of, code.value);
    if (!next.length && !errors.length) return;
    if (text !== code.value) {
      notes = shift(notes, text, code.value);
      text = code.value;
    }
    errors = next;
    hideCard();
    paint();
  }

  // revealError puts the caret on the first of a refused run's marks, the
  // line in view: the card then opens as it does for a caret in any mark.
  function revealError() {
    const e = errors[0];
    if (!e) return;
    code.focus({ preventScroll: true });
    code.setSelectionRange(e.from, e.from);
    const lh = parseFloat(getComputedStyle(code).lineHeight) || 20;
    const top = (e.line - 1) * lh;
    if (top < code.scrollTop || top + lh > code.scrollTop + code.clientHeight) {
      code.scrollTop = Math.max(0, top - code.clientHeight / 3);
    }
  }

  code.addEventListener("input", () => {
    typedAt = performance.now();
    hideCard();
    if (notes.length || errors.length) {
      notes = shift(notes, text, code.value);
      errors = shift(errors, text, code.value);
      text = code.value;
      paint();
    } else {
      text = code.value;
    }
    clearTimeout(timer);
    timer = setTimeout(refresh, SETTLE_MS);
  });
  code.addEventListener("scroll", () => {
    sync();
    hideCard();
  });
  code.addEventListener("blur", hideCard);
  code.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && shown && !tip.hidden) {
      hideCard();
      // The card was the thing to close: the panel stays.
      e.preventDefault();
      e.stopPropagation();
    }
  });

  // ---- the card ----

  function spans() {
    return layer.querySelectorAll(".lm");
  }

  // overMark is the mark under a point of the screen. The rects come from the
  // layer's own spans — real boxes, whatever the font, the tabs or the
  // scroll — rather than a column worked out from the pointer.
  function overMark(x, y) {
    for (const s of spans()) {
      for (const r of s.getClientRects()) {
        if (x >= r.left - 1 && x <= r.right + 1 && y >= r.top && y <= r.bottom) return s;
      }
    }
    return null;
  }

  function showCard(span) {
    const ids = span.dataset.n.split(" ").map(Number);
    const key = ids.join(" ");
    const t = tipElement();
    if (shown === key && !t.hidden) return;
    shown = key;
    // The strongest first: a refusal before the remarks that share its words.
    t.innerHTML = ids.map((i) => painted[i]).filter(Boolean).sort((a, b) => RANK[b.level] - RANK[a.level]).map((n) =>
      `<div class="lt-item lt-${n.level}"><span class="lt-rule">${escapeHTML(n.rule)}</span>${escapeHTML(n.message)}</div>`).join("");
    t.style.left = "0px";
    t.style.top = "0px";
    t.hidden = false;
    const r = span.getClientRects()[0];
    if (!r) {
      hideCard();
      return;
    }
    // Under the words; over them when there is no room, and kept inside the
    // window sideways. It is not transformed, so offsetWidth is its layout
    // size.
    const w = t.offsetWidth, h = t.offsetHeight;
    const left = Math.max(8, Math.min(r.left, window.innerWidth - w - 8));
    const below = r.bottom + 6;
    t.style.left = `${left}px`;
    t.style.top = `${below + h > window.innerHeight - 8 ? Math.max(8, r.top - h - 6) : below}px`;
  }

  function hideCard() {
    clearTimeout(hoverTimer);
    clearTimeout(hideTimer);
    shown = null;
    if (tip) tip.hidden = true;
  }

  // At most once a frame: the hit test reads the layout of every mark.
  let moving = null;
  let lastX = 0, lastY = 0;
  code.addEventListener("mousemove", (e) => {
    const first = !moving;
    moving = { x: e.clientX, y: e.clientY };
    lastX = e.clientX;
    lastY = e.clientY;
    if (!first) return;
    requestAnimationFrame(() => {
      const { x, y } = moving;
      moving = null;
      const span = overMark(x, y);
      clearTimeout(hoverTimer);
      clearTimeout(hideTimer);
      if (span) {
        hoverTimer = setTimeout(() => showCard(span), tip && !tip.hidden ? 0 : HOVER_MS);
      } else if (shown) {
        hideTimer = setTimeout(restCard, 120);
      }
    });
  });
  code.addEventListener("mouseleave", () => {
    clearTimeout(hoverTimer);
    hideTimer = setTimeout(restCard, 120);
  });

  // The caret in the words asks the same question as the pointer on them. Not
  // while typing, which would put a card on every JOIN before its ON is
  // written.
  // The card the caret asks for, or none. Where the pointer's card goes when the
  // pointer leaves: the caret may still be on words of its own.
  function restCard() {
    if (document.activeElement === code && code.selectionStart === code.selectionEnd
        && performance.now() - typedAt >= TYPING_MS) {
      const at = code.selectionStart;
      // The span that says the most about the caret: where a remark and a
      // refused run's mark overlap, the stretch both cover, not the edge of
      // one of them.
      const under = new Set();
      painted.forEach((n, i) => { if (n.from <= at && at <= n.to) under.add(String(i)); });
      let span = null, best = 0;
      if (under.size) {
        for (const s of spans()) {
          const k = s.dataset.n.split(" ").filter((i) => under.has(i)).length;
          if (k > best) [span, best] = [s, k];
        }
      }
      if (span) {
        showCard(span);
        return;
      }
    }
    hideCard();
  }
  // A caret that moved to nothing leaves a card the pointer opened alone.
  function caretCard() {
    if (document.activeElement === code && !hovering()) restCard();
  }
  const hovering = () => code.matches(":hover") && !!overMark(lastX, lastY);
  document.addEventListener("selectionchange", caretCard);
  // The rules are a setting: an editor left open under the settings sheet is
  // read again when they are saved.
  document.addEventListener("legato:sql-prefs", refresh);

  return { refresh, clear, setError, revealError };
}

// How strong a level is, for the line's number and for a span two remarks
// share.
const RANK = { info: 0, warn: 1, error: 2 };

// marksHTML is the text with a span around every stretch a remark covers. Two
// remarks on the same words are one span that names both, and the stronger
// level wins.
export function marksHTML(text, notes) {
  if (!notes.length) return "";
  const markOf = (on, body) => {
    // Blanks are a background, not an underline: an underline under spaces at
    // the end of a line is the one nobody sees.
    const blank = on.every((i) => notes[i].rule === "whitespace");
    const level = on.map((i) => notes[i].level).reduce((a, b) => (RANK[b] > RANK[a] ? b : a), "info");
    return `<span class="lm lm-${level}${blank ? " lm-ws" : ""}" data-n="${on.join(" ")}">${body}</span>`;
  };
  // Ranges that do not meet — nearly always — are cut in one pass; the sweep
  // below is for the ones that do, and is quadratic in what it finds.
  if (notes.every((n, i) => n.from < n.to && (!i || notes[i - 1].to <= n.from))) {
    let out = "", at = 0;
    notes.forEach((n, i) => {
      out += escapeHTML(text.slice(at, n.from)) + markOf([i], escapeHTML(text.slice(n.from, n.to)));
      at = n.to;
    });
    return out + escapeHTML(text.slice(at)) + "\n";
  }
  const cuts = new Set([0, text.length]);
  for (const n of notes) {
    cuts.add(Math.min(n.from, text.length));
    cuts.add(Math.min(n.to, text.length));
  }
  const points = [...cuts].sort((a, b) => a - b);
  let out = "";
  for (let k = 0; k + 1 < points.length; k++) {
    const a = points[k], b = points[k + 1];
    const on = [];
    notes.forEach((n, i) => {
      if (n.from <= a && n.to >= b) on.push(i);
    });
    const body = escapeHTML(text.slice(a, b));
    out += on.length ? markOf(on, body) : body;
  }
  return out + "\n";
}

// shift moves the ranges of `before` onto `after`. The edit is the stretch
// between the text the two share at their start and at their end; a range
// before it stays, one after it moves by what the edit added, and one it
// touches is dropped — its words are not the ones that were read.
export function shift(notes, before, after) {
  let p = 0;
  const max = Math.min(before.length, after.length);
  while (p < max && before.charCodeAt(p) === after.charCodeAt(p)) p++;
  let s = 0;
  while (s < max - p && before.charCodeAt(before.length - 1 - s) === after.charCodeAt(after.length - 1 - s)) s++;
  const delta = after.length - before.length;
  const tail = before.length - s;
  const lines = count(after) - count(before);
  const out = [];
  for (const n of notes) {
    if (n.to <= p) out.push(n);
    else if (n.from >= tail) out.push({ ...n, from: n.from + delta, to: n.to + delta, line: n.line + lines });
  }
  return out;
}

function count(text) {
  let n = 0;
  for (let i = text.indexOf("\n"); i >= 0; i = text.indexOf("\n", i + 1)) n++;
  return n;
}
