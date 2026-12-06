// What a query run answers, drawn: the rows, or the question asked before any
// were read.
//
// One drawing for the recipe editor and for the console, because it is one
// answer — the server decides which of five it is (rows, a list of statements
// to choose from, a script that would write, a query that cannot be limited, an
// error) and this only draws it. Two copies would drift in the details that
// matter here: what is said before anything runs, and what is said after.

import { tr } from "./i18n.js";
import { escapeHTML } from "./api.js";
import { sampleHTML, wireSample } from "./sample.js";

// renderRun draws a result into its box and returns the line the owner puts in
// its status band: { text, kind }.
//
//   stale        the notice for a result about text that has changed since;
//                markup, and empty when it has not
//   onStatement  a statement of a list was chosen (its 1-based index)
//   openMenu     the menu primitive, for the table's cells and headers
//   notify       what the table says about its own gestures (a copy…)
//   onPlace      the place an error points to was asked for (its first mark)
export function renderRun(box, result, { stale = "", onStatement, openMenu, notify, onPlace } = {}) {
  if (result.error) {
    // Where it is, or why that could not be read — said under the message
    // either way, since a database's "line 3" is about a text nobody typed.
    const place = result.place;
    const where = !place ? "" : place.marks?.length
      ? tr(`<div class="ed-note ed-where"><button class="btn btn-tiny" type="button" data-place>See in the code</button> ${escapeHTML(place.note)}</div>`, `<div class="ed-note ed-where"><button class="btn btn-tiny" type="button" data-place>Voir dans le code</button> ${escapeHTML(place.note)}</div>`)
      : `<div class="ed-note ed-where">${escapeHTML(place.note)}</div>`;
    box.innerHTML = stale + `<div class="ed-note warn">${escapeHTML(result.error)}</div>` + where;
    box.querySelector("[data-place]")?.addEventListener("click", () => onPlace?.(place.marks[0]));
    return { text: tr("Run impossible.", "Exécution impossible."), kind: "warn" };
  }
  if (result.statements) {
    const list = result.statements;
    box.innerHTML = stale +
      tr(`<div class="ed-note warn">This text holds ${list.length} statements. ${escapeHTML(result.why || "")}
       Only one runs here, and the others are not started: if one depends on a statement that creates or sets something,
       its result will not be the recipe's. Pick which one to read.</div>`, `<div class="ed-note warn">Ce texte contient ${list.length} instructions. ${escapeHTML(result.why || "")}
       Une seule s'exécute ici, et les autres ne sont pas lancées : si l'une dépend d'une instruction qui crée ou règle quelque chose,
       son résultat ne sera pas celui de la recipe. Choisissez laquelle lire.</div>`) +
      `<div class="ed-stmts">` + list.map((st) =>
        `<button class="btn" data-stmt="${st.index}"${st.read ? "" : " disabled"}>` +
        `<b>${st.index}${st.index === list.length ? tr(" · last", " · dernière") : ""}</b> ` +
        `<code>${escapeHTML(st.preview)}</code>${st.read ? "" : tr(" <i>(not a read)</i>", " <i>(n'est pas une lecture)</i>")}</button>`).join("") + `</div>`;
    box.querySelectorAll("[data-stmt]").forEach((b) =>
      b.addEventListener("click", () => onStatement?.(Number(b.dataset.stmt))));
    return { text: tr("Nothing was run.", "Rien n'a été exécuté."), kind: "warn" };
  }
  if (result.willWrite) {
    box.innerHTML = stale +
      tr(`<div class="ed-note warn">This text changes more than its session: ${result.willWrite.length > 1 ? "these statements can" : "this statement can"} change data that outlives it.
       Press « Run and write » again to start it as is.</div>`, `<div class="ed-note warn">Ce texte change plus que sa session : ${result.willWrite.length > 1 ? "ces instructions peuvent" : "cette instruction peut"} modifier des données qui lui survivent.
       Appuyez de nouveau sur « Exécuter et écrire » pour le lancer tel quel.</div>`) +
      `<ol class="smp-steps ed-writes">` + result.willWrite.map((st) =>
        `<li><b>${st.index}</b> <code>${escapeHTML(st.preview)}</code></li>`).join("") + `</ol>` +
      sentHTML(result.sql, result.variables);
    return { text: tr("Nothing was run.", "Rien n'a été exécuté."), kind: "warn" };
  }
  if (result.confirm) {
    const c = result.confirm;
    box.innerHTML = stale +
      tr(`<div class="ed-note warn">This query cannot be limited on the database side (${escapeHTML(c.why || "")}):
       it would run whole, to read only its first rows.
       Press « Run whole » again to start it anyway.</div>`, `<div class="ed-note warn">Cette requête ne peut pas être limitée côté base (${escapeHTML(c.why || "")}) :
       elle s'exécuterait en entier, pour n'en lire que les premières lignes.
       Appuyez de nouveau sur « Exécuter en entier » pour la lancer quand même.</div>`) +
      sentHTML(c.pending, c.variables);
    return { text: tr("Nothing was run.", "Rien n'a été exécuté."), kind: "warn" };
  }
  const r = result.data;
  // Said when DSS was bypassed: the rows came with the token's rights, not
  // with the connection's.
  const where = r.target.direct
    ? tr(`${r.target.direct}, for ${r.target.connection}`, `${r.target.direct}, pour ${r.target.connection}`)
    : `${r.target.connection} (${r.target.type})`;
  const head = `${where} · ${humanMS(r.elapsedMs)}` +
    (r.steps && r.steps.length > 1 ? tr(` · ${r.steps.length} statements, one session`, ` · ${r.steps.length} instructions, une session`) : "");
  const notes = [...(r.notes || [])];
  if (!r.sent.bounded) notes.unshift(tr(`Query run whole: ${r.sent.why}.`, `Requête exécutée en entier : ${r.sent.why}.`));
  const shown = { ...r, notes };
  box.innerHTML = stale + sampleHTML(shown, { head }) + sentHTML(r.sent, r.variables, r.steps);
  // Sorting only: a query's result is read again by running it, not through
  // a filter.
  wireSample(box, shown, { openMenu, notify });
  // A script's temporary tables live as long as its session and no longer.
  return {
    text: r.wrote
      ? tr(`Run as is: this text could change data in ${r.target.connection}.`, `Exécuté tel quel : ce texte pouvait modifier des données dans ${r.target.connection}.`)
      : r.steps && r.steps.length > 1
      ? tr(`Nothing was written durably in ${r.target.connection}: the session left only temporary tables.`, `Rien n'a été écrit durablement dans ${r.target.connection} : la session n'a laissé que des tables temporaires.`)
      : tr(`Read-only: nothing was written in ${r.target.connection}.`, `Lecture seule : rien n'a été écrit dans ${r.target.connection}.`),
    kind: "",
  };
}

