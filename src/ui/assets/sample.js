// Rows on screen: a dataset's first lines, or what a recipe's query returned.
//
// One renderer for both, because it is one question — what does this data
// look like — asked from two places, and two tables would drift apart in the
// details that matter: which columns are numbers, what an empty cell means,
// whether the rows shown are all of them. All of it is decided in Go and
// arrives with the rows — the profile under each column name, the two orders
// each column sorts in, the cells whose value was cut; this draws them and
// rearranges rows by the indices it was given.

import { tr } from "./i18n.js";
import { colName, escapeHTML } from "./api.js";

// The state of each mounted table, by its box: the rows it shows, the sort on
// them and what its owner wants to hear about. A box is re-rendered by
// innerHTML, so its listeners are attached once and read the state here.
const mounted = new WeakMap();
// The same boxes, to walk when the case of column names changes: few, and
// dropped once they leave the page.
const wired = new Set();

document.addEventListener("legato:names", () => {
  for (const box of wired) {
    const st = mounted.get(box);
    if (!box.isConnected || !st) { wired.delete(box); continue; }
    const cols = st.s.columns || [];
    box.querySelectorAll(".smp thead th[data-col]").forEach((th, j) => {
      if (cols[j]) th.outerHTML = headHTML(st.s, cols[j], j, st.sort, st.pinned);
    });
    const card = box.querySelector(".smp-card");
    if (card && st.card !== null) card.innerHTML = cardHTML(st, st.card);
  }
});

// sampleHTML is the table and what it covers.
//
//   head    what the caller has to say first — where the rows came from;
//           plain text
//   sort    { col, dir, server } — the order shown; `server` when the rows
//           arrived in it, sorted by the database, and are not rearranged
//   tools   markup the caller puts at the end of the head line
//   pinned  the name of the column held at the left edge
//   tail    what follows the count: how many rows there are in all
export function sampleHTML(s, { head = "", sort = null, tools = "", pinned = "", tail = "" } = {}) {
  const cols = s.columns || [];
  const rows = s.rows || [];
  const count = rows.length
    ? `${rows.length} ${tr("row", "ligne")}${rows.length > 1 ? "s" : ""}${s.more ? tr(", and more after", ", et d'autres après") : ""}`
    : tr("No rows", "Aucune ligne");
  const top = [head, count, tail].filter(Boolean).join(" · ");
  const th = cols.map((c, j) => headHTML(s, c, j, sort, pinned)).join("");
  const notes = (s.notes || []).map((n) => `<li>${escapeHTML(n)}</li>`).join("");
  return `<div class="smp-head"><span class="smp-count">${escapeHTML(top)}</span>${tools}</div>` +
    (cols.length
      ? `<div class="smp-scroll"><table class="smp"><thead><tr><th class="smp-n"></th>${th}</tr></thead>` +
        `<tbody>${bodyHTML(s, sort, pinned)}</tbody></table></div>`
      : "") +
    (notes ? `<ul class="smp-notes">${notes}</ul>` : "");
}

function headHTML(s, c, j, sort, pinned) {
  const p = (s.profiles || [])[j];
  const on = sort && sort.col === j;
  const arrow = on ? (sort.dir === "asc" ? " ↑" : " ↓") : "";
  const cls = [c.numeric ? "num" : "", on ? "sorted" : "", c.name === pinned ? "pin" : ""].filter(Boolean).join(" ");
  return `<th class="${cls}" data-col="${j}" aria-sort="${on ? (sort.dir === "asc" ? "ascending" : "descending") : "none"}">` +
    `<button class="smp-colbtn" type="button" data-col="${j}" title="${escapeHTML(profileTitle(s, c, p))}">` +
    `<span class="smp-col">${escapeHTML(colName(c.name))}${arrow}</span>` +
    `${c.type ? `<span class="smp-type">${escapeHTML(c.type)}</span>` : ""}` +
    (p ? profileHTML(s, c, p) : "") +
    `</button></th>`;
}

