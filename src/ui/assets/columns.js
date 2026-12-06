// The column lineage of a dataset, on a canvas of its own.
//
// The flow's canvas draws cards wired card to card; this one draws tables wired
// row to row, and the two are different pictures with different hit tests, so
// they are different canvases. What makes them one window is the hand-over:
// this one starts on the flow's own camera, over the flow's own picture, and
// each card that has a table here grows into it — sliding to its place and
// opening downwards into its columns — while the rest of the flow fades. The
// way back is the same motion reversed.
//
// Everything placed here was placed by the server (layout/columns.go): boxes,
// row centres and wire ends arrive in final coordinates. This file moves a
// camera, tweens rectangles and paints.

import { tr } from "./i18n.js";
import {
  paintGround, kindIcon, roundRect, withAlpha, truncateMiddle, nameFont, subFont,
  readColors, easeInOut, clamp, MOTION, fontStack,
  castLift, strokeLiftLip, paintLaneHeader, laneHeaderFont, LANE,
} from "./flow.js";
import { colName } from "./api.js";

// The measures layout/columns.go lays out with. The header is a flow card's
// height: a card opening into a table keeps its name where it was.
const BOX = { HEADER: 46, FOOT: 22, PAD_END: 6, RADIUS: 8, ICON: 26, ICON_X: 10, TEXT_X: 46, ROW_X: 16, TYPE_PAD: 14 };

// How long one hop of the wave takes to draw, as on the flow's lineage: the
// links arrive from the table asked about outwards, one layer at a time. A
// column's trail, when it lights up, arrives the same way from that column.
const HOP_MS = 280;

// The scale the view frames at: never past 1, where the tables are at their
// own size, and not so far back that the names can no longer be read — at
// 0.55, measured, a row's name was six pixels high. Past that the view centres
// on the table asked about instead of showing all.
const FRAME = { MAX: 1, MIN: 0.8, PAD: 56 };

const MIN_SCALE = 0.08;
const MAX_SCALE = 3;

// Below this many screen pixels a row's text is not drawn: it would be a grey
// line, and a grey line says it better.
const MIN_TEXT_PX = 5;

export class ColumnView {
  constructor(canvas, flow) {
    this.canvas = canvas;
    this.ctx = canvas.getContext("2d", { alpha: false });
    this.flow = flow;
    this.data = null;
    this.boxes = new Map();
    this.scale = 1;
    this.offsetX = 0;
    this.offsetY = 0;
    this.dpr = window.devicePixelRatio || 1;
    this.colors = readColors();
    this._tiles = new Map();
    this._morph = null;
    this._wave = null;
    this._frame = 0;
    this.hot = null;
    this.pinned = null;
    this.hoverHeader = null;
    this.listeners = { refocus: [], hover: [], closed: [], viewport: [] };
    this._bindEvents();
    // A row is measured in a monospace font, so the case of its name changes
    // what is written and never the width the layout gave it: no new layout.
    document.addEventListener("legato:names", () => this.refreshColors());
    if (typeof ResizeObserver === "function") {
      new ResizeObserver(() => this._resize()).observe(canvas);
    }
  }

  get active() { return !!this.data; }
  get viewW() { return this.canvas.clientWidth; }
  get viewH() { return this.canvas.clientHeight; }

  on(event, fn) {
    this.listeners[event]?.push(fn);
    return this;
  }

  _emit(event, payload) {
    for (const fn of this.listeners[event] || []) fn(payload);
  }

  refreshColors() {
    this.colors = readColors();
    this._tiles.clear();
    if (this.data) this._prepare();
    this.schedule();
  }

  // ---- opening, changing, closing ----

  // open takes over from the flow: same camera, same picture, and every card
  // of the lineage travels to its table.
  open(data) {
    const flow = this.flow;
    this.canvas.hidden = false;
    this._resize();
    this.scale = flow.scale;
    this.offsetX = flow.offsetX;
    this.offsetY = flow.offsetY;
    const from = new Map();
    for (const b of data.boxes) {
      const node = flow.byId?.get(b.id);
      if (node) from.set(b.id, flow.screenRect(node));
    }
    this._set(data);
    this._start({ from, leaving: [], snapshot: "out", cam1: this._frameFor(data) });
  }

  // update replaces one lineage with another — a table's header was clicked —
  // and the tables both have in common travel between them.
  update(data) {
    const from = new Map();
    const leaving = [];
    for (const [id, b] of this.boxes) {
      const r = this._screenOf(b);
      if (data.boxes.some((n) => n.id === id)) from.set(id, r);
      else leaving.push({ box: b, rect: r });
    }
    this._set(data);
    this._start({ from, leaving, snapshot: null, cam1: this._frameFor(data) });
  }