// sentHTML is the query exactly as it went to the database — variables
// replaced, limit added — folded under the rows: it is what to read when the
// rows are not the ones expected.
function sentHTML(sent, variables, steps) {
  if (!sent || !sent.sql) return "";
  const vars = (variables || []).filter((v) => !v.unknown)
    .map((v) => `\${${v.name}} = ${v.value}`).join(" · ");
  // A script: the order they ran in, and which one the rows are from.
  const script = steps && steps.length > 1;
  const order = (script ? steps : []).map((st) =>
    `<li><b>${st.index}</b> <code>${escapeHTML(st.preview)}</code>${st.index === steps.length ? tr(" <i>(the result)</i>", " <i>(le résultat)</i>") : ""}</li>`).join("");
  return tr(`<details class="smp-sent"><summary>${script ? `Session of ${steps.length} statements, run in order` : "Query sent"}${vars ? ` · ${escapeHTML(vars)}` : ""}</summary>`, `<details class="smp-sent"><summary>${script ? `Session de ${steps.length} instructions, exécutées dans l'ordre` : "Requête envoyée"}${vars ? ` · ${escapeHTML(vars)}` : ""}</summary>`) +
    (order ? `<ol class="smp-steps">${order}</ol>` : "") +
    `<pre>${escapeHTML(sent.sql)}</pre></details>`;
}

function humanMS(ms) {
  if (!ms || ms < 1000) return `${ms || 0} ms`;
  return `${(ms / 1000).toFixed(1)} s`;
}
