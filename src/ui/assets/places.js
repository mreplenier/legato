// Back and forward through the places the window has been.
//
// A place is the home page, or a project and the object looked at in it. The
// browser's own history carries them — pushState, one entry per place — rather
// than a stack of this module's own: the mouse's back and forward buttons, Alt
// and an arrow, and a reload that comes back where it was all come with it, and
// in a native window with no toolbar they are the only back there is.
//
// What a place does not hold is what is on screen around it: the open panel,
// the lineage, the zoom. Coming back to an object selects it and frames it;
// the rest is a view of it, one gesture away.

// A walk — the arrow keys over a dozen cards, or a project opened and its first
// object chosen — is one place, not one per step: a second arrival in the same
// project within this long replaces the entry instead of adding to it.
const WALK_MS = 1500;

let restore = async () => {};
let current = null;
let pushedAt = 0;
let sequence = 0;
// Above zero while a place is being restored: what the restoring selects and
// loads is the place itself, not somewhere new.
let restoring = 0;
let chain = Promise.resolve();

// hashOf is the address of a place, the one `legato flow` also opens on.
export function hashOf(place) {
  if (place.home) return location.pathname + location.search;
  const parts = [`project=${encodeURIComponent(place.project)}`];
  if (place.node) parts.push(`object=${encodeURIComponent(place.node)}`);
  if (place.instance) parts.push(`instance=${encodeURIComponent(place.instance)}`);
  return "#" + parts.join("&");
}

// placeOf reads an address back; null when it names no place.
export function placeOf(hash) {
  const params = new URLSearchParams(hash.replace(/^#/, ""));
  const project = params.get("project");
  if (!project) return null;
  return { project, node: params.get("object") || "", instance: params.get("instance") || "" };
}

// initPlaces takes `restore(place)`, which brings the window to a place and
// resolves when it is there.
export function initPlaces(options) {
  restore = options.restore;
  window.addEventListener("popstate", (e) => {
    const place = e.state?.place || (e.state === null ? placeOf(location.hash) : null);
    if (!place) return;
    sequence = e.state?.n ?? sequence;
    chain = chain.then(() => go(place));
  });
  // Alt and an arrow, the way a browser has them, but not leaving the page at
  // the first place of a tab.
  document.addEventListener("keydown", (e) => {
    if (!e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    if (e.key === "ArrowLeft") {
      e.preventDefault();
      if (sequence > 0) history.back();
    } else if (e.key === "ArrowRight") {
      e.preventDefault();
      history.forward();
    }
  });
}

async function go(place) {
  restoring++;
  try {
    await restore(place);
  } catch {
    // A place that no longer opens — the object was deleted since — leaves the
    // window where it was; the loading it started says why.
  } finally {
    restoring--;
  }
  current = place;
}

function same(a, b) {
  if (!a || !b) return false;
  if (a.home || b.home) return !!a.home && !!b.home;
  // A project-level arrival says nothing of the object: it is the same place as
  // any in that project.
  return a.project === b.project && (a.instance || "") === (b.instance || "") &&
    (b.node === undefined || (a.node || "") === (b.node || ""));
}

// arrive records where the window now is. `node` left out means "the project,
// whatever is selected in it".
export function arrive(place) {
  if (restoring) {
    current = { ...place, node: place.node ?? current?.node ?? "" };
    return;
  }
  if (same(current, place)) return;
  const full = { ...place, node: place.node ?? "" };
  const now = performance.now();
  const walking = current && !current.home && !full.home && current.project === full.project &&
    (current.instance || "") === (full.instance || "") && now - pushedAt < WALK_MS;
  try {
    if (current === null || walking) {
      history.replaceState({ place: full, n: sequence }, "", hashOf(full));
    } else {
      sequence++;
      history.pushState({ place: full, n: sequence }, "", hashOf(full));
    }
  } catch {
    // A shell that refuses the history API has no back to offer: the place is
    // still tracked, so that nothing else changes.
  }
  if (!walking) pushedAt = now;
  current = full;
}