  // close hands back to the flow: every table shrinks to its card, and the
  // flow fades back in under them.
  close() {
    if (!this.data) return;
    const flow = this.flow;
    const to = new Map();
    for (const [id, b] of this.boxes) {
      const node = flow.byId?.get(id);
      if (node) to.set(id, flow.screenRect(node));
    }
    this.pinned = this.hot = null;
    this._emit("hover", null);
    this._start({
      to, leaving: [], snapshot: "in",
      cam1: { scale: flow.scale, offsetX: flow.offsetX, offsetY: flow.offsetY },
      done: () => {
        this.data = null;
        this.boxes = new Map();
        this.canvas.hidden = true;
        this._emit("closed");
      },
    });
  }

  // dismiss ends the view at once, for a flow replaced under it.
  dismiss() {
    if (this._frame) cancelAnimationFrame(this._frame);
    this._frame = 0;
    this._morph = this._wave = null;
    this.data = null;
    this.boxes = new Map();
    this.canvas.hidden = true;
  }

  _set(data) {
    this.data = data;
    this.boxes = new Map(data.boxes.map((b) => [b.id, b]));
    this.focus = data.boxes.find((b) => b.focus) || data.boxes[0];
    this.pinned = this.hot = null;
    this.hoverHeader = null;
    this._lit = null;
    this._prepare();
  }

  _start({ from = null, to = null, leaving, snapshot, cam1, done = null }) {
    const motion = this.flow.motion;
    this._morph = {
      t0: performance.now(), from, to, leaving, snapshot, done,
      cam0: { scale: this.scale, offsetX: this.offsetX, offsetY: this.offsetY }, cam1,
      dur: motion ? MOTION.LAYOUT_MS : 0,
    };
    // The links wait for the tables: a wire to a row that is still on its way
    // there would be drawn to the wrong place.
    this._wave = to ? null : { t0: this._morph.t0 + this._morph.dur, still: !motion };
    this.schedule();
  }

  // _frameFor is where the camera goes for a lineage: all of it if it can be
  // read whole, centred on the table asked about otherwise.
  _frameFor(data) {
    const flow = this.flow;
    const usableW = flow.usableW;
    const usableH = flow.usableH;
    const top = flow.topInset;
    const fit = Math.min((usableW - FRAME.PAD * 2) / Math.max(1, data.width),
      (usableH - FRAME.PAD * 2) / Math.max(1, data.height));
    const scale = clamp(fit, FRAME.MIN, FRAME.MAX);
    if (fit >= FRAME.MIN) {
      return {
        scale,
        offsetX: (usableW - data.width * scale) / 2,
        offsetY: top + (usableH - data.height * scale) / 2,
      };
    }
    const f = this.focus;
    const cy = f.y + Math.min(f.h, usableH / scale - FRAME.PAD * 2) / 2;
    return {
      scale,
      offsetX: usableW / 2 - (f.x + f.w / 2) * scale,
      offsetY: top + usableH / 2 - cy * scale,
    };
  }

  // ---- measuring once ----

  // The labels are cut once per lineage and not per frame: a table's room does
  // not change with the zoom, only how big it is drawn.
  _prepare() {
    const ctx = this.ctx;
    const incoming = new Map();
    for (const l of this.data.links) {
      if (l.stop || !l.toCol) continue;
      const k = key(l.to, l.toCol);
      if (!incoming.has(k)) incoming.set(k, []);
      incoming.get(k).push(l);
    }
    this.incoming = incoming;
    // A recipe that could not be read has no box: the links into it are stubs
    // out of their rows, and the topmost of each table's stubs to one recipe
    // says what kind of recipe it is, beside its free end.
    const tops = new Map();
    for (const l of this.data.links) {
      if (!l.stop) continue;
      l._label = "";
      const g = (l.toCol ? l.to : l.from) + "\u0000" + l.recipe;
      if (!tops.has(g) || l.y1 < tops.get(g).y1) tops.set(g, l);
    }
    // What the recipe is, and not its name: between a stub's end and the next
    // layer there is room for « Python · non lu » and no more — a name is
    // forty characters on a real instance. The row's card names the recipe.
    for (const l of tops.values()) l._label = l.label || tr("not read", "non lu");
    for (const b of this.data.boxes) {
      ctx.font = nameFont(12);
      b._title = truncateMiddle(ctx, b.title || b.id, b.w - BOX.TEXT_X - 14);
      ctx.font = subFont();
      b._sub = truncateMiddle(ctx, b.sub || "", b.w - BOX.TEXT_X - 14);
      b._colour = this.colors["--node-dataset"];
      for (const r of b.rows || []) {
        const ins = incoming.get(key(b.id, r.name)) || [];
        const derived = ins.find((l) => l.derived);
        // A row reached only by name says so on itself: the link into it is
        // a lead, and the row is where someone reads the table.
        const guessed = ins.length && ins.every((l) => l.byName);
        r._tag = derived ? (derived.kind === "agg" ? "Σ" : "ƒ") : guessed ? "≈" : "";
        ctx.font = nameFont(11);
        r._type = r.type ? truncateMiddle(ctx, r.type, 90) : "";
        const typeW = r._type ? ctx.measureText(r._type).width + 10 : 0;
        ctx.font = nameFont(12);
        const tagW = r._tag ? 16 : 0;
        r._label = truncateMiddle(ctx, colName(r.name), b.w - BOX.ROW_X - BOX.TYPE_PAD - typeW - tagW);
        r._ends = (b.ends || {})[r.name] || [];
      }
    }
  }

