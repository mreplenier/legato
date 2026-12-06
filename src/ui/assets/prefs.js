// What the window remembers between two openings.
//
// Not localStorage: the local server listens on a port the OS picks, and
// localStorage is keyed by origin — port included — so each launch opened onto
// an empty store. The server keeps the values in a file and stamps them on the
// page (`LEGATO_PREFS`), which makes reads synchronous; writes go back through the
// API and nobody waits for them.

const kept = { ...(window.LEGATO_PREFS || {}) };

export function getPref(key) {
  return Object.hasOwn(kept, key) ? kept[key] : null;
}

// setPref with null forgets the key. A failed write is no reason to refuse the
// gesture: the value holds for this session, which is all localStorage in a
// private window ever promised.
//
// It returns the write, for the gesture whose next request reads the value back
// from the server (a lane's name, which the layout sets a width from).
export function setPref(key, value) {
  if (value === null || value === undefined) delete kept[key];
  else kept[key] = String(value);
  return fetch("/api/prefs", {
    method: "PUT",
    headers: { "X-Legato-Token": window.LEGATO_TOKEN, "Content-Type": "application/json" },
    body: JSON.stringify({ key, value: getPref(key) }),
  }).catch(() => { /* not kept beyond this session */ });
}