// profileHTML is the column's shape in one line: a histogram for a number, the
// share of its most frequent values for anything else, and the figure that
// matters most beside it.
function profileHTML(s, c, p) {
  const n = (s.rows || []).length;
  if (!n) return "";
  let graph = "";
  if (p.bins && p.bins.length) {
    const peak = Math.max(...p.bins);
    graph = `<span class="smp-hist" aria-hidden="true">` +
      p.bins.map((b) => `<i style="height:${b ? Math.max(8, Math.round((b / peak) * 100)) : 0}%"></i>`).join("") +
      `</span>`;
  } else {
    const parts = (p.top || []).map((t, k) => `<i class="t${k}" style="width:${(t.count / n) * 100}%"></i>`);
    if (p.empty) parts.push(`<i class="e" style="width:${(p.empty / n) * 100}%"></i>`);
    graph = `<span class="smp-bar" aria-hidden="true">${parts.join("")}</span>`;
  }
  let fig;
  if (p.empty === n) fig = tr("always empty", "toujours vide");
  else if (p.bins && p.bins.length) fig = `${p.min} … ${p.max}`;
  else if (p.unique) fig = tr("all different", "toutes différentes");
  else fig = tr(`${p.distinct} value${p.distinct > 1 ? "s" : ""}`, `${p.distinct} valeur${p.distinct > 1 ? "s" : ""}`);
  if (p.empty && p.empty < n) fig += ` · ${p.empty} vide${p.empty > 1 ? "s" : ""}`;
  return `<span class="smp-prof">${p.empty === n ? "" : graph}<span class="smp-fig">${escapeHTML(fig)}</span></span>`;
}

function profileTitle(s, c, p) {
  if (!p) return colName(c.name);
  const n = (s.rows || []).length;
  const lines = [tr(`On ${n} row${n > 1 ? "s" : ""} read, not on the dataset:`, `Sur ${n} ligne${n > 1 ? "s" : ""} lue${n > 1 ? "s" : ""}, pas sur le dataset :`)];
  lines.push(tr(`${p.distinct} distinct value${p.distinct > 1 ? "s" : ""}, ${p.empty} empty`, `${p.distinct} valeur${p.distinct > 1 ? "s" : ""} distincte${p.distinct > 1 ? "s" : ""}, ${p.empty} vide${p.empty > 1 ? "s" : ""}`));
  if (p.min !== undefined && p.min !== "") lines.push(tr(`from ${p.min} to ${p.max}`, `de ${p.min} à ${p.max}`));
  if (p.unreadable) lines.push(tr(`${p.unreadable} cell${p.unreadable > 1 ? "s" : ""} that are not numbers`, `${p.unreadable} cellule${p.unreadable > 1 ? "s" : ""} qui ne sont pas des nombres`));
  for (const t of p.top || []) lines.push(`${t.value} · ${t.count}`);
  lines.push(tr("Click to sort, filter, hide or pin.", "Cliquer pour trier, filtrer, masquer ou épingler."));
  return lines.join("\n");
}

// displayOrder is the rows' indices as shown: as read, or in the order Go
// computed for the sorted column. A sort the database applied is already the
// order of the rows.
function displayOrder(s, sort) {
  const order = sort && !sort.server ? (s.orders || [])[sort.col]?.[sort.dir] : null;
  return order || (s.rows || []).map((_, i) => i);
}

function bodyHTML(s, sort, pinned) {
  const cols = s.columns || [];
  const rows = s.rows || [];
  const cut = new Set((s.cut || []).map(([r, j]) => r + ":" + j));
  return displayOrder(s, sort)
    .map((i) => {
      const r = rows[i];
      return `<tr data-row="${i}"><td class="smp-n" title="${tr("See the row as a card", "Voir la ligne en fiche")}">${i + 1}</td>` + cols
        .map((c, j) => {
          const v = r[j] ?? "";
          const cls = [c.numeric ? "num" : "", v === "" ? "empty" : "", cut.has(i + ":" + j) ? "cut" : "",
            c.name === pinned ? "pin" : ""].filter(Boolean).join(" ");
          return `<td class="${cls}" data-col="${j}">${escapeHTML(v)}</td>`;
        })
        .join("") + `</tr>`;
    })
    .join("");
}