  // ---- the camera ----

  _screenOf(b) {
    return {
      x: b.x * this.scale + this.offsetX,
      y: b.y * this.scale + this.offsetY,
      w: b.w * this.scale,
      h: b.h * this.scale,
    };
  }

  toLayout(sx, sy) {
    return { x: (sx - this.offsetX) / this.scale, y: (sy - this.offsetY) / this.scale };
  }

  zoomAt(factor, sx, sy) {
    const next = clamp(this.scale * factor, MIN_SCALE, MAX_SCALE);
    const p = this.toLayout(sx, sy);
    this.scale = next;
    this.offsetX = sx - p.x * next;
    this.offsetY = sy - p.y * next;
    this.schedule();
  }

  fit() {
    if (!this.data || this._morph) return;
    Object.assign(this, this._frameFor(this.data));
    this.schedule();
  }

  // ---- what is lit ----

  // The trail of one row: what it is made of, all the way up, and what is
  // made of it, all the way down — not sideways, which is the same rule the
  // server walked by.
  _trail(at) {
    const rows = new Set([key(at.box, at.col)]);
    // Each link with how many hops it is from the column, and which way the
    // walk crossed it: the wave that draws the trail goes by both. Breadth
    // first, so that a link reached by two paths counts the shorter.
    const links = new Map();
    const ls = this.data.links;
    for (const up of [true, false]) {
      let front = [key(at.box, at.col)];
      for (let hop = 0; front.length; hop++) {
        const next = [];
        for (const k of front) {
          ls.forEach((l, i) => {
            const here = up ? key(l.to, l.toCol || "") : key(l.from, l.fromCol || "");
            if (here !== k || links.has(i)) return;
            links.set(i, { hop, up });
            const far = up ? key(l.from, l.fromCol || "") : key(l.to, l.toCol || "");
            rows.add(far);
            next.push(far);
          });
        }
        front = next;
      }
    }
    return { rows, links, at: key(at.box, at.col) };
  }

  // _light lights the trail of a column, or none. A trail that is not the one
  // already lit starts its wave; the same one, asked for again, stays drawn.
  _light(at) {
    const lit = at ? this._trail(at) : null;
    lit && (lit.t0 = lit.at === this._lit?.at ? this._lit.t0 : performance.now());
    this._lit = lit;
  }

  _setHot(hit) {
    const same = (a, b) => (a && b ? a.box === b.box && a.col === b.col : a === b);
    if (same(hit, this.hot)) return;
    this.hot = hit;
    this._light(this.pinned || this.hot);
    this._emit("hover", hit ? { ...hit, ...this.describe(hit) } : null);
    this.schedule();
  }

  // describe is what the hover card says about a row: where it comes from and
  // how, and where its reading stopped.
  describe(at) {
    const b = this.boxes.get(at.box);
    const row = b?.rows?.find((r) => r.name === at.col);
    const ins = (this.incoming.get(key(at.box, at.col)) || []);
    const outs = this.data.links.filter((l) => !l.stop && l.from === at.box && l.fromCol === at.col).length;
    // A table nothing in the lineage writes is where the project reads from.
    const source = b?.kind === "dataset" && !this.data.links.some((l) => l.to === at.box);
    return { table: b, row, ins, outs, source, ends: row?._ends || [] };
  }

  // ---- input ----

  _hit(sx, sy) {
    const p = this.toLayout(sx, sy);
    for (const b of this.data.boxes) {
      if (p.x < b.x || p.x > b.x + b.w || p.y < b.y || p.y > b.y + b.h) continue;
      if (p.y < b.y + BOX.HEADER) return { box: b.id, header: true };
      for (const r of b.rows || []) {
        if (Math.abs(r.y - p.y) <= 12) return { box: b.id, col: r.name };
      }
      return { box: b.id };
    }
    // A stub stands for its row: what the pointer finds there is the row's
    // card, which says which recipe stopped it and why.
    for (const l of this.data.links) {
      if (!l.stop || p.x < Math.min(l.x1, l.x2) || p.x > Math.max(l.x1, l.x2) || Math.abs(p.y - l.y1) > 8) continue;
      return l.toCol ? { box: l.to, col: l.toCol } : { box: l.from, col: l.fromCol };
    }
    return null;
  }

