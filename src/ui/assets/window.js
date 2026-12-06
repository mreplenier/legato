import { tr } from "./i18n.js";
// The window's own controls, for a native window that has no title bar.
//
// A native host (internal/window) injects window.legatoHost before any of this
// page's scripts; a browser tab or a Chromium app window has none, and then
// nothing here does anything. With one, the page takes over what a title bar
// did: the three buttons, an island in the top bar like the others; moving the
// window, from the gaps between the bar's islands, which in a tab pan the
// canvas; the window menu on a right click there; and the links meant for a
// window of their own, which go to the default browser instead of opening a
// second, bare WebView.

const host = window.legatoHost;

// What may lie over the band of the top bar. A press there belongs to that
// surface and not to the window: the islands, and the overlays that cover the
// whole page — a sheet's scrim, the palette — which a press must still close.
const SURFACES = ".island, .search, .jobs-wrap, .jobs-panel, .menu, .palette, .sheet, .col-card, .toast, aside";

// How far down from its top the window resizes, where the host keeps no border
// of its own there. The islands start 10 px down, so the strip never covers one.
const EDGE = 5;
const CORNER = 8;

// How long a close that would lose work stays armed, as the other armed
// buttons do (runner.js).
const ARM_MS = 6000;

const inside = (r, x, y) => x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3];

// region is where a press moves the window, in CSS pixels: the band of the top
// bar, full width, minus every surface over it.
function region() {
  const bar = document.querySelector(".topbar");
  const holes = [];
  for (const el of document.querySelectorAll(SURFACES)) {
    // getClientRects is empty for what is not displayed, `hidden` included;
    // offsetParent would also say so of every fixed overlay that is showing.
    if (!el.getClientRects().length) continue;
    const b = el.getBoundingClientRect();
    holes.push([Math.floor(b.left), Math.floor(b.top), Math.ceil(b.width), Math.ceil(b.height)]);
  }
  const bottom = bar ? Math.round(bar.getBoundingClientRect().bottom) : 0;
  return { band: [0, 0, innerWidth, bottom], holes };
}

function movesWindow(x, y) {
  const r = region();
  return inside(r.band, x, y) && !r.holes.some((h) => inside(h, x, y));
}

// edgeAt names the edge a press at (x, y) resizes from, or "".
function edgeAt(x, y) {
  if (!(host.edges || []).includes("top") || host.state.maximized || y >= EDGE) return "";
  if (x < CORNER) return "top-left";
  if (x >= innerWidth - CORNER) return "top-right";
  return "top";
}

// GTK catches presses before WebKit does, from the region the page reports:
// it is sent again whenever something that could change it has moved, and only
// when it did change, since most mutations of the page leave the bar alone.
function reportRegion() {
  let queued = false;
  let last = "";
  const send = () => {
    queued = false;
    const r = JSON.stringify(region());
    if (r === last) return;
    last = r;
    host.send("region:" + r);
  };
  const queue = () => {
    if (queued) return;
    queued = true;
    requestAnimationFrame(send);
  };
  new MutationObserver(queue).observe(document.body, {
    subtree: true, childList: true, attributes: true, attributeFilter: ["hidden", "class", "style"],
  });
  addEventListener("resize", queue);
  // A panel that slides in is somewhere new only once it has stopped.
  document.addEventListener("transitionend", queue, true);
  document.addEventListener("animationend", queue, true);
  queue();
}

// Elsewhere the page sees the press and asks for the move. The canvas pans from
// a pointerdown, so that is stopped in the gaps; the move itself is asked on the
// mousedown, whose detail counts the clicks of a double-click.
function moveFromPage() {
  addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    if (edgeAt(e.clientX, e.clientY) || movesWindow(e.clientX, e.clientY)) e.stopImmediatePropagation();
  }, true);
  addEventListener("mousedown", (e) => {
    if (e.button !== 0) return;
    const edge = edgeAt(e.clientX, e.clientY);
    if (!edge && !movesWindow(e.clientX, e.clientY)) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    if (edge) host.send("resize:" + edge);
    else host.send(e.detail === 2 ? "max" : "drag");
  }, true);
  // The canvas answers clicks and double-clicks of its own (select, fit), and
  // the press that started them was the window's.
  for (const type of ["click", "dblclick"]) {
    addEventListener(type, (e) => {
      if (movesWindow(e.clientX, e.clientY)) e.stopImmediatePropagation();
    }, true);
  }
}

// A link meant for another window opens in the default browser: a WebView has
// no tabs, and DSS is a site one reads in one.
function openOutside() {
  const open = (url) => {
    try {
      host.send("open:" + new URL(url, location.href).href);
    } catch {
      // An address that does not parse goes nowhere, as it would in a tab.
    }
  };
  window.open = (url) => {
    if (url) open(String(url));
    return null;
  };
  document.addEventListener("click", (e) => {
    const a = e.target instanceof Element && e.target.closest("a[href]");
    if (!a || a.target !== "_blank") return;
    e.preventDefault();
    open(a.href);
  }, true);
  // A middle click is the request for another window, whatever the link says.
  document.addEventListener("auxclick", (e) => {
    const a = e.button === 1 && e.target instanceof Element && e.target.closest("a[href]");
    if (!a) return;
    e.preventDefault();
    open(a.href);
  }, true);
}

