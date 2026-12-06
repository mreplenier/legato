// Find and replace in a code field: Ctrl+F, Ctrl+H, a bar in the field's top
// right corner, every match lit behind the text.
//
// The search runs here and not in Go, against the rule that the page only
// paints: it answers every keystroke of the query and of the code, on text the
// page already holds, and a round trip per letter would be the slowest way to
// highlight what is on screen. Nothing it finds is written anywhere but the
// field.
//
// The matches are a layer of the field like the selection (gutter.js): the
// same text in a transparent ink, a background behind each match, moved by
// what the text area reports. Behind the coloured copy, so the glyphs stay
// readable on the brightest match.
//
// Replacing goes through insertText, as every edit of a code field does
// (codekeys.js): Ctrl+Z takes it back, and "Tout" is one edit, so one Ctrl+Z.

import { tr } from "./i18n.js";
import { escapeHTML } from "./api.js";
import { insertText } from "./codekeys.js";

// Past this, the count is said and the rest is not drawn: a layer of a
// hundred thousand spans costs more than the search.
const MAX_MATCHES = 5000;
// And past this, the search stops counting.
const MAX_COUNTED = 20000;

const OPTIONS = [
  { key: "case", label: "Aa", title: tr("Match case (Alt+C)", "Respecter la casse (Alt+C)"), code: "KeyC" },
  { key: "word", label: "ab", title: tr("Whole word (Alt+W)", "Mot entier (Alt+W)"), code: "KeyW" },
  { key: "regex", label: ".*", title: tr("Regular expression (Alt+R)", "Expression régulière (Alt+R)"), code: "KeyR" },
];

// The choices are the same in every field: who searches with the case on in
// the editor wants it on in the console.
const opts = { case: false, word: false, regex: false };
// What was last looked for, offered again on the next Ctrl+F of any field.
let lastQuery = "";