  _bindEvents() {
    const c = this.canvas;
    let drag = null;
    c.addEventListener("pointerdown", (e) => {
      if (!this.data || this._morph) return;
      try { c.setPointerCapture(e.pointerId); } catch { /* without capture */ }
      drag = { x: e.offsetX, y: e.offsetY, moved: false };
      c.classList.add("panning");
    });
    c.addEventListener("pointermove", (e) => {
      if (!this.data || this._morph) return;
      if (drag) {
        const dx = e.offsetX - drag.x, dy = e.offsetY - drag.y;
        if (Math.abs(dx) + Math.abs(dy) > 2) drag.moved = true;
        if (drag.moved) {
          this.offsetX += dx;
          this.offsetY += dy;
          drag.x = e.offsetX;
          drag.y = e.offsetY;
          this.schedule();
          return;
        }
      }
      const hit = this._hit(e.offsetX, e.offsetY);
      const header = hit?.header && hit.box !== this.data.dataset && this.boxes.get(hit.box)?.kind === "dataset" ? hit.box : null;
      if (header !== this.hoverHeader) {
        this.hoverHeader = header;
        this.schedule();
      }
      c.classList.toggle("over-node", !!(header || hit?.col));
      this._setHot(hit?.col ? { box: hit.box, col: hit.col, x: e.clientX, y: e.clientY } : null);
    });
    c.addEventListener("pointerup", (e) => {
      c.classList.remove("panning");
      const d = drag;
      drag = null;
      if (!d || d.moved || !this.data || this._morph) return;
      const hit = this._hit(e.offsetX, e.offsetY);
      if (hit?.header && hit.box !== this.data.dataset && this.boxes.get(hit.box)?.kind === "dataset") {
        this._emit("refocus", hit.box);
        return;
      }
      // A click pins the trail under the pointer so that it stays while the
      // pointer goes to read the far end of it; a second click, or one
      // anywhere else, lets it go.
      const at = hit?.col ? { box: hit.box, col: hit.col } : null;
      const same = at && this.pinned && at.box === this.pinned.box && at.col === this.pinned.col;
      this.pinned = same ? null : at;
      this._light(this.pinned || this.hot);
      this.schedule();
    });
    c.addEventListener("pointerleave", () => {
      if (this.hoverHeader) {
        this.hoverHeader = null;
        this.schedule();
      }
      this._setHot(null);
    });
    c.addEventListener("wheel", (e) => {
      e.preventDefault();
      if (!this.data || this._morph) return;
      this.zoomAt(Math.exp(-e.deltaY * 0.0015), e.offsetX, e.offsetY);
    }, { passive: false });
    c.addEventListener("dblclick", (e) => {
      if (this.data && !this._hit(e.offsetX, e.offsetY)) this.fit();
    });
  }

  // centerOn brings a row into the middle of what is in sight.
  centerOn(table, col) {
    const b = this.boxes.get(table);
    if (!b) return;
    const row = b.rows?.find((r) => r.name === col);
    const y = row ? row.y : b.y + b.h / 2;
    this.offsetX = this.flow.usableW / 2 - (b.x + b.w / 2) * this.scale;
    this.offsetY = this.flow.midY - y * this.scale;
    if (row) {
      this.pinned = { box: table, col };
      this._light(this.pinned);
    }
    this.schedule();
  }

  // ---- painting ----

  _resize() {
    this.dpr = window.devicePixelRatio || 1;
    const w = Math.max(1, Math.round(this.viewW * this.dpr));
    const h = Math.max(1, Math.round(this.viewH * this.dpr));
    if (this.canvas.width !== w || this.canvas.height !== h) {
      this.canvas.width = w;
      this.canvas.height = h;
    }
    this.schedule();
  }

  schedule() {
    if (this._frame || this.canvas.hidden) return;
    this._frame = requestAnimationFrame((now) => {
      this._frame = 0;
      this.draw(now);
    });
  }

