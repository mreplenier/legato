// An object's history: the saves that touched it, who made them, which were
// deployed, and what each changed.
//
// It is read from the project's own Git repository, where DSS commits every
// save. The server finds the object's commits, the last bundle and the names
// behind the logins, and turns each patch into the numbered lines the instance
// comparison already draws; this module lists and paints. One module for the
// recipe editor and the dataset panel, which host it in place of their body.

import { tr } from "./i18n.js";
import { api, escapeHTML } from "./api.js";
import { skeleton } from "./skeleton.js";
import { highlight, isHighlightable } from "./highlight.js";

// The two questions a save of an object answers.
const MODES = {
  // What this one save changed.
  commit: tr("This save", "Cette sauvegarde"),
  // Everything that changed after it, up to the newest save.
  since: tr("Since this version", "Depuis cette version"),
};

const RESTORE = tr("Restore this version", "Restaurer cette version");
const RESTORE_ARMED = tr("Replace the unsaved code", "Remplacer le code non enregistré");
const ARM_MS = 6000;

// showHistory fills host with the history of one object, and reads it.
// `kind` is recipe or dataset; `type` the recipe's type, which decides which
// file its code is in. `restore`, for a host that can take an old version of
// the code back, is { dirty(), run(version, label) }: the button arms when
// `dirty` says the text it replaces is not saved.
export function showHistory(host, { instance, project, kind, name, type = "", restore = null }) {
  const state = { history: null, selected: null, mode: "commit", seq: 0 };
  host.innerHTML = tr(`<div class="ed-note">Reading the history of ${escapeHTML(name)}…</div>`, `<div class="ed-note">Lecture de l'historique de ${escapeHTML(name)}…</div>`) + skeleton("list");
  const params = { instance, project, kind, name, type };

  api("/api/history", params).then(
    (res) => {
      state.history = res;
      render();
      // The first question asked is "what changed since it was deployed", so
      // that is where the view opens when there is a bundle to answer it.
      const b = res.lastBundle;
      if (b && b.since > 0) readDiff({ from: b.commit, to: res.commits[0].id, label: "bundle", bundle: b });
      else if (res.commits.length) select(res.commits[0].id, "commit");
    },
    (err) => {
      host.innerHTML = `<div class="ed-note warn">${escapeHTML(err.hint ? `${err.message} — ${err.hint}` : err.message)}</div>`;
    },
  );

  function who(login) {
    return state.history?.people?.[login] || login;
  }

  function render() {
    const h = state.history;
    const notes = [];
    if (h.note) notes.push(`<p class="hist-note warn">${escapeHTML(h.note)}</p>`);
    if (h.uncommitted) {
      notes.push(tr(`<p class="hist-note">The project has changes not committed yet: the last save listed is not quite what is on screen.</p>`, `<p class="hist-note">Le projet a des modifications pas encore commitées : la dernière sauvegarde listée n'est pas tout à fait ce qui est à l'écran.</p>`));
    }
    const b = h.lastBundle;
    const bundle = b
      ? `<div class="hist-bundle">
           <span>${tr("Last bundle", "Dernier bundle")} <b>${escapeHTML(b.id)}</b> · ${escapeHTML(when(b.time))} ·
           ${b.since ? tr(`${b.since} save${b.since > 1 ? "s" : ""} of this object since`, `${b.since} sauvegarde${b.since > 1 ? "s" : ""} de cet objet depuis`) : tr("nothing changed here since", "rien n'a changé ici depuis")}</span>
           ${b.since ? `<button class="btn btn-tiny" type="button" data-act="bundle">${tr("See since the bundle", "Voir depuis le bundle")}</button>` : ""}
         </div>`
      : `<div class="hist-bundle"><span class="ds-hint">${escapeHTML(h.bundleNote || tr("No bundle found.", "Aucun bundle trouvé."))}</span></div>`;

    // A bundle tags whatever commit was the project's last, which is rarely
    // one of this object's: it is drawn between the object's saves, where
    // the server placed it, rather than on a save. Several bundles between
    // the same two saves hold the same version of it, and make one line.
    const seps = new Map();
    for (const b of h.bundles || []) {
      if (seps.has(b.since)) seps.get(b.since).older.push(b);
      else seps.set(b.since, { ...b, older: [] });
    }
    const sepHTML = (at) => {
      const b = seps.get(at);
      if (!b) return "";
      const older = b.older.length
        ? tr(` <span title="${escapeHTML(b.older.map((o) => o.id).join(", "))}">· +${b.older.length} older</span>`, ` <span title="${escapeHTML(b.older.map((o) => o.id).join(", "))}">· +${b.older.length} plus ancien${b.older.length > 1 ? "s" : ""}</span>`)
        : "";
      return `<li class="hist-sep" data-bundle="${escapeHTML(b.id)}" title="${tr("What is above was not in this bundle", "Ce qui est au-dessus n'était pas dans ce bundle")}">
          <span>bundle <b>${escapeHTML(b.id)}</b> · ${escapeHTML(when(b.time))}${older}</span>
        </li>`;
    };
    const rows = h.commits.map((c, i) => sepHTML(i) +
      `<li class="hist-row${state.selected === c.id ? " on" : ""}" data-id="${escapeHTML(c.id)}">
          <span class="hist-when">${escapeHTML(when(c.time))}</span>
          <span class="hist-who">${escapeHTML(who(c.author))}</span>
          <span class="hist-what">${escapeHTML(c.summary || c.message)}</span>
        </li>`).join("") + (h.commits.length ? sepHTML(h.commits.length) : "");

    host.innerHTML = `<div class="hist">
        ${notes.join("")}
        ${bundle}
        <ul class="hist-list">${rows || `<li class="diff-empty">${tr("No save of this object in the project's history.", "Aucune sauvegarde de cet objet dans l'historique du projet.")}</li>`}</ul>
        ${h.more ? `<p class="hist-note">${tr(`The ${h.commits.length} most recent saves.`, `Les ${h.commits.length} sauvegardes les plus récentes.`)}</p>` : ""}
        <div class="hist-bar">
          <div class="seg seg-compact" role="group" aria-label="Ce qu'on compare">
            ${Object.entries(MODES).map(([m, label]) =>
              `<button class="seg-btn" type="button" data-mode="${m}" aria-pressed="${state.mode === m}">${label}</button>`).join("")}
          </div>
          <span class="hist-head"></span>
          ${restore ? `<button class="btn btn-tiny hist-restore" type="button" data-act="restore" disabled>${RESTORE}</button>` : ""}
        </div>
        <div class="hist-patch" tabindex="0" role="region" aria-label="${tr("What changed", "Ce qui a changé")}"></div>
      </div>`;
  }

  function select(id, mode = state.mode) {
    state.selected = id;
    state.mode = mode;
    for (const li of host.querySelectorAll(".hist-row")) li.classList.toggle("on", li.dataset.id === id);
    for (const li of host.querySelectorAll(".hist-sep")) li.classList.remove("on");
    for (const b of host.querySelectorAll(".hist-bar .seg-btn")) {
      b.setAttribute("aria-pressed", String(b.dataset.mode === mode));
    }
    syncRestore();
    const commits = state.history.commits;
    if (mode === "commit") {
      readDiff({ from: id, label: "commit" });
      return;
    }
    // Since this version: from it to the newest save of the object. The
    // newest itself has nothing after it, and that is said rather than drawn
    // as an empty diff.
    if (commits[0].id === id) {
      paint(null, tr(`<div class="ed-note">This is the most recent version: nothing changed since.</div>`, `<div class="ed-note">C'est la version la plus récente : rien n'a changé depuis.</div>`));
      return;
    }
    readDiff({ from: id, to: commits[0].id, label: "since" });
  }

  async function readDiff({ from, to = "", label, bundle }) {
    const seq = ++state.seq;
    const patch = host.querySelector(".hist-patch");
    if (patch) patch.innerHTML = tr(`<div class="ed-note">Reading the diff…</div>`, `<div class="ed-note">Lecture du diff…</div>`) + skeleton("code");
    if (label === "bundle") markBundle(bundle);
    try {
      const res = await api("/api/history/diff", {
        ...params, from, to, files: (state.history.files || []).join(","),
      });
      if (seq !== state.seq) return;
      paint(res, null, label);
    } catch (err) {
      if (seq !== state.seq) return;
      paint(null, `<div class="ed-note warn">${escapeHTML(err.message)}</div>`);
    }
  }

  function paint(res, html, label) {
    const patch = host.querySelector(".hist-patch");
    const head = host.querySelector(".hist-head");
    if (!patch) return;
    if (html) {
      patch.innerHTML = html;
      head.textContent = "";
      return;
    }
    const from = res.from;
    head.innerHTML = label === "bundle"
      ? tr(`Numbers: <b>now</b>, then <b>bundle ${escapeHTML(state.bundle.id)}</b>`, `Numéros : <b>maintenant</b>, puis <b>bundle ${escapeHTML(state.bundle.id)}</b>`)
      : label === "since"
      ? tr(`Numbers: <b>now</b>, then <b>${escapeHTML(when(from?.time))}</b>`, `Numéros : <b>maintenant</b>, puis <b>${escapeHTML(when(from?.time))}</b>`)
      : tr(`Numbers: <b>after</b>, then <b>before</b> this save`, `Numéros : <b>après</b>, puis <b>avant</b> cette sauvegarde`);
    const files = res.files || [];
    const others = res.others
      ? tr(`<div class="ed-note hist-others">${res.others} other file${res.others > 1 ? "s" : ""} of the project ${res.others > 1 ? "have" : "has"} changed in ${label === "commit" ? "this save" : "this interval"}.</div>`, `<div class="ed-note hist-others">${res.others} autre${res.others > 1 ? "s" : ""} fichier${res.others > 1 ? "s" : ""} du projet ${res.others > 1 ? "ont" : "a"} changé dans ${label === "commit" ? "cette sauvegarde" : "cet intervalle"}.</div>`)
      : "";
    if (!files.length) {
      patch.innerHTML = tr(`<div class="ed-note">Nothing changed in this object${label === "commit" ? " in this save" : ""}.</div>`, `<div class="ed-note">Rien n'a changé dans cet objet${label === "commit" ? " dans cette sauvegarde" : ""}.</div>`) + others;
      return;
    }
    let widest = 1;
    for (const f of files) for (const l of f.lines) widest = Math.max(widest, l.here || 0, l.there || 0);
    patch.style.setProperty("--gut-w", String(widest).length + "ch");
    patch.innerHTML = files.map(fileHTML).join("") + others;
  }

  // Assigned rather than added: the host is reused from one object to the
  // next, and a listener per opening would answer each click several times.
  host.onclick = (e) => {
    const row = e.target.closest(".hist-row");
    if (row) {
      select(row.dataset.id);
      return;
    }
    const mode = e.target.closest(".hist-bar .seg-btn");
    if (mode && state.selected) {
      select(state.selected, mode.dataset.mode);
      return;
    }
    const sep = e.target.closest(".hist-sep");
    if (sep) {
      sinceBundle(state.history.bundles.find((b) => b.id === sep.dataset.bundle));
      return;
    }
    const restoreBtn = e.target.closest('[data-act="restore"]');
    if (restoreBtn) {
      restoreNow(restoreBtn);
      return;
    }
    if (e.target.closest('[data-act="bundle"]')) sinceBundle(state.history.lastBundle);
  };

  // markBundle selects a bundle's separator: no save is selected then, and
  // neither question of the bar is the one answered.
  function markBundle(b) {
    state.selected = null;
    state.bundle = b;
    for (const li of host.querySelectorAll(".hist-row")) li.classList.remove("on");
    for (const li of host.querySelectorAll(".hist-sep")) li.classList.toggle("on", li.dataset.bundle === b.id);
    for (const btn of host.querySelectorAll(".hist-bar .seg-btn")) btn.setAttribute("aria-pressed", "false");
    syncRestore();
  }

  // The version the button would put back: what the selected save left, or
  // what the project was at the selected bundle.
  function restoreTarget() {
    const h = state.history;
    if (state.selected) {
      const c = h.commits.find((x) => x.id === state.selected);
      return c && { id: c.id, label: `${when(c.time)} de ${who(c.author)}` };
    }
    const b = state.bundle;
    const onBundle = b && host.querySelector(`.hist-sep.on[data-bundle="${CSS.escape(b.id)}"]`);
    return onBundle ? { id: b.commit, label: `${when(b.time)} (bundle ${b.id})` } : null;
  }

  let armTimer = null;
  function disarm() {
    clearTimeout(armTimer);
    armTimer = null;
    const btn = host.querySelector('[data-act="restore"]');
    if (!btn) return;
    btn.classList.remove("armed");
    btn.textContent = RESTORE;
  }

  function syncRestore() {
    const btn = host.querySelector('[data-act="restore"]');
    if (!btn) return;
    disarm();
    btn.disabled = !restoreTarget();
  }

  async function restoreNow(btn) {
    const target = restoreTarget();
    if (!target) return;
    if (restore.dirty() && !btn.classList.contains("armed")) {
      btn.classList.add("armed");
      btn.textContent = RESTORE_ARMED;
      armTimer = setTimeout(disarm, ARM_MS);
      return;
    }
    disarm();
    btn.disabled = true;
    try {
      await restore.run(target.id, target.label);
    } finally {
      btn.disabled = !restoreTarget();
    }
  }

  // sinceBundle shows what changed in the object after a bundle was built;
  // a bundle with nothing after it says so instead of drawing an empty diff.
  function sinceBundle(b) {
    if (b.since > 0) {
      readDiff({ from: b.commit, to: state.history.commits[0].id, label: "bundle", bundle: b });
      return;
    }
    state.seq++;
    markBundle(b);
    paint(null, tr(`<div class="ed-note">Nothing changed in this object since bundle ${escapeHTML(b.id)}.</div>`, `<div class="ed-note">Rien n'a changé dans cet objet depuis le bundle ${escapeHTML(b.id)}.</div>`));
  }
}

