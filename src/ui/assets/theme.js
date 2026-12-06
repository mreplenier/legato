// Theme switching.
//
// Which theme a window opens in is a setting (Settings → Appearance): light,
// dark, the system's, or — the default — whichever the toggle last chose. Light
// when nothing was ever chosen: it used to follow the OS, which is what
// WebView2 reports from the Windows app theme, and that made the default depend
// on a setting most people have never opened. Following the system is still on
// offer; it is just something you ask for.
//
// The toggle changes the window you are in, and is remembered as "the last
// chosen". The setting is read by the server into <html data-start-theme>, and
// the first stamping happens in the inline script in index.html, before the
// page paints. This module owns everything after that.

import { getPref, setPref } from "./prefs.js";

const KEY = "legato.theme";

const listeners = [];
const systemDark = matchMedia("(prefers-color-scheme: dark)");

// The theme a window opens in, as the setting says.
function startTheme() {
  const start = document.documentElement.dataset.startTheme;
  if (start === "light" || start === "dark") return start;
  if (start === "system") return systemDark.matches ? "dark" : "light";
  return remembered();
}

function remembered() {
  const v = getPref(KEY);
  return v === "dark" || v === "light" ? v : "light";
}

// theme is the one on screen.
export function theme() {
  return document.documentElement.dataset.theme === "dark" ? "dark" : "light";
}

// toggleTheme switches to the opposite of what is on screen: you see what you
// get, and one click changes it.
export function toggleTheme() {
  const next = theme() === "dark" ? "light" : "dark";
  setPref(KEY, next);
  toggled = true;
  reveal(() => apply(next));
}

// reveal plays the change of theme as a circle growing from the button, the new
// theme painted over the old one. Only the gesture gets it: a theme that
// follows the system or a saved setting just changes. A running panel morph is
// left alone too, since a second view transition would cut it short and the
// panel would snap to its end.
//
// The old half of a view transition is a still picture, so a canvas captured
// in it would freeze — a lineage would stop pulsing on the side the circle has
// not reached. So the page is captured in two parts (app.css): the canvas, kept
// live, which paints both themes itself split by the circle (flow.js), and
// everything else, cut by the same circle and laid over it. Both edges are
// read from one clock, on the main thread: an edge left to the compositor runs
// a frame or two ahead of what a canvas can paint, and the gap between the two
// shows as a band.
function reveal(update) {
  const root = document.documentElement;
  const btn = document.getElementById("theme-btn");
  if (!document.startViewTransition || !btn || root.classList.contains("morphing") ||
      root.classList.contains("popping") ||
      matchMedia("(prefers-reduced-motion: reduce)").matches) {
    update();
    return;
  }
  // A second click mid-wipe starts from the theme it lands on.
  running?.skipTransition();
  const b = btn.getBoundingClientRect();
  const x = b.left + b.width / 2, y = b.top + b.height / 2;
  const radius = Math.hypot(Math.max(x, innerWidth - x), Math.max(y, innerHeight - y));
  // The clock is an animation that changes nothing: the transition lasts as
  // long as it does, and its eased progress is the radius. Animations advance
  // once per frame, before anything paints, so whoever reads it in a frame —
  // the page's mask here, the canvas in flow.js — reads the same circle.
  let clock = null;
  const wipe = { x, y, r: () => (clock ? radius * (clock.effect.getComputedTiming().progress ?? 1) : 0) };
  root.style.setProperty("--wipe-at", `${x}px ${y}px`);
  // Closed before the old picture is taken: until the clock starts, the canvas
  // and the new page must both show the old theme only.
  root.style.setProperty("--wipe-r", "0px");
  root.dataset.wipe = "";
  for (const fn of wipeListeners) fn(wipe);
  // apply() recolours the canvas through the listeners, so it has to run inside
  // the callback, where the canvas paints the new palette inside a circle that
  // is still empty.
  const vt = document.startViewTransition(update);
  running = vt;
  vt.ready.then(() => {
    clock = root.animate({ opacity: [1, 1] }, {
      duration: 450, easing: "cubic-bezier(0.3, 0, 0.2, 1)",
      pseudoElement: "::view-transition-group(wipe-page)",
    });
    const tick = () => {
      if (running !== vt) return;
      root.style.setProperty("--wipe-r", `${wipe.r()}px`);
      if (clock.playState === "running") requestAnimationFrame(tick);
    };
    tick();
  }, () => {});
  vt.finished.finally(() => {
    if (running !== vt) return;
    running = null;
    delete root.dataset.wipe;
    root.style.removeProperty("--wipe-at");
    root.style.removeProperty("--wipe-r");
    for (const fn of wipeListeners) fn(null);
  });
}

// running is the wipe on screen, so that the end of one cut short by the next
// does not tear down what the next has set up.
let running = null;

// onWipe tells flow.js when a wipe starts — its centre, and its radius as of
// the current frame — and, with null, when it is over.
const wipeListeners = [];
export function onWipe(fn) {
  wipeListeners.push(fn);
}

// toggled says the toggle has been used in this window, after which a change
// of the system's theme no longer overrides what was chosen here.
let toggled = false;

// setStartTheme takes a newly saved setting. A fixed theme or the system's
// applies at once — that is what saving it is for; "the last chosen" leaves the
// window as it is, since what is on screen is the last chosen.
export function setStartTheme(start) {
  start = start || "";
  // Every save of the settings comes through here, and one that did not touch
  // the theme must not undo a toggle made since the window opened.
  if (start === (document.documentElement.dataset.startTheme || "")) return;
  document.documentElement.dataset.startTheme = start;
  toggled = false;
  if (start) apply(startTheme());
}

export function onThemeChange(fn) {
  listeners.push(fn);
}

export function initTheme() {
  const t = startTheme();
  apply(t);
  systemDark.addEventListener("change", () => {
    if (document.documentElement.dataset.startTheme === "system" && !toggled) apply(startTheme());
  });
  return t;
}

function apply(next) {
  // The colours of every control change on the same frame: a control that
  // eases its background (the search field, the buttons) would otherwise be
  // caught halfway while its neighbours have already switched. The class stays
  // a moment (a timer, not a frame: a hidden window runs no frames), long enough for the new styles to be computed without
  // transitions, and goes before any hover that follows.
  const root = document.documentElement;
  root.classList.add("theme-switching");
  setTimeout(() => root.classList.remove("theme-switching"), 100);
  root.dataset.theme = next;
  syncWindowChrome(next);
  for (const fn of listeners) fn(next);
}

// What frames the page is painted outside it. A Chromium app window takes its
// title bar's colour from the theme-color meta, read again whenever it
// changes; a native window (window.js) is told, for its border, its shadow and
// what it shows before the page has painted. In a browser tab there is no frame
// of ours to repaint, and that is the normal case rather than a failure.
function syncWindowChrome(next) {
  let meta = document.querySelector('meta[name="theme-color"]');
  if (!meta) {
    meta = document.createElement("meta");
    meta.name = "theme-color";
    document.head.append(meta);
  }
  // The colour comes from the token, so the frame follows the scale when it
  // moves; reading it right after data-theme changed already sees the new one.
  meta.content = getComputedStyle(document.documentElement).getPropertyValue("--bg").trim();

  window.legatoHost?.send("theme:" + next);
}