  draw(now = performance.now()) {
    if (!this.data) return;
    const ctx = this.ctx;
    const m = this._morph;
    let t = 1;
    if (m) {
      t = m.dur ? clamp((now - m.t0) / m.dur, 0, 1) : 1;
      const e = easeInOut(t);
      const { cam0, cam1 } = m;
      this.scale = cam0.scale * Math.pow(cam1.scale / cam0.scale, e);
      this.offsetX = cam0.offsetX + (cam1.offsetX - cam0.offsetX) * e;
      this.offsetY = cam0.offsetY + (cam1.offsetY - cam0.offsetY) * e;
    }

    if (this.scale !== this._shownScale) {
      this._shownScale = this.scale;
      this._emit("viewport", this.scale);
    }

    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.fillStyle = this.colors["--bg"];
    ctx.fillRect(0, 0, this.canvas.width, this.canvas.height);
    paintGround(ctx, this, this.colors["--text-faint"], this._tiles);

    // The flow as it was left, fading out as the tables leave it — or back in
    // as they return to it. Its own ground is under the same camera at the
    // ends of the motion, so the two grids never show as two.
    if (m?.snapshot) {
      const a = m.snapshot === "out" ? 1 - clamp(t / 0.45, 0, 1) : clamp((t - 0.55) / 0.45, 0, 1);
      if (a > 0) {
        ctx.globalAlpha = a;
        ctx.drawImage(this.flow.canvas, 0, 0);
        ctx.globalAlpha = 1;
      }
    }

    // The links under the tables, so that a wire runs into a row's edge and
    // not across its text.
    const linkAlpha = m?.to ? 1 - clamp(t / 0.3, 0, 1) : m ? 0 : 1;
    let waving = false;
    if (linkAlpha > 0) waving = this._drawLinks(ctx, now, linkAlpha);

    const e = easeInOut(t);
    const drawn = [];
    for (const b of this.data.boxes) {
      const end = this._screenOf(b);
      let rect = end, alpha = 1;
      if (m) {
        const a = m.from ? m.from.get(b.id) : end;
        const z = m.to ? m.to.get(b.id) : end;
        if (m.from && !a) {
          alpha = clamp(t * 2 - 1, 0, 1);
        } else if (m.to && !z) {
          alpha = 1 - clamp(t * 2, 0, 1);
        } else if (m.to) {
          rect = lerpRect(this._screenOfAt(b, m.cam0), z, e);
        } else {
          rect = lerpRect(m.from ? a : end, end, e);
        }
      }
      // How far open the rows are: they open as a card leaves the flow and
      // close as it returns to it. Between two lineages a table is a table
      // the whole way, and its rows stay.
      const open = !m ? 1 : m.to ? 1 - t : m.snapshot === "out" ? t : 1;
      if (alpha > 0) drawn.push({ b, rect, alpha, open });
    }
    if (m) {
      for (const { box, rect } of m.leaving) {
        const alpha = 1 - clamp(t * 2, 0, 1);
        if (alpha > 0) drawn.push({ b: box, rect, alpha, open: 1 });
      }
    }
    // Every table stands off the ground on the zones' own lift, and all the
    // shadows go down before any table, so that one never falls across a
    // neighbour drawn before it. Cast by the height the table is open to.
    castLift(ctx, this.colors, this.dpr, drawn.map(({ b, rect, alpha }) => {
      const s = rect.w / b.w;
      return { x: rect.x, y: rect.y, w: rect.w, h: rect.h, r: BOX.RADIUS * s, alpha: alpha * alpha * alpha };
    }));
    for (const d of drawn) this._drawBox(ctx, d.b, d.rect, d.alpha, d.open);

    // The flow's lanes, with the flow's headers: they come in with the
    // tables and go with them.
    const laneAlpha = !m ? 1 : m.to ? 1 - clamp(t / 0.3, 0, 1) : m.snapshot === "out" ? clamp(t * 2 - 1, 0, 1) : 1;
    if (laneAlpha > 0) this._drawLanes(ctx, laneAlpha);
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.globalAlpha = 1;

    if (m && t >= 1) {
      this._morph = null;
      if (m.done) {
        m.done();
        return;
      }
    }
    // The frame that ends the motion drew no links; the wave starts on the next.
    if (this._morph || waving || (m && this._wave)) this.schedule();
  }

  // _drawLanes writes each lane's header over its run of tables, as the flow
  // writes it over its zones: held under the top bar when the lane runs on
  // above the window, never past the lane's end.
  _drawLanes(ctx, alpha) {
    const lanes = this.data.lanes;
    if (!lanes?.length) return;
    const { scale } = this;
    const px = LANE.FONT;
    const top = this.flow.topInset + LANE.STICK;
    ctx.save();
    ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    ctx.globalAlpha = alpha;
    laneHeaderFont(ctx);
    // All on one line, as on the flow: above the highest table of any lane.
    const head = Math.min(...lanes.map((l) => l.top));
    lanes.forEach((lane, i) => {
      const x = lane.x * scale + this.offsetX;
      const next = lanes[i + 1];
      const w = next ? next.x * scale + this.offsetX - x - LANE.GAP : Math.max(lane.w * scale, LANE.MIN_W);
      // By as much as the band left for it allows once zoomed out.
      const natural = head * scale + this.offsetY - Math.min(LANE.ABOVE, 30 * scale);
      const bottom = lane.bottom * scale + this.offsetY - LANE.ABOVE;
      const y = Math.min(Math.max(natural, top + px), bottom);
      if (x + w < 0 || x > this.viewW || y < this.flow.topInset || y > this.viewH + px) return;
      ctx.globalAlpha = alpha;
      paintLaneHeader(ctx, this.colors, {
        x, y, w, held: clamp((y - natural) / 8, 0, 1) * alpha,
        label: this.flow.laneName(lane, lane.index), count: lane.tables, color: lane.color,
      });
    });
    ctx.letterSpacing = "0px";
    ctx.restore();
  }

