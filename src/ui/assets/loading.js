// What the project is still reading in the background, beside the zoom.
//
// Opening a project starts readings nobody has asked for yet — every dataset's
// metrics, every object's Git history, the scenarios, the column index — so
// that the first click answers at once. Until they land, a panel opens with
// half its lines, and without a word about them that reads as a bug. The
// server counts its own readings as they go (/api/flow/loading, which costs no
// request to DSS); the page's own are tracked here by their promise.
//
// The box is there while something runs, and stays afterwards only when part
// of it could not be read: an impasse is said where it happened, never folded
// away with the rest.

import { tr } from "./i18n.js";
import { api, escapeHTML } from "./api.js";
import { closeOnOutside } from "./dismiss.js";

// POLL is how often the counters are read while something runs. In-memory on
// the server, so cheap; slower than this and a short reading is never seen
// moving.
const POLL = 400;

// LINGER is how long "loaded" stays once everything went well: long enough to
// be read as an end rather than a flicker, short enough not to sit there.
const LINGER = 2200;

const el = {};
let run = null;

export function initLoading() {
  for (const id of ["loading", "loading-btn", "loading-text", "loading-arc", "loading-pop"]) {
    el[id.replace(/-(\w)/g, (_, c) => c.toUpperCase())] = document.getElementById(id);
  }
  el.loadingBtn.addEventListener("click", () => setOpen(el.loadingPop.hidden));
  closeOnOutside({
    isOpen: () => !el.loadingPop.hidden,
    inside: "#loading",
    close: () => setOpen(false),
  });
}

function setOpen(open) {
  el.loadingPop.hidden = !open;
  el.loadingBtn.setAttribute("aria-expanded", String(open));
  if (open) renderPop();
  // Closed on a run that ended well: the box was only kept for the panel.
  else if (el.loading.dataset.state === "done") el.loading.hidden = true;
}

// startLoading follows the readings of a project just opened. The previous
// project's are dropped: what it still reads is no longer about this screen.
export function startLoading(instance, project) {
  if (run) clearTimeout(run.timer);
  run = { instance, project, server: [], local: new Map(), seenRunning: false, timer: 0, error: "" };
  poll(run);
}

// trackLoading adds one of the page's own readings to the current project's.
export function trackLoading(id, label, promise) {
  const r = run;
  if (!r) return;
  const task = { id, label, running: true, done: 0, total: 1, started: performance.now(), elapsedMs: 0 };
  r.local.set(id, task);
  const end = (note) => {
    if (run !== r || r.local.get(id) !== task) return;
    task.running = false;
    task.elapsedMs = Math.round(performance.now() - task.started);
    task.done = 1;
    if (note) { task.failed = 1; task.note = note; }
    render(r);
    // The server's readings may all be over already, and nothing else would
    // notice this one finishing.
    if (!r.timer) poll(r);
  };
  promise.then(() => end(""), (err) => end(err?.message || String(err)));
  render(r);
}

async function poll(r) {
  r.timer = 0;
  try {
    const res = await api("/api/flow/loading", { instance: r.instance, project: r.project });
    if (run !== r) return;
    r.server = res.tasks || [];
    r.error = "";
  } catch (err) {
    if (run !== r) return;
    // The counters themselves unreadable: said, and the polling stops rather
    // than hammering a server that is not answering.
    r.error = tr(`Reading state unreadable: ${err.message}`, `État des lectures illisible : ${err.message}`);
    render(r);
    return;
  }
  render(r);
  if (tasks(r).some((t) => t.running)) r.timer = setTimeout(() => poll(r), POLL);
}

function tasks(r) {
  return [...r.server, ...r.local.values()];
}