// wireSample makes a table already in box answer: a column name opens what
// can be done with the column, a cell what can be done with its value, a row
// number the row as a card. The menus are the app's, which `openMenu` is.
//
// What the owner gives decides what is offered:
//   onFilter(term)        filter the dataset on a value — absent for a
//                         query's result, which is read again by running it
//   onCompose(column)     open the filter form on a column
//   onServerSort(sort)    sort the whole dataset, in its database, rather
//                         than the rows read
//   onHide(column)        stop reading a column
//   onPin(column|"")      hold a column at the left edge
export function wireSample(box, s, opts = {}) {
  const first = !mounted.has(box);
  const st = { s, sort: null, card: null, notify: () => {}, ...opts };
  mounted.set(box, st);
  pinOffset(box);
  if (!first) return;
  wired.add(box);
  box.addEventListener("click", (e) => {
    const st = mounted.get(box);
    if (!st || !(e.target instanceof Element)) return;
    if (onCardClick(box, st, e)) return;
    if (!st.openMenu) return;
    const head = e.target.closest(".smp-colbtn");
    if (head && box.contains(head)) {
      st.openMenu({ x: e.clientX, y: e.clientY, items: columnItems(box, st, Number(head.dataset.col)) });
      return;
    }
    const num = e.target.closest("td.smp-n");
    if (num && box.contains(num)) {
      openCard(box, st, Number(num.parentElement.dataset.row));
      return;
    }
    const td = e.target.closest("td[data-col]");
    // A drag that selected text is someone copying by hand, not asking.
    if (String(window.getSelection?.() || "")) return;
    if (td && box.contains(td)) {
      const row = Number(td.parentElement.dataset.row);
      const col = Number(td.dataset.col);
      st.openMenu({ x: e.clientX, y: e.clientY, items: cellItems(box, st, row, col, td.classList.contains("cut")) });
    }
  });
  box.addEventListener("keydown", (e) => {
    const st = mounted.get(box);
    if (!st || st.card === null) return;
    if (e.key === "Escape") {
      // The card's own Escape: back to the table, the panel stays open.
      e.stopPropagation();
      closeCard(box, st);
    } else if (e.key === "ArrowDown" || e.key === "j") {
      e.preventDefault();
      stepCard(box, st, 1);
    } else if (e.key === "ArrowUp" || e.key === "k") {
      e.preventDefault();
      stepCard(box, st, -1);
    }
  });
}

// pinOffset puts a pinned column right after the row numbers once it sticks:
// the numbers' width is the layout's, known only once drawn.
function pinOffset(box) {
  const n = box.querySelector(".smp thead th.smp-n");
  const table = box.querySelector(".smp");
  if (n && table) table.style.setProperty("--pin-left", n.offsetWidth + "px");
}

function setSort(box, st, sort) {
  st.sort = sort;
  const table = box.querySelector(".smp");
  if (!table) return;
  table.querySelector("tbody").innerHTML = bodyHTML(st.s, sort, st.pinned);
  const ths = table.querySelectorAll("thead th[data-col]");
  const cols = st.s.columns || [];
  ths.forEach((th, j) => { th.outerHTML = headHTML(st.s, cols[j], j, sort, st.pinned); });
  if (st.onSort) st.onSort(sort);
}