// fileHTML is one file of a patch: its name and change, then its lines, each
// in the colours of the file's own language.
function fileHTML(f) {
  const lang = /\.py$/.test(f.path) ? "python" : /\.(sql|hql)$/.test(f.path) ? "sql_query" : /\.json$/.test(f.path) ? "json" : "";
  const gutter = (l, mark) =>
    `<span class="ed-side"><span class="ed-num ed-num-here">${l.here || ""}</span>` +
    `<span class="ed-num ed-num-there">${l.there || ""}</span><span class="ed-mark">${mark}</span></span>`;
  const rows = f.lines.map((l) => {
    if (l.kind === "@") return `<div class="ed-line ed-fold">${gutter(l, "")}<span>${escapeHTML(l.text)}</span></div>`;
    const cls = l.kind === "+" ? "ed-add" : l.kind === "-" ? "ed-del" : "ed-keep";
    const code = lang && isHighlightable(l.text) ? highlight(l.text, lang) : escapeHTML(l.text);
    return `<div class="ed-line ${cls}">${gutter(l, escapeHTML(l.kind.trim()))}<code>${code}</code></div>`;
  }).join("");
  // On one line: the patch is set in pre, where the whitespace between two
  // tags is a blank line.
  return `<div class="hist-file"><span class="hist-path">${escapeHTML(f.path)}</span>` +
    `<span class="hist-count">+${f.added} −${f.removed}</span></div><div class="ed-rows">${rows}</div>`;
}

// when says a date the way the rest of the window does.
function when(ms) {
  if (!ms) return "";
  const d = new Date(ms);
  return d.toLocaleDateString("fr-FR", { day: "2-digit", month: "2-digit", year: "2-digit" }) +
    " " + d.toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit" });
}