// wireFind adds the bar to a code field. `hl` is its coloured copy, which the
// matches' layer goes right in front of in the document — under it on screen.
// `selectAll`, when given, takes the matches as selections of their own:
// Alt+Enter in the bar. Returns { close, refresh }.
export function wireFind({ code, hl, selectAll }) {
  const wrap = code.parentElement;
  const layer = document.createElement("pre");
  layer.className = "editor-code editor-highlight editor-find";
  layer.setAttribute("aria-hidden", "true");
  layer.appendChild(document.createElement("code"));
  layer.hidden = true;
  hl.before(layer);

  const bar = document.createElement("div");
  bar.className = "find-bar";
  bar.setAttribute("role", "search");
  bar.hidden = true;
  bar.innerHTML = `
    <button class="btn-icon find-more" type="button" aria-expanded="false" title="${tr(`Replace (Ctrl+H)`, `Remplacer (Ctrl+H)`)}" aria-label="${tr(`Replace`, `Remplacer`)}">
      <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true"><path d="M4.5 2.5 8 6l-3.5 3.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>
    </button>
    <div class="find-rows">
      <div class="find-row">
        <input class="input mono find-q" type="text" spellcheck="false" autocomplete="off" placeholder="${tr("Find", "Rechercher")}" aria-label="${tr("Find", "Rechercher")}">
        ${OPTIONS.map((o) => `<button class="find-opt" type="button" data-opt="${o.key}" aria-pressed="false" title="${o.title}" aria-label="${o.title}">${o.label}</button>`).join("")}
        <span class="find-count" aria-live="polite"></span>
        <button class="btn-icon" type="button" data-go="-1" title="${tr(`Previous (Shift+Enter)`, `Précédent (Maj+Entrée)`)}" aria-label="${tr(`Previous`, `Précédent`)}">
          <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true"><path d="M2.5 7.5 6 4l3.5 3.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>
        </button>
        <button class="btn-icon" type="button" data-go="1" title="${tr(`Next (Enter) — Alt+Enter selects all`, `Suivant (Entrée) — Alt+Entrée sélectionne tout`)}" aria-label="${tr(`Next`, `Suivant`)}">
          <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true"><path d="M2.5 4.5 6 8l3.5-3.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>
        </button>
        <button class="btn-icon" type="button" data-close title="${tr(`Close (Esc)`, `Fermer (Échap)`)}" aria-label="${tr(`Close`, `Fermer`)}">×</button>
      </div>
      <div class="find-row" data-replace-row hidden>
        <input class="input mono find-r" type="text" spellcheck="false" autocomplete="off" placeholder="${tr(`Replace with`, `Remplacer par`)}" aria-label="${tr(`Replace with`, `Remplacer par`)}">
        <button class="btn btn-tiny" type="button" data-replace title="${tr(`Replace this one and go to the next (Enter)`, `Remplacer celui-ci et passer au suivant (Entrée)`)}">${tr(`Replace`, `Remplacer`)}</button>
        <button class="btn btn-tiny" type="button" data-all title="${tr(`Replace all (Ctrl+Alt+Enter)`, `Tout remplacer (Ctrl+Alt+Entrée)`)}">${tr(`All`, `Tout`)}</button>
      </div>
    </div>`;
  wrap.appendChild(bar);

  const q = bar.querySelector(".find-q");
  const r = bar.querySelector(".find-r");
  const count = bar.querySelector(".find-count");
  const more = bar.querySelector(".find-more");
  const replaceRow = bar.querySelector("[data-replace-row]");

  let matches = []; // [from, to] in UTF-16 units of code.value
  let current = -1;
  let error = "";

  function open(replace) {
    const { selectionStart: s, selectionEnd: e, value } = code;
    // A selection on one line is what to look for, as in every editor; one
    // over several lines is not a query anyone means.
    const picked = s !== e && !value.slice(s, e).includes("\n") ? value.slice(s, e) : "";
    if (picked) q.value = opts.regex ? picked.replace(/[.*+?^${}()|[\]\\]/g, "\\$&") : picked;
    else if (!q.value) q.value = lastQuery;
    showReplace(replace || (!replaceRow.hidden && !bar.hidden));
    bar.hidden = false;
    layer.hidden = false;
    syncOptions();
    search(s);
    const field = replace && q.value ? r : q;
    field.focus();
    field.select();
  }

  function close({ focus = true } = {}) {
    if (bar.hidden) return;
    bar.hidden = true;
    layer.hidden = true;
    matches = [];
    current = -1;
    paint();
    if (focus) code.focus();
  }

  function showReplace(on) {
    replaceRow.hidden = !on;
    more.setAttribute("aria-expanded", String(on));
  }

  function syncOptions() {
    for (const b of bar.querySelectorAll("[data-opt]")) b.setAttribute("aria-pressed", String(opts[b.dataset.opt]));
  }

  function pattern() {
    if (!q.value) return null;
    let src = opts.regex ? q.value : q.value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    // A word is what Ctrl and an arrow step over (codekeys.js): letters,
    // digits and underscores.
    if (opts.word) src = `(?<![\\p{L}\\p{N}_])(?:${src})(?![\\p{L}\\p{N}_])`;
    return new RegExp(src, "gmu" + (opts.case ? "" : "i"));
  }

  // search finds every match and makes current the first at or after `from`.
  function search(from = matches[current]?.[0] ?? code.selectionStart) {
    matches = [];
    error = "";
    let re = null;
    try {
      re = pattern();
    } catch {
      error = tr("Invalid expression", "Expression invalide");
    }
    if (re) {
      const text = code.value;
      for (let m = re.exec(text); m; m = re.exec(text)) {
        // A match of nothing (^, a*) lights nothing and would never move on.
        if (!m[0].length) {
          re.lastIndex = m.index + (text.codePointAt(m.index) > 0xffff ? 2 : 1);
          continue;
        }
        matches.push([m.index, m.index + m[0].length]);
        if (matches.length > MAX_COUNTED) break;
      }
    }
    current = matches.length ? Math.max(0, matches.findIndex(([a]) => a >= from)) : -1;
    if (current < 0 && matches.length) current = 0;
    paint();
  }

  function paint() {
    const n = matches.length;
    count.classList.toggle("find-none", !!q.value && !n);
    count.textContent = error || (!q.value ? "" : !n ? tr("No results", "Aucun résultat")
      : n > MAX_COUNTED ? tr(`${current + 1} of more than ${MAX_COUNTED}`, `${current + 1} sur plus de ${MAX_COUNTED}`) : `${current + 1} sur ${n}`);
    bar.querySelectorAll("[data-go], [data-replace], [data-all]").forEach((b) => { b.disabled = !n; });
    if (layer.hidden || !n) {
      layer.firstElementChild.innerHTML = "";
      return;
    }
    const text = code.value;
    let html = "", at = 0;
    const shown = matches.length > MAX_MATCHES ? nearCurrent() : matches;
    for (const [a, b] of shown) {
      const cls = matches[current]?.[0] === a ? "fm fm-cur" : "fm";
      html += escapeHTML(text.slice(at, a)) + `<span class="${cls}">${escapeHTML(text.slice(a, b))}</span>`;
      at = b;
    }
    layer.firstElementChild.innerHTML = html + escapeHTML(text.slice(at)) + "\n";
    move();
  }

  // The matches drawn when there are too many: those around the current one.
  function nearCurrent() {
    const lo = Math.max(0, Math.min(current - MAX_MATCHES / 2, matches.length - MAX_MATCHES));
    return matches.slice(lo, lo + MAX_MATCHES);
  }

  function move() {
    layer.firstElementChild.style.transform = `translate(${-code.scrollLeft}px, ${-code.scrollTop}px)`;
  }

  // go steps to the next or previous match, selects it in the field and
  // brings it into view. The focus stays in the bar, where the typing is.
  function go(dir) {
    if (!matches.length) return;
    current = (current + dir + matches.length) % matches.length;
    paint();
    reveal();
  }

  function reveal() {
    const m = matches[current];
    if (!m) return;
    code.setSelectionRange(m[0], m[1]);
    const span = layer.querySelector(".fm-cur");
    if (!span) return;
    // In the layer's own coordinates, before its transform: where the match
    // is in the text, whatever the scroll.
    const pad = 24;
    const top = span.offsetTop, left = span.offsetLeft;
    if (top < code.scrollTop + pad || top + span.offsetHeight > code.scrollTop + code.clientHeight - pad) {
      code.scrollTop = Math.max(0, top - code.clientHeight / 3);
    }
    if (left < code.scrollLeft + pad || left + span.offsetWidth > code.scrollLeft + code.clientWidth - pad) {
      code.scrollLeft = Math.max(0, left - code.clientWidth / 3);
    }
    move();
  }

  // replacement is what a match becomes: the text typed, or with $1, $<nom>,
  // $& and $$ read as a regular expression's replace reads them.
  function replacement(a, b) {
    if (!opts.regex) return r.value;
    const re = pattern();
    re.lastIndex = a;
    const m = re.exec(code.value);
    if (!m || m.index !== a || m.index + m[0].length !== b) return r.value;
    return r.value.replace(/\$(\$|&|\d{1,2}|<([^>]*)>)/g, (all, what, name) => {
      if (what === "$") return "$";
      if (what === "&") return m[0];
      if (name !== undefined) return m.groups?.[name] ?? "";
      const k = Number(what);
      return k > 0 && k < m.length ? (m[k] ?? "") : all;
    });
  }

  function replaceOne() {
    if (code.readOnly || !matches.length) return;
    const [a, b] = matches[current];
    const text = replacement(a, b);
    edit(a, b, text);
    search(a + text.length);
    reveal();
  }

  // replaceAll is one edit over the stretch from the first match to the
  // last: one Ctrl+Z gives it all back, and the text around is not retyped.
  function replaceAll() {
    if (code.readOnly || !matches.length) return;
    const value = code.value;
    const first = matches[0][0], last = matches[matches.length - 1][1];
    let out = "", at = first;
    for (const [a, b] of matches) {
      out += value.slice(at, a) + replacement(a, b);
      at = b;
    }
    const n = matches.length;
    edit(first, last, out);
    search(first);
    count.textContent = tr(`${n} replaced`, `${n} remplacé${n > 1 ? "s" : ""}`);
  }

  // edit puts text in place of [a, b) as typing would, the focus kept where
  // it was: the bar, usually.
  function edit(a, b, text) {
    const back = document.activeElement;
    code.focus({ preventScroll: true });
    code.setSelectionRange(a, b);
    if (!insertText(code, text)) {
      code.setRangeText(text, a, b, "end");
      code.dispatchEvent(new Event("input"));
    }
    if (back && back !== code) back.focus({ preventScroll: true });
  }

  // ---- wiring ----

  q.addEventListener("input", () => {
    lastQuery = q.value;
    search(code.selectionStart);
    if (matches.length) reveal();
  });
  bar.addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b || b.disabled) return;
    if (b.dataset.opt) {
      opts[b.dataset.opt] = !opts[b.dataset.opt];
      syncOptions();
      search();
      q.focus();
    } else if (b.dataset.go) go(Number(b.dataset.go));
    else if (b.hasAttribute("data-close")) close();
    else if (b.hasAttribute("data-replace")) replaceOne();
    else if (b.hasAttribute("data-all")) replaceAll();
    else if (b === more) {
      showReplace(replaceRow.hidden);
      (replaceRow.hidden ? q : r).focus();
    }
  });
  bar.addEventListener("keydown", (e) => {
    // The bar's keys are its own: the panel's Escape, the flow's letters and
    // the field's shortcuts are not for a query being typed.
    e.stopPropagation();
    const mod = e.ctrlKey || e.metaKey;
    if (e.key === "Escape") {
      e.preventDefault();
      close();
    } else if (e.key === "Enter" && mod && e.altKey) {
      e.preventDefault();
      replaceAll();
    } else if (e.key === "Enter" && e.altKey && !mod) {
      e.preventDefault();
      if (!selectAll || !matches.length) return;
      const picked = matches.slice(0, MAX_COUNTED);
      close();
      selectAll(picked);
    } else if (e.key === "Enter" && e.target === r) {
      e.preventDefault();
      replaceOne();
    } else if (e.key === "Enter" || e.key === "F3") {
      e.preventDefault();
      go(e.shiftKey ? -1 : 1);
    } else if (mod && !e.altKey && (e.key.toLowerCase() === "f" || e.key.toLowerCase() === "h")) {
      e.preventDefault();
      open(e.key.toLowerCase() === "h");
    } else if (e.altKey && !mod) {
      const o = OPTIONS.find((x) => x.code === e.code);
      if (!o) return;
      e.preventDefault();
      opts[o.key] = !opts[o.key];
      syncOptions();
      search();
    }
  });

  code.addEventListener("keydown", (e) => {
    if (e.defaultPrevented || e.isComposing) return;
    const mod = (e.ctrlKey || e.metaKey) && !e.altKey;
    const key = e.key.toLowerCase();
    if (mod && !e.shiftKey && (key === "f" || key === "h")) {
      e.preventDefault();
      e.stopPropagation();
      open(key === "h");
    } else if (e.key === "F3" && !bar.hidden) {
      e.preventDefault();
      go(e.shiftKey ? -1 : 1);
    } else if (e.key === "Escape" && !bar.hidden) {
      // The bar is what was opened last over the field: it goes first.
      e.preventDefault();
      e.stopPropagation();
      close();
    }
  });
  // The code changed under the matches — typed, formatted, replaced — or the
  // field now shows another text.
  code.addEventListener("input", () => {
    if (!bar.hidden) search(matches[current]?.[0] ?? code.selectionStart);
  });
  code.addEventListener("scroll", move);

  return {
    close: () => close({ focus: false }),
    // refresh reads the field again, after its text is set from code.
    refresh: () => { if (!bar.hidden) search(code.selectionStart); },
  };
}