function columnItems(box, st, j) {
  const c = st.s.columns[j];
  const p = (st.s.profiles || [])[j] || {};
  const n = (st.s.rows || []).length;
  const on = st.sort && st.sort.col === j ? st.sort.dir : null;
  const up = c.numeric ? tr("from smallest to largest", "du plus petit au plus grand") : tr("from A to Z", "de A à Z");
  const down = c.numeric ? tr("from largest to smallest", "du plus grand au plus petit") : tr("from Z to A", "de Z à A");
  const items = [{ head: colName(c.name) + (c.type ? ` · ${c.type}` : "") }];
  if (st.onServerSort) {
    // Sorted by the database, over the whole dataset: the first rows of that
    // order, not the rows already read rearranged.
    items.push(
      { label: tr(`Sort the whole dataset ${up}`, `Trier tout le dataset ${up}`), hint: on === "asc" ? "✓" : "",
        title: tr("Sorted by the database, on the whole dataset", "Trié par la base, sur tout le dataset"),
        run: () => st.onServerSort({ column: c.name, desc: false }) },
      { label: tr(`Sort the whole dataset ${down}`, `Trier tout le dataset ${down}`), hint: on === "desc" ? "✓" : "",
        title: tr("Sorted by the database, on the whole dataset", "Trié par la base, sur tout le dataset"),
        run: () => st.onServerSort({ column: c.name, desc: true }) });
    if (st.sort) items.push({ label: tr("Reading order", "Ordre de lecture"), run: () => st.onServerSort(null) });
  } else {
    items.push(
      { label: tr(`Sort the rows read ${up}`, `Trier les lignes lues ${up}`), hint: on === "asc" ? "✓" : "",
        run: () => setSort(box, st, { col: j, dir: "asc" }) },
      { label: tr(`Sort the rows read ${down}`, `Trier les lignes lues ${down}`), hint: on === "desc" ? "✓" : "",
        run: () => setSort(box, st, { col: j, dir: "desc" }) });
    if (st.sort) items.push({ label: tr("Reading order", "Ordre de lecture"), title: tr("The order in which the rows were returned", "L'ordre dans lequel les lignes ont été rendues"),
      run: () => setSort(box, st, null) });
  }
  if (st.onPin || st.onHide) items.push({ sep: true });
  if (st.onPin) {
    items.push(st.pinned === c.name
      ? { label: tr("Unpin", "Ne plus épingler"), run: () => st.onPin("") }
      : { label: tr("Pin to the left", "Épingler à gauche"), run: () => st.onPin(c.name) });
  }
  if (st.onHide) {
    items.push({ label: tr("Hide this column", "Masquer cette colonne"), title: tr("Stop reading it: the next reading is lighter", "Ne plus la lire : la lecture suivante est plus légère"),
      disabled: (st.s.columns || []).length < 2, run: () => st.onHide(c.name) });
  }
  if (!st.onFilter) return items;
  // The most frequent values are at most three, so the menu stays short;
  // their counts are about the rows read, and the heading says it.
  items.push({ sep: true }, { head: tr(`Filter · frequencies over ${n} rows read`, `Filtrer · fréquences sur ${n} lignes lues`) });
  for (const t of p.top || []) {
    items.push({ label: `= ${short(t.value)}`, hint: String(t.count),
      run: () => st.onFilter({ column: c.name, op: "eq", value: t.value }) });
  }
  if (p.empty) {
    items.push({ label: tr("is empty", "est vide"), hint: String(p.empty), run: () => st.onFilter({ column: c.name, op: "empty" }) });
  }
  items.push({ label: tr("Other filter on this column…", "Autre filtre sur cette colonne…"), run: () => st.onCompose && st.onCompose(c.name) });
  return items;
}

function cellItems(box, st, row, j, cut) {
  const c = st.s.columns[j];
  const v = (st.s.rows[row] || [])[j] ?? "";
  const items = [{ head: tr(`${colName(c.name)} · row ${row + 1}`, `${colName(c.name)} · ligne ${row + 1}`) }];
  const f = st.onFilter;
  if (f) {
    if (v === "") {
      items.push({ label: tr("Filter: is empty", "Filtrer : est vide"), run: () => f({ column: c.name, op: "empty" }) },
        { label: tr("Exclude: is not empty", "Exclure : n'est pas vide"), run: () => f({ column: c.name, op: "nonempty" }) });
    } else if (cut) {
      // What is on screen is not the value: = would look for another one.
      // The beginning shown is exact, and « commence par » says only that.
      const start = v.replace(/…$/, "");
      items.push({ label: tr(`Starts with « ${short(start)} »`, `Commence par « ${short(start)} »`), title: tr("Value cut for display: only its start is sure", "Valeur coupée à l'affichage : seul son début est sûr"),
        run: () => f({ column: c.name, op: "starts", value: start }) });
    } else {
      items.push({ label: `= ${short(v)}`, run: () => f({ column: c.name, op: "eq", value: v }) },
        { label: `≠ ${short(v)}`, run: () => f({ column: c.name, op: "ne", value: v }) });
      if (c.numeric) {
        items.push({ label: `≥ ${short(v)}`, run: () => f({ column: c.name, op: "ge", value: v }) },
          { label: `≤ ${short(v)}`, run: () => f({ column: c.name, op: "le", value: v }) });
      }
    }
    items.push({ sep: true });
  }
  items.push({ label: cut ? tr("Copy the start shown", "Copier le début affiché") : tr("Copy the value", "Copier la valeur"), disabled: v === "",
    run: () => copy(cut ? v.replace(/…$/, "") : v, st.notify) },
  { label: tr("See the row as a card", "Voir la ligne en fiche"), run: () => openCard(box, st, row) });
  return items;
}

// ---- one row, as a card ----
//
// Forty columns do not fit across a panel; one row read down does. The card
// takes the table's place — the table is hidden, not redrawn, so going back
// finds it scrolled where it was — and steps through the rows in the order
// they are shown.

function openCard(box, st, row) {
  const scroll = box.querySelector(".smp-scroll");
  if (!scroll) return;
  st.card = row;
  scroll.hidden = true;
  let card = box.querySelector(".smp-card");
  if (!card) {
    card = document.createElement("div");
    card.className = "smp-card";
    card.tabIndex = 0;
    scroll.after(card);
  }
  card.innerHTML = cardHTML(st, row);
  card.focus();
}