// closeWith builds what a close asks before the window goes, whether it came
// from the page's button or from the system (Alt+F4, the dock, the taskbar).
// The page answers every close at once — stay — so that the host knows it is
// alive and waits for the person rather than forcing the window shut; then
// each guard settles its own work (the editor asks with its sheet: save, drop
// or keep editing), and whatever still holds unsaved work, by the
// beforeunload a tab would have run, arms the close instead of losing it: the
// next close within a few seconds is the choice.
function closeWith({ guards, notify, button }) {
  let armedUntil = 0;
  let running = null;
  const disarm = () => {
    armedUntil = 0;
    button.classList.remove("armed");
    button.title = tr("Close", "Fermer");
  };
  const close = async () => {
    host.send("stay");
    for (const guard of guards) {
      if (!(await guard())) return;
    }
    const ev = new Event("beforeunload", { cancelable: true });
    window.dispatchEvent(ev);
    if (ev.defaultPrevented && Date.now() > armedUntil) {
      armedUntil = Date.now() + ARM_MS;
      button.classList.add("armed");
      button.title = tr("Close without saving", "Fermer sans enregistrer");
      setTimeout(() => { if (Date.now() >= armedUntil) disarm(); }, ARM_MS);
      notify(tr("Changes are not saved: close again to give them up.", "Des modifications ne sont pas enregistrées : fermer encore pour les abandonner."));
      return;
    }
    host.send("close");
  };
  // A second close while the first is still asking is the same question.
  return () => {
    running ??= close().finally(() => { running = null; });
    return running;
  };
}

// WebKitGTK's GTK 4 port binds none of the editing keys that take Ctrl: in a
// text field Ctrl+Z, Ctrl+Maj+Z, Ctrl+Y and Ctrl+A do nothing, while the
// commands themselves work. They are given back here, on Linux only — WebView2
// has them, and on macOS they are the Edit menu's, so a second binding there
// would undo twice. Prevented, the key is not the engine's any more either,
// which keeps it single the day the port binds them.
const TEXT_INPUTS = new Set(["text", "search", "url", "email", "password", "number", "tel"]);

function editingKeys() {
  addEventListener("keydown", (e) => {
    if (!e.ctrlKey || e.altKey || e.metaKey || e.defaultPrevented) return;
    const f = e.target;
    const field = f instanceof HTMLTextAreaElement || (f instanceof HTMLInputElement && TEXT_INPUTS.has(f.type));
    if (!field) return;
    const k = e.key.toLowerCase();
    const cmd = k === "z" ? (e.shiftKey ? "redo" : "undo")
      : e.shiftKey ? null
      : k === "y" ? "redo" : k === "a" ? "selectAll" : null;
    if (!cmd || (f.readOnly && cmd !== "selectAll")) return;
    e.preventDefault();
    if (cmd === "selectAll") f.select();
    else document.execCommand(cmd);
  });
}

// initWindow wires the page to its native window. `guards` are asked in turn
// before the window closes, and resolve to whether it may; `notify` says what
// an armed close is about.
export function initWindow({ guards = [], notify = () => {} } = {}) {
  if (!host) return;
  const root = document.documentElement;
  root.dataset.frame = host.platform;
  root.dataset.frameEdges = (host.edges || []).join(" ");

  const controls = document.getElementById("window-controls");
  const maxBtn = controls.querySelector('[data-window="max"]');
  // The controls stay at the right end of the bar, in the same order, on every
  // platform, macOS included: the window is the app's, not the system's, and
  // reads the same wherever it runs.
  controls.hidden = false;
  host.closing = closeWith({ guards, notify, button: controls.querySelector('[data-window="close"]') });
  controls.addEventListener("click", (e) => {
    const b = e.target.closest("[data-window]");
    if (!b) return;
    if (b.dataset.window === "close") host.closing();
    else host.send(b.dataset.window);
  });

  host.onState = (s) => {
    root.toggleAttribute("data-maximized", !!s.maximized);
    const label = s.maximized ? "Restaurer" : tr("Maximize", "Agrandir");
    maxBtn.title = label;
    maxBtn.setAttribute("aria-label", label);
  };
  host.onState(host.state);

  if (host.hitTest === "region") reportRegion();
  else moveFromPage();
  addEventListener("contextmenu", (e) => {
    if (!movesWindow(e.clientX, e.clientY)) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    host.send("menu");
  }, true);
  openOutside();
  if (host.platform === "linux") editingKeys();
  host.send("ready");
}