  // The rectangle a box had under the camera at the start of a motion: where
  // it was on screen when the motion began.
  _screenOfAt(b, cam0) {
    return {
      x: b.x * cam0.scale + cam0.offsetX,
      y: b.y * cam0.scale + cam0.offsetY,
      w: b.w * cam0.scale,
      h: b.h * cam0.scale,
    };
  }

  // _drawBox draws a table at a rectangle on screen. The rectangle may be a
  // card's on its way to becoming the table: the content is scaled to the
  // width, and the height cuts off the rows not yet opened.
  _drawBox(ctx, b, rect, alpha, open) {
    const dpr = this.dpr;
    const s = rect.w / b.w;
    if (!(s > 0)) return;
    const h = rect.h / s;
    ctx.setTransform(dpr * s, 0, 0, dpr * s, dpr * rect.x, dpr * rect.y);
    ctx.globalAlpha = alpha;
    const c = this.colors;
    const lit = this._lit;

    roundRect(ctx, 0, 0, b.w, h, BOX.RADIUS);
    ctx.fillStyle = c["--bg-elevated"];
    ctx.fill();
    strokeLiftLip(ctx, c, b.w, h, BOX.RADIUS, 1 / s);

    ctx.save();
    roundRect(ctx, 0, 0, b.w, h, BOX.RADIUS);
    ctx.clip();
    if (b.id === this.hoverHeader) {
      ctx.fillStyle = c["--bg-hover"];
      ctx.fillRect(0, 0, b.w, BOX.HEADER);
    }

    // The header: a flow card, as it was on the flow.
    const iy = (BOX.HEADER - BOX.ICON) / 2;
    roundRect(ctx, BOX.ICON_X, iy, BOX.ICON, BOX.ICON, 6);
    ctx.fillStyle = withAlpha(b._colour, 0.13);
    ctx.fill();
    kindIcon(ctx, "dataset", BOX.ICON_X + BOX.ICON / 2, iy + BOX.ICON / 2, b._colour, s);
    ctx.textBaseline = "middle";
    const big = s * 12 >= MIN_TEXT_PX;
    if (big) {
      ctx.font = nameFont(12);
      ctx.fillStyle = c["--text"];
      const mid = BOX.HEADER / 2;
      ctx.fillText(b._title, BOX.TEXT_X, b._sub ? mid - 7 : mid);
      if (b._sub) {
        ctx.font = subFont();
        ctx.fillStyle = c["--text-faint"];
        ctx.fillText(b._sub, BOX.TEXT_X, mid + 8);
      }
    }

    if (h > BOX.HEADER + 1) {
      ctx.globalAlpha = alpha * clamp(open * 1.6 - 0.4, 0, 1);
      ctx.beginPath();
      ctx.moveTo(0, BOX.HEADER + 0.5 / s);
      ctx.lineTo(b.w, BOX.HEADER + 0.5 / s);
      ctx.lineWidth = 1 / s;
      ctx.strokeStyle = c["--border"];
      ctx.stroke();
      for (const r of b.rows || []) {
        const y = r.y - b.y;
        if (y - 12 > h) break;
        const k = key(b.id, r.name);
        const on = lit?.rows.has(k);
        const here = (this.pinned && this.pinned.box === b.id && this.pinned.col === r.name) ||
          (this.hot && this.hot.box === b.id && this.hot.col === r.name);
        if (here || on) {
          ctx.fillStyle = here ? c["--bg-hover"] : withAlpha(c["--accent"], 0.08);
          ctx.fillRect(0, y - 12, b.w, 24);
          if (on) {
            ctx.fillStyle = c["--accent"];
            ctx.fillRect(0, y - 12, 2, 24);
          }
        }
        if (!big) continue;
        const dim = lit && !on;
        ctx.font = nameFont(12);
        ctx.fillStyle = c[on ? "--text" : dim ? "--text-faint" : "--text-dim"];
        ctx.fillText(r._label, BOX.ROW_X, y + 0.5);
        let right = b.w - BOX.TYPE_PAD;
        if (r._type) {
          ctx.font = nameFont(11);
          ctx.textAlign = "right";
          ctx.fillStyle = c["--text-faint"];
          ctx.fillText(r._type, right, y + 0.5);
          right -= ctx.measureText(r._type).width + 10;
          ctx.textAlign = "left";
        }
        if (r._tag) {
          ctx.font = `600 12px ${fontStack()}`;
          ctx.textAlign = "right";
          ctx.fillStyle = withAlpha(c["--node-recipe"], dim ? 0.4 : 1);
          ctx.fillText(r._tag, right, y + 0.5);
          ctx.textAlign = "left";
        }
      }
      if (b.others && big) {
        const y = b.h - BOX.PAD_END - BOX.FOOT / 2;
        if (y < h) {
          ctx.font = subFont();
          ctx.fillStyle = c["--text-faint"];
          ctx.fillText(tr(`+ ${b.others} more column${b.others > 1 ? "s" : ""}`, `+ ${b.others} autre${b.others > 1 ? "s" : ""} colonne${b.others > 1 ? "s" : ""}`), BOX.ROW_X, y);
        }
      }
    }
    ctx.restore();
    ctx.globalAlpha = alpha;

    // The edge: the accent for the table asked about, dashed for what this
    // view cannot see inside of — a table of another project.
    roundRect(ctx, 0, 0, b.w, h, BOX.RADIUS);
    ctx.lineWidth = (b.focus ? 1.8 : 1) / s;
    ctx.strokeStyle = b.focus ? c["--accent"] : b.id === this.hoverHeader ? c["--border-strong"] : c["--card-edge"] || c["--border"];
    if (b.foreign) ctx.setLineDash([4 / s, 3 / s]);
    ctx.stroke();
    ctx.setLineDash([]);

    // Where a row's reading stopped, on the side it stopped: an amber dot for
    // an impasse, a hollow one for a column born in its recipe. Never folded
    // away — the hover card says why, but the dot says where without asking.
    // A recipe that could not be read at all has its stub instead.
    if (open > 0.6) {
      for (const r of b.rows || []) {
        const y = r.y - b.y;
        if (y > h) break;
        for (const end of r._ends) {
          if (end.stop) continue;
          const x = end.side === "up" ? 0 : b.w;
          ctx.beginPath();
          ctx.arc(x, y, 3.5, 0, Math.PI * 2);
          if (end.origin) {
            ctx.fillStyle = c["--bg-elevated"];
            ctx.fill();
            ctx.lineWidth = 1.2;
            ctx.strokeStyle = c["--text-faint"];
            ctx.stroke();
          } else {
            ctx.fillStyle = c["--warn"];
            ctx.fill();
          }
        }
      }
    }
  }