function closeCard(box, st) {
  st.card = null;
  box.querySelector(".smp-card")?.remove();
  const scroll = box.querySelector(".smp-scroll");
  if (scroll) scroll.hidden = false;
}

function stepCard(box, st, by) {
  const order = displayOrder(st.s, st.sort);
  const next = order[order.indexOf(st.card) + by];
  if (next !== undefined) openCard(box, st, next);
}

function cardHTML(st, row) {
  const s = st.s;
  const order = displayOrder(s, st.sort);
  const at = order.indexOf(row);
  const cut = new Set((s.cut || []).filter(([r]) => r === row).map(([, j]) => j));
  const fields = (s.columns || []).map((c, j) => {
    const v = s.rows[row][j] ?? "";
    const value = v === ""
      ? `<span class="smp-card-empty">vide</span>`
      : `<span class="smp-card-val${c.numeric ? " num" : ""}">${escapeHTML(v)}` +
        (cut.has(j) ? tr(`<span class="smp-card-cut">value cut for display</span>`, `<span class="smp-card-cut">valeur coupée à l'affichage</span>`) : "") + `</span>`;
    return `<div class="smp-card-row"><span class="smp-card-key">${escapeHTML(colName(c.name))}` +
      `<span class="smp-type">${escapeHTML(c.type || "")}</span></span>${value}</div>`;
  }).join("");
  return `<div class="smp-card-head">` +
    `<button class="btn btn-tiny" type="button" data-card="back">${tr("← Table", "← Tableau")}</button>` +
    tr(`<span class="smp-card-pos">Row ${row + 1} · ${at + 1} of ${order.length}</span>`, `<span class="smp-card-pos">Ligne ${row + 1} · ${at + 1} sur ${order.length}</span>`) +
    `<button class="btn btn-tiny" type="button" data-card="prev" ${at <= 0 ? "disabled" : ""} title="${tr("Previous (↑)", "Précédente (↑)")}">↑</button>` +
    `<button class="btn btn-tiny" type="button" data-card="next" ${at >= order.length - 1 ? "disabled" : ""} title="${tr("Next (↓)", "Suivante (↓)")}">↓</button>` +
    tr(`<button class="btn btn-tiny" type="button" data-card="copy" title="The row as JSON, as shown">Copy as JSON</button>`, `<button class="btn btn-tiny" type="button" data-card="copy" title="La ligne en JSON, telle qu'affichée">Copier en JSON</button>`) +
    `</div><div class="smp-card-body">${fields}</div>`;
}

function onCardClick(box, st, e) {
  const btn = e.target.closest("[data-card]");
  if (!btn || !box.contains(btn) || st.card === null) return false;
  const act = btn.dataset.card;
  if (act === "back") closeCard(box, st);
  else if (act === "prev") stepCard(box, st, -1);
  else if (act === "next") stepCard(box, st, 1);
  else if (act === "copy") {
    const obj = {};
    (st.s.columns || []).forEach((c, j) => { obj[c.name] = st.s.rows[st.card][j] ?? ""; });
    copy(JSON.stringify(obj, null, 2), st.notify, tr("Row copied as JSON.", "Ligne copiée en JSON."));
  }
  return true;
}

// ---- copying ----

// rowsAsTSV is what is on screen, in the order shown, the way a spreadsheet
// pastes it: tab-separated, a value holding a tab, a newline or a quote
// quoted the way Excel quotes it.
export function rowsAsTSV(s, sort = null) {
  const quote = (v) => (/[\t\n\r"]/.test(v) ? `"${v.replace(/"/g, '""')}"` : v);
  const cols = s.columns || [];
  const lines = [cols.map((c) => quote(c.name)).join("\t")];
  for (const i of displayOrder(s, sort)) {
    lines.push(cols.map((_, j) => quote(s.rows[i][j] ?? "")).join("\t"));
  }
  return lines.join("\n");
}

function short(v) {
  return v.length > 40 ? v.slice(0, 39) + "…" : v;
}

export async function copy(text, notify, said = "") {
  try {
    await navigator.clipboard.writeText(text);
    notify(said || tr(`Copied: ${short(text)}`, `Copié : ${short(text)}`), "");
  } catch {
    notify(tr("Copy refused by the browser.", "Copie refusée par le navigateur."), "warn");
  }
}