function render(r) {
  if (run !== r) return;
  const all = tasks(r);
  const running = all.some((t) => t.running);
  const failed = all.filter((t) => t.failed || t.note);
  if (running) r.seenRunning = true;
  clearTimeout(r.hide);

  let state;
  if (r.error) state = "failed";
  else if (running) state = "running";
  else if (failed.length) state = "partial";
  else state = "done";
  el.loading.dataset.state = state;

  // A project reopened from the cache has nothing left to read: no box at all,
  // rather than a "loaded" flashing for work done minutes ago.
  if (state === "done" && !r.seenRunning) {
    el.loading.hidden = true;
    setOpen(false);
    return;
  }
  el.loading.hidden = false;

  // The fraction is of steps, not of time: a history step and a metric cost
  // about the same request, and a count is what the server can vouch for. A
  // reading that does not know its size yet weighs nothing until it does.
  let done = 0, total = 0;
  for (const t of all) {
    if (t.total > 0) { done += Math.min(t.done, t.total); total += t.total; }
  }
  const frac = total ? done / total : 0;
  el.loadingArc.style.strokeDasharray = `${Math.round(frac * 100)} 100`;
  el.loading.dataset.indeterminate = String(running && total === 0);

  if (state === "running") {
    el.loadingText.textContent = total ? `Chargement ${Math.floor(frac * 100)} %` : tr("Loading", "Chargement");
  } else if (state === "done") {
    el.loadingText.textContent = tr("Loaded", "Chargé");
    r.hide = setTimeout(() => {
      if (run === r && el.loadingPop.hidden) el.loading.hidden = true;
    }, LINGER);
  } else {
    el.loadingText.textContent = tr("Incomplete reading", "Lecture incomplète");
  }
  el.loadingBtn.title = all.map(summary).join("\n") + (r.error ? `\n${r.error}` : "");
  if (!el.loadingPop.hidden) renderPop();
}

function summary(t) {
  return `${t.label} : ${count(t)}`;
}

function count(t) {
  if (t.running) return t.total > 1 ? `${t.done} / ${t.total}` : tr("running", "en cours");
  const bad = t.failed ? ` · ${t.failed} illisible${t.failed > 1 ? "s" : ""}` : "";
  return (t.total > 1 ? `${t.done} / ${t.total}` : "lu") + bad;
}

function renderPop() {
  const r = run;
  if (!r) return;
  const rows = tasks(r).map((t) => {
    const state = t.waiting ? "waiting" : t.running ? "running" : (t.failed || t.note ? "failed" : "done");
    const pct = t.total > 0 ? Math.round(100 * Math.min(t.done, t.total) / t.total) : (t.running ? 0 : 100);
    return `<li class="jobs-item" data-state="${state}">
      <div class="jobs-line">
        <span class="jobs-targets">${escapeHTML(t.label)}</span>
        <span class="jobs-state">${escapeHTML(count(t))} · ${escapeHTML(t.waiting ? tr(`after ${t.waiting}`, `après ${t.waiting}`) : duration(elapsed(t)))}</span>
      </div>
      <div class="jobs-bar"><span style="width:${pct}%"></span></div>
      ${t.note ? `<div class="loading-note">${escapeHTML(t.note)}</div>` : ""}
    </li>`;
  });
  el.loadingPop.innerHTML =
    `<div class="jobs-head"><span>Lectures en fond · ${escapeHTML(r.project)}</span></div>` +
    (r.error ? `<div class="loading-note">${escapeHTML(r.error)}</div>` : "") +
    (rows.length ? `<ul class="jobs-list">${rows.join("")}</ul>`
      : tr(`<div class="jobs-empty">Nothing was started for this project.</div>`, `<div class="jobs-empty">Rien n'a été lancé pour ce projet.</div>`));
}

// elapsed is the server's figure for its readings — its own turn, waits
// excluded, so two readings that take turns do not both count the first one's
// time — and the page's own clock for a reading of the page's still running.
// A reading queued behind another shows what it waits for instead of a time.
function elapsed(t) {
  return t.started && t.running ? Math.round(performance.now() - t.started) : t.elapsedMs;
}

function duration(ms) {
  if (!ms || ms < 1000) return `${ms || 0} ms`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)} s`;
  return `${Math.floor(ms / 60_000)} min ${String(Math.floor((ms % 60_000) / 1000)).padStart(2, "0")} s`;
}
