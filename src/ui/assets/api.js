import { tr } from "./i18n.js";
// Shared access to the local API. Both the flow shell and the settings panel go
// through here so the session token and the error shape are handled in exactly
// one place.

export class AppError extends Error {
  // `data` is the whole answer, for the failures that say more than a message:
  // a refused save carries the code it found.
  constructor(message, hint, data = null) {
    super(message);
    this.hint = hint;
    this.data = data;
  }
}

async function request(path, { method = "GET", params = {}, body } = {}) {
  const url = new URL(path, location.origin);
  for (const [k, v] of Object.entries(params)) {
    if (v !== undefined && v !== null && v !== "") url.searchParams.set(k, v);
  }

  const headers = { "X-Legato-Token": window.LEGATO_TOKEN };
  const init = { method, headers };
  if (body !== undefined) {
    headers["Content-Type"] = "application/json";
    init.body = JSON.stringify(body);
  }

  const resp = await fetch(url, init);
  const text = await resp.text();

  let payload = null;
  try {
    payload = text ? JSON.parse(text) : null;
  } catch {
    // A non-JSON body means something other than our server answered, which is
    // worth reporting verbatim rather than as a parse error.
    throw new AppError(tr(`Unexpected answer from the local server (${resp.status})`, `Réponse inattendue du serveur local (${resp.status})`), text.slice(0, 200));
  }
  if (!resp.ok) throw new AppError(payload?.error || tr(`Error ${resp.status}`, `Erreur ${resp.status}`), payload?.hint, payload);
  return payload;
}

export function api(path, params = {}) {
  return request(path, { params });
}

export function apiPost(path, body) {
  return request(path, { method: "POST", body });
}

export function apiPut(path, body) {
  return request(path, { method: "PUT", body });
}

export function apiDelete(path, body) {
  return request(path, { method: "DELETE", body });
}

// holdSession keeps the local server alive for as long as this page is open,
// when it was started for a browser tab rather than a window: the server stops
// once no page has held it for a few seconds. onLost runs if the socket closes
// while the page is still here, which means the server has stopped — the page
// can no longer do anything, and should say so rather than fail call by call.
export function holdSession(onLost) {
  if (!window.LEGATO_HOLD) return;
  const url = new URL("/api/session", location.origin);
  url.protocol = "ws:";
  url.searchParams.set("token", window.LEGATO_TOKEN);
  const ws = new WebSocket(url);
  // Closing or reloading the tab closes the socket too, with the page already
  // on its way out: at worst the notice shows for the instant before it goes.
  ws.addEventListener("close", () => onLost());
}

// softBreak escapes an identifier and marks where it may be split across lines:
// after each separator, and never inside a word.
//
// A real instance's names are `int_core_i_gesp_i_releves_dossiers` and
// `NUMERO_DOSSIER_ETABLISSEMENT_REFERENT`. With no break opportunity in them a
// browser either overflows or, with `word-break: break-all`, cuts wherever the
// line happens to end — which gave `NUMERO_DOSSIER_ETABLISSEMENT_REFEREN` on one
// line and `T` alone on the next. At the underscores the same name reads.
//
// `<wbr>` is an opportunity, not a character: nothing is added to what a
// copy-paste yields, unlike a soft hyphen. Escaping happens first, and the
// separators looked for appear in no HTML entity, so the markup is untouched.
export function softBreak(s) {
  return escapeHTML(s).replace(/[_.\-/]/g, "$&<wbr>");
}

// colName is a column's name as the person asked to read them (Settings ·
// Appearance): in capitals, in lower case, or as the schema spells it. It is for
// what is drawn only — a request, a filter or a written schema carries the name
// as DSS has it, since to a database `"Client"` and `CLIENT` are two columns.
// A name with quotes or brackets in it keeps its case, for the same reason.
let nameCase = window.LEGATO_NAMES || "";

export function colName(s) {
  s = String(s ?? "");
  if (/["`[]/.test(s)) return s;
  if (nameCase === "upper") return s.toUpperCase();
  if (nameCase === "lower") return s.toLowerCase();
  return s;
}

// setNameCase takes a saved setting into the page. What is already on screen
// redraws on the event; anything else reads the new case when it next draws.
export function setNameCase(c) {
  if ((c || "") === nameCase) return;
  nameCase = c || "";
  document.dispatchEvent(new Event("legato:names"));
}

export function escapeHTML(s) {
  return String(s).replace(/[&<>"']/g, (c) =>
    ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
}