  // _drawLinks draws every wire, those of the wave as far as it has got, and
  // says whether the wave is still going.
  _drawLinks(ctx, now, alpha) {
    const c = this.colors;
    const dpr = this.dpr;
    const lit = this._lit;
    const focusLayer = this.focus?.layer ?? 0;
    const w = this._wave;
    let going = false;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.lineCap = "round";

    const pass = (on) => {
      this.data.links.forEach((l, i) => {
        const isLit = lit ? lit.links.has(i) : false;
        if (isLit !== on) return;
        // A stub has a box at one end only, which stands for both.
        const a = this.boxes.get(l.from) || (l.stop && this.boxes.get(l.to));
        const b = this.boxes.get(l.to) || (l.stop && a);
        if (!a || !b) return;
        let p = 1;
        let back = false;
        const trail = on ? lit.links.get(i) : null;
        if (trail && !(w && !w.still)) {
          // The trail arrives from the column, hop by hop, on the side the
          // walk went — under it, the link is already drawn faint.
          back = trail.up;
          p = this.flow.motion ? clamp((now - lit.t0 - trail.hop * HOP_MS) / HOP_MS, 0, 1) : 1;
          if (p < 1) going = true;
          if (p <= 0) return;
        } else if (w && !w.still) {
          const hop = a.layer >= focusLayer ? a.layer - focusLayer : focusLayer - b.layer;
          back = a.layer < focusLayer;
          p = clamp((now - w.t0 - hop * HOP_MS) / HOP_MS, 0, 1);
          if (p < 1) going = true;
          if (p <= 0) return;
        }
        const x1 = l.x1 * this.scale + this.offsetX, y1 = l.y1 * this.scale + this.offsetY;
        const x2 = l.x2 * this.scale + this.offsetX, y2 = l.y2 * this.scale + this.offsetY;
        if (Math.max(x1, x2) < -20 || Math.min(x1, x2) > this.viewW + 20 ||
          Math.max(y1, y2) < -20 || Math.min(y1, y2) > this.viewH + 20) return;
        ctx.globalAlpha = alpha * (lit && !on ? 0.16 : 1);
        // Amber is everything that was not read: a stub into a recipe that
        // could not be, and a link guessed by the column's name across one.
        // It keeps its amber when the trail goes by — lit in the accent, a
        // guess would read as a lineage like the others.
        const guess = l.stop || l.byName;
        ctx.strokeStyle = guess ? c["--warn"] : on ? c["--accent"] : c["--edge"];
        // A pixel, or a hair over for what is lit: a wider stroke is one
        // Chrome triangulates on the CPU, and these are many.
        ctx.lineWidth = on ? 1.6 : 1;
        // Dashed, an impasse; dotted, a link by name — neither was read.
        const dash = l.stop ? [4, 3] : l.byName ? [1.5, 3] : null;
        if (dash) ctx.setLineDash(dash);
        if (l.stop) {
          traceStub(ctx, x1, y1, x2, y2, p, back);
        } else {
          traceWire(ctx, x1, y1, x2, y2, p, back);
        }
        ctx.stroke();
        if (dash) ctx.setLineDash([]);
        if (l.stop) this._drawStubEnd(ctx, l, x1, x2, y1, p);
      });
    };
    pass(false);
    if (lit) pass(true);
    ctx.globalAlpha = 1;
    if (w && !going) this._wave = null;
    return going;
  }

