// The width of the right-hand slot, dragged by hand.
//
// The inspector is not in this, and that is the point: what it shows is bounded
// and knowable — fields, a column list, a scenario's steps — so it is for the
// panel to take the width it needs, which is what `inspector-wide` already
// does. A grip there would ask someone to set by hand what the panel can work
// out for itself.
//
// Code is not bounded. A SQL query with three levels of CASE has no ideal width
// known in advance, and the original `min(52vw, 660px)` caps it: on a 2560px
// screen it hands out 660 and leaves the rest. It is the one place where only
// the person reading knows how much they want.
//
// One width for every panel that carries code, not one per panel: whoever
// widens the editor wants the diff wide too, and four remembered widths are
// four things to drift apart.

import { getPref, setPref } from "./prefs.js";

const KEY = "legato.slot";
// The floor is the content's, not a taste: below it the line numbers and the
// code no longer sit side by side.
const MIN = 360;
// What is left to the flow. A panel that covers everything leaves a window that
// is no longer a flow client.
const KEEP = 360;
// The panel sits at `right: 10px`; the grip is on its left edge.
const EDGE = 10;

// Everything that occupies the right-hand slot. They are not all resizable, but
// they all cover the canvas there, and that is what framing has to know.
//
// #job-panel is deliberately not among them: it is the one panel anchored on the
// *left*, and counting it here would have shifted the framing to the right —
// away from the side it actually covers.
const PANELS = "#inspector, #editor, #dsettings, #variables, #docs, #compose, #remove, #storage";

// The reference recipe (reference.js) is not an occupant of the seat: it sits
// against the seat's left edge, so it is counted after it and never instead.
const REFERENCE = "#reference";
const REF_KEY = "legato.ref";
// What it has to keep, and the floor under which a line of SQL is not readable.
const REF_MIN = 280;

export function initSlot() {
  apply(stored());
  applyReference(storedReference());

  // One delegated listener rather than one per panel: the grip belongs to the
  // slot and not to each of its occupants, and a rule copied into four panels
  // is a rule that will end up diverging in one of the four.
  document.addEventListener("pointerdown", (e) => {
    const grip = e.target instanceof Element && e.target.closest(".slot-grip");
    if (!grip) return;
    e.preventDefault();
    drag(grip, e);
  });

  document.addEventListener("dblclick", (e) => {
    if (!(e.target instanceof Element) || !e.target.closest(".slot-grip")) return;
    // Going back to the default lives here, on the thing itself, rather than in
    // the settings: what is dragged by hand is put back by one gesture in the
    // same place.
    if (e.target.closest(".slot-grip").dataset.slot === "ref") {
      setPref(REF_KEY, null);
      applyReference(null);
      return;
    }
    setPref(KEY, null);
    apply(null);
  });
}

// slotWidth is what an open panel actually covers, edge included. Read from the
// DOM rather than from what was stored, because the stylesheet's `max-width`
// may have cut it down and it is the displayed value that framing needs.
//
// Handed to the view as a function, not called and pushed: see setInsetSource.
export function slotWidth() {
  const seat = seatWidth();
  const ref = document.querySelector(REFERENCE);
  if (!ref || ref.hidden) return seat;
  return Math.max(EDGE, seat) + ref.offsetWidth + EDGE;
}

// seatWidth is what the seat's occupant covers alone: where the reference
// starts.
function seatWidth() {
  let widest = 0;
  for (const panel of document.querySelectorAll(PANELS)) {
    if (panel.hidden) continue;
    widest = Math.max(widest, panel.offsetWidth);
  }
  return widest ? widest + EDGE * 2 : 0;
}

// watchSlot tells `fn` how much of the right the panels cover, now and each time
// that changes: a panel opens or closes, or is pulled wider. For what sits on
// the canvas and has to stop at the panel's edge rather than go under it. The
// second argument is the seat alone, for what sits against it.
export function watchSlot(fn) {
  const panels = document.querySelectorAll(`${PANELS}, ${REFERENCE}`);
  const tell = () => fn(slotWidth(), seatWidth());
  const opened = new MutationObserver(tell);
  const sized = new ResizeObserver(tell);
  for (const panel of panels) {
    opened.observe(panel, { attributes: true, attributeFilter: ["hidden"] });
    sized.observe(panel);
  }
  tell();
}

function stored() {
  const n = Number(getPref(KEY));
  return Number.isFinite(n) && n >= MIN ? n : null;
}

function storedReference() {
  const n = Number(getPref(REF_KEY));
  return Number.isFinite(n) && n >= REF_MIN ? n : null;
}

// apply writes the width as a variable and never onto a panel: that is what
// makes it shared, and what leaves the stylesheet the last word on the bounds —
// `max-width: calc(100vw - KEEP)` handles a window that shrinks, with no
// listener at all.
function apply(px) {
  const root = document.documentElement;
  if (px) root.style.setProperty("--slot-w", `${Math.round(px)}px`);
  else root.style.removeProperty("--slot-w");
}

// The reference has a width of its own: it holds one recipe to read, not the
// code being worked in, and the two would not both fit at the editor's.
function applyReference(px) {
  const root = document.documentElement;
  if (px) root.style.setProperty("--ref-w", `${Math.round(px)}px`);
  else root.style.removeProperty("--ref-w");
}

function drag(grip, start) {
  const ref = grip.dataset.slot === "ref";
  // The reference's right edge is wherever the seat ends, not the window's.
  const right = ref ? parseFloat(grip.parentElement.style.getPropertyValue("--ref-r")) || EDGE : EDGE;
  // Without this, dragging selects the code under the cursor, and the cursor
  // flips back to a text bar the moment it leaves the six-pixel grip.
  document.body.classList.add("slot-dragging");
  // Capture is a convenience, not the mechanism: it throws when there is no
  // active pointer, and the listeners are on the window so that the drag keeps
  // working when it does — and when the cursor leaves the panel, which is the
  // normal case since one drags leftwards.
  try { grip.setPointerCapture(start.pointerId); } catch { /* without capture */ }

  const move = (e) => {
    const want = window.innerWidth - e.clientX - right;
    if (ref) {
      applyReference(Math.max(REF_MIN, Math.min(window.innerWidth - right - KEEP, want)));
      return;
    }
    const max = window.innerWidth - KEEP;
    apply(Math.max(MIN, Math.min(max, want)));
  };
  const stop = () => {
    document.body.classList.remove("slot-dragging");
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", stop);
    window.removeEventListener("pointercancel", stop);
    const px = parseInt(document.documentElement.style.getPropertyValue(ref ? "--ref-w" : "--slot-w"), 10);
    if (px) setPref(ref ? REF_KEY : KEY, px);
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", stop);
  window.addEventListener("pointercancel", stop);
}