  // _drawStubEnd closes a stub on an amber dot where the reading stopped, and
  // the topmost of a group writes the recipe beside it.
  _drawStubEnd(ctx, l, x1, x2, y, p) {
    if (p < 1) return;
    const c = this.colors;
    const free = l.toCol ? x1 : x2;
    ctx.beginPath();
    ctx.arc(free, y, 2.6, 0, Math.PI * 2);
    ctx.fillStyle = c["--warn"];
    ctx.fill();
    if (!l._label || this.scale * 11 < MIN_TEXT_PX) return;
    ctx.save();
    ctx.translate(free, y);
    ctx.scale(this.scale, this.scale);
    ctx.font = subFont();
    ctx.textBaseline = "middle";
    // On a ground of its own: it is written where the next layer's wires fan
    // out, and would otherwise be read through them.
    const tw = ctx.measureText(l._label).width;
    const tx = l.toCol ? -8 - tw : 8;
    ctx.fillStyle = c["--bg"];
    ctx.fillRect(tx - 4, -8, tw + 8, 16);
    ctx.fillStyle = c["--warn"];
    ctx.fillText(l._label, tx, 0.5);
    ctx.restore();
  }
}

// traceStub is a stub drawn whole or up to a fraction of its length, from its
// row outwards.
function traceStub(ctx, x1, y1, x2, y2, p, back) {
  ctx.beginPath();
  if (back) {
    ctx.moveTo(x2, y2);
    ctx.lineTo(x2 + (x1 - x2) * p, y1);
  } else {
    ctx.moveTo(x1, y1);
    ctx.lineTo(x1 + (x2 - x1) * p, y2);
  }
}

function key(box, col) {
  return box + "\u0000" + (col || "").toLowerCase();
}

function lerpRect(a, b, e) {
  return {
    x: a.x + (b.x - a.x) * e,
    y: a.y + (b.y - a.y) * e,
    w: a.w + (b.w - a.w) * e,
    h: a.h + (b.h - a.h) * e,
  };
}

// traceWire is a link as an S between two row edges, drawn whole or up to a
// fraction of its length — from its start, or from its end when the wave runs
// upstream.
function traceWire(ctx, x1, y1, x2, y2, p, back) {
  const dx = Math.max(36, Math.abs(x2 - x1) / 2);
  const c1x = x1 + dx, c2x = x2 - dx;
  ctx.beginPath();
  if (p >= 1) {
    ctx.moveTo(x1, y1);
    ctx.bezierCurveTo(c1x, y1, c2x, y2, x2, y2);
    return;
  }
  const at = (t) => {
    const u = 1 - t;
    return {
      x: u * u * u * x1 + 3 * u * u * t * c1x + 3 * u * t * t * c2x + t * t * t * x2,
      y: u * u * u * y1 + 3 * u * u * t * y1 + 3 * u * t * t * y2 + t * t * t * y2,
    };
  };
  const n = 24;
  const from = back ? 1 : 0;
  const to = back ? 1 - p : p;
  let q = at(from);
  ctx.moveTo(q.x, q.y);
  for (let i = 1; i <= n; i++) {
    q = at(from + (to - from) * (i / n));
    ctx.lineTo(q.x, q.y);
  }
}
