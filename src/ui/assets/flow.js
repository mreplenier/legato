import { tr } from "./i18n.js";
import { getPref, setPref } from "./prefs.js";

// Canvas renderer for the flow graph.
//
// Positions arrive already computed from the Go side, so this file only paints.
// Three techniques keep a large flow at frame rate, and each is load-bearing:
//
//   Culling      — only nodes and edges intersecting the viewport are visited.
//   Batching     — draw calls are grouped by colour so fillStyle changes once
//                  per group rather than once per node; state changes are the
//                  expensive part of Canvas2D, not the fills.
//   Level of detail — pulled back, a zoned project is drawn as its zones
//                  rather than as thousands of cards two pixels wide. Shaping
//                  that many labels costs far more than every rectangle
//                  combined, and the zones are what you pulled back to see.

// What a build state is drawn as.
//
// Only the states worth doing something about get a mark. A project where
// everything is built would otherwise carry a green dot on every card, which
// says the same thing three hundred times and buries the four that do not. The
// absence of a mark is the ordinary case; the inspector answers precisely for
// whatever is selected, and the topbar counts what is not ordinary.
const STATE_MARKS = {
  out_of_date: { token: "--warn", hollow: false },
  failed: { token: "--danger", hollow: false },
  empty: { token: "--text-faint", hollow: true },
};

// An object a build is currently writing. Not a state DSS reports — it is what
// this window knows and the instance does not yet, which is exactly why it is
// worth drawing: it answers "where is the work happening" on the map rather
// than in a list.
const BUILDING_MARK = { token: "--accent", hollow: false };

// How a flow is drawn when what it shows is one build in progress.
//
// Not a dot per card. A build is a thing that happens *to* the flow, over time,
// and a row of coloured dots says only what a list already said in words. What
// the picture can say instead is the shape of it: the part that exists, the part
// being written this second, and the part that is still nothing. So the drawing
// splits across the three things a card already has.
//
//   the body     whether the object exists yet — solid once written, a dashed
//                outline while it is still only planned
//   the border   what is happening to it now — accent while it is being
//                written, danger where it stopped
//   the edges    how far the front has come: solid behind it, lit and running
//                across it, faint ahead of it
//
// Read together they are a front advancing through the flow, which is the one
// thing neither a list of steps nor a legend of dots can show.
const JOB_ANIM = {
  // One pass of the sweep across a card, in seconds. Slow enough to read as
  // one object being worked on rather than a flicker.
  SWEEP: 1.25,
  // How far back an object that does not exist yet stands.
  GHOST: 0.32,
  // How strongly the sweep tints the card it crosses.
  TINT: 0.3,
};

// The colours the key uses, which are the ones the cards and edges use. The key
// is allowed dots; the flow is not.
export const JOB_MARKS = {
  running: { token: "--accent", hollow: false },
  done: { token: "--ok", hollow: false },
  failed: { token: "--danger", hollow: false },
  waiting: { token: "--text-faint", hollow: true },
};

const NODE_COLORS = {
  dataset: "--node-dataset",
  recipe: "--node-recipe",
  managed_folder: "--node-folder",
  saved_model: "--node-model",
  model_evaluation_store: "--node-model",
  streaming_endpoint: "--node-streaming",
  unknown: "--node-unknown",
};

// A flow is drawn at two levels of detail, and the threshold is the zoom at
// which the level above it stops carrying information.
//
//   ZONE_MAP — below it the cards inside a zone are a few pixels of grey and say
//              nothing, so they are not drawn: the zone boxes stay exactly where
//              they were, their names grow, and what is left is a map of the
//              project and what runs between its zones. FADE is the band just
//              above it over which the map turns back into the flow, so that
//              zooming in resolves one into the other rather than switching.
//
//              That band happens in two halves rather than all at once. First
//              the zone's name shrinks and slides out above its box; only then
//              do the contents fade in underneath. Done together, the title of
//              a card and the first column of cards it is turning into are
//              written over each other for the whole width of the band.
//   SIMPLE   — below it the cards become plain rectangles in one batched path
//              per colour. Only a flow with no zones gets that far down, since a
//              zoned one has become its map by then.
const LOD = { ZONE_MAP: 0.26, FADE: 0.08, SIMPLE: 0.22 };

// The zone's name inside the flow: in flow units, so it stays welded to its box
// rather than drifting as the box grows under it, with a floor in screen pixels
// below which it would be a smudge.
const ZONE_LABEL = { SIZE: 15, MIN_PX: 11 };

// The zone's name once the box has become a card on the project map. Here the
// type is sized in *screen* pixels and never grows: a label that keeps its size
// in flow units while the box shrinks under it ends up filling the card edge to
// edge, which is what a card is not. It shrinks with the card when the card gets
// too short to give it room, drops what it holds before dropping its name, and
// stops being written at all once it would be unreadable — the ordinary way a
// map sheds detail rather than piling it up.
const ZONE_CARD = {
  TITLE_PX: 13,
  // Of the card's height, for the block — margin, title, gap, counts, margin —
  // about 4.5 titles tall.
  HELD_SHARE: 0.22,
  // Of the card's height, for the tightest block that still holds both lines.
  PACKED_SHARE: 0.38,
  // The smallest a title agrees to become so that a long name fits, as a share
  // of the size it would have had. Below it, legibility costs more than the
  // truncation it spares.
  TITLE_FLOOR_SHARE: 0.62,
  // The line under the title is in the mono, a step down and faint: figures
  // that line up from card to card, and a voice clearly not the title's.
  SUB_RATIO: 0.85,
  // Card height below which what the zone holds is dropped. Low enough that the
  // map pulled all the way back still says it: the counts are what a map of a
  // project is read for, more than the shape of its boxes. At HELD_SHARE it
  // leaves the title about 8 px, the smallest worth keeping the counts for.
  SUB_MIN_PX: 38,
  // Semibold, as the project's name in the top bar: at 700 the names were
  // the loudest thing on screen, louder than the cards they stand for.
  WEIGHT: 600,
  MIN_PX: 2, // title size below which nothing is written
  // The shared type stops shrinking here, so a card a little lower than the
  // fifth it is sized on still shows a smear of text rather than nothing.
  FLOOR_PX: 4,
};

// A zone box's corners: a little rounder than the cards it holds (CARD.RADIUS),
// so the two read as nested rather than as two of the same thing. In flow units,
// so the corner shrinks with the box — down to a floor in screen pixels, past
// which a project map pulled back far enough was a grid of square tiles in an
// interface where every other surface is rounded. The floor itself gives way
// to a share of the boxes' height: on a map where a box is fourteen pixels
// tall, seven pixels of corner turned every card into a pill.
const ZONE_RADIUS = 12;
const ZONE_RADIUS_MIN_PX = 7;
const ZONE_RADIUS_SHARE = 0.1;

// The smallest a label is written at on screen where it is held at a floor size
// rather than shrunk with its box: a recipe's operation, a proposed object's
// name. Cards themselves shrink whole (see _drawNodes). Names give up past
// MAX_LABELS of them at once, where they would overlap into a grey band
// whatever their size.
const LABEL_MIN_PX = 9.5;
const MAX_LABELS = 900;

// The light that runs along a lit route, in screen pixels and pixels per
// second: a streak that brightens from its tail to its head, over a track that
// steps back to let it be read. It runs along a build's front, and only
// there: a build is the one thing that moves on its own. A lineage draws
// itself once (see WAVE); what a filter, a hover or a selection lights holds
// still — streaks on those kept the whole canvas repainting under a
// question that had already been answered.
//
// One pattern for every lit route, inside a zone and between zones alike.
// They once had two — a sparse pulse on the edges and a tight march of dashes
// on the zone links — and a lit set crossing a zone boundary changed its look
// at the moment it was most worth following. A streak works at both lengths:
// on a short edge it is one light passing, on a long link several, and its
// tail says which way it goes even when frozen. Every route shares the phase,
// so lights leave every source at once and the whole set moves as one thing.
//
// LEVELS is how many steps the tail fades in: each is one stroke for every
// lit route on screen, so the cost is in strokes, not in streaks.
const BEAM = { LENGTH: 72, GAP: 150, SPEED: 150, LIFT: 0.35, LEVELS: 8, TRACK: 0.38 };

// A lineage draws itself, once, in waves outwards from what was asked about,
// and then holds still: the streaks said which way data runs, and never
// where the answer starts.
//
// Every lit route is some hops from the origins — downstream along the edges,
// upstream against them — and starts drawing HOP_MS after the routes one hop
// nearer, over DRAW_MS. Downstream it is drawn from its source, upstream from
// its target, so both halves grow away from the selection. Hops and not
// distance: what is two steps away arrives together however long the edges,
// which is what reads as a wave. (A fill moving at one speed along the drawn
// routes was tried and taken out: the front crawled along long edges and
// raced along short ones, and nothing arrived together.)
//
// A crossing between zones is two hops, the link between the boxes and the
// proxy's edge, drawn in the order the data takes them. A lineage started on
// the zone map counts only the crossings: the map draws nothing inside a
// zone, so a hop there is a zone further, and a slower one (MAP_HOP_MS). A
// lineage long enough to outlast MAX_MS steps faster rather than drag on.
//
// A piece of a crossing waits for the one drawn before it to get there:
// edges overlap by design, the next starting while the last is 80% drawn, but
// a link that left the zone's edge before the line into it had reached it
// read as the lineage skipping ahead. The link starts LEAD hops after the
// inner edge that comes before it, and the pieces of a crossing are GAP apart.
export const WAVE = { HOP_MS: 160, MAP_HOP_MS: 220, DRAW_MS: 400, MAX_MS: 2600, LEAD: 1, GAP: 2 };
// The landing page's mark (home.js) eases its wave with the same curve, as CSS.
export const WAVE_EASE = [0.3, 0.7, 0.3, 1];
const waveEase = cubicBezier(...WAVE_EASE);

// A proxy — an object of another zone drawn beside the recipe that uses it — is
// an outline with the zone's ground showing through, dotted where an object of
// another project is dashed, and a step back from the zone's own cards until
// something asks about it.
const PROXY = { ALPHA: 0.72, DASH: 1.5, GAP: 3 };

// The shortest time between two frames of something moving on a still view. A
// running light needs sixty a second to look smooth, and a screen at 144 Hz would
// otherwise ask for every one of its own.
const AMBIENT_MS = 1000 / 64;

// How long the view takes to travel to what it was asked to frame, and how long
// a new layout takes to settle from the old one. Longer than the panels' morph:
// the camera crosses a whole project, and a layout moves every card at once —
// both need the time for the eye to follow one object through the change.
export const MOTION = { CAMERA_MS: 420, LAYOUT_MS: 560 };

// How long a zone takes to step back, or to come forward again, when the
// lineage on the map changes under the pointer. Short: it follows the mouse
// across a row of zones, and must never lag behind it — but long enough that
// sweeping over the map reads as one light moving, not as boxes blinking.
const ZONE_FADE_MS = 200;

// How long the canvas takes to go from the map to the flow, or back, when it
// does so in one step rather than with the zoom: a lineage lit or put out at
// a scale where the map would show (see _shownAmount).
const LOD_STEP_MS = 240;

// How much of its strength a zone link keeps while nothing is asked of it, and
// how that depends on how many there are. A project of five zones has a handful
// of links and they are its whole structure, worth drawing firmly; one of thirty
// has a hundred, and at the same strength they become a hatch over the map.
// The strength falls with the square root of the count past DENSE, down to MIN.
const ZONE_LINK_REST = { MAX: 0.95, MIN: 0.32, DENSE: 10 };

// How finely beamsAlong walks a curve, in screen pixels per chord, and how far
// in screen pixels a straight piece of a streak may stray from it.
const BEAM_CHORD = 8;
const BEAM_FLAT = 0.3;
// How wide each step of the streak is in its picture (see _beamStrip): wide
// enough that smoothing it when it is stretched blurs only the seam.
const BEAM_STRIP_STEP = 16;

// Where the canvas is not left to cast a zone's shadows itself: a blur up to
// RINGS_UNDER device pixels wide is drawn ring by ring (see _castRings), a
// wider one on a small canvas where it comes out SAMPLE pixels wide (see
// _castShadow).
const SHADOW = { SAMPLE: 4, RINGS_UNDER: 8 };

// Whether the canvas casts the shadow of a rounded box for next to nothing,
// which Gecko's does and Chrome's does not: Chrome blurs each one in a GPU
// pass of its own, Gecko draws it from a blur it keeps. The hundred shadows of
// the zone map, which cost Chrome most of a frame, cost Gecko a millisecond —
// and the ways around them that spare Chrome cost Gecko more: ten
// milliseconds on a small canvas, and fifty for the boxes in a single path,
// whose whole bounding box Gecko blurs on the CPU. Both engines draw the same
// picture at a different price, so there is nothing to feature-test, and the
// engine is read from the user agent: Gecko's says Gecko/ and a date, where
// Blink's and WebKit's say "like Gecko".
const CASTS_ROUND_SHADOWS = /\bGecko\/\d/.test(navigator.userAgent);




// The air a zone box keeps around the objects being created inside it, in flow
// units. The same order as the padding the layout leaves around real objects:
// what is about to exist should sit in the box the way what exists already does.
const ZONE_GHOST_PAD = 22;

// How many lit nodes still get a name chip when zoomed out. Past this the chips
// would overlap into a single band of text and say less than nothing.
const MAX_NAME_CHIPS = 40;

// A lane's header, in screen pixels: the size it is written at, how far above
// the lane's first box its baseline sits, how far under the top bar it stays
// once the lane runs on above the window, the room the last one has, and the
// space kept before the next. TRACK is the letter-spacing of the capitals, in
// ems; COUNT_GAP the space before the count, wide enough, with the count a
// shade fainter, that "STEP 2" and its 14 zones never read as "STEP 214".
const LANE = { FONT: 11, TRACK: 0.06, COUNT_GAP: 12, ABOVE: 26, STICK: 12, MIN_W: 180, GAP: 16 };

// The absolute floor, for a flow with no zones to set one of its own.
const MIN_SCALE = 0.02;
const MAX_SCALE = 3;

// The ground: a grid of dots, anchored to the flow so that a pan or a zoom is
// felt against it, and kept between MIN_PX and twice that apart on screen
// whatever the zoom. Pulling back, every other dot fades out over the first
// half of the octave before the grid doubles; past it the grid is even again,
// which is what it is at almost every zoom. The dots themselves stay one size
// on screen: they are the surface, not something drawn on it.
const GROUND = { STEP: 24, MIN_PX: 14, RADIUS: 1, ALPHA: 0.26 };

// A dataset's card: an icon of its kind in a tinted square, then its name in
// the mono and what it is stored in. TEXT_X is where the name starts; the
// layout's LabelPad counts it, and a change here belongs there.
const CARD = { RADIUS: 8, ICON: 26, ICON_X: 10, TEXT_X: 46 };

// A recipe is a pill carrying its operation, after a dot of the recipe colour:
// layout.recipePad and recipeFont are its measures.
const RECIPE = { FONT: 12, DOT_X: 15, TEXT_X: 25 };

const OPPOSITE_KEY = { ArrowLeft: "ArrowRight", ArrowRight: "ArrowLeft", ArrowUp: "ArrowDown", ArrowDown: "ArrowUp" };

export class FlowView {
  constructor(canvas) {
    this.canvas = canvas;
    this.ctx = canvas.getContext("2d", { alpha: false });

    this.nodes = [];
    this.edges = [];
    // The objects of other zones drawn again beside the recipes that use them,
    // and the edges wiring them in; see setData.
    this.proxies = [];
    this.proxyEdges = [];
    this.zones = [];
    // A zone box grown to hold objects that do not exist yet; see _growZoneFor.
    this.zoneGrown = null;
    this.zoneLinks = [];
    this.contentW = 0;
    this.contentH = 0;
    // What a lineage was asked about, which is where it draws itself from
    // (see WAVE), and its plan once worked out. _waveSig outlives a reload, so
    // that one handing back the same lineage does not draw it again.
    this.origins = null;
    this._wave = null;
    this._waveSig = null;
    this._waveFresh = false;
    this._waveCarry = null;

    // Viewport transform: flow coords -> screen = (p * scale) + offset.
    this.scale = 1;
    this.offsetX = 0;
    this.offsetY = 0;
    // What the open panels cover of the canvas; see usableW.
    this._insetRight = () => 0;
    this._insetBottom = () => 0;

    // The labels are cut once, on loading, and the web font arrives after.
    // Measured with the fallback font, they are cut for a font that will not be
    // the one shown — the same trap as the palette's row of chips, and here it
    // cuts table names. They are measured again once the fonts are there.
    canvasFonts().then(() => {
      if (!this.nodes.length) return;
      this._prepareLabels();
      this.schedule();
    });

    this.hover = null;
    // The card a context menu is about. The pointer leaves the canvas to reach
    // the menu, and the card has to stay marked while it does.
    this.held = false;
    this.hoverZone = null;
    this.zonePreview = null;
    this.nodePreview = null;
    // A zone picked out on the map. Hovering says what a zone touches while the
    // pointer is on it; picking one says it after the pointer has moved on,
    // which is what you need to read the rest of the picture.
    this.pickedZone = null;
    // The zones selected on the map, by id — one to edit, several to act on at
    // once. The page owns the selection; this only draws it.
    this.zoneSel = new Set();
    // The zones' columns grouped by colour (layout/lanes.go), the header of
    // each as last drawn on screen, and the one being renamed.
    this.lanes = [];
    this._laneHits = [];
    this._laneEditing = -1;
    this.selected = null;
    // The objects picked together for acting on them at once, by id. Drawn as
    // selected, each one: it is a selection, not a highlight, so it takes no
    // channel from the one foreground the flow has.
    this.multi = new Set();
    // The rectangle a shift-drag is drawing, in flow coordinates, or null.
    this.marquee = null;
    this.matches = null; // Set of ids when a filter is active, else null

    // Objects a build is writing right now, by id.
    this.building = new Set();

    // Set while the flow on screen is one build's DAG: id -> "waiting" |
    // "running" | "done" | "failed". While it is set the whole picture is drawn
    // as that build's progress, because in that view the only thing anything on
    // screen is being asked is how far the job got with it.
    this.jobStates = null;
    // The same, rolled up per zone, so the links between boxes can carry the
    // front at the zoom where the cards no longer can.
    this.jobZones = null;

    // What the composer is proposing, placed in flow coordinates, or null. It is
    // not part of the flow: it is drawn over it, dashed, and disappears when the
    // panel closes without anything having been created.
    this.ghosts = null;

    // What a pending deletion would take, and what it would break. Two sets, or
    // null. Drawn on the cards themselves because the panel lists names, and a
    // name only says *where* once it is on the flow.
    this.doomed = null;

    // The verdict of a comparison against another instance, as ref -> status,
    // or null. Only the objects that differ are in it: a flow where every card
    // carried a verdict would say nothing, and what the view is for is the few
    // that stand out.
    this.diff = null;

    // How long each object takes to build, as 0..1 against the slowest, or null.
    // A separate channel from the diff because they are different questions and
    // only one is ever being asked.
    this.heat = null;
    this.heatZones = null;

    this.grid = null; // spatial index for hit testing
    this.cellSize = 400;

    this.dirty = false;
    // Whether the scene has changed since it was last painted whole. Only the
    // render loop's own frames — the ones asked for because something is
    // moving — leave it unset, and those repaint only where things move.
    this.stale = true;
    // Where the last whole paint drew something that moves, in flow
    // coordinates: what the loop's next frames repaint, and nothing else.
    this._moving = [];
    this._ambientAt = 0;
    this.listeners = { select: [], hover: [], viewport: [], menu: [], pick: [], marquee: [], zoneselect: [], zonepick: [], zonemarquee: [], zonehover: [], painted: [] };

    this.colors = readColors();
    this.dpr = window.devicePixelRatio || 1;

    // Whether anything lit is currently animating, recomputed every frame: it
    // is what keeps the render loop running, and what stops it. Whatever sets
    // it also says where it moves (_moves), for the frames that follow.
    this.flowing = false;
    // Each zone's way to its receded look and back: id -> { from, to, at }.
    this.zoneFade = new Map();
    this._zoneFading = false;
    // Where the step between the map and the flow has got to (_shownAmount).
    this._amount = null;
    this._amountEasing = false;
    const still = window.matchMedia("(prefers-reduced-motion: reduce)");
    this.motion = !still.matches;
    still.addEventListener("change", (e) => {
      this.motion = !e.matches;
      this.schedule();
    });

    // How a change the canvas asks for is shown in the rest of the page. A
    // click selects, and selecting reshapes the right-hand panel; the page
    // hands in its morph so that the panel changes shape instead of swapping,
    // without this file knowing there is a panel. Called with the change, at
    // the edge of the gesture, and nothing after it reads what it did.
    this.transition = (fn) => fn();

    this._bindEvents();
    this._observeResize();
  }

  on(event, fn) {
    if (this.listeners[event]) this.listeners[event].push(fn);
    return this;
  }

  _emit(event, payload) {
    for (const fn of this.listeners[event] || []) fn(payload);
  }

  // ---- data ----

  // frame: false leaves the viewport where it is instead of fitting the new
  // content to it. For a flow that replaces another the caller then has to say
  // where to look, and isolating does: at the object you were already on, at
  // the scale you were already reading it at.
  //
  // morph: true says the new flow is the same project seen again — reloaded
  // after a creation, a deletion, a move between zones; isolated or given back
  // whole — and the cards travel from where they were to where the new layout
  // puts them; see _layoutTween.
  setData(flow, { frame = true, morph = false } = {}) {
    const before = morph && this.motion && this.nodes.length ? this._onScreen(() => this._layoutSnapshot()) : null;
    this._layout = null;
    this._cam = null;
    this.nodes = flow.nodes || [];
    this.edges = flow.edges || [];
    this.project = flow.projectKey || "";
    this.instance = flow.instance || "";
    this.zones = flow.zones || [];
    this.zoneLinks = flow.zoneLinks || [];
    this.lanes = flow.lanes || [];
    this._laneHits = [];
    this.contentW = flow.width || 0;
    this.contentH = flow.height || 0;
    this.hover = null;
    this.held = false;
    this.pickedZone = null;
    this.hoverZone = null;
    this.zoneSel = new Set();
    this.selected = null;
    this.multi = new Set();
    this.marquee = null;
    this.matches = null;
    this.origins = null;
    this._wave = null;
    this.ghosts = null;
    this.doomed = null;
    this.diff = null;
    this.coverage = null;
    this.heat = null;
    this.heatZones = null;
    this.gap = null;

    // Index nodes by id once: edges reference ids, and resolving them per frame
    // through a linear scan is what turns a large flow quadratic.
    this.byId = new Map();
    for (const n of this.nodes) this.byId.set(n.id, n);

    // A proxy (layout.Proxy) is its object for everything but where it stands.
    // It inherits from it rather than copying it, so that every channel asking
    // about an id — a lineage, a filter, a build, a comparison — answers for
    // both cards at once, a state the object gains later shows on both, and
    // clicking either selects the one object there is.
    this.proxies = [];
    this.proxyEdges = [];
    for (const p of flow.proxies || []) {
      const real = this.byId.get(p.of);
      if (!real) continue;
      const n = Object.create(real);
      // host is the zone it is drawn in; zone, inherited, is its object's.
      Object.assign(n, { x: p.x, y: p.y, w: p.w, h: p.h, proxy: p.id, real, host: p.zone || "" });
      this.proxies.push(n);
      for (const e of p.edges || []) this.proxyEdges.push({ ...e, proxy: p.id });
    }

    this._prepareLabels();
    this._measureCardFloor();
    this._buildIndex();
    if (before) this._layout = this._layoutTween(before);
    if (frame) this.fit(48, { animate: false });
    else this.schedule();
  }

  // ---- a layout that settles from the one before ----
  //
  // A reload used to replace the picture: the object you were working on was
  // held in place by the anchor, and everything else jumped. After a creation
  // the question is "where did it go", after an isolation "which of these were
  // the ones I had", and a jump answers neither. So the cards travel: each one
  // present on both sides moves from its old place to its new one, the links
  // follow their ends, the zone boxes stretch, what is new fades in once the
  // others have made room, and what is gone fades out where it was.
  //
  // Nothing of this is kept in the flow's own data between frames. Each frame
  // writes the in-between positions, draws, and writes the final ones back, so
  // that hit testing, framing and every caller only ever see the new layout.

  // A new flow can land while the last one is still settling: leaving an
  // isolation gives the whole flow back at once and reads it again behind it,
  // and the reading comes back mid-way. Between two frames the flow holds its
  // final places (see _stepLayout) while the camera is where the last frame
  // left it, so a snapshot taken then started the next tween from where the
  // cards were going, not from where they were: they jumped there, and the
  // anchor, read from the same mix, moved the view too. So both read the
  // layout as it is on screen, and the snapshot copies what it keeps — the
  // running tween writes the final places back into the objects themselves.
  _onScreen(fn) {
    const restore = this._layout ? this._stepLayout(performance.now()) : null;
    try {
      return fn();
    } finally {
      restore?.();
    }
  }

  _layoutSnapshot() {
    // A copy keeps a proxy's prototype, which is its object.
    const copy = (o) => Object.assign(Object.create(Object.getPrototypeOf(o)), o);
    const zones = this.zones.map(copy);
    return {
      nodes: new Map(this.nodes.map((n) => [n.id, copy(n)])),
      edges: new Map(this.edges.map((e) => [e.from + "\u0000" + e.to, copy(e)])),
      proxies: new Map(this.proxies.map((p) => [p.proxy, copy(p)])),
      proxyEdges: new Map(this.proxyEdges.map((e) => [proxyEdgeKey(e), copy(e)])),
      zones: new Map(zones.map((z) => [z.id || "", { x: z.x, y: z.y, w: z.w, h: z.h, fade: z._fade ?? 1 }])),
      zoneObjs: zones,
      links: new Map(this.zoneLinks.map((l) => [l.from + "\u0000" + l.to, l.points])),
      cam: { scale: this.scale, offsetX: this.offsetX, offsetY: this.offsetY },
    };
  }

  _layoutTween(before) {
    const moves = [];
    const entering = [];
    // A card caught half faded in by the tween this one replaces goes on
    // from there, instead of showing at once.
    const rising = [];
    const keep = (n, o) => {
      if ((o._fade ?? 1) < 1) rising.push([n, o._fade]);
      if (o.x !== n.x || o.y !== n.y) moves.push([n, o.x, o.y, n.x, n.y]);
    };
    for (const n of this.nodes) {
      const o = before.nodes.get(n.id);
      if (!o) entering.push(n);
      else keep(n, o);
    }
    const leaving = [...before.nodes.values()].filter((o) => !this.byId.has(o.id));
    // A proxy travels as a card does, under its own id: it is a second card of
    // the same object, somewhere else.
    for (const p of this.proxies) {
      const o = before.proxies.get(p.proxy);
      if (!o) entering.push(p);
      else keep(p, o);
    }
    const shown = new Set(this.proxies.map((p) => p.proxy));
    const leavingProxies = [...before.proxies.values()].filter((o) => !shown.has(o.proxy));

    const paths = (items, old, key, get) => {
      const out = [];
      const fresh = new Set();
      for (const it of items) {
        const pts = get(it);
        const was = old.get(key(it));
        const from = was && (was.points || was);
        if (!pts || pts.length < 2) continue;
        if (!from || from.length < 2) { fresh.add(it); continue; }
        const m = Math.max(pts.length, from.length);
        out.push([it, stretch(from, m), stretch(pts, m), pts]);
      }
      return { out, fresh };
    };
    const edges = paths(this.edges, before.edges, (e) => e.from + "\u0000" + e.to, (e) => e.points);
    const kept = new Set(this.edges.map((e) => e.from + "\u0000" + e.to));
    const goneEdges = [...before.edges.entries()].filter(([k]) => !kept.has(k)).map(([, e]) => e);
    const links = paths(this.zoneLinks, before.links, (l) => l.from + "\u0000" + l.to, (l) => l.points);
    const proxyEdges = paths(this.proxyEdges, before.proxyEdges, proxyEdgeKey, (e) => e.points);
    const keptProxyEdges = new Set(this.proxyEdges.map(proxyEdgeKey));
    const goneProxyEdges = [...before.proxyEdges.entries()]
      .filter(([k]) => !keptProxyEdges.has(k)).map(([, e]) => e);
    const zones = [];
    const newZones = new Set();
    for (const z of this.zones) {
      const o = before.zones.get(z.id || "");
      if (o) zones.push([z, o, { x: z.x, y: z.y, w: z.w, h: z.h }]);
      else newZones.add(z);
      if (o && o.fade < 1) rising.push([z, o.fade]);
    }
    const ids = new Set(this.zones.map((z) => z.id || ""));
    const goneZones = before.zoneObjs.filter((z) => !ids.has(z.id || ""));

    if (!moves.length && !entering.length && !rising.length && !leaving.length &&
        !leavingProxies.length && !zones.length) return null;
    return {
      t0: 0, cam0: before.cam, cam1: null,
      moves, entering, rising, leaving, edges, goneEdges, links, zones, newZones, goneZones,
      leavingProxies, proxyEdges, goneProxyEdges,
    };
  }

  // _stepLayout writes where the layout has got to and returns what puts the
  // final one back, or null once it has arrived.
  _stepLayout(now) {
    const L = this._layout;
    // The view the caller chose for the new flow — kept where it was, centred
    // on the isolated object — is only known once the caller has chosen it,
    // which is after setData. The camera travels with the cards: an object
    // held in place on screen by the anchor then stays exactly in place, since
    // its flow position and the offsets move by the same fraction.
    if (!L.cam1) {
      L.cam1 = this._cam ? { ...this._cam.target } : { scale: this.scale, offsetX: this.offsetX, offsetY: this.offsetY };
      this._cam = null;
      L.t0 = now;
    }
    const t = Math.min(1, (now - L.t0) / MOTION.LAYOUT_MS);
    if (t >= 1) {
      this._layout = null;
      this.scale = L.cam1.scale;
      this.offsetX = L.cam1.offsetX;
      this.offsetY = L.cam1.offsetY;
      this._emit("viewport", this.scale);
      return null;
    }
    const e = easeInOut(t);
    const lerp = (a, b) => a + (b - a) * e;
    const { cam0, cam1 } = L;
    this.scale = cam0.scale * Math.pow(cam1.scale / cam0.scale, e);
    this.offsetX = lerp(cam0.offsetX, cam1.offsetX);
    this.offsetY = lerp(cam0.offsetY, cam1.offsetY);

    for (const [n, x0, y0, x1, y1] of L.moves) {
      n.x = lerp(x0, x1);
      n.y = lerp(y0, y1);
    }
    // What leaves goes in the first half, what arrives in the second: the
    // room a new card needs is made before it appears in it.
    const out = 1 - clamp(t * 2, 0, 1);
    const inn = clamp(t * 2 - 1, 0, 1);
    for (const n of L.entering) n._fade = inn;
    for (const [n, f] of L.rising) n._fade = f + (1 - f) * inn;
    // The zone boxes come and go with their cards rather than switching at
    // the middle: a box is the largest thing on the canvas, and one appearing
    // whole in one frame read as a blink.
    for (const z of L.newZones) z._fade = inn;
    for (const z of L.goneZones) z._fade = (z._fade0 ??= z._fade ?? 1) * out;
    // A leaving card is a copy (see _layoutSnapshot), which may have been
    // fading already.
    for (const n of L.leaving) n._fade = (n._fade0 ??= n._fade ?? 1) * out;
    for (const n of L.leavingProxies) n._fade = (n._fade0 ??= n._fade ?? 1) * out;
    const setPts = (list) => {
      for (const [it, a, b] of list) it.points = a.map((p, i) => ({ x: lerp(p.x, b[i].x), y: lerp(p.y, b[i].y) }));
    };
    setPts(L.edges.out);
    setPts(L.links.out);
    setPts(L.proxyEdges.out);
    for (const [z, a, b] of L.zones) {
      z.x = lerp(a.x, b.x); z.y = lerp(a.y, b.y);
      z.w = lerp(a.w, b.w); z.h = lerp(a.h, b.h);
    }

    const nodes = this.nodes, edges = this.edges, links = this.zoneLinks, boxes = this.zones;
    const proxies = this.proxies, proxyEdges = this.proxyEdges;
    if (L.leaving.length && out > 0) this.nodes = nodes.concat(L.leaving);
    if (L.leavingProxies.length && out > 0) this.proxies = proxies.concat(L.leavingProxies);
    // A link is one stroke in a batch and has no opacity of its own, so it
    // switches rather than fades: the links of what is leaving until the
    // middle, those of what arrives after it — each one with its card.
    if (t < 0.5) {
      this.edges = edges.filter((x) => !L.edges.fresh.has(x)).concat(L.goneEdges);
      this.proxyEdges = proxyEdges.filter((x) => !L.proxyEdges.fresh.has(x)).concat(L.goneProxyEdges);
      this.zoneLinks = links.filter((x) => !L.links.fresh.has(x));
      // And the boxes: one that empties stays as long as its cards do.
      this.zones = boxes.filter((z) => !L.newZones.has(z)).concat(L.goneZones);
    }
    return () => {
      this.nodes = nodes;
      this.zones = boxes;
      this.edges = edges;
      this.zoneLinks = links;
      this.proxies = proxies;
      this.proxyEdges = proxyEdges;
      for (const [n, , , x1, y1] of L.moves) { n.x = x1; n.y = y1; }
      for (const n of L.entering) delete n._fade;
      for (const [n] of L.rising) delete n._fade;
      for (const z of L.newZones) delete z._fade;
      for (const [it, , , pts] of L.edges.out) it.points = pts;
      for (const [it, , , pts] of L.links.out) it.points = pts;
      for (const [it, , , pts] of L.proxyEdges.out) it.points = pts;
      for (const [z, , b] of L.zones) Object.assign(z, b);
    };
  }

  // anchor is where the thing being looked at sits on screen, so that a reload
  // can put it back there: the selected zones, the selected object, the first
  // of a selection of several — or, failing all of them, whatever is nearest
  // the middle of the view. Taken before the new flow replaces this one.
  anchor() {
    return this._onScreen(() => this._anchor());
  }

  _anchor() {
    const centre = (r) => ({ x: r.x + r.w / 2, y: r.y + r.h / 2 });
    const screen = (p) => ({ sx: p.x * this.scale + this.offsetX, sy: p.y * this.scale + this.offsetY });
    const zone = this.zones.find((z) => this.zoneSel.has(z.id || ""));
    if (zone) return { zone: zone.id || "", scale: this.scale, ...screen(centre(zone)) };
    const node = this.selected || this.byId.get([...this.multi][0]);
    if (node) return { node: node.id, scale: this.scale, ...screen(centre(node)) };
    const mid = this.toFlow(this.usableW / 2, this.midY);
    let best = null, bestD = Infinity;
    for (const n of this.nodes) {
      const c = centre(n);
      const d = (c.x - mid.x) ** 2 + (c.y - mid.y) ** 2;
      if (d < bestD) { best = n; bestD = d; }
    }
    return best ? { node: best.id, scale: this.scale, ...screen(centre(best)) } : { scale: this.scale };
  }

  // restoreAnchor puts that thing back where it was on screen, at the scale it
  // was read at. The layout may have moved it — a longer zone name widens its
  // box, a moved object reshuffles its zone — so the view follows the object,
  // not the coordinates.
  restoreAnchor(a) {
    if (!a) return;
    this._stopCamera();
    this.scale = a.scale;
    let r = null;
    if (a.zone !== undefined) r = this.zones.find((z) => (z.id || "") === a.zone);
    else if (a.node) r = this.byId.get(a.node);
    if (r && a.sx !== undefined) {
      this.offsetX = a.sx - (r.x + r.w / 2) * this.scale;
      this.offsetY = a.sy - (r.y + r.h / 2) * this.scale;
    }
    this.schedule();
    this._emit("viewport", this.scale);
  }

  // setBuilding says which objects a build is writing. The labels are prepared
  // again rather than only redrawn: a card that has just gained a mark has to
  // give up the room it takes, and that is decided where the name is truncated.
  // statesChanged redraws the freshness marks of nodes whose states were
  // written in place, without the reset a new flow (setData) carries.
  statesChanged() {
    this._prepareLabels();
    this.schedule();
  }

  setBuilding(ids) {
    this.building = ids && ids.size ? ids : new Set();
    this._prepareLabels();
    this.schedule();
  }

  // setJobStates draws the flow as one build's progress, or stops.
  //
  // The zone-level roll-up is derived here rather than per frame: it changes
  // only when the job does, and the links between boxes are drawn on every one.
  setJobStates(states) {
    this.jobStates = states && states.size ? states : null;
    this.jobZones = this.jobStates ? this._rollUpZones() : null;
    this._prepareLabels();
    this.schedule();
  }

  // Where a whole zone has got to — as a fraction, not as a verdict.
  //
  // A verdict was the obvious thing and it was wrong. "Working if anything in it
  // is working" makes every zone that spans more than a couple of layers read as
  // working for almost the whole build, which on a real project is every zone,
  // for the whole time. The box would be lit from the first second to the last
  // and would have said nothing.
  //
  // What a box can say that a card cannot is how much of it is done. So it
  // carries a count, and is drawn filling up. The state is kept alongside for
  // the links between boxes, where a fraction has no meaning: a line either has
  // work crossing it or it has not.
  _rollUpZones() {
    const out = new Map();
    for (const n of this.nodes) {
      // Datasets only. A build writes objects; a recipe is the writing of one,
      // and it carries the state of what it writes rather than a state of its
      // own. Counting them doubled every zone's total with steps that are not
      // steps — « 12/19 » where the build had nine things to write.
      if (n.kind === "recipe") continue;
      const zone = n.zone || "";
      let z = out.get(zone);
      if (!z) {
        z = { total: 0, done: 0, running: 0, failed: 0, state: "waiting" };
        out.set(zone, z);
      }
      z.total++;
      const step = this.jobStates.get(n.id) || "waiting";
      if (step === "done") z.done++;
      else if (step === "running") z.running++;
      else if (step === "failed") z.failed++;
    }
    for (const z of out.values()) {
      z.ratio = z.total ? z.done / z.total : 0;
      z.state = z.failed ? "failed" : z.running ? "running" : z.done === z.total ? "done" : "waiting";
    }
    return out;
  }

  // refreshColors re-reads the palette after a theme change. Every colour the
  // renderer uses comes from the stylesheet, but two of them are read once and
  // kept: the palette itself, and the per-node colour baked in by
  // _prepareLabels. Both have to be refreshed or the graph keeps the old theme
  // while the chrome around it changes.
  refreshColors() {
    this._usePalette(readColors());
    this.schedule();
  }

  // Labels are truncated once, at the node's fixed width, rather than per
  // frame: measureText is costly and the width never changes with zoom.
  _prepareLabels() {
    const ctx = this.ctx;
    ctx.save();
    for (const n of this.nodes) {
      n._color = this.colors[NODE_COLORS[n.kind] || "--node-unknown"];
      n._chip = n.kind === "recipe";
      if (n._chip) {
        // Written under the junction rather than inside it, so it is bounded by
        // the gap it sits in and not by the dot's own width.
        ctx.font = recipeFont();
        n._label = truncateMiddle(ctx, recipeLabel(n), n.w - RECIPE.TEXT_X - 12);
        n._sub = "";
        continue;
      }
      // Freshness, and nothing else. In a build view the marks are suppressed
      // altogether: a dot saying an object is out of date, on a card that is
      // being drawn as not yet written, is the same fact told twice and in a
      // weaker word.
      n._mark = this.jobStates
        ? null
        : this.building.has(n.id) ? BUILDING_MARK : STATE_MARKS[n.state] || null;
      ctx.font = nameFont();
      // A marked card gives up the room the mark takes, rather than letting the
      // two overlap at the width where the name is longest.
      const room = n.w - CARD.TEXT_X - (n._mark ? 28 : 14);
      n._label = truncateMiddle(ctx, n.name || n.id, room);
      ctx.font = subFont();
      n._sub = n.subType ? truncate(ctx, n.subType, room) : "";
    }
    for (const p of this.proxies) {
      // Its own truncation, not the object's: the label inherited from it was
      // cut for the width of a card elsewhere, which is not this one's.
      ctx.font = nameFont();
      p._label = truncateMiddle(ctx, p.name || p.id, p.w - CARD.TEXT_X - (p._mark ? 28 : 14));
    }
    // Everything else a proxy shows is its object's, inherited; what it says
    // under the name is where that object actually is. The type of a table is
    // a detail, and on a card that is not the table, where to find it is not.
    ctx.font = subFont();
    for (const p of this.proxies) {
      const home = this.zones.find((z) => (z.id || "") === (p.zone || ""));
      const where = home && (home.name || home.id) ? tr(`in ${home.name || home.id}`, `dans ${home.name || home.id}`) : tr("in the default zone", "dans la zone par défaut");
      p._sub = truncate(ctx, where, p.w - CARD.TEXT_X - 28);
    }
    ctx.restore();
  }

  // The zoom below which a zone card can no longer say what it is, measured
  // rather than guessed.
  //
  // Both of the card's dimensions have a say. Its height has to hold the two
  // lines; its width has to hold the longer of them — and the width is the one
  // that bites first, because the padding and the colour dot are sized in screen
  // pixels and so take a growing share of a box that is shrinking. Measuring the
  // line that actually has to fit, rather than picking a minimum width and
  // hoping, is what keeps this right for a project whose zones are named in
  // another language or hold five-digit counts.
  //
  // The zone's *name* is deliberately left out of it: names are unbounded, and
  // one long one would push the floor up for the whole project. A name that does
  // not fit is truncated, as it is everywhere else.
  _measureCardFloor() {
    this._cardFloor = 0;
    if (this.zones.length < 2) return;
    const ctx = this.ctx;
    ctx.save();
    const title = ZONE_CARD.TITLE_PX;
    ctx.font = `400 ${title * ZONE_CARD.SUB_RATIO}px ${monoStack()}`;
    // Left padding, the swatch and its gap, the line, right padding.
    const around = title * 2 + title * 0.5 * 1.8;
    for (const z of this.zones) {
      const needed = around + ctx.measureText(zoneHolds(z)).width;
      this._cardFloor = Math.max(
        this._cardFloor,
        needed / z.w,
        (ZONE_CARD.SUB_MIN_PX + 3) / z.h
      );
      // The size, in flow units, at which this zone's name fits its box.
      // Measured once: the name's width in ems depends on nothing else, and
      // the box's width is fixed in flow units.
      z._titleMax = zoneTitleCeiling(ctx, z);
    }
    ctx.restore();
  }

  _buildIndex() {
    this.grid = new Map();
    if (!this.nodes.length) return;
    for (const n of this.nodes.concat(this.proxies)) {
      const c0 = Math.floor(n.x / this.cellSize);
      const c1 = Math.floor((n.x + n.w) / this.cellSize);
      const r0 = Math.floor(n.y / this.cellSize);
      const r1 = Math.floor((n.y + n.h) / this.cellSize);
      for (let c = c0; c <= c1; c++) {
        for (let r = r0; r <= r1; r++) {
          const key = c + ":" + r;
          let bucket = this.grid.get(key);
          if (!bucket) this.grid.set(key, (bucket = []));
          bucket.push(n);
        }
      }
    }
  }

  // ---- viewport ----

  get viewW() { return this.canvas.clientWidth; }
  get viewH() { return this.canvas.clientHeight; }

  // The canvas runs up under the top bar, whose islands float over it, so the
  // top of the window is not the top of what is in sight. Framing — like the
  // right-hand panels' inset above — works on what is left; painting and hit
  // testing keep the whole canvas, which is why the cards scroll under the
  // islands instead of being cut off by a band behind them.
  get topInset() {
    if (this._topInset === undefined) {
      this._topInset = parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--topbar-h")) || 0;
    }
    return this._topInset;
  }
  // Everything under the top bar, whatever is open over it: what bounds how far
  // back the view may go (see _fitScale).
  get fullH() { return this.viewH - this.topInset; }
  // What is left in sight for framing: the console covers the bottom the way a
  // panel covers the right (see usableW), and a window that is nearly all
  // console still keeps a strip of flow to frame in.
  get usableH() { return this.fullH - this._coveredBottom(); }
  get midY() { return this.topInset + this.usableH / 2; }
  _coveredBottom() {
    return Math.max(0, Math.min(this._insetBottom() || 0, this.fullH - 200));
  }

  // The panels float *over* the canvas rather than beside it, so the canvas is
  // always the full window and half of it can be hidden. Framing something in
  // the middle of viewW then puts it behind the open panel — which is exactly
  // when it happens, since opening a panel is what one does after finding the
  // object it is about.
  //
  // So framing uses the part still in sight. Only framing: the scale, the hit
  // testing and the painting all keep the whole canvas, because the graph under
  // the panel is still there and scrolling brings it back.
  get usableW() {
    const right = Math.max(0, Math.min(this._insetRight() || 0, this.viewW - 200));
    return this.viewW - right;
  }

  // setInsetSource takes a function rather than a value, and that is the whole
  // difference: a value pushed on every panel open arrives too late half the
  // time — lighting a scenario frames the flow in the same turn of the loop
  // that opens the panel, before anything could have announced it. Read at
  // framing time it is always right, and no caller has to think about it.
  setInsetSource(fn) {
    if (typeof fn === "function") this._insetRight = fn;
  }

  // The same for the bottom: what the console covers, read when framing.
  setInsetBottomSource(fn) {
    if (typeof fn === "function") this._insetBottom = fn;
  }

  // The zoom at which the whole project is on screen. On the whole canvas and
  // not on usableW: this one bounds how far back the view may go, and a floor
  // that moved every time a panel opened would zoom the graph on its own.
  _fitScale(padding = 48) {
    if (!this.contentW || !this.contentH) return 1;
    const sx = (this.viewW - padding * 2) / this.contentW;
    const sy = (this.fullH - padding * 2 - this._headRoom(padding)) / this.contentH;
    return Math.min(sx, sy);
  }

  // What framing keeps free above the content, over its padding, for the
  // lanes' headers. They are written in screen pixels while the band the
  // layout leaves them is in flow units, and at the scale a whole project fits
  // that band is a few pixels: framed without this, the headers end up pinned
  // under the top bar and pressed against the boxes they name.
  _headRoom(padding) {
    if (!this.lanes.length) return 0;
    return Math.max(0, LANE.STICK + LANE.FONT + LANE.ABOVE - padding);
  }

  // How far back the view may go.
  //
  // Not as far as it likes. Past the point where a zone card can no longer
  // carry its name and what it holds, pulling back costs the map the one thing
  // it exists to say and gives nothing back — the project is already whole on
  // screen, so there is nothing further out to see. Stopping there is what lets
  // the cards keep their type at a fixed size instead of shrinking with the
  // boxes until they have to start dropping lines.
  //
  // The floor never rises above the fit, though: a project too big for its zone
  // cards to stay legible must still be viewable whole.
  _minScale() {
    const fit = this._fitScale();
    if (!this._cardFloor) return Math.min(MIN_SCALE, fit);
    return Math.max(MIN_SCALE, Math.min(this._cardFloor, fit));
  }

  // animate: false is for a flow that has just arrived, which has no previous
  // view on it to travel from.
  fit(padding = 48, { animate = true } = {}) {
    if (!this.contentW || !this.contentH) {
      this._cam = null;
      this.scale = 1;
      this.offsetX = 0;
      this.offsetY = 0;
      this.schedule();
      return;
    }
    const scale = clamp(this._fitFor(padding), this._minScale(), 1);
    this._goTo(scale,
      (this.usableW - this.contentW * scale) / 2,
      this._fitTop(scale, padding),
      animate);
  }

  _fitFor(padding) {
    const sx = (this.usableW - padding * 2) / this.contentW;
    const sy = (this.usableH - padding * 2 - this._headRoom(padding)) / this.contentH;
    return Math.min(sx, sy);
  }

  // Where a framed project's top goes: centred in what is left once the
  // headers' room is set aside, less what the layout's own band above the
  // boxes already gives at this scale. The scale is chosen without that
  // discount, since the band is what the scale decides.
  _fitTop(scale, padding) {
    const room = Math.max(0, this._headRoom(padding) - this.laneHead * scale);
    return this.topInset + room + (this.usableH - room - this.contentH * scale) / 2;
  }

  // _fitNow frames the whole of what is on screen at once, without travel.
  _fitNow(padding) {
    const scale = clamp(this._fitFor(padding), this._minScale(), 1);
    this._cam = null;
    this.scale = scale;
    this.offsetX = (this.usableW - this.contentW * scale) / 2;
    this.offsetY = this._fitTop(scale, padding);
    this.schedule();
  }

  // _goTo moves the view to a scale and offsets, travelling there rather than
  // cutting. A cut to another part of the project leaves the eye with nothing
  // to hold: the picture is simply other, and where it is relative to the one
  // before has to be worked out. Travelling says it.
  //
  // The travel is in the flow's own terms: the point at the middle of the
  // screen moves in a straight line while the scale changes geometrically, so
  // that zooming in by four feels like two doublings and not like a lurch at
  // the start. Anything the pointer does — a drag, the wheel — takes the view
  // back at once; see _stopCamera.
  //
  // this.scale and the offsets are where the view *is*, not where it is going:
  // read during the travel they give the frame on screen, which is what hit
  // testing needs. Where it is going is _cam.target.
  _goTo(scale, offsetX, offsetY, animate = true) {
    if (!animate || !this.motion || !this.nodes.length) {
      this._cam = null;
      this.scale = scale;
      this.offsetX = offsetX;
      this.offsetY = offsetY;
      this.schedule();
      this._emit("viewport", this.scale);
      return;
    }
    const mx = this.viewW / 2, my = this.midY;
    this._cam = {
      t0: performance.now(),
      mx, my,
      s0: this.scale,
      x0: (mx - this.offsetX) / this.scale,
      y0: (my - this.offsetY) / this.scale,
      s1: scale,
      x1: (mx - offsetX) / scale,
      y1: (my - offsetY) / scale,
      target: { scale, offsetX, offsetY },
    };
    this.schedule();
  }

  // _stepCamera puts the view where the travel has got to, and says whether it
  // has further to go.
  _stepCamera(now) {
    const c = this._cam;
    const t = Math.min(1, (now - c.t0) / MOTION.CAMERA_MS);
    const e = easeInOut(t);
    if (t >= 1) {
      this.scale = c.target.scale;
      this.offsetX = c.target.offsetX;
      this.offsetY = c.target.offsetY;
      this._cam = null;
    } else {
      this.scale = c.s0 * Math.pow(c.s1 / c.s0, e);
      this.offsetX = c.mx - (c.x0 + (c.x1 - c.x0) * e) * this.scale;
      this.offsetY = c.my - (c.y0 + (c.y1 - c.y0) * e) * this.scale;
    }
    this._emit("viewport", this.scale);
    return t < 1;
  }

  _stopCamera() {
    this._cam = null;
  }

  // Zoom anchored on a screen point, so the graph stays put under the cursor.
  zoomAt(factor, sx, sy) {
    this._stopCamera();
    const next = clamp(this.scale * factor, this._minScale(), MAX_SCALE);
    if (next === this.scale) return;
    const fx = (sx - this.offsetX) / this.scale;
    const fy = (sy - this.offsetY) / this.scale;
    this.scale = next;
    this.offsetX = sx - fx * this.scale;
    this.offsetY = sy - fy * this.scale;
    this.schedule();
    this._emit("viewport", this.scale);
  }

  // The buttons and the keys, which zoom in steps: each one travels, and a
  // step pressed during the travel counts from where the last one was going,
  // so three quick presses are three steps and not three fractions of one.
  zoomBy(factor) {
    const from = this._cam ? this._cam.target : this;
    const next = clamp(from.scale * factor, this._minScale(), MAX_SCALE);
    if (next === from.scale) return;
    const sx = this.usableW / 2, sy = this.midY;
    const fx = (sx - from.offsetX) / from.scale;
    const fy = (sy - from.offsetY) / from.scale;
    this._goTo(next, sx - fx * next, sy - fy * next);
  }

  // Takes a node or its id. Callers hold one or the other depending on where
  // they came from, and a string reaching the arithmetic below sets the offsets
  // to NaN, which paints nothing at all.
  centerOn(node, targetScale) {
    if (typeof node === "string") node = this.byId.get(node);
    if (!node) return;
    const scale = targetScale ? clamp(targetScale, this._minScale(), MAX_SCALE) : this.scale;
    this._goTo(scale,
      this.usableW / 2 - (node.x + node.w / 2) * scale,
      this.midY - (node.y + node.h / 2) * scale);
  }

  toFlow(sx, sy) {
    return { x: (sx - this.offsetX) / this.scale, y: (sy - this.offsetY) / this.scale };
  }

  // Where a node is on screen, for the one thing the canvas cannot do: put a DOM
  // element next to a card. A tooltip with real text in it — selectable, wrapped,
  // syntax-coloured — is worth the crossing.
  screenRect(node) {
    if (!node) return null;
    return {
      x: node.x * this.scale + this.offsetX,
      y: node.y * this.scale + this.offsetY,
      w: node.w * this.scale,
      h: node.h * this.scale,
    };
  }

  // Visible region in flow coordinates, grown by a margin so that a node just
  // off screen still contributes its edge stubs.
  _visibleBounds(margin = 200) {
    const a = this.toFlow(-margin, -margin);
    const b = this.toFlow(this.viewW + margin, this.viewH + margin);
    return { x0: a.x, y0: a.y, x1: b.x, y1: b.y };
  }

  // ---- filtering ----

  setFilter(query) {
    const q = (query || "").trim().toLowerCase();
    this.keepMap = false;
    this._setOrigins(null);
    if (!q) {
      this.matches = null;
      this.schedule();
      return 0;
    }
    this.matches = new Set();
    for (const n of this.nodes) {
      const hay = (n.name + " " + n.id + " " + (n.subType || "")).toLowerCase();
      if (hay.includes(q)) this.matches.add(n.id);
    }
    this.schedule();
    return this.matches.size;
  }

  // setMatches lets a caller light up a set of nodes it computed itself — the
  // lineage walk — through the same channel the text filter uses. Only one of
  // them can own the set at a time, which is the honest constraint: the graph
  // has one foreground.
  //
  // keepMap says the set answers a question asked about zones — the lineage of
  // a zone selected on the map — and the map may stay the map: the zones it
  // touches stay lit, the others recede, and the links carry the lineage.
  //
  // origins names what a lineage was asked about, which is where it draws
  // itself from (see WAVE). A set without them — a filter, a search — has no
  // such place, and is lit still.
  setMatches(ids, { keepMap = false, origins = null } = {}) {
    this.matches = ids && ids.size ? ids : null;
    this.keepMap = keepMap;
    this._setOrigins(this.matches && origins?.length ? origins : null);
    this.schedule();
    return this.matches ? this.matches.size : 0;
  }

  // _setOrigins starts a lineage drawing itself, unless it is the one already
  // on screen handed back by a reload. Its plan waits for the next paint,
  // which is when the zoom it starts at — map or flow — is known.
  _setOrigins(origins) {
    this.origins = origins ? new Set(origins) : null;
    this._wave = null;
    // The proxy the selection was made on is where its wave leaves from, so
    // the same object asked about from another of its cards starts afresh.
    const sig = origins
      ? [...this.origins].sort().join("\u0000") + "|" + this.matches.size + "|" + this.keepMap +
        "|" + (this._stand?.proxy || "")
      : null;
    this._waveFresh = sig !== null && sig !== this._waveSig;
    this._waveSig = sig;
    // Clicking the zone being hovered answers with the lineage its preview is
    // already drawing: the wave carries on rather than starting over.
    const p = this.zonePreview;
    this._waveCarry = null;
    if (this._waveFresh && p?.wave && p.sig === sig) {
      this._waveFresh = false;
      this._waveCarry = p.wave.t0;
    }
  }

  // _wavePlan is when each lit route of a lineage starts drawing, and which
  // way (see WAVE), worked out on the first paint of the lineage: two walks of
  // the lit set, down along its edges and up against them, counting hops.
  // Null when what is lit is not a lineage.
  //
  // A route's start is in milliseconds from the plan's t0, and rev says it is
  // drawn from its target end. A crossing between zones has two pieces, the
  // link and the proxy's edge: `link` and `proxy` are their starts.
  //
  // Two things draw themselves so: a lineage that was asked for, and the one
  // the zone under the pointer previews on the map (see setZonePreview),
  // drawn afresh each time the pointer comes onto a zone.
  _wavePlan() {
    if (this.origins && this.matches) {
      if (this._wave) return this._wave;
      const t0 = this._waveFresh && this.motion ? performance.now() : this._waveCarry ?? -Infinity;
      this._waveFresh = false;
      this._waveCarry = null;
      const host = this._stand && this.origins.size === 1 && this.origins.has(this._stand.id)
        ? this._stand.host : null;
      return (this._wave = this._planWave(this.matches, this.origins, t0, host));
    }
    const q = this._nodeLit() ? this.nodePreview : null;
    const p = q || this.zonePreview;
    if (!p || this.matches || (!q && this._zoneLit() !== p.ids)) return null;
    p.wave ??= this._planWave(p.ids, p.origins, this.motion ? performance.now() : -Infinity, q?.node.proxy ? q.node.host : null);
    return p.wave;
  }

  // host is the zone of the proxy the wave leaves from, when it leaves from one
  // rather than its object: a crossing between the origin and that zone is
  // then only the proxy's edge, which starts at once like the edges of any
  // other card. The object's other crossings leave from the object, as ever.
  _planWave(set, wanted, t0, host = null) {
    const origins = new Set([...wanted].filter((id) => set.has(id)));
    const map = this.zoneMode;
    const weight = (e) => {
      if (!e.cross) return map ? 0 : 1;
      if (host !== null) {
        const far = origins.has(e.from) ? e.to : origins.has(e.to) ? e.from : null;
        if (far !== null && (this.byId.get(far)?.zone || "") === host) return 1;
      }
      return map ? 1 : WAVE.LEAD + WAVE.GAP + 1;
    };
    const down = new Map(), up = new Map();
    const lit = [];
    for (const e of this.edges) {
      if (!set.has(e.from) || !set.has(e.to)) continue;
      lit.push(e);
      const w = weight(e);
      if (!down.has(e.from)) down.set(e.from, []);
      if (!up.has(e.to)) up.set(e.to, []);
      down.get(e.from).push([e.to, w]);
      up.get(e.to).push([e.from, w]);
    }
    // The weights are 0, 1 and 2, so the shortest walk needs no heap: a
    // bucket per distance, a 0 putting the next one back in the bucket being
    // emptied.
    const walk = (adj) => {
      const dist = new Map();
      const buckets = [[...origins]];
      for (const id of origins) dist.set(id, 0);
      for (let d = 0; d < buckets.length; d++) {
        const bucket = buckets[d];
        while (bucket?.length) {
          const id = bucket.pop();
          if (dist.get(id) < d) continue;
          for (const [next, w] of adj.get(id) || []) {
            const nd = d + w;
            if (dist.has(next) && dist.get(next) <= nd) continue;
            dist.set(next, nd);
            (buckets[nd] ??= []).push(next);
          }
        }
      }
      return dist;
    };
    const below = walk(down), above = walk(up);

    // Hops first, milliseconds once the longest is known.
    const hops = new Map();
    let last = 0;
    for (const e of lit) {
      const w = weight(e);
      let n, rev = false;
      if (origins.has(e.from) && origins.has(e.to)) n = 0;
      else if (above.has(e.to) && above.has(e.from) && !origins.has(e.from)) { n = above.get(e.to); rev = true; }
      else if (below.has(e.from) && below.has(e.to) && !origins.has(e.to)) n = below.get(e.from);
      // Lit without lying on either walk — from something upstream of the
      // origins to something downstream — and drawn once both ends are.
      else n = Math.max(above.get(e.from) ?? below.get(e.from) ?? 0, above.get(e.to) ?? below.get(e.to) ?? 0);
      // The pieces of a crossing in the order the data takes them: the link
      // then the proxy's edge into the recipe reading it, the recipe's edge
      // to the proxy then the link for one writing into another zone. Drawn
      // against the data, the second piece goes first. The link waits for the
      // inner edge before it: LEAD hops when it opens the crossing, GAP after
      // the piece before it otherwise.
      const writes = this.byId.get(e.from)?.kind === "recipe";
      const cross = w > 1;
      const linkFirst = writes === rev;
      const opens = n + (cross && linkFirst ? WAVE.LEAD : 0);
      const closes = opens + (cross ? WAVE.GAP : 0);
      const first = rev ? closes : opens;
      const next = rev ? opens : closes;
      hops.set(e.from + "\u0000" + e.to, {
        n, rev, cross: !!e.cross,
        link: writes ? next : first,
        proxy: writes ? first : next,
      });
      last = Math.max(last, closes);
    }
    const hop = Math.min(map ? WAVE.MAP_HOP_MS : WAVE.HOP_MS, (WAVE.MAX_MS - WAVE.DRAW_MS) / Math.max(1, last));
    const edges = new Map();
    const zones = new Map();
    for (const [key, h] of hops) {
      const at = { at: h.n * hop, link: h.link * hop, proxy: h.proxy * hop, rev: h.rev };
      edges.set(key, at);
      if (!h.cross) continue;
      const [from, to] = key.split("\u0000");
      const pair = (this.byId.get(from)?.zone || "") + "\u0000" + (this.byId.get(to)?.zone || "");
      const z = zones.get(pair);
      if (!z || at.link < z.at) zones.set(pair, { at: at.link, rev: h.rev });
    }
    return { t0, edges, zones, end: t0 + last * hop + WAVE.DRAW_MS };
  }

  // How far a route of the lineage has drawn itself, 0 to 1, and whether the
  // next frames still have to repaint it: from just before it starts to just
  // after it ends, so that the frame drawing its first piece and the one
  // drawing its last are both asked for.
  _waveAt(plan, at, now) {
    if (at === undefined) return 1;
    return waveEase(clamp((now - plan.t0 - at) / WAVE.DRAW_MS, 0, 1));
  }

  _waveLive(plan, at, now) {
    if (at === undefined) return false;
    const t = now - plan.t0 - at;
    return t > -3 * AMBIENT_MS && t < WAVE.DRAW_MS + 3 * AMBIENT_MS;
  }

  // setZonePreview is what clicking the zone under the pointer would light: the
  // lineage of everything it holds, walked by the caller with the same walk the
  // click uses, so that the preview and the answer cannot disagree. It is tied
  // to the zone it was worked out for, and only ever shown while that zone is
  // the one hovered.
  //
  // Its wave starts from the zone's own objects, and each time the pointer
  // comes onto a zone: the caller hands a new preview only then.
  setZonePreview(zone, ids) {
    if (!zone || !ids || !ids.size) {
      this.zonePreview = null;
      this.schedule();
      return;
    }
    const id = zone.id || "";
    const origins = this.nodes.filter((n) => (n.zone || "") === id).map((n) => n.id);
    const sig = [...origins].sort().join("\u0000") + "|" + ids.size + "|true";
    this.zonePreview = { zone, ids, origins, sig, wave: null };
    this.schedule();
  }

  // setNodePreview is the same preview for a card in the flow: pointing at one
  // draws its whole lineage in waves out of it, then holds still. Handed over
  // by the caller on each new card, so the wave starts afresh with it.
  setNodePreview(node, ids) {
    this.nodePreview = node && ids && ids.size > 1
      ? { node, ids, origins: [node.id], wave: null }
      : null;
    this.schedule();
  }

  // What the card under the pointer lights, while nothing asked owns the
  // foreground: a lineage on screen wins, as it does over a zone's.
  _nodeLit() {
    const p = this.nodePreview;
    if (!p || this.zoneMode || this.matches || this.jobStates || p.node !== this.hover) return null;
    return p.ids;
  }

  // The set the map answers with: a zone's lineage that was asked for by a
  // click, or the one under the pointer while nothing else owns the
  // foreground. A filter or an object's lineage answer about objects, and the
  // map greys nothing for them.
  _zoneLit() {
    if (this.matches) return this.keepMap ? this.matches : null;
    const p = this.zonePreview;
    if (!p || !this.zoneMode || p.zone !== this.hoverZone || this.jobZones) return null;
    return p.ids;
  }

  // Frames the current matches, which is what makes filtering feel like
  // navigation rather than mere dimming.
  zoomToMatches(padding = 80) {
    if (!this.matches || !this.matches.size) return;
    let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
    for (const n of this.nodes) {
      if (!this.matches.has(n.id)) continue;
      x0 = Math.min(x0, n.x); y0 = Math.min(y0, n.y);
      x1 = Math.max(x1, n.x + n.w); y1 = Math.max(y1, n.y + n.h);
    }
    const w = x1 - x0, h = y1 - y0;
    if (!(w > 0) || !(h > 0)) return;
    const sx = (this.usableW - padding * 2) / w;
    const sy = (this.usableH - padding * 2) / h;
    const scale = clamp(Math.min(sx, sy), this._minScale(), MAX_SCALE);
    this._goTo(scale,
      this.usableW / 2 - (x0 + w / 2) * scale,
      this.midY - (y0 + h / 2) * scale);
  }

  // ---- hit testing ----

  // The zone under a screen point. There are a dozen of them, so the spatial
  // index the nodes need would cost more than the scan it saves.
  zoneAt(sx, sy) {
    const p = this.toFlow(sx, sy);
    // In the flow a zone's title sits above its box, and it is the handle one
    // reaches for to pick the zone out: the band it is drawn in counts as the
    // zone. On the map the title is inside the box, which already counts.
    const title = this.zoneMode ? 0 : this._zoneLabelSize() * 1.5;
    for (let i = this.zones.length - 1; i >= 0; i--) {
      const z = this.zones[i];
      if (p.x >= z.x && p.x <= z.x + z.w && p.y >= z.y - title && p.y <= z.y + z.h) return z;
    }
    return null;
  }


  // Frames one zone, at a zoom past the cross-fade so that opening a zone shows
  // what is in it rather than a larger box.
  openZone(z, padding = 64) {
    this.pickedZone = null;
    this.hoverZone = null;
    const box = this.zones.find((b) => (b.id || "") === (z.id || "")) || z;
    const sx = (this.usableW - padding * 2) / box.w;
    const sy = (this.usableH - padding * 2) / box.h;
    const scale = clamp(Math.min(sx, sy), Math.max(this._minScale(), LOD.ZONE_MAP + LOD.FADE), MAX_SCALE);
    this._goTo(scale,
      this.usableW / 2 - (box.x + box.w / 2) * scale,
      this.midY - (box.y + box.h / 2) * scale);
  }

  nodeAt(sx, sy) {
    if (!this.grid) return null;
    const p = this.toFlow(sx, sy);
    const key = Math.floor(p.x / this.cellSize) + ":" + Math.floor(p.y / this.cellSize);
    const bucket = this.grid.get(key);
    if (!bucket) return null;
    // Reverse order so the node drawn last — the one visually on top — wins.
    for (let i = bucket.length - 1; i >= 0; i--) {
      const n = bucket[i];
      if (p.x >= n.x && p.x <= n.x + n.w && p.y >= n.y && p.y <= n.y + n.h) return n;
    }
    return null;
  }

  // release lets go of the card a context menu held as hovered.
  release() {
    if (!this.held) return;
    this.held = false;
    this.hover = null;
    this._emit("hover", null);
    this.schedule();
  }

  // ---- walking ----

  // neighbour is the card an arrow key goes to from `card`, or null when there
  // is nowhere that way. A card is an object or one of its proxies: the walk
  // goes over what is drawn, so the dotted outlines beside a recipe are stops
  // like any other, and the object they stand for is what gets selected.
  //
  // Left and right follow the flow rather than the picture: the steps that
  // feed this card, the steps it feeds, by the edges as they are drawn — a
  // dependency leaving its zone is read through the proxy that redraws it.
  // Whatever is drawn beside a card is there because the layout had room for
  // it, and walking to it would be walking out of the lineage the selection
  // has just lit. Of several, the one in the same zone and nearest wins, which
  // is the one the eye was already on. A dead end stays one: past the last
  // step there is nothing downstream, and jumping to some other pipeline would
  // say there is.
  //
  // Up and down are the picture's: the next card in the same column, or, when
  // the column ends, the nearest one that way within a cone — across a zone's
  // border if that is where it is.
  //
  // Left and right: the opposite key goes back to where the last one came
  // from, so a step taken among several is undone by its reverse rather than
  // by a second guess. Not up and down: a recipe sits beside its tables, so
  // going up from one lands on the table above-left, and honouring the reverse
  // there sent a press of down to the recipe instead of the card below.
  neighbour(card, key) {
    const keyOf = (n) => n.proxy || n.id;
    const cards = new Map();
    for (const n of this.nodes) cards.set(n.id, n);
    for (const n of this.proxies) cards.set(n.proxy, n);
    const back = this._walked;
    const sideways = key === "ArrowLeft" || key === "ArrowRight";
    if (sideways && back && back.to === keyOf(card) && back.key === OPPOSITE_KEY[key] && cards.has(back.from)) {
      return cards.get(back.from);
    }
    const cx = card.x + card.w / 2, cy = card.y + card.h / 2;
    const centre = (n) => ({ x: n.x + n.w / 2, y: n.y + n.h / 2 });
    const zone = card.zone || "";
    const me = keyOf(card);

    if (sideways) {
      const down = key === "ArrowRight";
      const seen = new Set();
      const ends = [];
      const take = (id) => {
        if (!id || seen.has(id) || !cards.has(id)) return;
        seen.add(id);
        ends.push(cards.get(id));
      };
      // A dependency into a recipe that leaves its zone is drawn through a
      // proxy, whose own edges stand in for it.
      const drawn = (e) => !e.cross || (this.byId.get(e.from)?.kind !== "recipe" && this.byId.get(e.to)?.kind !== "recipe");
      for (const e of this.edges) {
        if (!drawn(e)) continue;
        const [f, t] = [e.from, e.to];
        if (down ? f === me : t === me) take(down ? t : f);
      }
      const viaProxy = new Set();
      const proxyById = new Map(this.proxies.map((x) => [x.proxy, x]));
      for (const e of this.proxyEdges) {
        // The proxy end is the one that names the proxy's own object; the
        // other end is the recipe it is wired to.
        const p = proxyById.get(e.proxy);
        if (!p) continue;
        const proxyIsFrom = e.from === p.real.id;
        const [f, t] = proxyIsFrom ? [e.proxy, e.to] : [e.from, e.proxy];
        if (down ? f === me : t === me) take(down ? t : f);
        // The object in its own zone, seen from the proxy: walking on from the
        // proxy goes to where the object lives, past the recipe it is wired
        // to. The proxy has the one edge, so the other way is the way out.
        if (card.proxy && e.proxy === me && (down ? t === me : f === me)) take(card.real.id);
        // And the other way round: an object whose dependency leaves its zone
        // goes on through the proxy drawn beside the recipe that uses it.
        if (!card.proxy && p.real === card && (down ? e.from === me : e.to === me)) {
          take(e.proxy);
          viaProxy.add(e.proxy);
        }
      }
      const cost = (n) => {
        const c = centre(n);
        // Within the zone first; the way on through a proxy after what the
        // zone itself offers.
        return ((n.zone || "") === zone ? 0 : 1e9) + (viaProxy.has(n.proxy) ? 5e8 : 0) + Math.hypot(c.x - cx, c.y - cy);
      };
      ends.sort((a, b) => cost(a) - cost(b));
      return ends[0] || null;
    }

    const dir = key === "ArrowDown" ? 1 : -1;
    const self = card.real || card;
    let column = null, columnDy = Infinity;
    let near = null, nearCost = Infinity;
    for (const n of cards.values()) {
      if (n === card || (n.real || n) === self) continue;
      const dy = (centre(n).y - cy) * dir;
      if (dy <= 0) continue;
      const gap = Math.max(0, Math.max(n.x, card.x) - Math.min(n.x + n.w, card.x + card.w));
      if (gap === 0) {
        if (dy < columnDy) { column = n; columnDy = dy; }
      } else if (gap <= dy * 2) {
        const c = dy + gap * 3;
        if (c < nearCost) { near = n; nearCost = c; }
      }
    }
    return column || near;
  }

  // walk moves the selection one step with an arrow key, and says where it
  // went. With nothing selected the first press picks the card nearest the
  // middle of what is in sight, so that a key is enough to start.
  walk(key) {
    // Zones are walked the way cards are, from the one selected zone — or,
    // from the map where zones are what is drawn, from the one nearest the
    // middle. Several selected at once are left alone, as several cards are.
    if (!this.selected && (this.zoneSel.size || (this.zoneMode && this.zones.length))) return this._walkZone(key);
    let to;
    if (this.selected) {
      // The card the walk stands on: a proxy when that is what was clicked or
      // walked to, which the selection alone — its object — cannot say.
      const here = this._stand && this._stand.id === this.selected.id ? this._stand : this.selected;
      to = this.neighbour(here, key);
      if (to) this._walked = { from: here.proxy || here.id, to: to.proxy || to.id, key };
    } else {
      to = this._nearestToMiddle();
      this._walked = null;
    }
    if (!to) return null;
    this.transition(() => this.select(to.id, to));
    this.reveal(to);
    return to;
  }

  // neighbourZone is neighbour() for zones. Left and right follow the links
  // between boxes — the zones feeding this one, the zones it feeds — and a
  // dead end stays one; up and down are the picture's: the box below that
  // shares some of its width, else the nearest one within a cone.
  neighbourZone(zone, key) {
    const idOf = (z) => z.id || "";
    const back = this._zoneWalked;
    const sideways = key === "ArrowLeft" || key === "ArrowRight";
    if (sideways && back && back.to === idOf(zone) && back.key === OPPOSITE_KEY[key]) {
      const was = this.zones.find((z) => idOf(z) === back.from);
      if (was) return was;
    }
    const cx = zone.x + zone.w / 2, cy = zone.y + zone.h / 2;
    const dist = (z) => Math.hypot(z.x + z.w / 2 - cx, z.y + z.h / 2 - cy);
    if (sideways) {
      const down = key === "ArrowRight";
      const ends = [];
      for (const l of this.zoneLinks) {
        if ((down ? l.from : l.to) !== idOf(zone)) continue;
        const other = this.zones.find((z) => idOf(z) === (down ? l.to : l.from));
        if (other && other !== zone && !ends.includes(other)) ends.push(other);
      }
      ends.sort((a, b) => dist(a) - dist(b));
      return ends[0] || null;
    }
    const dir = key === "ArrowDown" ? 1 : -1;
    let column = null, columnDy = Infinity;
    let near = null, nearCost = Infinity;
    for (const z of this.zones) {
      if (z === zone) continue;
      const dy = (z.y + z.h / 2 - cy) * dir;
      if (dy <= 0) continue;
      const gap = Math.max(0, Math.max(z.x, zone.x) - Math.min(z.x + z.w, zone.x + zone.w));
      if (gap === 0) {
        if (dy < columnDy) { column = z; columnDy = dy; }
      } else if (gap <= dy * 2) {
        const c = dy + gap * 3;
        if (c < nearCost) { near = z; nearCost = c; }
      }
    }
    return column || near;
  }

  _walkZone(key) {
    let to;
    if (this.zoneSel.size === 1) {
      const here = this.zones.find((z) => this.zoneSel.has(z.id || ""));
      to = here && this.neighbourZone(here, key);
      if (to) this._zoneWalked = { from: here.id || "", to: to.id || "", key };
    } else if (!this.zoneSel.size) {
      const m = this.toFlow(this.usableW / 2, this.midY);
      let bestD = Infinity;
      for (const z of this.zones) {
        const d = Math.hypot(z.x + z.w / 2 - m.x, z.y + z.h / 2 - m.y);
        if (d < bestD) { to = z; bestD = d; }
      }
      this._zoneWalked = null;
    }
    if (!to) return null;
    this.transition(() => this._emit("zoneselect", to));
    // The scale is kept: a zone is a box to be seen whole from the map and a
    // place to read from inside, and either way it is the pan that follows.
    const from = this._cam ? this._cam.target : this;
    this.centerOn(to, from.scale);
    return to;
  }

  _nearestToMiddle() {
    const m = this.toFlow(this.usableW / 2, this.midY);
    let best = null, bestD = Infinity;
    for (const n of this.nodes.concat(this.proxies)) {
      const d = Math.hypot(n.x + n.w / 2 - m.x, n.y + n.h / 2 - m.y);
      if (d < bestD) { best = n; bestD = d; }
    }
    return best;
  }

  // reveal centres the object the walk landed on, in the room the panels leave.
  // A slide to the nearest edge was tried and read as the view lagging behind
  // the selection: the eye follows the highlight, so the highlight stays put
  // and the flow moves under it. From where the cards cannot be read — the
  // map, a dot field — it also goes to reading size, as the C key does: a walk
  // is a reading. Scale is taken from where the camera is heading rather than
  // where it is, so that quick presses add up instead of each starting from
  // mid-travel.
  reveal(node) {
    const from = this._cam ? this._cam.target : this;
    const unreadable = from.scale < LOD.SIMPLE || this._flowAmount() < 1;
    this.centerOn(node, unreadable ? Math.max(from.scale, 1) : from.scale);
  }

  // `card` is the proxy the selection was made on, when it was made on one.
  select(id, card = null) {
    this.selected = id ? this.byId.get(id) || null : null;
    this._stand = this.selected && card && card.proxy ? card : null;
    this.schedule();
    this._emit("select", this.selected);
  }

  // setZoneSelection replaces the zones selected on the map. One selected zone
  // is also the picked one, whose links keep moving once the pointer has left.
  setZoneSelection(ids) {
    this.zoneSel = new Set(ids || []);
    this.pickedZone = this.zoneSel.size === 1
      ? this.zones.find((z) => this.zoneSel.has(z.id || "")) || null : null;
    this.schedule();
  }

  // setMulti replaces the multiple selection. It says nothing to the listeners:
  // the page is the one asking, and the single selection it clears is cleared
  // on purpose — two answers to "what is selected" would be one too many.
  setMulti(ids) {
    this.multi = new Set((ids || []).filter((id) => this.byId.has(id)));
    if (this.multi.size) this.selected = null;
    this.schedule();
  }

  // ---- render loop ----

  // schedule asks for a whole repaint: every change to what is on screen ends
  // here. The loop's own frames go through _frame and leave the scene as it is.
  schedule() {
    this.stale = true;
    this._frame();
  }

  _frame() {
    if (this.dirty) return;
    this.dirty = true;
    requestAnimationFrame(() => {
      this.dirty = false;
      this.draw();
    });
  }

  // _moves records a box, in flow coordinates, where something is drawn that
  // changes with time alone. Padded by the caller for what it strokes around
  // the box: line width, round caps, an arrowhead.
  _moves(x0, y0, x1, y1) {
    this._moving.push({ x0, y0, x1, y1 });
  }

  // _movesAlong records a path's bounding box. The curves through its points
  // stay inside it (their control points are the points' own coordinates), so
  // the box with `pad` around it holds every pixel of the stroke.
  _movesAlong(pts, pad) {
    let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
    for (const p of pts) {
      if (p.x < x0) x0 = p.x;
      if (p.x > x1) x1 = p.x;
      if (p.y < y0) y0 = p.y;
      if (p.y > y1) y1 = p.y;
    }
    this._moves(x0 - pad, y0 - pad, x1 + pad, y1 + pad);
  }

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

  // How far through the change from map to flow the view is: 0 is the zone map,
  // 1 is the flow, and in between is the band where one becomes the other. The
  // first half of that band belongs to the zone labels and the second to the
  // contents; draw() splits it.
  //
  // A filter or a lineage forces the flow: they are questions about particular
  // objects, and answering one with a map of zones would be answering a
  // different question. Except a lineage asked about zones, which the map
  // answers in its own terms.
  _flowAmount() {
    if (this.zones.length < 2 || (this.matches !== null && !this.keepMap)) return 1;
    return clamp((this.scale - LOD.ZONE_MAP) / LOD.FADE, 0, 1);
  }

  // _shownAmount is _flowAmount as it is painted. The zoom moves it a little
  // at a time and is followed frame by frame. A lineage moves it all at once —
  // a lit path is always drawn on the flow, and the map comes back when it
  // goes out — and that step used to switch every box and card on screen in
  // one frame: opening a column lineage from far out flashed the map for a
  // few frames before the tables came. So a step is eased, from wherever the
  // last one had got to, and a target that moves while one runs is aimed at
  // where it is now.
  _shownAmount(now) {
    const target = this._flowAmount();
    const f = this._amount;
    if (!f || !this.motion) {
      this._amount = { from: target, to: target, at: now };
      return target;
    }
    let t = clamp((now - f.at) / LOD_STEP_MS, 0, 1);
    if (t >= 1) {
      if (Math.abs(target - f.to) < 0.3) {
        f.from = f.to = target;
        return target;
      }
      f.from = f.to;
      f.at = now;
      t = 0;
    }
    f.to = target;
    this._amountEasing = true;
    return f.from + (f.to - f.from) * (1 - (1 - t) ** 3);
  }

  // Whether the pointer is over the zones rather than over the objects, which is
  // what decides if a click selects an object or a zone.
  get zoneMode() {
    return this._flowAmount() < 0.5;
  }

  // The size, in flow units, a zone's name is written at above its box while
  // the flow is on screen.
  _zoneLabelSize() {
    return Math.max(ZONE_LABEL.SIZE, ZONE_LABEL.MIN_PX / this.scale);
  }

  // How far, in screen pixels, the zone names stand above the top of their
  // boxes: what a lane's header has to clear. Nothing on the map, where the
  // names have slid down into the boxes.
  _zoneLabelBand() {
    const label = clamp(this._shownAmount(performance.now()) * 2, 0, 1);
    return label * this._zoneLabelSize() * 1.6 * this.scale;
  }

  // _paint draws the scene once, in whatever palette is current. `view` is what
  // is worth drawing, in flow coordinates; everything by default.
  _paint(view = this._visibleBounds()) {
    const ctx = this.ctx;
    const { scale } = this;

    ctx.save();
    ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    ctx.fillStyle = this.colors["--bg"];
    ctx.fillRect(0, 0, this.viewW, this.viewH);

    if (!this.nodes.length) { ctx.restore(); return; }
    this._paintGround(ctx);

    ctx.translate(this.offsetX, this.offsetY);
    ctx.scale(scale, scale);

    const progress = this._shownAmount(performance.now());
    const label = clamp(progress * 2, 0, 1);
    const content = clamp(progress * 2 - 1, 0, 1);

    // The zone links go down first, so that one crossing a zone reads as
    // passing behind it rather than through it. Their ends sit on the borders
    // of the boxes they join.
    this._drawZoneLinks(ctx, view, scale);
    if (this.zones.length) this._drawZones(ctx, view, scale, label);

    let labelled = true;
    if (content > 0) {
      ctx.globalAlpha = content;
      this._drawEdges(ctx, view, scale);
      ctx.globalAlpha = 1;
      if (scale < LOD.SIMPLE) {
        this._drawNodesSimple(ctx, view, content);
        labelled = false;
      } else {
        labelled = this._drawNodes(ctx, view, scale, content);
      }
      this._drawGhosts(ctx, scale, content);
    }

    this._drawMarquee(ctx, scale);
    ctx.restore();

    if (!labelled || content < 1) this._drawNameChips(ctx);
    this._drawLanes(this.ctx);
  }

  // A lane's header: its colour, its name, and how many zones it holds.
  // Written on screen rather than in the flow, so it keeps one size at every
  // zoom, and it stays at the top of the window while the lane runs under it:
  // a tall project is read lane by lane, scrolled down.
  //
  // Set as a group heading is in a list: small capitals in the mono, spaced
  // and dim. The lane is the quieter of the two on purpose — it names a
  // column, the cards under it are what is read; set larger than their
  // titles it competed with every one of them.
  _drawLanes(ctx) {
    this._laneHits = [];
    if (!this.lanes.length) return;
    const { scale } = this;
    const px = LANE.FONT;
    const top = this.topInset + LANE.STICK;
    const band = this._zoneLabelBand();
    ctx.save();
    ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    laneHeaderFont(ctx);
    this.lanes.forEach((lane, i) => {
      const x = lane.x * scale + this.offsetX;
      // A header may run on past its lane's boxes, up to the next header: a
      // lane of narrow boxes is often the one with the long name.
      const next = this.lanes[i + 1];
      const w = next ? next.x * scale + this.offsetX - x - LANE.GAP : Math.max(lane.w * scale, LANE.MIN_W);
      // Under the band left for it, above the first box's name, and never
      // further down than the lane goes. The zone names come down into their
      // boxes on the way to the map, and the header follows them down.
      const natural = (lane.y + this.laneHead) * scale + this.offsetY - LANE.ABOVE - band;
      const bottom = (lane.y + lane.h) * scale + this.offsetY - LANE.ABOVE;
      const y = Math.min(Math.max(natural, top + px), bottom);
      if (x + w < 0 || x > this.viewW || y < this.topInset || y > this.viewH + px) return;
      // Marker, name and count all hang on the middle of the capitals.
      const mid = y - px * 0.36;
      const editing = this._laneEditing === i;
      const tx = paintLaneHeader(ctx, this.colors, {
        x, y, w, held: clamp((y - natural) / 8, 0, 1), editing,
        label: this.laneName(lane, i), count: lane.zones, color: lane.color,
      });
      this._laneHits.push({ i, x, y: mid - px * 0.5 - 8, w, h: px + 16, tx });
    });
    ctx.letterSpacing = "0px";
    ctx.restore();
  }

  // The band the layout leaves above the boxes for the headers: where the
  // highest box of any lane starts.
  get laneHead() {
    let top = Infinity;
    for (const z of this.zones) if (!z.empty) top = Math.min(top, z.y);
    return Number.isFinite(top) ? top : 0;
  }

  // What a lane is called: the name given to its colour in this project, or
  // the word its zones' names all start with, or its place in the project.
  laneName(lane, i) {
    return getPref(this._laneKey(lane)) || lane.name || tr(`Step ${(lane.index ?? i) + 1}`, `Étape ${(lane.index ?? i) + 1}`);
  }

  _laneKey(lane) {
    return `lane:${this.instance || ""}/${this.project || ""}/${(lane.color || "").toLowerCase()}`;
  }

  _laneAt(sx, sy) {
    const h = this._laneHits.find((r) => sx >= r.x - 4 && sx <= r.x + r.w && sy >= r.y && sy <= r.y + r.h);
    return h ? h.i : -1;
  }

  // Renaming a lane, in place: an input over its header. Enter keeps, Escape
  // gives up, and an empty name gives the lane back its default.
  editLane(i) {
    const lane = this.lanes[i];
    const hit = this._laneHits.find((r) => r.i === i);
    if (!lane || !hit) return;
    const box = this.canvas.getBoundingClientRect();
    const input = document.createElement("input");
    input.className = "input lane-input";
    input.value = getPref(this._laneKey(lane)) || "";
    input.placeholder = lane.name || tr(`Step ${(lane.index ?? i) + 1}`, `Étape ${(lane.index ?? i) + 1}`);
    input.style.left = `${box.left + hit.tx - 6}px`;
    input.style.top = `${box.top + hit.y}px`;
    input.style.fontSize = `${LANE.FONT}px`;
    this._laneEditing = i;
    this.schedule();
    let done = false;
    const finish = (keep) => {
      if (done) return;
      done = true;
      if (keep && (input.value.trim() || null) !== getPref(this._laneKey(lane))) {
        // The lanes' widths come from the layout, which asks for this name to
        // be held: once the server has it, the flow is laid out again — a hook
        // of the shell does that.
        setPref(this._laneKey(lane), input.value.trim() || null).then(() => this.onLaneRenamed?.());
      }
      input.remove();
      this._laneEditing = -1;
      this.schedule();
    };
    input.addEventListener("keydown", (e) => {
      e.stopPropagation();
      if (e.key === "Enter") finish(true);
      else if (e.key === "Escape") finish(false);
    });
    input.addEventListener("blur", () => finish(true));
    document.body.appendChild(input);
    input.focus();
  }

  _paintGround(ctx) {
    this._groundTiles ??= new Map();
    paintGround(ctx, this, this.colors["--text-faint"], this._groundTiles);
  }

  // setWipe follows a change of theme as it wipes across the window (theme.js),
  // and is given null when it is over. The page around the canvas is a still
  // picture for that time, cut by the wipe's circle; the canvas stays live, and
  // paints the old palette outside the circle and the new one inside.
  setWipe(w) {
    if (w && w !== this.wipe) {
      // Called before the theme changes: the palette still on screen.
      this.wipeColors = this.colors;
      this.wipeBox = this.canvas.getBoundingClientRect();
    }
    this.wipe = w;
    this.schedule();
  }

  // Each palette is painted only on its side of the circle: both halves are
  // still drawn whole, but only once rasterised.
  _paintWiped() {
    const r = this.wipe.r();
    const x = this.wipe.x - this.wipeBox.left, y = this.wipe.y - this.wipeBox.top;
    const next = this.colors;
    const ctx = this.ctx;
    const side = (outside) => {
      ctx.save();
      ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
      ctx.beginPath();
      if (outside) ctx.rect(0, 0, this.viewW, this.viewH);
      ctx.arc(x, y, r, 0, 2 * Math.PI);
      ctx.clip("evenodd");
      this._paint();
      ctx.restore();
    };
    this._usePalette(this.wipeColors);
    if (r <= 0) this._paint();
    else side(true);
    this._usePalette(next);
    if (r > 0) side(false);
  }

  _usePalette(colors) {
    this.colors = colors;
    for (const n of this.nodes) n._color = colors[NODE_COLORS[n.kind] || "--node-unknown"];
  }

  draw() {
    const now = performance.now();
    let travelling = this._cam ? this._stepCamera(now) : false;
    const settle = this._layout ? this._stepLayout(now) : null;
    if (settle) travelling = true;
    const whole = this.stale || travelling || this.wipe;
    this.stale = false;
    // A wave in progress repaints whole, at the same pace the clipped light
    // does. The clip is the box of what the last paint found moving, and a
    // route that starts later, far from it, is never in it: it was not drawn,
    // so it never said it was about to move, and it showed up all at once at
    // the next whole paint — the lineage's routes arriving by batches.
    const waving = !whole && this._waving(now);
    if (waving && now - this._ambientAt < AMBIENT_MS) {
      this.flowing = true;
    } else if (whole || waving) {
      if (waving) this._ambientAt = now;
      this.flowing = false;
      this._moving = [];
      if (this.wipe) this._paintWiped();
      else this._paint();
    } else {
      this._paintMoving();
    }
    // A lineage is still to draw, and nothing in the frame just painted is
    // moving yet: a source's first piece is the link between two boxes, which
    // starts a hop after the click, and the edge crossing the zone is never
    // drawn at all. Left to the edges alone the loop stopped here, and the
    // routes appeared complete at the next repaint — the pointer moving.
    if (!this.flowing && this._waving(performance.now())) this.flowing = true;
    // A whole paint is the one that can follow the camera — a pan only
    // schedules one, without a viewport event — so it is what a DOM element
    // pinned to a card listens for.
    if (whole) this._emit("painted");

    // Something is moving, so ask for the next frame. Nothing else drives a
    // repaint once the pointer stops, and the loop ends by itself the moment
    // the last lit edge goes. The view travelling repaints whole; a light on
    // a still view repaints only where it runs.
    settle?.();
    // A zone on its way back or forward repaints whole: the ground under every
    // card in it changes, which no clip of what moves would hold.
    const fading = this._zoneFading || this._amountEasing;
    this._zoneFading = false;
    this._amountEasing = false;
    if (travelling || this.wipe || fading) this.schedule();
    else if (this.flowing) this._frame();
  }

  // _zoneRecede is how far a zone has stepped back, from 0 to 1, easing toward
  // target from wherever it was when the target last changed — a zone left
  // half-way by a pointer that came back turns round from there.
  _zoneRecede(id, target, now) {
    if (!this.motion) return target;
    let f = this.zoneFade.get(id);
    if (!f) {
      if (!target) return 0;
      f = { from: 0, to: 0, at: now };
      this.zoneFade.set(id, f);
    }
    const at = (f) => {
      const t = clamp((now - f.at) / ZONE_FADE_MS, 0, 1);
      return f.from + (f.to - f.from) * (1 - (1 - t) ** 3);
    };
    if (f.to !== target) {
      f.from = at(f);
      f.to = target;
      f.at = now;
    }
    const v = at(f);
    if (v !== f.to) this._zoneFading = true;
    else if (!target) this.zoneFade.delete(id);
    return v;
  }

  // Whether a lineage is still drawing itself, with a few frames' margin so
  // that the one that finishes the last route is a whole paint too.
  _waving(now) {
    if (this.jobStates || this.jobZones) return false;
    const plan = this._wavePlan();
    return plan !== null && now < plan.end + 4 * AMBIENT_MS;
  }

  // _paintMoving repaints the boxes the last whole paint said were moving, and
  // only them — the same drawing, clipped. A selected recipe keeps its edges
  // pulsing for as long as it is selected, which is most of the time the
  // editor is open, and repainting a whole project sixty times a second for a
  // few dashes rasterised the whole canvas on every frame, and handed the
  // compositor a whole canvas to redraw — with every glass panel over it to
  // blur again. Clipped, the canvas reports only the clip as changed.
  //
  // What it does not save is the drawing calls: at the zoom a project is
  // usually read at, everything is near enough to the boxes to be drawn.
  //
  // Exact, not approximate: inside the clip the scene is painted from its
  // background up, in its own order, so a dash that passes under a card stays
  // under it. The clip is snapped to device pixels so that its edge is not
  // blended into what is already there. What is drawn is everything that
  // reaches the boxes, with the same margin the screen's edge gets: a label
  // that overhangs its card is drawn when its card is near.
  _paintMoving() {
    // What moves is out of sight: the loop stops, and a pan or a zoom, which
    // repaints whole, starts it again if it comes back into view.
    if (!this._moving.length) {
      this.flowing = false;
      return;
    }
    // The loop's frames come at the screen's rate, which on a fast screen is
    // two or three times what a running light needs to look smooth.
    const now = performance.now();
    if (now - this._ambientAt < AMBIENT_MS) {
      this.flowing = true;
      return;
    }
    this._ambientAt = now;
    const { dpr, scale } = this;
    let fx0 = Infinity, fy0 = Infinity, fx1 = -Infinity, fy1 = -Infinity;
    for (const b of this._moving) {
      fx0 = Math.min(fx0, b.x0); fy0 = Math.min(fy0, b.y0);
      fx1 = Math.max(fx1, b.x1); fy1 = Math.max(fy1, b.y1);
    }
    // One rectangle around them all: a clip of several costs the canvas more
    // on every operation than the pixels it spares.
    const x0 = Math.max(0, Math.floor((fx0 * scale + this.offsetX) * dpr));
    const y0 = Math.max(0, Math.floor((fy0 * scale + this.offsetY) * dpr));
    const x1 = Math.min(this.canvas.width, Math.ceil((fx1 * scale + this.offsetX) * dpr));
    const y1 = Math.min(this.canvas.height, Math.ceil((fy1 * scale + this.offsetY) * dpr));
    if (x1 <= x0 || y1 <= y0) {
      this.flowing = false;
      return;
    }
    const ctx = this.ctx;
    ctx.save();
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.beginPath();
    ctx.rect(x0, y0, x1 - x0, y1 - y0);
    ctx.clip();
    // Drawn no further than the screen's own margin. A lit zone link or a long
    // edge reaches far past the window, and their box with it: at half zoom
    // on a large project the light redrew three times the cards a whole
    // repaint does, all of them clipped away.
    const margin = 200 / scale;
    const seen = this._visibleBounds();
    this.flowing = false;
    this._moving = [];
    this._paint({
      x0: Math.max(fx0 - margin, seen.x0), y0: Math.max(fy0 - margin, seen.y0),
      x1: Math.min(fx1 + margin, seen.x1), y1: Math.min(fy1 + margin, seen.y1),
    });
    ctx.restore();
  }

  // Names at a zoom where they no longer fit on the cards.
  //
  // Below the text threshold a label drawn in flow coordinates is a smudge, and
  // growing it to stay readable would make it wider than the card it belongs to
  // and turn a dense flow into overlapping text. So at that zoom only some names
  // are drawn, each as a chip in screen coordinates: the one under the pointer,
  // the selected one, and whatever a search or a lineage has lit — which is the
  // case where you pulled back precisely to find something.
  //
  // **As many as fit, and not one more.** The chips are a fixed size on screen
  // while the cards they belong to shrink with the zoom, so pulling back far
  // enough always reaches the point where they would sit on top of each other —
  // and a lineage of thirty objects reaches it quickly. Each one is placed only
  // where it lands clear of those already down; the rest are left out, exactly
  // as the on-card labels are. Zooming in is what brings them back.
  //
  // Order decides which survive, so it is not the order the nodes happen to be
  // in: the pointer first, then the selection, then the lit objects nearest the
  // selection. What you asked about keeps its name, and so does what is around
  // it.
  _drawNameChips(ctx) {
    const wanted = [];
    const seen = new Set();
    const push = (node) => {
      if (!node || seen.has(node.id)) return;
      seen.add(node.id);
      wanted.push(node);
    };
    push(this.hover);
    push(this.selected);
    // Not for a lineage asked about zones: on the map it is told by the boxes
    // and their links, and forty names laid over the boxes would bury both.
    if (this.matches && !this.keepMap && this.matches.size <= MAX_NAME_CHIPS) {
      const lit = [];
      for (const n of this.nodes) {
        if (this.matches.has(n.id) && !seen.has(n.id)) lit.push(n);
      }
      const anchor = this.selected || this.hover || lit[0];
      if (anchor) {
        const ax = anchor.x + anchor.w / 2;
        const ay = anchor.y + anchor.h / 2;
        const far = (n) => (n.x + n.w / 2 - ax) ** 2 + (n.y + n.h / 2 - ay) ** 2;
        lit.sort((a, b) => far(a) - far(b));
      }
      for (const n of lit) push(n);
    }
    if (!wanted.length) return;

    ctx.save();
    ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    ctx.font = `500 11px ${fontStack()}`;
    ctx.textBaseline = "middle";

    const padX = 5;
    const height = 17;
    const gap = 3;
    const placed = [];
    const clear = (x, y, w) => {
      for (const r of placed) {
        if (x < r.x + r.w + gap && x + w + gap > r.x &&
            y < r.y + height + gap && y + height + gap > r.y) return false;
      }
      return true;
    };

    for (const n of wanted) {
      const cx = (n.x + n.w / 2) * this.scale + this.offsetX;
      const top = n.y * this.scale + this.offsetY;
      const bottom = (n.y + n.h) * this.scale + this.offsetY;
      const label = n.name || n.id;
      const width = ctx.measureText(label).width + padX * 2;
      const x = cx - width / 2;
      if (x + width < 0 || x > this.viewW) continue;

      // Above the card, or below it when above is taken. The second chance is
      // worth having: on a chain running left to right it is what lets every
      // other name through instead of every third one.
      let y = top - height - 4;
      if (!clear(x, y, width)) {
        y = bottom + 4;
        if (!clear(x, y, width)) continue;
      }
      if (y + height < 0 || y > this.viewH) continue;
      placed.push({ x, y, w: width });

      roundRect(ctx, x, y, width, height, 4);
      ctx.fillStyle = this.colors["--bg-elevated"];
      ctx.fill();
      ctx.lineWidth = 1;
      ctx.strokeStyle = this.colors["--border-strong"];
      ctx.stroke();

      ctx.fillStyle = this.colors["--text"];
      ctx.fillText(label, x + padX, y + height / 2 + 0.5);
    }
    ctx.restore();
  }

  // The zones: one box per zone, around its own objects, and the zone's name.
  //
  // `labelAmount` is how far the view is into the flow, 0 on the map and 1 once
  // the cards are drawn. In the flow the body is a shade off the ground, so that
  // the cards inside — white, bordered — are the only white surfaces on screen
  // and a zone reads as the place they stand in. Pulled back to the map the
  // same box becomes a card, one white surface carrying its name and what it
  // holds: the shade is what a box is told from its contents by, and there are
  // no contents left to tell.
  _drawZones(ctx, view, scale, labelAmount) {
    const now = performance.now();
    // One size for every zone, taken from the card least able to hold it: sizing
    // each label to its own box would set every title at a different size, which
    // reads as an accident rather than as a scale.
    // Taken from the lower fifth rather than the very shortest: one sliver of
    // a zone among a hundred would set every title at a size no one can read.
    // The slivers themselves shrink to what their own height allows, below.
    const heights = this.zones.map((z) => z.h * scale).sort((a, b) => a - b);
    const shortestPx = heights[Math.floor(heights.length * 0.2)] ?? Infinity;
    const R = Math.max(ZONE_RADIUS,
      Math.min(ZONE_RADIUS_MIN_PX, shortestPx * ZONE_RADIUS_SHARE) / scale);
    // The counts are written at every zoom, down to the whole project on one
    // screen: a card that only said its name sent you back in to learn what
    // it held, so the type shrinks with the boxes instead of dropping a line.
    // At the share a card has when the type is at full size, so pulling back
    // scales the whole card down together instead of swelling the type in it.
    let titlePx = Math.min(ZONE_CARD.TITLE_PX,
      Math.max(ZONE_CARD.FLOOR_PX, shortestPx * ZONE_CARD.HELD_SHARE));
    // Chosen so that the names fit rather than fixed beforehand, but with a
    // floor: past it one very long name is truncated rather than every other
    // title made tiny for its sake.
    let ceiling = Infinity;
    for (const z of this.zones) ceiling = Math.min(ceiling, z._titleMax ?? Infinity);
    if (ceiling < Infinity) {
      titlePx = Math.max(titlePx * ZONE_CARD.TITLE_FLOOR_SHARE,
                         Math.min(titlePx, ceiling * scale));
    }

    // Past the point where the card cannot give its title a readable size, the
    // map says what it can with the boxes alone.
    // A lineage asked about zones, on the map — by a click, or previewed by
    // the pointer resting on one: the zones it reaches keep their strength,
    // the rest recede — what dimming cards does in the flow.
    let reached = null;
    const zoneLit = this._zoneLit();
    if (zoneLit) {
      reached = new Set();
      for (const id of zoneLit) {
        const n = this.byId.get(id);
        if (n) reached.add(n.zone || "");
      }
    }
    // The box as it is drawn: the zone's own rectangle, or the one grown to
    // hold the objects being created inside it. Identity stays with `zone`;
    // everything geometric reads `z`.
    const boxOf = (zone) => {
      const grown = this.zoneGrown && this.zoneGrown.get(zone.id || "");
      const z = grown ? { ...zone, ...grown } : zone;
      if (z.x > view.x1 || z.x + z.w < view.x0 || z.y > view.y1 || z.y + z.h < view.y0) return null;
      return z;
    };
    const macro = 1 - labelAmount;
    const groundOf = (zone) => {
      const build = macro > 0 && this.jobZones ? this.jobZones.get(zone.id || "") : null;
      const back = this._zoneRecede(zone.id || "", reached && !reached.has(zone.id || "") ? 1 : 0, now);
      const recede = lerp(1, lerp(1, 0.3, macro), back);
      return (build?.state === "waiting" ? lerp(1, JOB_ANIM.GHOST, macro) : 1) * recede * (zone._fade ?? 1);
    };
    // Opaque: a see-through body would show the shadow under it as a stain.
    // It turns white on the same half of the band the name slides in on, so
    // that the name lands on the card it belongs to.
    const body = mixHex(
      mixHex(this.colors["--bg"], this.colors["--text"], this.colors.zoneWash),
      this.colors["--bg-panel"], macro);
    const lift = this.colors.lift || [];

    // How far past its box a shadow reaches, in flow units.
    const reach = lift.reduce((m, l) => l.inset ? m
      : Math.max(m, (l.blur + Math.abs(l.x) + Math.abs(l.y)) * 2), 0) / scale;

    ctx.save();
    // The boxes stand on the ground the way the panels stand over the canvas,
    // on the same shadow. All the shadows go down before any box, so that one
    // falls on the ground and never across a neighbour drawn before it. An
    // empty zone stands on it too: the dashed border alone says it is waiting
    // for work, and a flat box beside raised ones read as a hole.
    const casts = [];
    for (const zone of this.zones) {
      const z = boxOf(zone);
      if (!z) continue;
      // A zone that recedes also comes down to the ground, and faster than it
      // fades: its box is see-through by then, and a shadow showing through
      // it would be a stain.
      const g = groundOf(zone);
      // Cast by the part of the box that can reach the screen, and not by the
      // whole box: Gecko blurs the whole shape, and zoomed in, one zone is
      // several screens wide — a pan dropped to 45 frames a second for
      // shadows drawn almost entirely off screen. The edges cut here are
      // further out than any shadow reaches, so what shows is the same.
      const x0 = Math.max(z.x, view.x0 - reach), y0 = Math.max(z.y, view.y0 - reach);
      const x1 = Math.min(z.x + z.w, view.x1 + reach), y1 = Math.min(z.y + z.h, view.y1 + reach);
      casts.push({ x: x0, y: y0, w: x1 - x0, h: y1 - y0, alpha: g * g * g });
    }
    if (CASTS_ROUND_SHADOWS) {
      ctx.fillStyle = body;
      for (const c of casts) {
        ctx.globalAlpha = c.alpha;
        roundRect(ctx, c.x, c.y, c.w, c.h, R);
        for (const l of lift) {
          if (l.inset) continue;
          ctx.shadowColor = l.colour;
          ctx.shadowBlur = l.blur * this.dpr;
          ctx.shadowOffsetX = l.x * this.dpr;
          ctx.shadowOffsetY = l.y * this.dpr;
          ctx.fill();
        }
      }
      ctx.shadowColor = "transparent";
    } else {
      for (const l of lift) {
        if (l.inset) continue;
        if (l.blur * this.dpr <= SHADOW.RINGS_UNDER) this._castRings(ctx, l, R, casts);
        else this._castShadow(ctx, l, R, casts);
      }
    }
    ctx.globalAlpha = 1;

    // The boxes go down in passes — bodies, lips, borders — rather than box by
    // box, so that the lips and the borders, which are lines a pixel wide,
    // can each be one stroke per look: Chrome draws a batch of thin lines at
    // the cost of one, where a hundred zones made each of them a hundred
    // operations on every frame of a pan. The bodies stay one fill each: a
    // single rounded box is a shape the canvas fills for almost nothing, and
    // a hundred of them in one path is one it has to rasterise on the CPU.
    // Zones never overlap, so the order between two of them is never seen.
    const shown = [];
    for (const zone of this.zones) {
      const z = boxOf(zone);
      if (!z) continue;
      // A box carries a build exactly as a card does, in the same three
      // registers: pulled back far enough the boxes are all there is, and a
      // build you can only follow by zooming into it is a build you cannot
      // follow at all. It fades in as the cards fade out, on the same
      // crossfade: while the flow is on screen the objects say all of this
      // themselves, more precisely than a box ever could.
      const build = macro > 0 && this.jobZones ? this.jobZones.get(z.id || "") : null;
      const cost = macro > 0 && this.heatZones ? this.heatZones.get(z.id || "") : null;
      shown.push({ zone, z, build, step: build ? build.state : null, cost, ground: groundOf(zone) });
    }
    const batches = new Map();
    const batch = (key, make) => {
      let b = batches.get(key);
      if (!b) batches.set(key, (b = { ...make(), path: new Path2D() }));
      return b.path;
    };
    const paint = (prefix, draw) => {
      for (const [key, b] of batches) {
        if (!key.startsWith(prefix)) continue;
        ctx.globalAlpha = b.alpha;
        draw(b);
      }
    };
    ctx.fillStyle = body;
    for (const { z, ground } of shown) {
      ctx.globalAlpha = ground;
      roundRect(ctx, z.x, z.y, z.w, z.h, R);
      ctx.fill();
      // The lit lip along the top edge, where the token has one: a line as
      // thick as the token's offset, just inside the top of the box.
      lift.forEach((l, i) => {
        if (l.inset) lipPath(batch(`lip|${ground}|${i}`, () => ({ alpha: ground, colour: l.colour, width: l.y / scale })), z.x, z.y, z.w, z.h, R, l.y / scale);
      });
    }
    paint("lip|", (b) => {
      ctx.strokeStyle = b.colour;
      ctx.lineWidth = b.width;
      ctx.stroke(b.path);
    });

    // The zone's share of the night, or of the build, filled from the side
    // the flow runs from: a zone that eats two fifths of the build should
    // look two fifths full, and a zone half written looks half written.
    for (const { z, build, cost, ground } of shown) {
      const share = cost && cost.share > 0 ? [heatColour(this.colors, cost.level), cost.share, 0.22]
        : build && build.ratio > 0 ? [this.colors["--ok"], build.ratio, 0.11] : null;
      if (!share) continue;
      ctx.globalAlpha = ground;
      ctx.save();
      roundRect(ctx, z.x, z.y, z.w, z.h, R);
      ctx.clip();
      const edge = Math.min(z.w * 0.12, 60);
      const end = z.x + z.w * share[1];
      const level = ctx.createLinearGradient(end - edge, 0, end, 0);
      level.addColorStop(0, withAlpha(share[0], share[2] * macro));
      level.addColorStop(1, withAlpha(share[0], 0));
      ctx.fillStyle = level;
      ctx.fillRect(z.x, z.y, z.w * share[1], z.h);
      ctx.restore();
    }

    for (const { zone, z, ground } of shown) {
      // A selected zone is drawn as a selected card is: the accent, heavier.
      const chosen = this.zoneSel.has(zone.id || "");
      const hovered = zone === this.hoverZone || zone === this.pickedZone;
      const width = Math.max(chosen ? 1.6 : 0.8, (chosen ? 2 : 1) / scale);
      const colour = chosen ? this.colors["--accent"]
        : hovered ? this.colors["--border-strong"] : this.colors["--border"];
      const dashed = !!zone.empty;
      roundRectPath(batch(`border|${ground}|${colour}|${width}|${dashed}`,
        () => ({ alpha: ground, colour, width, dashed })), z.x, z.y, z.w, z.h, R);
    }
    paint("border|", (b) => {
      ctx.lineWidth = b.width;
      ctx.strokeStyle = b.colour;
      // An empty zone is a place waiting for work, dashed as an object not
      // yet built is. The dashes start again at each box, batched or not.
      ctx.setLineDash(b.dashed ? [6 / scale, 4 / scale] : []);
      ctx.stroke(b.path);
    });
    ctx.setLineDash([]);

    for (const { z, step, cost, ground } of shown) {
      // The build's own border, and the accent of the zone the longest chain
      // runs through, go over that one at the crossfade's strength rather than
      // replacing it: two colours mixed by alpha, which is the one way to cross
      // between them that never passes through a third.
      const live = cost?.critical ? "--accent"
        : step === "running" ? "--accent" : step === "failed" ? "--danger" : step === "done" ? "--ok" : null;
      if (live) {
        roundRect(ctx, z.x, z.y, z.w, z.h, R);
        ctx.globalAlpha = ground * macro;
        ctx.lineWidth = Math.max(0.8, 1.6 / scale);
        ctx.strokeStyle = this.colors[live];
        ctx.stroke();
      }

      // The same band a card's sweep is, crossing the same way. A zone is
      // wider than a card, so it sweeps faster across the screen for the same
      // duration — which is right: what is moving is a whole zone's worth.
      if (step === "running" && this.motion) {
        this.flowing = true;
        this._moves(z.x, z.y, z.x + z.w, z.y + z.h);
        const accent = this.colors["--accent"];
        const t = (performance.now() / 1000 / JOB_ANIM.SWEEP) % 1;
        const band = z.w * 0.5;
        const head = z.x - band + (z.w + band * 2) * t;
        const wash = ctx.createLinearGradient(head - band, 0, head, 0);
        wash.addColorStop(0, withAlpha(accent, 0));
        wash.addColorStop(0.7, withAlpha(accent, JOB_ANIM.TINT * 0.6 * macro));
        wash.addColorStop(1, withAlpha(accent, 0));
        ctx.globalAlpha = ground;
        ctx.save();
        roundRect(ctx, z.x, z.y, z.w, z.h, R);
        ctx.clip();
        ctx.fillStyle = wash;
        ctx.fillRect(z.x, z.y, z.w, z.h);
        ctx.restore();
      }
    }
    ctx.globalAlpha = 1;

    ctx.textBaseline = "alphabetic";
    for (const { z, build, cost, ground } of shown) {
      // A card with room gives its counts a full gap under the name; a shorter
      // one closes the gap, and one shorter still shrinks both to what its own
      // height allows.
      // Eased between the two layouts by the card's height in titles: a switch
      // would jump the counts closer to the name at some zoom as you pull back.
      const ratio = z.h * scale / titlePx;
      const held = clamp((ratio - 1 / ZONE_CARD.PACKED_SHARE)
        / (1 / ZONE_CARD.HELD_SHARE - 1 / ZONE_CARD.PACKED_SHARE), 0, 1);
      const roomy = held >= 1;
      const own = Math.min(titlePx, z.h * scale * ZONE_CARD.PACKED_SHARE);
      if (own < ZONE_CARD.MIN_PX && labelAmount === 0) continue;
      const size = lerp(own / scale, this._zoneLabelSize(), labelAmount);
      const pad = Math.min(size, z.w * 0.1, z.h * 0.2);
      ctx.globalAlpha = ground;

      // The name sits above the box while the flow is showing — a label that
      // has to stay readable as you pull back cannot also fit inside a padding
      // that shrinks with the zoom, and every attempt to keep it in there ends
      // with a zone's name written across its own first column of cards. As the
      // contents fade it slides down into the box, which by then is empty and is
      // exactly where a card's title belongs.
      // The zone's colour is this swatch and nothing else: a band across the
      // top of every card made the map a row of tabs, louder than the names.
      const dot = size * lerp(0.5, 0.42, labelAmount);
      // The name stays anchored top-left at every zoom, so the card reads the
      // same as it shrinks; only the gap to the counts closes.
      const inside = z.y + pad + size * 0.85;
      const baseline = lerp(inside, z.y - size * 0.45, labelAmount);
      ctx.font = `${ZONE_CARD.WEIGHT} ${size}px ${fontStack()}`;
      ctx.letterSpacing = `${-size * 0.01}px`;
      // Above a box wider than the window the name stays in sight, sliding
      // along the top edge as the box is panned — as far as the box's own
      // right end, which it never passes. On the map the card is whole on
      // screen or nearly, and the name stays in its corner.
      let dotX = z.x + pad;
      if (labelAmount > 0) {
        const left = (ZONE_LABEL.MIN_PX - this.offsetX) / scale;
        const span = dot * 1.8 + ctx.measureText(zoneName(z)).width;
        const stuck = clamp(left, dotX, Math.max(dotX, z.x + z.w - pad - span));
        dotX = lerp(dotX, stuck, labelAmount);
      }
      const textX = dotX + dot * 1.8;
      ctx.fillStyle = z.color || this.colors["--text-faint"];
      roundRect(ctx, dotX, baseline - dot, dot, dot, dot / 3);
      ctx.fill();

      ctx.fillStyle = labelAmount > 0.5 ? this.colors["--text-dim"] : this.colors["--text"];
      const room = z.x + z.w - pad - textX;
      // On one line. The layout makes the box wide enough for its name (see
      // intrinsicW in zoned.go), so truncating here is only the last resort
      // for a name so long that the width cap has bitten.
      ctx.fillText(truncate(ctx, zoneName(z), room), textX, baseline);
      ctx.letterSpacing = "0px";

      // What the zone holds, once its objects are no longer on screen to say so
      // themselves.
      if (labelAmount >= 1) { ctx.globalAlpha = 1; continue; }
      const sub = size * ZONE_CARD.SUB_RATIO;
      ctx.globalAlpha = ground * (1 - labelAmount);
      ctx.fillStyle = this.colors["--text-faint"];
      ctx.font = `400 ${sub}px ${monoStack()}`;
      // The second line answers whichever question is on screen. During a build
      // it is how much of the zone is written; with the durations on it is what
      // the zone costs; otherwise it is what the zone holds, which is what a map
      // of a project is for when nothing else is being asked.
      // A short card cannot give the line its full gap under the title: it
      // keeps the same margin at its foot as the title has at its head.
      const first = lerp(baseline + sub * 1.2,
        Math.max(baseline + sub * 1.4,
          Math.min(baseline + sub * 2, z.y + z.h - Math.max(pad, sub * 0.6))), held);
      if (build || cost) {
        const line = build ? `${build.done}/${build.total} construits`
          : widest(ctx, [cost.long, cost.text], room);
        ctx.fillText(truncate(ctx, line, room), textX, first);
      } else {
        // A line too long for the card breaks between its counts rather than
        // losing the last one to an ellipsis, set closer to keep the block
        // inside a card sized for two lines — and only where it then fits.
        const lines = holdLines(ctx, zoneHoldParts(z), room);
        let top = first, step = 0;
        if (lines.length > 1) {
          top = baseline + sub * 1.7;
          step = sub * 1.25;
          if (!roomy || top + step * (lines.length - 1) + sub * 0.3 > z.y + z.h) {
            lines.splice(0, lines.length, zoneHoldParts(z, true).join(" · "));
            top = first;
          }
        }
        lines.forEach((l, i) => ctx.fillText(truncate(ctx, l, room), textX, top + step * i));
      }
      ctx.globalAlpha = 1;
    }
    ctx.restore();
  }

  // _castRings lays a tight shadow under every box in `casts` as the blur
  // would come out, ring by ring: one line a pixel wide at each pixel's
  // distance from the edge of the box moved by the shadow's offset, as dark
  // as a Gaussian blur of that edge is at that distance. A line a pixel wide
  // is the one thing Chrome draws in a batch for the cost of one, so each
  // ring is a single stroke for all the boxes — where blurring them, on the
  // GPU or on a canvas of its own, cost it a pass per box or the upload of a
  // screenful. The rings round the corners as the box does, a shade darker
  // there than a true blur, which at a blur of a few pixels no one can see.
  _castRings(ctx, l, R, casts) {
    const unit = 1 / (this.dpr * this.scale);
    const sigma = (l.blur * this.dpr) / 2;
    const strength = alphaOf(l.colour);
    // From as far inside the moved box as the offset uncovers, out to where
    // the blur has faded to nothing.
    const inside = Math.ceil(Math.max(Math.abs(l.x), Math.abs(l.y)) * this.dpr);
    const outside = Math.ceil(sigma * 3);
    const dx = l.x * this.dpr * unit, dy = l.y * this.dpr * unit;
    // A box that recedes casts a fainter shadow: one batch per strength.
    const heights = new Map();
    for (const c of casts) {
      if (!heights.has(c.alpha)) heights.set(c.alpha, []);
      heights.get(c.alpha).push(c);
    }
    ctx.save();
    ctx.lineWidth = unit;
    for (let i = -inside; i < outside; i++) {
      const d = i + 0.5;
      const alpha = strength * (1 - normalCdf(d / sigma));
      if (alpha < 0.002) continue;
      const grow = d * unit;
      ctx.strokeStyle = withAlpha(l.colour, alpha);
      for (const [height, boxes] of heights) {
        const path = new Path2D();
        for (const c of boxes) {
          if (c.w + grow * 2 <= 0 || c.h + grow * 2 <= 0) continue;
          roundRectPath(path, c.x + dx - grow, c.y + dy - grow, c.w + grow * 2, c.h + grow * 2, Math.max(0, R + grow));
        }
        ctx.globalAlpha = height;
        ctx.stroke(path);
      }
    }
    ctx.restore();
  }

  // _castShadow lays one wide shadow layer under every box in `casts`, cast
  // on a small canvas of its own by the CPU and stretched back over the
  // screen. Chrome, left to cast them on the canvas itself, blurs each box in
  // a GPU pass of its own, and a hundred zones on the map paid that a hundred
  // times a frame.
  //
  // Small, because a blur is all low frequencies: cast where it comes out
  // SAMPLE pixels wide — an eighth of the screen's resolution for the zones'
  // 32-pixel lift — and stretched back, it cannot be told apart from the
  // full-size one, and the box it falls from covers its sharp side.
  _castShadow(ctx, l, R, casts) {
    const { dpr, scale } = this;
    // Pixels of the small canvas per pixel of the screen's.
    const k = Math.min(1, SHADOW.SAMPLE / (l.blur * dpr));
    const w = Math.ceil(this.canvas.width * k) + 1;
    const h = Math.ceil(this.canvas.height * k) + 1;
    // One canvas per resolution, so that the layers do not reallocate one
    // another's on every frame.
    this._shadowLayers ??= new Map();
    let layer = this._shadowLayers.get(k);
    if (!layer) this._shadowLayers.set(k, (layer = document.createElement("canvas")));
    if (layer.width !== w || layer.height !== h) {
      layer.width = w;
      layer.height = h;
    }
    // Drawn by the CPU: a hundred blurs on a canvas this small cost it next to
    // nothing, where the GPU pays a fixed price for each one, and handing the
    // result over is one small upload.
    const s = layer.getContext("2d", { willReadFrequently: true });
    s.setTransform(1, 0, 0, 1, 0, 0);
    s.clearRect(0, 0, w, h);
    // Each box is drawn far enough to the left to be out of the canvas, and
    // its shadow is cast back into place: only the shadow lands. Far enough
    // means past the right end of the box furthest right, which may lie
    // beyond the screen's own edge.
    const f = dpr * k * scale;
    let right = w;
    for (const c of casts) right = Math.max(right, (c.x + c.w) * f + this.offsetX * dpr * k);
    const away = Math.ceil(right) + l.blur * dpr * k * 4;
    s.setTransform(f, 0, 0, f, this.offsetX * dpr * k - away, this.offsetY * dpr * k);
    s.shadowColor = l.colour;
    s.shadowBlur = l.blur * dpr * k;
    s.shadowOffsetX = away + l.x * dpr * k;
    s.shadowOffsetY = l.y * dpr * k;
    s.fillStyle = "#000";
    for (const c of casts) {
      s.globalAlpha = c.alpha;
      roundRect(s, c.x, c.y, c.w, c.h, R);
      s.fill();
    }
    ctx.save();
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.globalAlpha = 1;
    ctx.imageSmoothingEnabled = true;
    ctx.drawImage(layer, 0, 0, w / k, h / k);
    ctx.restore();
  }

  // Which zone links the thing currently lit actually passes through.
  //
  // A lineage that leaves a zone does so by one of the links already drawn
  // between the boxes, so that is what lights up. Returns null when nothing is
  // lit, which is the ordinary case and the one worth not paying for.
  _litZonePairs() {
    // A card under the pointer lights no link between zones, though the
    // shortcut it stops at has a dependency across one: the link starts
    // drawing with that shortcut, so the wave left the zone while the cards
    // inside it were still being reached. A selection always has a lineage,
    // which sets `filtering`.
    const set = this.matches ?? this._zoneLit();
    const filtering = set !== null;
    const focus = this.selected?.id;
    if (!filtering && !focus) return null;
    const pairs = new Set();
    for (const e of this.edges) {
      if (!e.cross) continue;
      const lit = filtering
        ? set.has(e.from) && set.has(e.to)
        : e.from === focus || e.to === focus;
      if (!lit) continue;
      const a = this.byId.get(e.from);
      const b = this.byId.get(e.to);
      if (a && b) pairs.add((a.zone || "") + "\u0000" + (b.zone || ""));
    }
    return pairs;
  }

  // What runs between the zones: one line per ordered pair.
  //
  // This is what makes a zoned project readable. Its hundreds of crossing
  // dependencies all run between the same handful of boxes, so drawn one by one
  // they are a hatch of identical lines over the flow they cross, answering
  // nothing the single line does not. They are neutral and thin on purpose: the
  // zone graph is the shape of the project, not its subject. Hovering a zone
  // lights what it touches.
  //
  // These stay at every zoom: the project's shape, whatever the view is close
  // enough to read inside the boxes.
  _drawZoneLinks(ctx, view, scale) {
    if (!this.zoneLinks.length) return;
    // A lineage draws itself across the links it takes (see WAVE).
    const plan = this._wavePlan();
    const now = performance.now();
    const growing = [];

    // A lineage crossing a zone boundary is shown by the link it crosses by.
    // That link then carries the same light the lit edges do, because it is
    // part of the same answer — and the ones it does not pass through recede,
    // exactly as the objects around a lineage do.
    const litPairs = this._litZonePairs();
    // A zone under the pointer, or picked out, asks the same question a lineage
    // does — what does this touch — so it gets the same answer, drawn the same
    // way. On the map that is the whole of what there is to ask, and the zone
    // under the pointer is answered in full: its lineage, previewed (see
    // _zoneLit), arrives here as lit pairs like any other.
    //
    // Three rules keep the two from fighting. What is under the pointer wins
    // over what was picked, as hovering a card wins over the selected one. A
    // lit lineage wins over both: it is the answer on screen, and adding a
    // zone's every link to it would draw paths the lineage does not take — the
    // cards behave the same way, hover changes no edge while a lineage is lit.
    // And in the flow the pointer only outlines the box: crossing the canvas
    // would otherwise set lights running under every move of the mouse.
    const pointed = this.zoneMode ? this.hoverZone : null;
    const zone = litPairs ? null : pointed || this.pickedZone;
    // A build in progress is the one thing that sets these lines moving: a
    // lineage draws itself across them once (see WAVE), and a zone pointed at
    // or picked out lights its links and leaves them still.
    const running = this.motion && this.jobZones !== null;
    this.flowing = this.flowing || running;
    const routes = [];
    const count = this.zoneLinks.length;
    const rest = count <= ZONE_LINK_REST.DENSE ? ZONE_LINK_REST.MAX
      : clamp(ZONE_LINK_REST.MAX * Math.sqrt(ZONE_LINK_REST.DENSE / count), ZONE_LINK_REST.MIN, ZONE_LINK_REST.MAX);
    // A few links are drawn a little heavier as well as stronger: they are the
    // project's whole structure, and a hairline across a map read as a trace.
    // Many are a pixel wide exactly, the one width Chrome strokes a batch of
    // for the cost of one.
    const restWidth = count <= ZONE_LINK_REST.DENSE ? 1.5 : 1;

    // One stroke per look rather than one per link: Chrome's canvas turns
    // every stroke wider than a pixel into triangles on the CPU, and paid for
    // a project's two hundred links one by one on every frame of a pan. A
    // stroke covers a pixel once, so where links fan out of a zone they no
    // longer add up into a bright knot: the fan keeps the strength ZONE_LINK_REST
    // gives a link. The links at rest go down first, so that what a question lights
    // is drawn over them.
    const batches = new Map();
    const batch = (rank, alpha, colour, width) => {
      const key = `${rank}|${alpha}|${colour}|${width}`;
      let b = batches.get(key);
      if (!b) batches.set(key, (b = { rank, alpha, colour, width, lines: new Path2D() }));
      return b;
    };
    for (const link of this.zoneLinks) {
      const pts = link.points;
      if (!pts || pts.length < 2) continue;
      if (!segmentVisible(pts, view)) continue;
      const touched = zone !== null && (zone.id === link.from || zone.id === link.to);
      const onPath = touched || (litPairs && litPairs.has(link.from + "\u0000" + link.to));
      const faded = (litPairs || zone) && !onPath;

      // In a build view the links answer the same question the edges do, one
      // level up: the front has reached this box, is crossing into that one, or
      // has not come this way yet. Without this they would be the only thing on
      // screen drawn at full strength, and they would be saying nothing.
      const into = this.jobZones?.get(link.to)?.state;
      const outOf = this.jobZones?.get(link.from)?.state;
      const step = this.jobZones
        ? into === "failed"
          ? "failed"
          : into === "running"
          ? "running"
          : outOf === "done" && into === "done"
          ? "done"
          : "waiting"
        : null;

      let b;
      if (plan && litPairs && onPath && !step) {
        // Ahead of the wave the link keeps the look of the ones it does not
        // take; the wave draws over it, and its head comes with its end — at
        // once for one drawn from its end, against the data.
        const start = plan.zones.get(link.from + "\u0000" + link.to);
        const p = this._waveAt(plan, start?.at, now);
        if (this._waveLive(plan, start?.at, now)) {
          this._movesAlong(pts, 16 / scale);
          this.flowing = true;
        }
        const lit = batch(1, 1, this.colors["--accent"], 2 / scale);
        if (p < 1) {
          traceZoneLink(batch(0, 0.22, this.colors["--edge"], restWidth / scale).lines, pts);
          if (p > 0) growing.push([pts, p, start.rev]);
          continue;
        }
        b = lit;
      } else if (step && step !== "running") {
        b = batch(1, (step === "waiting" ? 0.3 : faded ? 0.22 : 1),
          this.colors[step === "failed" ? "--danger" : step === "done" ? "--ok" : "--edge-dim"],
          (step === "waiting" ? 1.6 : 1.9) / scale);
      } else if (onPath || step === "running") {
        // The track the light runs on, stepped back as the edges' is.
        b = batch(1, (running ? BEAM.TRACK : faded ? 0.22 : 1), this.colors["--accent"], 2 / scale);
        if (running) {
          routes.push(flatRoute(pts, "zone"));
          this._movesAlong(pts, 16 / scale);
        }
      } else {
        b = batch(0, (faded ? 0.22 : rest), this.colors["--edge"], restWidth / scale);
      }
      traceZoneLink(b.lines, pts);
    }
    ctx.save();
    ctx.lineCap = "round";
    const base = ctx.globalAlpha;
    for (const b of [...batches.values()].sort((x, y) => x.rank - y.rank)) {
      ctx.globalAlpha = base * b.alpha;
      ctx.strokeStyle = ctx.fillStyle = b.colour;
      ctx.lineWidth = b.width;
      ctx.stroke(b.lines);
    }
    if (growing.length) {
      ctx.strokeStyle = this.colors["--accent"];
      ctx.lineWidth = 2 / scale;
      for (const [pts, p, rev] of growing) {
        const route = flatRoute(pts, "zone");
        const end = route.at[route.at.length - 1];
        ctx.globalAlpha = base;
        ctx.beginPath();
        traceRouteRange(ctx, route, rev ? end * (1 - p) : 0, rev ? end : end * p);
        ctx.stroke();
      }
    }
    ctx.restore();
    this._drawBeams(ctx, routes, view, scale, 2 / scale);
  }

  // The edges of a build, which are where its progress is actually legible.
  //
  // Solid behind the front, lit and running across it, faint ahead of it. A glance
  // gives you how far it has come and where it is working; the panel beside it
  // gives you the names. Nothing here is dimmed to make a point — what is faint
  // is faint because it does not exist yet.
  _drawJobEdges(ctx, view, scale) {
    const written = [];
    const active = [];
    const broken = [];
    const ahead = [];
    for (const e of this.edges.concat(this.proxyEdges)) {
      const pts = e.points;
      // A dependency leaving its zone is drawn once, as the link between the
      // boxes, exactly as it is everywhere else in this renderer.
      if (!pts || pts.length < 2 || e.cross) continue;
      if (!segmentVisible(pts, view)) continue;
      const to = this.jobStates.get(e.to) || "waiting";
      const from = this.jobStates.get(e.from) || "waiting";
      if (to === "failed") broken.push(pts);
      else if (to === "running") active.push(pts);
      else if (to === "done" && from === "done") written.push(pts);
      else ahead.push(pts);
    }

    const stroke = (paths, color, width, alpha = 1) => {
      if (!paths.length) return;
      ctx.globalAlpha *= alpha;
      ctx.beginPath();
      ctx.strokeStyle = color;
      ctx.lineWidth = Math.max(width * 0.7, width / scale);
      for (const pts of paths) tracePath(ctx, pts, scale);
      ctx.stroke();
      ctx.globalAlpha /= alpha;
    };

    stroke(ahead, this.colors["--edge-dim"], 1.1, 0.5);
    stroke(written, this.colors["--ok"], 1.5);
    stroke(broken, this.colors["--danger"], 1.6);
    if (!active.length) return;
    const running = this.motion;
    this.flowing = this.flowing || running;
    // The front runs the same light a lineage does, over the same stepped-back
    // track: what moves is what you read.
    stroke(active, this.colors["--accent"], 1.5, running ? BEAM.TRACK : 1);
    if (!running) return;
    for (const pts of active) this._movesAlong(pts, 8 / scale);
    const shape = scale < LOD.SIMPLE ? "line" : "edge";
    this._drawBeams(ctx, active.map((pts) => flatRoute(pts, shape)), view, scale, Math.max(1.5 * 0.7, 1.5 / scale));
  }

  _drawEdges(ctx, view, scale) {
    if (this.jobStates) { this._drawJobEdges(ctx, view, scale); return; }
    const filtering = this.matches !== null;
    const shown = this.matches ?? this._nodeLit();
    ctx.lineWidth = Math.max(0.6, 1 / scale);
    // A lineage draws itself (see WAVE): what the wave has finished with is
    // drawn whole, what it is crossing in part over the receding line it
    // keeps until then, and nothing runs along it once it is drawn.
    const plan = this._wavePlan();
    const now = performance.now();
    const growing = [];

    // One path per stroke style: a stroke() per edge would dominate the frame
    // on a dense flow. An edge with both ends inside the match set keeps the
    // ordinary colour while the rest recede — without that, a lineage would be
    // a set of lit nodes joined by invisible lines, which is the opposite of
    // what was asked.
    const inside = [];
    const highlighted = [];
    ctx.beginPath();
    // A proxy's edges are the zone's own and drawn as such: they name the real
    // objects at both ends, so a lineage or a selection lights them like any
    // other — and the dependency they redraw stays undrawn below, as cross.
    for (const e of this.edges.concat(this.proxyEdges)) {
      const pts = e.points;
      if (!pts || pts.length < 2) continue;
      if (!segmentVisible(pts, view)) continue;

      const focused = this._edgeIsFocused(e);
      const lit = shown !== null && shown.has(e.from) && shown.has(e.to);
      // A dependency that leaves its zone is never drawn here, not even when it
      // is the one being asked about. What crosses between two zones is drawn
      // once, as the link between their boxes — and a lineage that ignored that
      // rule to run its own straight line across the project would undo, at the
      // moment you most need to read the picture, the thing that made it
      // readable. The zone link it passes through lights up instead.
      if (e.cross) continue;
      if (lit && plan) {
        const start = plan.edges.get(e.from + "\u0000" + e.to);
        const at = e.proxy ? start?.proxy : start?.at;
        if (this._waveLive(plan, at, now)) {
          this._movesAlong(pts, 8 / scale);
          this.flowing = true;
        }
        const p = this._waveAt(plan, at, now);
        if (p >= 1) { inside.push(pts); continue; }
        tracePath(ctx, pts, scale);
        if (p > 0) growing.push([pts, p, start.rev]);
        continue;
      }
      if (focused) { highlighted.push(pts); continue; }
      if (lit) {
        inside.push(pts);
        continue;
      }
      tracePath(ctx, pts, scale);
    }
    ctx.strokeStyle = filtering ? this.colors["--edge-dim"] : this.colors["--edge"];
    ctx.stroke();

    if (growing.length) {
      const shape = scale < LOD.SIMPLE ? "line" : "edge";
      ctx.beginPath();
      for (const [pts, p, rev] of growing) {
        if (p <= 0) continue;
        const route = flatRoute(pts, shape);
        const end = route.at[route.at.length - 1];
        traceRouteRange(ctx, route, rev ? end * (1 - p) : 0, rev ? end : end * p);
      }
      ctx.strokeStyle = this.colors["--accent"];
      ctx.lineWidth = Math.max(1, 1.5 / scale);
      ctx.stroke();
      ctx.lineWidth = Math.max(0.6, 1 / scale);
    }

    // An edge with both ends lit *is* the lineage. Drawing it in the accent
    // rather than merely leaving it undimmed is what turns a set of lit cards
    // into a route you can follow with your eye. Lit and still: outside a
    // build nothing runs along it (see BEAM).
    if (inside.length) {
      ctx.beginPath();
      ctx.strokeStyle = this.colors["--accent"];
      ctx.lineWidth = Math.max(1, 1.5 / scale);
      for (const pts of inside) tracePath(ctx, pts, scale);
      ctx.stroke();
      ctx.lineWidth = Math.max(0.6, 1 / scale);
    }

    if (highlighted.length) {
      ctx.beginPath();
      ctx.strokeStyle = this.colors["--accent"];
      ctx.lineWidth = Math.max(1.1, 1.7 / scale);
      for (const pts of highlighted) tracePath(ctx, pts, scale);
      ctx.stroke();
    }
  }

  // _drawBeams runs BEAM's light along every route given, source to target,
  // so that an offset growing negative carries the streaks downstream — which
  // is the way a lineage reads from either end: towards the selected object
  // when you asked what feeds it, away from it when you asked what it feeds.
  //
  // The light is exactly as wide as the track under it, in flow units like
  // the track: it runs inside the line rather than over it. Wider, its head
  // read as a bead swelling out of the edge.
  _drawBeams(ctx, routes, view, scale, width) {
    if (!routes.length) return;
    // The travel is in flow units, so that the streaks advance at a steady
    // speed on screen whatever the zoom.
    const offset = -(performance.now() / 1000) * BEAM.SPEED / scale;
    // Held to the screen, and to the part of it being repainted.
    const seen = this._visibleBounds(0);
    const pad = width * 2;
    const within = {
      x0: Math.max(view.x0, seen.x0) - pad, y0: Math.max(view.y0, seen.y0) - pad,
      x1: Math.min(view.x1, seen.x1) + pad, y1: Math.min(view.y1, seen.y1) + pad,
    };
    const pieces = [];
    for (const route of routes) beamsAlong(pieces, route, scale, offset, within);
    if (!pieces.length) return;
    // Every streak is the same picture (see _beamStrip), laid along x from the
    // tail (0) to the head: each piece is a rectangle turned onto its stretch
    // of route and slid along x by its distance from the tail, and shows the
    // part of the picture that falls there, so the streak continues from one
    // piece to the next.
    const strip = this._beamStrip();
    const length = BEAM.LENGTH / scale;
    const across = strip.width / length;
    const m = ctx.getTransform();
    const h = width / 2;
    ctx.save();
    ctx.imageSmoothingEnabled = true;
    for (let i = 0; i < pieces.length; i += 5) {
      const x0 = pieces[i], y0 = pieces[i + 1], u = pieces[i + 4];
      const dx = pieces[i + 2] - x0, dy = pieces[i + 3] - y0;
      const len = Math.hypot(dx, dy);
      if (!len) continue;
      const c = dx / len, sn = dy / len;
      // The piece's own frame, with its origin back along it at the tail.
      const ox = x0 - c * u, oy = y0 - sn * u;
      ctx.setTransform(
        m.a * c + m.c * sn, m.b * c + m.d * sn,
        m.c * c - m.a * sn, m.d * c - m.b * sn,
        m.a * ox + m.c * oy + m.e, m.b * ox + m.d * oy + m.f);
      ctx.drawImage(strip, u * across, 0, Math.min(len * across, strip.width - u * across), 1, u, -h, len, width);
    }
    ctx.restore();
  }

  // _beamStrip is a streak as a picture a pixel high, kept for as long as the
  // palette: BEAM.LEVELS hard steps from tail to head. The tail is the accent
  // fading in; the head is the accent pushed towards the text colour, which
  // is towards the light on a dark canvas and towards ink on a light one —
  // away from the ground either way, so that it reads over a track of its
  // own colour.
  //
  // A picture rather than a gradient: Gecko's canvas cannot draw a gradient
  // turned along a route on the GPU, draws it on the CPU instead, and after
  // enough of those leaves the whole canvas there — the lineage of a zone on
  // SPIDER fell to twenty frames a second and stayed there. A picture turned
  // any way is what both engines draw for almost nothing.
  _beamStrip() {
    const accent = this.colors["--accent"];
    const bright = mixHex(accent, this.colors["--text"], BEAM.LIFT);
    const key = accent + "|" + bright;
    if (this._strip?.key === key) return this._strip.canvas;
    const canvas = document.createElement("canvas");
    canvas.width = BEAM.LEVELS * BEAM_STRIP_STEP;
    canvas.height = 1;
    const s = canvas.getContext("2d");
    for (let i = 0; i < BEAM.LEVELS; i++) {
      const f = (i + 1) / BEAM.LEVELS;
      s.fillStyle = withAlpha(mixHex(accent, bright, f * f), 0.12 + 0.88 * f);
      s.fillRect(i * BEAM_STRIP_STEP, 0, BEAM_STRIP_STEP, 1);
    }
    this._strip = { key, canvas };
    return canvas;
  }

  // An edge is focused when it touches the selection or the hovered node,
  // which is how the graph answers "what feeds this?" without a click.
  //
  // A proxy's edge is the exception for hover: it names the object it stands
  // for, which lives in another zone, and pointing at that object must not
  // light a line in the zone the proxy is drawn in. Only the recipe it is wired
  // to, or the proxy itself, lights it.
  _edgeIsFocused(e) {
    const picked = this.selected?.id;
    if (picked) return e.from === picked || e.to === picked;
    const hover = this.hover;
    if (!hover) return false;
    if (e.proxy) {
      if (hover.proxy) return hover.proxy === e.proxy;
      const recipe = this.byId.get(e.from)?.kind === "recipe" ? e.from : e.to;
      return recipe === hover.id;
    }
    return e.from === hover.id || e.to === hover.id;
  }

  // At very low zoom a node is a couple of pixels: colour and position are the
  // only information that survives, so draw exactly that, batched per colour.
  _drawNodesSimple(ctx, view, alpha = 1) {
    // Two passes rather than one, because what is dimmed has to be dimmed as a
    // group: mixing alphas inside a batch would mean a fill call per node, which
    // is the cost this whole path exists to avoid.
    const lit = new Map();
    const dim = new Map();
    const faint = new Map();
    for (const n of this.nodes.concat(this.proxies)) {
      if (n.x > view.x1 || n.x + n.w < view.x0 || n.y > view.y1 || n.y + n.h < view.y0) continue;
      // One alpha per batch, so a card arriving or leaving (see _stepLayout)
      // is either there or not — at this size a fade would not be seen anyway.
      if ((n._fade ?? 1) < 0.5) continue;
      const dimmed = this.matches !== null && !this.matches.has(n.id);
      const groups = dimmed ? dim : n.proxy ? faint : lit;
      const color = dimmed ? this.colors["--text-faint"] : n._color;
      let bucket = groups.get(color);
      if (!bucket) groups.set(color, (bucket = []));
      bucket.push(n);
    }
    for (const [groups, opacity] of [[dim, 0.22], [faint, PROXY.ALPHA * 0.6], [lit, 0.9]]) {
      ctx.globalAlpha = opacity * alpha;
      for (const [color, bucket] of groups) {
        ctx.fillStyle = color;
        ctx.beginPath();
        for (const n of bucket) ctx.rect(n.x, n.y, n.w, n.h);
        ctx.fill();
      }
    }
    // At this zoom a card is a few pixels of colour, and the selection has to
    // be told apart from the lit ones: an outline, in one batch.
    if (this.multi.size) {
      ctx.globalAlpha = alpha;
      ctx.strokeStyle = this.colors["--accent"];
      ctx.lineWidth = 2 / this.scale;
      ctx.beginPath();
      for (const n of this.nodes.concat(this.proxies)) {
        if (!this.multi.has(n.id)) continue;
        ctx.rect(n.x - 1 / this.scale, n.y - 1 / this.scale, n.w + 2 / this.scale, n.h + 2 / this.scale);
      }
      ctx.stroke();
    }
    ctx.globalAlpha = 1;
  }

  // Returns whether the cards came out with their names on, which is what
  // decides if the chips have to stand in for them.
  _drawNodes(ctx, view, scale, alpha = 1) {
    const filtering = this.matches !== null;
    const selectedId = this.selected?.id;
    const hoverId = this.hover?.id;

    const visible = [];
    for (const n of this.nodes.concat(this.proxies)) {
      if (n.x > view.x1 || n.x + n.w < view.x0 || n.y > view.y1 || n.y + n.h < view.y0) continue;
      visible.push(n);
    }

    // A card is one picture at every zoom: icon, name and subtitle shrink
    // together until the zone map or the plain rectangles take over. Holding
    // the name at a floor size while the card shrank under it meant a second,
    // stripped card — no icon, no subtitle, another font — for the whole band
    // between reading the flow and reading its map, and it read as a third
    // view rather than as the flow pulled back. Past MAX_LABELS visible cards
    // the names would overlap into a band of grey, so there they give up and
    // the chips take over for whatever is hovered, selected or lit.
    const size = 12;
    const withText = visible.length <= MAX_LABELS;

    // No shadow under the cards: the zones cast one, and a card is already
    // lifted off its zone by a rung of the background ladder and its edge. A
    // canvas blur costs the area it covers, and on a real project (SPIDER,
    // 1 068 objects) a single cast under every card added 5 to 12 ms to each
    // whole repaint zoomed in — most of a frame while panning — for a
    // difference a screenshot comparison counted in a few hundred pixels.

    if (withText) {
      ctx.font = nameFont(size);
      ctx.textBaseline = "middle";
    }

    for (const n of visible) {
      const dimmed = filtering && !this.matches.has(n.id);
      const isSelected = n.id === selectedId || this.multi.has(n.id);
      // The pointer is on one card: a proxy of the hovered object, drawn in
      // another zone, is not hovered with it.
      const isHover = n.proxy ? n === this.hover : n.id === hoverId;

      // Where this object has got to in the build, when a build is what the
      // flow on screen is. Anything the DAG does not place is treated as not
      // yet reached, which on a subset laid out from the job's own steps is
      // what it is.
      const step = this.jobStates ? this.jobStates.get(n.id) || "waiting" : null;
      const pending = step === "waiting";

      // While a comparison is on, what matches recedes. It is almost the whole
      // project on a healthy one, and leaving it at full strength would make the
      // handful that differ a needle in it.
      const settled =
        (this.diff && !this.diff.has(n.id)) || (this.heat && !this.heat.has(n.id));
      ctx.globalAlpha = (dimmed ? 0.16 : settled ? 0.3 : pending ? JOB_ANIM.GHOST : 1) * alpha * (n._fade ?? 1);
      // A proxy steps back unless it is part of what is being asked about: it
      // is a reminder of an input, and a zone that reads twenty tables from
      // elsewhere should still read as its own flow first.
      const quiet = n.proxy && !isSelected && !isHover && !(filtering && !dimmed);
      if (quiet) ctx.globalAlpha *= PROXY.ALPHA;

      // A recipe is not drawn like a dataset. A dataset is a thing the project
      // holds and carries its own name; a recipe is something done between two
      // of them, and its name — compute_<output>, as DSS writes it — is the
      // dataset beside it said twice. So it comes out as a chip carrying the
      // operation, which is the part the flow could not otherwise tell you.
      const r = n._chip ? n.h / 2 : CARD.RADIUS;
      roundRect(ctx, n.x, n.y, n.w, n.h, r);
      // A proxy is the outline of a card, not a card: the zone's own ground
      // shows through it, which is what tells it from the objects that live
      // here before any name is read.
      if (!n.proxy) {
        ctx.fillStyle = this.colors["--bg-elevated"];
        ctx.fill();
      }

      // A pending deletion tints the card, and not only its border. The warn
      // colour and a recipe's own colour are the same colour — an amber border
      // on an amber chip says nothing — so what carries the mark is the fill,
      // which nothing else on a card is using.
      // A comparison and a pending deletion use the same two channels — a tint
      // and a border — because they are the same kind of statement about a card
      // and only one of them is ever on screen. What differs is the vocabulary:
      // here, what only this instance has is what a deployment would add, what
      // only the other has is what it would leave behind, and amber is the
      // middle case in both.
      let tint = null;
      let tintColor = null;
      if (this.doomed) {
        tint = this.doomed.going.has(n.id)
          ? "--danger"
          : this.doomed.breaking.has(n.id)
          ? "--warn"
          : null;
      } else if (this.diff) {
        const verdict = this.diff.get(n.id);
        // The comparison and the recent changes share this channel: what only
        // this instance has and what was just created are both new here.
        tint = verdict === "only_here" || verdict === "created" ? "--ok" : verdict === "changed" ? "--warn" : null;
      } else if (this.coverage) {
        // Two states and a silence. Built by something that runs on its own is
        // the ordinary case and gets the quiet green; built by nothing that
        // does, while a recipe writes it, is the whole point of the view and
        // gets the amber. An object no recipe produces is neither — it is a
        // source, and painting it would bury the answer under every input the
        // project has.
        const verdict = this.coverage.get(n.id);
        tint = verdict === "covered" ? "--ok" : verdict === "orphan" ? "--warn" : null;
      } else if (this.heat) {
        // A ramp rather than three buckets: what this view answers is "how much
        // of the night is this one", and a threshold would turn a continuous
        // answer into a verdict that moves when the threshold does.
        const level = this.heat.get(n.id);
        if (level !== undefined) tintColor = heatColour(this.colors, level);
      }
      if (tint) tintColor = this.colors[tint];
      if (tintColor) {
        // Heavier for what breaks than for what goes, which looks backwards and
        // is not: what goes also gets a dashed red border, and a recipe chip is
        // already amber, so the warn tint has to work harder to be seen at all.
        ctx.fillStyle = withAlpha(tintColor, tint === "--warn" ? 0.34 : this.heat ? 0.42 : 0.2);
        ctx.fill();
      }

      // What a build has already written keeps the colour of having been
      // written. Without it "done" is drawn exactly like an ordinary card, and
      // the only thing moving on screen is the accent front — which reads as a
      // highlight hopping from one card to the next rather than as a flow
      // filling up. The built part has to accumulate, or there is nothing to
      // watch but the hop.
      //
      // A recipe is left out of it. You do not build a recipe — you build what
      // it writes, which is the card beside it — so a chip claiming a build
      // state is claiming something that does not exist. It still fades with
      // the part of the flow that has not been reached, because that is about
      // where the front is and not about the chip.
      const built = step === "done" && !n._chip;
      if (!n._chip) {
        if (built) {
          ctx.fillStyle = withAlpha(this.colors["--ok"], 0.1);
          ctx.fill();
        }
        // The kind's icon keeps the card itself neutral. In a build the kind
        // is not the question and the icon's colour answers the one that is.
        const colour = built ? this.colors["--ok"] : n.proxy ? this.colors["--text-faint"] : n._color;
        const ix = n.x + CARD.ICON_X, iy = n.y + (n.h - CARD.ICON) / 2;
        roundRect(ctx, ix, iy, CARD.ICON, CARD.ICON, 6);
        ctx.fillStyle = withAlpha(colour, n.proxy ? 0.1 : 0.13);
        ctx.fill();
        kindIcon(ctx, n.proxy ? "proxy" : n.kind, ix + CARD.ICON / 2, iy + CARD.ICON / 2, colour, scale);
        roundRect(ctx, n.x, n.y, n.w, n.h, r);
      }

      // Border. Foreign objects get a dashed one: they belong to another
      // project and cannot be edited from here — and so, in a build, does an
      // object that has not been written yet. The two never appear together,
      // and they mean the same shape of thing: an outline around something this
      // view cannot show you the inside of.
      const live =
        n._chip ? null : step === "running" ? "--accent" : step === "failed" ? "--danger" : null;
      // A card about to be deleted, or about to be left reading something that
      // will not be there. It outranks selection and hover: while that question
      // is on screen it is the only question, and the answer has to be legible
      // on a card the pointer is nowhere near.
      const doom = tint || (this.heat && tintColor ? "heat" : null);
      ctx.lineWidth = (isSelected || live || doom ? 1.8 : 1) / scale;
      ctx.strokeStyle = doom
        ? tintColor
        : live
        ? this.colors[live]
        : isSelected
        ? this.colors["--accent"]
        : isHover || n.proxy
        ? this.colors["--border-strong"]
        : n._chip
        ? this.colors["--border-strong"]
        : this.colors["--card-edge"] || this.colors["--border"];
      if (n.foreign || (pending && !n._chip)) ctx.setLineDash([4 / scale, 3 / scale]);
      else if (n.proxy && !isSelected) ctx.setLineDash([PROXY.DASH / scale, PROXY.GAP / scale]);
      // Struck through, in the sense a list is: what is going is drawn as
      // already on its way out, so that "part" and "casse" cannot be confused
      // for one another by colour alone.
      if (doom === "--danger") ctx.setLineDash([5 / scale, 3 / scale]);
      if (doom === "heat") ctx.lineWidth = 1.4 / scale;
      roundRect(ctx, n.x, n.y, n.w, n.h, r);
      ctx.stroke();
      ctx.setLineDash([]);

      // The recipe's dot: its colour, or what is being said about it.
      if (n._chip) {
        ctx.beginPath();
        ctx.arc(n.x + RECIPE.DOT_X, n.y + n.h / 2, 3.2, 0, Math.PI * 2);
        ctx.fillStyle = doom ? tintColor : n._color;
        ctx.fill();
      }

      // Where a proxy's object lives is somewhere else: the arrow says so,
      // in the corner a link to elsewhere has.
      if (n.proxy && scale > 0.5) {
        const ax = n.x + n.w - 13, ay = n.y + 11;
        ctx.beginPath();
        ctx.moveTo(ax - 3, ay + 3);
        ctx.lineTo(ax + 3, ay - 3);
        ctx.moveTo(ax - 1.5, ay - 3);
        ctx.lineTo(ax + 3, ay - 3);
        ctx.lineTo(ax + 3, ay + 1.5);
        ctx.lineWidth = 1.1;
        ctx.strokeStyle = this.colors["--text-faint"];
        ctx.stroke();
      }

      // A band crossing the card while it is being written. It is the only
      // thing on screen that says "right now" rather than "as of the last
      // poll", and it is why the accent border is not left to do the job
      // alone: a border is a state, a sweep is work.
      if (step === "running" && !n._chip && this.motion) {
        this.flowing = true;
        this._moves(n.x - 2, n.y - 2, n.x + n.w + 2, n.y + n.h + 2);
        const accent = this.colors["--accent"];
        const t = (performance.now() / 1000 / JOB_ANIM.SWEEP) % 1;
        const band = n.w * 0.5;
        const head = n.x - band + (n.w + band * 2) * t;
        const wash = ctx.createLinearGradient(head - band, 0, head, 0);
        wash.addColorStop(0, withAlpha(accent, 0));
        wash.addColorStop(0.7, withAlpha(accent, JOB_ANIM.TINT));
        wash.addColorStop(1, withAlpha(accent, 0));
        ctx.save();
        roundRect(ctx, n.x, n.y, n.w, n.h, r);
        ctx.clip();
        ctx.fillStyle = wash;
        ctx.fillRect(n.x, n.y, n.w, n.h);
        ctx.restore();
      }

      // The state, on the side of the card away from its name.
      if (n._mark) {
        const r = Math.min(4.2, n.h * 0.1);
        const cx = n.x + n.w - r * 2.6;
        const cy = n.y + n.h / 2;
        ctx.beginPath();
        ctx.arc(cx, cy, r, 0, Math.PI * 2);
        if (n._mark.hollow) {
          // Never built reads as an outline: there is nothing in it.
          ctx.lineWidth = Math.max(0.9, 1.4 / scale);
          ctx.strokeStyle = this.colors[n._mark.token];
          ctx.stroke();
        } else {
          ctx.fillStyle = this.colors[n._mark.token];
          ctx.fill();
        }
      }

      if (!withText) continue;

      if (n._chip) {
        // Drawn at every zoom, like the cards beside it: a floor here made the
        // pill lose its operation while the names next to it were still on.
        ctx.font = recipeFont();
        ctx.fillStyle = this.colors["--text-dim"];
        ctx.fillText(n._label, n.x + RECIPE.TEXT_X, n.y + n.h / 2 + 0.5);
        ctx.font = nameFont(size);
        continue;
      }

      const tx = n.x + CARD.TEXT_X;
      ctx.fillStyle = this.colors[n.proxy ? "--text-dim" : "--text"];
      if (n._sub) {
        ctx.fillText(n._label, tx, n.y + n.h / 2 - 7);
        ctx.font = subFont();
        ctx.fillStyle = this.colors["--text-faint"];
        ctx.fillText(n._sub, tx, n.y + n.h / 2 + 8);
        ctx.font = nameFont(size);
      } else {
        ctx.fillText(n._label, tx, n.y + n.h / 2);
      }
    }
    ctx.globalAlpha = 1;
    return withText;
  }

  // ---- what is about to exist ----
  //
  // The composer proposes a step of the flow, and this is where that proposal is
  // shown on the flow itself rather than only in the panel: the new dataset and
  // the recipe that writes it, dashed, wired to the inputs that were picked.
  //
  // It is worth the code because of what it catches. Reading "sinistres_joined,
  // sur snowflake_prod" in a form tells you nothing about whether it is the
  // right step; seeing it land two columns to the right of the two tables it
  // reads, in the zone they are in, answers that before anything has been
  // written to DSS.
  //
  // The placement is this file's own, not the server's layout: a layout the
  // server has not computed yet cannot be fetched, and re-laying out the whole
  // project on every keystroke to show one card would cost far more than it
  // tells. So the ghost sits one column right of its furthest input, which is
  // where the real layout will put it in the ordinary case.
  // setHeat paints the flow by how long each object takes, or stops.
  //
  // Two maps, because the flow is drawn at two scales and the cards vanish at
  // the one where the question gets most interesting: a project's expensive
  // corner is usually a whole zone, and pulled back far enough the boxes are all
  // there is to say so.
  setHeat(levels, zones) {
    this.heat = levels && levels.size ? levels : null;
    this.heatZones = zones && zones.size ? zones : null;
    this.schedule();
  }

  // setDiff paints the flow by a comparison with another instance, or stops.
  setDiff(states) {
    this.diff = states && states.size ? states : null;
    this.schedule();
  }

  // What builds what, painted. Same slot as the comparison — they are the same
  // kind of statement about a card and only one is ever on screen.
  setCoverage(states) {
    this.coverage = states && states.size ? states : null;
    this.schedule();
  }

  // setDoomed marks a pending deletion, or clears it.
  setDoomed(preview) {
    this.doomed = preview
      ? { going: new Set(preview.going || []), breaking: new Set(preview.breaking || []) }
      : null;
    this.schedule();
  }

  setGhosts(preview) {
    this.zoneGrown = null;
    this.ghosts = preview && this.nodes.length ? this._placeGhosts(preview) : null;
    this.schedule();
  }

  // outputZone is the zone a new object made from these inputs goes in: the one
  // most of them are in, the first-picked one on a tie. Arbitrary on purpose when
  // they disagree — a deterministic choice the user can read in the panel beats
  // none, and moving the object afterwards is one menu entry. Empty when no
  // input has a zone, which is every flow without zones.
  outputZone(ins) {
    // An object with no zone of its own is in the default one, when it exists.
    const dflt = this.zones.some((z) => z.id === "default") ? "default" : "";
    const count = new Map();
    for (const n of ins) {
      const z = n && (n.zone || dflt);
      if (z) count.set(z, (count.get(z) || 0) + 1);
    }
    let best = "", top = 0;
    for (const [id, c] of count) {
      if (c > top) { best = id; top = c; }
    }
    return best;
  }

  // The zone a pair of ghosts belongs to, and the box it needs to hold them.
  //
  // A new object is created in the zone its inputs are in, so it is drawn there
  // — and a zone box is a rectangle around what it holds, which now holds one
  // more thing. Without this the ghost stands in the air beside the box it is
  // about to be part of, which reads as *outside* the zone: the opposite of what
  // is about to happen.
  //
  // Inputs from several zones say nothing about where their output belongs, but
  // a ghost has to stand somewhere and the creation has to file it somewhere, so
  // outputZone picks one — and the picture and the filing use the same pick.
  _growZoneFor(ins, boxes) {
    if (!boxes.length || !ins.length || this.zones.length < 2) return;
    const id = this.outputZone(ins);
    if (!id) return;
    const zone = this.zones.find((z) => (z.id || "") === id);
    if (!zone) return;

    const pad = ZONE_GHOST_PAD;
    let x0 = zone.x, y0 = zone.y, x1 = zone.x + zone.w, y1 = zone.y + zone.h;
    for (const b of boxes) {
      x0 = Math.min(x0, b.x - pad);
      y0 = Math.min(y0, b.y - pad);
      x1 = Math.max(x1, b.x + b.w + pad);
      y1 = Math.max(y1, b.y + b.h + pad);
    }
    this.zoneGrown = new Map([[id, { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }]]);
  }

  _placeGhosts(p) {
    const ins = (p.inputs || []).map((id) => this.byId.get(id)).filter(Boolean);
    const dataset = this._sampleBox("dataset");
    const recipe = this._sampleBox("recipe");
    const home = this.outputZone(ins);
    const gap = this._columnGap(home || null);

    let x, y;
    if (ins.length) {
      x = Math.max(...ins.map((n) => n.x + n.w)) + gap;
      // Vertically among the inputs of the chosen zone only: the mean of inputs
      // from two zones lands between the boxes, in neither.
      const beside = home ? ins.filter((n) => (n.zone || "default") === home) : ins;
      y = beside.reduce((sum, n) => sum + n.y + n.h / 2, 0) / beside.length;
    } else {
      // Nothing to hang it off: beside the project rather than inside it.
      x = this.contentW + gap;
      y = this.contentH / 2;
    }

    // One column right of the inputs is where the real layout will put it — and
    // it is also, on a flow of any size, where something already is. So the pair
    // slides down together until it stands clear. Drawing it over a card would
    // be worse than useless: the one thing the ghost is for is being read as
    // something that is not there yet, and two overlapping cards read as a
    // rendering fault.
    // Only the part that is actually being drawn needs room: with an existing
    // output there is just the recipe chip to place, and sliding a whole card's
    // width clear of the flow would push it somewhere it is not going.
    const width = p.existingOutput ? recipe.w : (p.recipe ? recipe.w + gap : 0) + dataset.w;
    y = this._freeBand(x, width, y, Math.max(dataset.h, recipe.h), gap);

    // An output that already exists is on the flow already. Drawing a ghost of it
    // would be drawing a second copy of a card the eye can see, so the wire runs
    // to the real one instead — which is also the picture that answers the
    // question being asked: *that* table is the one about to be written.
    const target = p.existingOutput ? this.byId.get(p.dataset) : null;

    const boxes = [];
    const edges = [];
    let chip = null;
    if (p.recipe) {
      chip = { x, y: y - recipe.h / 2, w: recipe.w, h: recipe.h, label: p.recipe, chip: true };
      boxes.push(chip);
      x += recipe.w + gap;
    }
    let out;
    if (target) {
      out = { x: target.x, y: target.y, w: target.w, h: target.h, label: target.name, real: true };
    } else {
      out = { x, y: y - dataset.h / 2, w: dataset.w, h: dataset.h, label: p.dataset };
      boxes.push(out);
    }

    const head = chip || out;
    for (const n of ins) {
      edges.push([{ x: n.x + n.w, y: n.y + n.h / 2 }, { x: head.x, y }]);
    }
    if (chip) edges.push([{ x: chip.x + chip.w, y }, { x: out.x, y: out.y + out.h / 2 }]);
    this._growZoneFor(ins, boxes);
    // What frameGhosts brings into view: the step about to be made and what it
    // reads, the real output card included — it is part of the picture too.
    const around = ins.length ? [...ins, ...boxes, ...(target ? [out] : [])] : [];
    return { boxes, edges, around };
  }

  // Frames a fresh composition: the source and the ghosts beside it. The
  // ghosts stand one column right of the selection and often lower, past the
  // panel that just opened over the canvas — drawn off screen, the proposal
  // goes unseen; and from the zone map they are specks, on screen but not
  // read. Never closer than the current zoom or 1:1, since a step of three
  // cards would otherwise fill the canvas; and nothing moves when it is all on
  // screen at a readable size already, so the view does not jump for nothing. Says
  // whether there was anything to frame: a proposal still being drafted has
  // no ghosts yet.
  frameGhosts(padding = 80) {
    const around = this.ghosts && this.ghosts.around;
    if (!around || !around.length) return false;
    let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
    for (const b of around) {
      x0 = Math.min(x0, b.x); y0 = Math.min(y0, b.y);
      x1 = Math.max(x1, b.x + b.w); y1 = Math.max(y1, b.y + b.h);
    }
    const w = x1 - x0, h = y1 - y0;
    const fit = Math.min((this.usableW - padding * 2) / w, (this.usableH - padding * 2) / h);
    const scale = clamp(Math.min(fit, Math.max(this.scale, 1)), this._minScale(), MAX_SCALE);
    const a = this.toFlow(padding, this.topInset + padding);
    const b = this.toFlow(this.usableW - padding, this.viewH - this._coveredBottom() - padding);
    const inView = x0 >= a.x && y0 >= a.y && x1 <= b.x && y1 <= b.y;
    if (inView && scale <= this.scale) return true;
    this._goTo(scale,
      this.usableW / 2 - (x0 + w / 2) * scale,
      this.midY - (y0 + h / 2) * scale);
    return true;
  }

  // _freeBand slides a band of the given width down from y until nothing is in
  // it, and gives up rather than running off the project: below everything is
  // still a place a ghost can be read, and a loop that could not end is not.
  _freeBand(x, w, y, h, gap) {
    const step = h + gap / 2;
    for (let i = 0; i < 60; i++) {
      const top = y - h / 2 - 6;
      const bottom = y + h / 2 + 6;
      let hit = false;
      for (const n of this.nodes) {
        if (n.x > x + w || n.x + n.w < x || n.y > bottom || n.y + n.h < top) continue;
        hit = true;
        break;
      }
      if (!hit) return y;
      y += step;
    }
    return this.contentH + h;
  }

  // A ghost is the size the real thing will be, measured off one that exists
  // rather than written down here — card sizes come from the server's layout and
  // a constant would be wrong the day it changes.
  _sampleBox(kind) {
    for (const n of this.nodes) {
      if (n.kind === kind) return { w: n.w, h: n.h };
    }
    return kind === "recipe" ? { w: 58, h: 22 } : { w: 150, h: 34 };
  }

  // The distance between two columns, read off the edges of the zone the ghost
  // goes in.
  //
  // The smallest gap an edge spans, not the first one found: on a zoned flow the
  // first edge can be one that leaves its zone, and its two ends are a whole
  // zone apart — the ghost then lands across the box, with the box stretched to
  // follow it. An edge that skips layers spans several gaps, and a zone too
  // small for its box is laid out with its columns spread, so the zone's own
  // edges are asked first and the whole flow's only when it has none.
  _columnGap(zone) {
    this.gap = this.gap || new Map();
    const key = zone == null ? "*" : zone;
    if (this.gap.has(key)) return this.gap.get(key);
    let best = Infinity;
    for (const e of this.edges) {
      if (e.cross) continue;
      const from = this.byId.get(e.from), to = this.byId.get(e.to);
      if (!from || !to) continue;
      if (zone != null && (from.zone || "") !== zone) continue;
      const gap = to.x - (from.x + from.w);
      if (gap > 0 && gap < best) best = gap;
    }
    const gap = best < Infinity ? best : zone != null ? this._columnGap(null) : 48;
    this.gap.set(key, gap);
    return gap;
  }

  // The rectangle being drawn by a shift-drag: the accent, faint, with a
  // hairline edge — the same vocabulary as a selected card, because what it
  // encloses is about to be selected.
  _drawMarquee(ctx, scale) {
    const m = this.marquee;
    if (!m) return;
    const x = Math.min(m.x0, m.x1), y = Math.min(m.y0, m.y1);
    const w = Math.abs(m.x1 - m.x0), h = Math.abs(m.y1 - m.y0);
    ctx.save();
    ctx.fillStyle = withAlpha(this.colors["--accent"], 0.08);
    ctx.fillRect(x, y, w, h);
    ctx.strokeStyle = this.colors["--accent"];
    ctx.lineWidth = 1 / scale;
    ctx.setLineDash([4 / scale, 3 / scale]);
    ctx.strokeRect(x, y, w, h);
    ctx.restore();
  }

  // The zones a box drawn on the map touches, by the same rule as the cards.
  _zonesInMarquee() {
    const m = this.marquee;
    if (!m) return [];
    const x0 = Math.min(m.x0, m.x1), x1 = Math.max(m.x0, m.x1);
    const y0 = Math.min(m.y0, m.y1), y1 = Math.max(m.y0, m.y1);
    return this.zones.filter((z) => z.x <= x1 && z.x + z.w >= x0 && z.y <= y1 && z.y + z.h >= y0);
  }

  // inMarquee is every card the rectangle touches. Touching rather than
  // containing: a long card half inside the box was aimed at, and a box that
  // has to swallow a card whole is a box drawn twice. The proxies are left
  // out: a box drawn round a zone's cards, to move them or delete them, is
  // about what lives there, not about what it reads from elsewhere.
  _inMarquee() {
    const m = this.marquee;
    if (!m) return [];
    const x0 = Math.min(m.x0, m.x1), x1 = Math.max(m.x0, m.x1);
    const y0 = Math.min(m.y0, m.y1), y1 = Math.max(m.y0, m.y1);
    return this.nodes.filter((n) => n.x <= x1 && n.x + n.w >= x0 && n.y <= y1 && n.y + n.h >= y0);
  }

  _drawGhosts(ctx, scale, alpha) {
    const g = this.ghosts;
    if (!g) return;
    ctx.save();
    ctx.setLineDash([5 / scale, 4 / scale]);
    ctx.strokeStyle = this.colors["--accent"];
    ctx.lineWidth = Math.max(0.9, 1.4 / scale);

    ctx.globalAlpha = 0.75 * alpha;
    ctx.beginPath();
    for (const [a, b] of g.edges) tracePath(ctx, [a, b], scale);
    ctx.stroke();

    for (const box of g.boxes) {
      roundRect(ctx, box.x, box.y, box.w, box.h, box.chip ? 8 : 6);
      ctx.globalAlpha = 0.92 * alpha;
      ctx.fillStyle = this.colors["--bg-elevated"];
      ctx.fill();
      ctx.globalAlpha = alpha;
      ctx.stroke();
    }
    ctx.setLineDash([]);

    const size = Math.max(11, LABEL_MIN_PX / scale);
    ctx.font = labelFont(size);
    ctx.textBaseline = "middle";
    ctx.fillStyle = this.colors["--accent"];
    for (const box of g.boxes) {
      const text = truncateMiddle(ctx, box.label, box.w - 14);
      ctx.fillText(text, box.x + 7, box.y + box.h / 2);
    }
    ctx.restore();
  }

  // ---- events ----

  _bindEvents() {
    const c = this.canvas;
    let dragging = false;
    let moved = false;
    let lastX = 0, lastY = 0;

    c.addEventListener("pointerdown", (e) => {
      // A convenience, not the mechanism: it throws for a pointer the browser
      // does not consider active, and the gesture must not die with it.
      try { c.setPointerCapture(e.pointerId); } catch { /* without capture */ }
      // A hand on the flow takes it from the camera, mid-travel or not.
      this._stopCamera();
      dragging = true;
      moved = false;
      lastX = e.offsetX;
      lastY = e.offsetY;
      // Shift held down draws a box instead of moving the flow: shift is
      // already what adds to a selection on a click, and a drag is the same
      // gesture over many cards — or, on the zone map, over many zones.
      if (e.shiftKey && e.button === 0) {
        const p = this.toFlow(e.offsetX, e.offsetY);
        this.marquee = { x0: p.x, y0: p.y, x1: p.x, y1: p.y };
        return;
      }
      c.classList.add("panning");
    });

    c.addEventListener("pointermove", (e) => {
      if (dragging && this.marquee) {
        if (Math.abs(e.offsetX - lastX) + Math.abs(e.offsetY - lastY) > 2) moved = true;
        const p = this.toFlow(e.offsetX, e.offsetY);
        this.marquee.x1 = p.x;
        this.marquee.y1 = p.y;
        this.schedule();
        return;
      }
      if (dragging) {
        const dx = e.offsetX - lastX;
        const dy = e.offsetY - lastY;
        // A few pixels of slack so a click with a shaky hand still selects.
        if (Math.abs(dx) + Math.abs(dy) > 2) moved = true;
        this.offsetX += dx;
        this.offsetY += dy;
        lastX = e.offsetX;
        lastY = e.offsetY;
        this.schedule();
        return;
      }
      // On the map the pointer is over zones, not over objects: the cards it
      // would be hit-testing are not on screen.
      if (this.zoneMode) {
        const zone = this.zoneAt(e.offsetX, e.offsetY);
        if (zone !== this.hoverZone) {
          this.hoverZone = zone;
          c.classList.toggle("over-node", !!zone);
          this._emit("zonehover", zone);
          this.schedule();
        }
        if (this.hover) {
          this.hover = null;
          this._emit("hover", null);
        }
        return;
      }
      const hit = this.nodeAt(e.offsetX, e.offsetY);
      if (hit !== this.hover && !this.held) {
        this.hover = hit;
        this._emit("hover", hit);
        this.schedule();
      }
      // In the flow too a zone is what a click on its title or its empty part
      // selects, so the box it would select says so under the pointer — its
      // border, as on the map. The cursor changes on the title only: a hand
      // over the whole canvas would say nothing.
      const z = hit ? null : this.zoneAt(e.offsetX, e.offsetY);
      if (z !== this.hoverZone) {
        this.hoverZone = z;
        this.schedule();
      }
      const onTitle = !!z && this.toFlow(e.offsetX, e.offsetY).y < z.y;
      c.classList.toggle("over-node", !!hit || onTitle);
    });

    c.addEventListener("pointerup", (e) => {
      const pressed = dragging;
      dragging = false;
      c.classList.remove("panning");
      // A release that began elsewhere is the end of someone else's gesture —
      // a text selection dragged out of the editor lands here — and picking on
      // it deselected, and closed, what was being worked on.
      if (!pressed) {
        this.marquee = null;
        return;
      }
      // Only the main button picks. The right one belongs to the context
      // menu, and selecting on its way up opened the inspector under it.
      if (e.button !== 0) {
        this.marquee = null;
        return;
      }
      if (this.marquee) {
        const onMap = this.zoneMode;
        const boxed = moved ? (onMap ? this._zonesInMarquee() : this._inMarquee()) : null;
        this.marquee = null;
        this.schedule();
        // A shift-click that did not drag is a shift-click, and falls through
        // to the pick below.
        if (boxed) {
          this.transition(() => this._emit(onMap ? "zonemarquee" : "marquee", boxed));
          return;
        }
      } else if (moved) {
        return;
      }
      if (this.zoneMode) {
        // On the map a zone is what a click selects, as a card is in the
        // flow; opening it is the double click. Shift adds or removes, as it
        // does for cards. The page decides what a selection shows.
        const zone = this.zoneAt(e.offsetX, e.offsetY);
        this.transition(() => {
          if (zone && e.shiftKey) {
            this._emit("zonepick", zone);
            return;
          }
          if (!zone) this.select(null);
          this._emit("zoneselect", zone);
        });
        return;
      }
      const hit = this.nodeAt(e.offsetX, e.offsetY);
      // A shift-click is a second gesture over the same cards: it adds and
      // removes rather than selecting. Shift rather than ctrl because on macOS
      // ctrl-click *is* the right click, and the menu would open under it.
      if (hit && e.shiftKey) {
        this.transition(() => this._emit("pick", hit));
        return;
      }
      // A zone is picked out at every zoom, not only on the map: a click on
      // its title or on the empty part of its box selects it, as a card is
      // selected — and shift adds it to the others, as it does for cards.
      if (!hit) {
        const zone = this.zoneAt(e.offsetX, e.offsetY);
        if (zone) {
          this.transition(() => this._emit(e.shiftKey ? "zonepick" : "zoneselect", zone));
          return;
        }
      }
      this.transition(() => this.select(hit?.id || null, hit));
    });

    c.addEventListener("pointerleave", () => {
      if (this.hoverZone) {
        this.hoverZone = null;
        this.schedule();
      }
      if (this.hover && !this.held) {
        this.hover = null;
        this._emit("hover", null);
        this.schedule();
      }
    });

    c.addEventListener(
      "wheel",
      (e) => {
        e.preventDefault();
        // Trackpads report ctrlKey for pinch; both gestures mean zoom here.
        const factor = Math.exp(-e.deltaY * 0.0015);
        this.zoomAt(factor, e.offsetX, e.offsetY);
      },
      { passive: false }
    );

    // Right-clicking an object is how anyone expects to act on one. The hit
    // test is the same as a left click's, but nothing is selected: the menu is
    // a question, and opening the inspector behind it answered one nobody
    // asked. The card stays marked as hovered until the menu lets it go, and
    // the page selects it only if an entry needs it.
    c.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      const node = this.zoneMode ? null : this.nodeAt(e.offsetX, e.offsetY);
      // The zone under the pointer when there is no card: on the map, and on
      // the empty part of a box in the flow — where a zone is right-clicked to
      // be renamed.
      const zone = node ? null : this.zoneAt(e.offsetX, e.offsetY);
      if (node) {
        this.hover = node;
        this.held = true;
        this.schedule();
      }
      this._emit("menu", { node, zone, x: e.clientX, y: e.clientY });
    });

    c.addEventListener("dblclick", (e) => {
      const lane = this._laneAt(e.offsetX, e.offsetY);
      if (lane >= 0) { this.editLane(lane); return; }
      if (this.zoneMode) {
        const zone = this.zoneAt(e.offsetX, e.offsetY);
        if (zone) this.openZone(zone);
        else this.fit();
        return;
      }

      const hit = this.nodeAt(e.offsetX, e.offsetY);
      // A proxy's double click goes where its object lives: the first click
      // already selected it, and the one question left is where it is.
      if (hit) this.centerOn(hit.real || hit, Math.max(this.scale, 1));
      else this.fit();
    });
  }

  _observeResize() {
    if (typeof ResizeObserver === "function") {
      new ResizeObserver(() => this._resize()).observe(this.canvas);
    } else {
      window.addEventListener("resize", () => this._resize());
    }
    this._resize();
  }
}

// ---- helpers ----

// paintGround lays the dot grid (GROUND) over the background, under a
// camera: the flow's, or the column lineage's, which keeps the same ground
// so that a card is seen opening into a table rather than leaving for a page.
// It is one
// pattern fill, not a dot per grid point: at the densest a 4K screen holds
// tens of thousands of them, and this is under every frame of a pan.
//
// The tile is two steps square and holds four dots — the one that stays as
// the grid doubles, and the three that fade — so that no dot is drawn twice
// over itself and comes out brighter than its neighbours.
export function paintGround(ctx, view, colour, tiles) {
  const { scale, dpr } = view;
  let step = GROUND.STEP;
  while (step * scale < GROUND.MIN_PX) step *= 2;
  while (step * scale >= GROUND.MIN_PX * 2) step /= 2;
  const px = step * scale;
  // Quantised, so that a zoom does not draw a new tile for every frame of it
  // where the only change is a fade no one could see.
  const fade = Math.round(clamp((px - GROUND.MIN_PX) / (GROUND.MIN_PX / 2), 0, 1) * 16) / 16;
  const period = px * 2 * dpr;
  const size = Math.max(4, Math.round(period));
  const key = `${size}|${fade}|${colour}`;
  let pattern = tiles.get(key);
  if (!pattern) {
    const tile = document.createElement("canvas");
    tile.width = tile.height = size;
    const t = tile.getContext("2d");
    t.fillStyle = colour;
    const dot = (x, y, alpha) => {
      t.globalAlpha = GROUND.ALPHA * alpha;
      t.beginPath();
      t.arc(x, y, GROUND.RADIUS * dpr, 0, 2 * Math.PI);
      t.fill();
    };
    const a = size / 4, b = (size * 3) / 4;
    dot(a, a, 1);
    if (fade > 0) {
      dot(b, a, fade);
      dot(a, b, fade);
      dot(b, b, fade);
    }
    pattern = ctx.createPattern(tile, "repeat");
    // A wipe between themes paints both palettes on every frame: room for
    // both, and for the tiles a zoom is passing through.
    if (tiles.size > 6) tiles.clear();
    tiles.set(key, pattern);
  }
  // The tile is a whole number of pixels and the period is not: the
  // pattern is scaled by the difference, which keeps the grid on the flow
  // instead of drifting off it by a fraction of a pixel per period.
  const f = period / size;
  pattern.setTransform(new DOMMatrix([f, 0, 0, f,
    view.offsetX * dpr - period / 4, view.offsetY * dpr - period / 4]));
  ctx.save();
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.fillStyle = pattern;
  ctx.fillRect(0, 0, view.canvas.width, view.canvas.height);
  ctx.restore();
}

// Reading the palette from CSS keeps one source of truth: changing a token in
// app.css restyles the graph too, with no duplicated hex values to forget.
export function readColors() {
  const s = getComputedStyle(document.documentElement);
  const names = [
    "--bg", "--bg-panel", "--bg-elevated", "--bg-hover", "--border", "--border-strong",
    "--text", "--text-dim", "--text-faint", "--accent", "--edge", "--edge-dim",
    "--ok", "--warn", "--danger", "--card-edge",
    "--node-dataset", "--node-recipe", "--node-folder", "--node-model",
    "--node-streaming", "--node-unknown",
  ];
  const out = {};
  for (const n of names) out[n] = s.getPropertyValue(n).trim();
  // Strengths rather than colours, so they are kept apart from the names
  // above: a missing token must fall back to a number, not to "".
  out.chipWash = parseFloat(s.getPropertyValue("--chip-wash")) || 0.12;
  out.chipEdge = parseFloat(s.getPropertyValue("--chip-edge")) || 0.34;
  out.zoneWash = parseFloat(s.getPropertyValue("--zone-wash")) || 0.025;
  // A zone is lifted off the ground by the deeper of the two shadow tokens —
  // a box seen whole from far back needs more than a panel's to read as
  // raised — and in the dark theme that includes the lit top lip.
  out.lift = parseShadow(s.getPropertyValue("--shadow-lg"));
  return out;
}

// parseShadow reads a box-shadow value into its layers, in CSS pixels. Only
// the forms the tokens use: offsets, an optional blur, a colour, maybe inset.
function parseShadow(value) {
  const layers = [];
  for (const part of (value || "").split(/,(?![^(]*\))/)) {
    const colour = /rgba?\([^)]*\)|#[0-9a-f]{3,8}\b/i.exec(part);
    if (!colour) continue;
    const nums = part.replace(colour[0], "").replace(/\binset\b/, "")
      .trim().split(/\s+/).map(parseFloat).filter(Number.isFinite);
    if (nums.length < 2) continue;
    layers.push({ inset: /\binset\b/.test(part), x: nums[0], y: nums[1], blur: nums[2] || 0, colour: colour[0] });
  }
  return layers;
}

// heatColour is the ramp a duration is drawn in: the theme's own three, green
// through amber to red, so the scale belongs to the palette rather than being a
// fourth vocabulary invented for one view.
function heatColour(colors, t) {
  const level = Math.max(0, Math.min(1, t));
  return level < 0.5
    ? mixHex(colors["--ok"], colors["--warn"], level * 2)
    : mixHex(colors["--warn"], colors["--danger"], (level - 0.5) * 2);
}

// mixHex blends two #rrggbb colours. The tokens are hex, which is the only
// reason this is three lines rather than a colour library.
function mixHex(a, b, t) {
  // Its own result is an rgb() string, so a mix of a mix has to read one.
  const parse = (colour) => {
    if (colour.trim().startsWith("rgb")) return colour.match(/[\d.]+/g).slice(0, 3).map(Number);
    const v = parseInt(colour.trim().replace("#", ""), 16);
    return [(v >> 16) & 255, (v >> 8) & 255, v & 255];
  };
  try {
    const [r1, g1, b1] = parse(a);
    const [r2, g2, b2] = parse(b);
    const m = (x, y) => Math.round(x + (y - x) * t);
    return `rgb(${m(r1, r2)}, ${m(g1, g2)}, ${m(b1, b2)})`;
  } catch {
    return a;
  }
}


// The names on the cards, in the mono; layout.labelFont is the same size.
export function nameFont(size = 12) {
  return `500 ${size}px ${monoStack()}`;
}

function labelFont(size = 12) {
  return `500 ${size}px ${fontStack()}`;
}

// A zone with no name is DSS's default zone: everything its authors never filed
// anywhere. It is a real place in the flow and gets called by its name.
// addressOf is where to send a request about a node.
//
// DSS spells an object another project owns as PROJECTKEY.name, and a flow
// carries a handful of those alongside its own. Everything that reads or writes
// one has to send the request to the project that holds it, under the name that
// project knows it by — which is the ref without the prefix.
// The string the server measures on its side, and the only link between its
// table of widths and the font this window really has. Both must be identical
// to the character; on the server's side it is layout.CalibrationString.
const CALIBRATION =
  "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-. /";

// measureEm answers the width of that string in the cards' font.
//
// It is what lets the server give a card the width of its name: it knows how
// many characters, not how many pixels, because the font lives here. One
// number instead of a whole table — the server scales its own. And measured
// once the fonts have arrived, otherwise the calibration is the fallback
// font's and every card is sized for another.
// canvasFonts resolves once the faces the canvas draws with are loaded.
// document.fonts.ready is not enough: it waits for loads already under way, and a
// web font starts loading only when some text asks for it — the canvas's own
// requests come too late for the measurement that sizes the cards.
export function canvasFonts() {
  if (!document.fonts?.load) return Promise.resolve();
  return Promise.all([
    document.fonts.load(labelFont()),
    document.fonts.load(nameFont()),
  ]).catch(() => {});
}

export function measureEm(canvas) {
  const c = (canvas || document.getElementById("canvas"))?.getContext("2d");
  if (!c) return 0;
  c.save();
  c.font = labelFont();
  const w = c.measureText(CALIBRATION).width;
  c.restore();
  return Math.round(w * 100) / 100;
}

export function addressOf(node, fallback) {
  const project = node.foreign || fallback || "";
  const prefix = project + ".";
  const name = project && node.id.startsWith(prefix) ? node.id.slice(prefix.length) : node.id;
  return { project, name };
}


// A proxy's edges share their ends with the dependency they redraw, and one
// object's proxies in two zones share them with each other: the proxy is the
// part that tells them apart.
function proxyEdgeKey(e) {
  return e.proxy + "\u0000" + e.from + "\u0000" + e.to;
}

function zoneName(z) {
  return z.name || z.id || tr("Default zone", "Zone par défaut");
}

function plural(n, word) {
  return n > 1 ? `${word}s` : word;
}

// What a zone holds, for when its objects are too small to be drawn. Zeroes are
// left out rather than written as "0 recipes", which is a fact about nothing.
function zoneHolds(z) {
  return zoneHoldParts(z).join(" · ");
}

// The holdings set on as few lines as fit `room`, broken only between counts.
function holdLines(ctx, parts, room) {
  const lines = [];
  for (const p of parts) {
    const joined = lines.length ? `${lines[lines.length - 1]} · ${p}` : null;
    if (joined && ctx.measureText(joined).width <= room) lines[lines.length - 1] = joined;
    else lines.push(p);
  }
  return lines;
}

// short is for a card too narrow for the words: the counts are what the map is
// read for, and an abbreviation keeps all of them where an ellipsis drops one.
function zoneHoldParts(z, short = false) {
  if (z.empty) return [tr("empty zone", "zone vide")];
  const parts = [];
  if (z.datasets) parts.push(`${z.datasets} ${short ? "ds" : plural(z.datasets, "dataset")}`);
  if (z.recipes) parts.push(`${z.recipes} ${short ? "scr" : plural(z.recipes, "script")}`);
  if (z.others) parts.push(`${z.others} ${short ? "obj" : plural(z.others, "objet")}`);
  return parts;
}


function lerp(a, b, t) {
  return a + (b - a) * t;
}

// traceZoneLink draws a zone link as S-curves, and returns a point behind its
// tip along the direction it arrives in, for the arrowhead to be aimed by.
//
// Every bend is an S: it leaves along an axis and arrives along the same axis,
// with both control points at the middle of the run. A link between two
// columns runs horizontally; one between two zones stacked in a column leaves
// by the bottom of one box and enters by the top of the other, so it runs
// vertically. A fixed minimum reach used to keep a short run curved, and
// overshot both ends of it into a loop — the arcs a stacked pair drew around
// their own boxes.
function traceZoneLink(ctx, pts) {
  const curves = zoneLinkCurves(pts);
  ctx.moveTo(pts[0].x, pts[0].y);
  for (const [, c1, c2, b] of curves) ctx.bezierCurveTo(c1.x, c1.y, c2.x, c2.y, b.x, b.y);
  return curves[curves.length - 1][2];
}

// zoneLinkCurves is traceZoneLink's shape as data, one cubic [a, c1, c2, b]
// per run, so that beamsAlong can walk the same curve.
function zoneLinkCurves(pts) {
  // Two boxes of one column share their x, and are anchored on the sides that
  // face each other: top and bottom.
  const vertical = Math.abs(pts[pts.length - 1].x - pts[0].x) < 1;
  const curves = [];
  for (let i = 1; i < pts.length; i++) {
    const a = pts[i - 1];
    const b = pts[i];
    if (vertical) {
      const my = (a.y + b.y) / 2;
      curves.push([a, { x: a.x, y: my }, { x: b.x, y: my }, b]);
    } else {
      const mx = (a.x + b.x) / 2;
      curves.push([a, { x: mx, y: a.y }, { x: mx, y: b.y }, b]);
    }
  }
  return curves;
}

// traceRouteRange adds to path the stretch of a flat route (see flatRoute)
// from distance a to distance b along it: what a lineage's wave has drawn of
// a route so far.
function traceRouteRange(path, route, a, b) {
  const { xs, ys, at } = route;
  const last = at.length - 1;
  if (b <= a || last < 1) return;
  let lo = 0, hi = last;
  while (lo < hi) {
    const m = (lo + hi + 1) >> 1;
    if (at[m] <= a) lo = m;
    else hi = m - 1;
  }
  const point = (i, d) => {
    const j = Math.min(i + 1, last);
    const t = at[j] > at[i] ? clamp((d - at[i]) / (at[j] - at[i]), 0, 1) : 0;
    return [xs[i] + (xs[j] - xs[i]) * t, ys[i] + (ys[j] - ys[i]) * t];
  };
  const [x0, y0] = point(lo, a);
  path.moveTo(x0, y0);
  let i = lo + 1;
  for (; i <= last && at[i] < b; i++) path.lineTo(xs[i], ys[i]);
  const [x1, y1] = point(i - 1, b);
  path.lineTo(x1, y1);
}

// edgeCurves is tracePath's shape as data, for beamsAlong: straight runs where
// tracePath draws them straight.
function edgeCurves(pts, straight) {
  const curves = [];
  for (let i = 1; i < pts.length; i++) {
    const a = pts[i - 1];
    const b = pts[i];
    if (straight) curves.push([a, a, b, b]);
    else {
      const mx = (a.x + b.x) / 2;
      curves.push([a, { x: mx, y: a.y }, { x: mx, y: b.y }, b]);
    }
  }
  return curves;
}

// A route a light runs along, flattened once into a polyline with the
// distance travelled at each of its points, and boxed in runs of
// ROUTE_RUN points so that what lies off screen is skipped a run at a time.
//
// Kept per points array and per shape: the arrays are the flow's own and are
// replaced, never changed in place (a layout settling writes new ones each
// frame), so a lineage lit for minutes flattens its routes once. Fine enough
// for the closest zoom, so that the distances, and with them where the
// streaks fall, are the same at every zoom: a streak never jumps as the view
// zooms past a threshold.
const ROUTE_STEP = BEAM_CHORD / MAX_SCALE;
const ROUTE_RUN = 32;
const flatRoutes = new WeakMap();

function flatRoute(pts, shape) {
  let byShape = flatRoutes.get(pts);
  if (!byShape) flatRoutes.set(pts, (byShape = {}));
  if (byShape[shape]) return byShape[shape];
  const curves = shape === "zone" ? zoneLinkCurves(pts)
    : edgeCurves(pts, shape === "line");
  const xs = [pts[0].x], ys = [pts[0].y], at = [0];
  for (const [a, c1, c2, b] of curves) {
    const reach = Math.hypot(c1.x - a.x, c1.y - a.y) + Math.hypot(c2.x - c1.x, c2.y - c1.y) + Math.hypot(b.x - c2.x, b.y - c2.y);
    const n = a === c1 && b === c2 ? 1 : Math.max(1, Math.ceil(reach / ROUTE_STEP));
    for (let k = 1; k <= n; k++) {
      const t = k / n;
      const u = 1 - t;
      const x = u * u * u * a.x + 3 * u * u * t * c1.x + 3 * u * t * t * c2.x + t * t * t * b.x;
      const y = u * u * u * a.y + 3 * u * u * t * c1.y + 3 * u * t * t * c2.y + t * t * t * b.y;
      at.push(at[at.length - 1] + Math.hypot(x - xs[xs.length - 1], y - ys[ys.length - 1]));
      xs.push(x);
      ys.push(y);
    }
  }
  const runs = [];
  for (let i = 0; i < xs.length - 1; i += ROUTE_RUN) {
    const j = Math.min(i + ROUTE_RUN, xs.length - 1);
    let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
    for (let k = i; k <= j; k++) {
      if (xs[k] < x0) x0 = xs[k];
      if (xs[k] > x1) x1 = xs[k];
      if (ys[k] < y0) y0 = ys[k];
      if (ys[k] > y1) y1 = ys[k];
    }
    runs.push({ i, j, x0, y0, x1, y1 });
  }
  return (byShape[shape] = { xs, ys, at, runs });
}

// beamsAlong lays the streaks of BEAM along a flat route, as straight pieces
// pushed onto `out` five numbers each: where a piece starts, where it ends,
// and how far its start is from its streak's tail — which is what places the
// streak's gradient on it (see _drawBeams). Streaks advance with the offset
// as a dash pattern does with lineDashOffset, and their head is their
// downstream end.
//
// Neither setLineDash nor a stroke of traced subpaths. Gecko's canvas strokes
// a dashed curve at a cost per dash: a zone's lineage marching across thirty
// zone links held Zen at ten frames a second. And Chrome's turns a stroke
// wider than a pixel into triangles on the CPU, path by path, vertex by
// vertex: the same lineage traced as subpaths, a few thousand a frame, held
// it at forty frames a second with the page's own thread idle. A rectangle
// is the one shape both draw for almost nothing, so a streak is a few of
// them: as many straight pieces as its bend needs to stay within a third of
// a pixel of the curve, which on most routes is one or two.
//
// Only the streaks that reach `view` are laid: the canvas would pay for the
// others before clipping them away, and zoomed in on a large lineage that is
// most of them.
function beamsAlong(out, route, scale, offset, view) {
  const length = BEAM.LENGTH / scale;
  const period = length + BEAM.GAP / scale;
  const { xs, ys, at, runs } = route;
  const total = at[at.length - 1];
  const stride = Math.max(1, Math.floor(BEAM_CHORD / scale / ROUTE_STEP));
  const tolerance = BEAM_FLAT / scale;
  // Where the pattern stands at the route's start: a streak begins wherever
  // start + distance is a whole number of periods.
  const start = ((offset % period) + period) % period;
  // k is the point a distance is measured from: found by halving at the
  // start of each streak, then walked forward along it.
  let k = 0;
  const seek = (d) => {
    let lo = 0, hi = at.length - 2;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (at[mid] <= d) lo = mid;
      else hi = mid - 1;
    }
    k = lo;
  };
  const xAt = (d) => {
    while (k < at.length - 2 && at[k + 1] < d) k++;
    const span = at[k + 1] - at[k];
    return span > 0 ? (d - at[k]) / span : 0;
  };
  // One streak, from distance d0 to d1 along the route, its tail at `tail`.
  // Pieces are grown point by point and cut where the next point would take
  // the one before it more than the tolerance off the straight line.
  const streak = (tail, d0, d1) => {
    seek(d0);
    let f = xAt(d0);
    let ax = xs[k] + (xs[k + 1] - xs[k]) * f, ay = ys[k] + (ys[k + 1] - ys[k]) * f, au = d0 - tail;
    let px = ax, py = ay, pu = au, held = false;
    const cut = () => {
      out.push(ax, ay, px, py, au);
      ax = px; ay = py; au = pu;
    };
    const reach = (qx, qy, qu) => {
      if (held) {
        // How far the point held back lies off the line from the piece's
        // start to the new one.
        const dx = qx - ax, dy = qy - ay;
        const len = Math.hypot(dx, dy);
        if (len > 0 && Math.abs((px - ax) * dy - (py - ay) * dx) / len > tolerance) cut();
      }
      px = qx; py = qy; pu = qu; held = true;
    };
    let last = k;
    for (let i = k + 1; i < at.length && at[i] < d1; i++) {
      if (i - last < stride) continue;
      reach(xs[i], ys[i], at[i] - tail);
      last = i;
    }
    f = xAt(d1);
    reach(xs[k] + (xs[k + 1] - xs[k]) * f, ys[k] + (ys[k + 1] - ys[k]) * f, d1 - tail);
    cut();
  };
  let done = -Infinity;
  for (let r = 0; r < runs.length; r++) {
    const b = runs[r];
    if (b.x0 > view.x1 || b.x1 < view.x0 || b.y0 > view.y1 || b.y1 < view.y0) continue;
    // The visible stretch, as distances along the route, joined with the
    // visible runs after it so that a streak across two is laid once.
    let r1 = r;
    while (r1 + 1 < runs.length) {
      const c = runs[r1 + 1];
      if (c.x0 > view.x1 || c.x1 < view.x0 || c.y0 > view.y1 || c.y1 < view.y0) break;
      r1++;
    }
    const a = at[b.i], z = at[runs[r1].j];
    r = r1;
    for (let d = Math.ceil((a - length + start) / period) * period - start; d < z; d += period) {
      if (d <= done) continue;
      done = d;
      const d0 = Math.max(0, d), d1 = Math.min(total, d + length);
      if (d1 > d0) streak(d, d0, d1);
    }
  }
}

export function subFont() {
  return `400 12px ${fontStack()}`;
}

// A recipe's operation is a word ("SQL", "Join"), not an identifier, so it is
// set in the interface's face; layout.recipeFont is the same size.
function recipeFont() {
  return `500 ${RECIPE.FONT}px ${fontStack()}`;
}

// What a recipe chip says: the operation, as the server spelled it for the
// chip it sized (layout.RecipeLabel) — "SQL", "Prepare" — or, from a server
// that did not send one, the type with its suffix and underscores taken off.
//
// When the instance does not say what type a recipe is, the chip falls back to
// its name. That is worse than the type and better than the alternative: a
// column of chips all reading "recipe" says less than nothing, and the whole
// reason the chip replaced the name was that the type carried more.
function recipeLabel(node) {
  if (node.operation) return node.operation;
  if (!node.subType) return node.name || node.id || "recipe";
  return node.subType.replace(/_query$/, "").replace(/_/g, " ");
}

// withAlpha turns a node's colour into a wash. The palette gives them as
// #rrggbb, but a theme token can land here too, so both that and the rgb() form
// have to work; anything else is passed through and the canvas decides.
export function withAlpha(color, alpha) {
  const c = (color || "").trim();
  const hex = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(c);
  if (hex) {
    let h = hex[1];
    if (h.length === 3) h = h[0] + h[0] + h[1] + h[1] + h[2] + h[2];
    const n = parseInt(h, 16);
    return `rgba(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}, ${alpha})`;
  }
  const rgb = /^rgba?\(([^)]+)\)$/i.exec(c);
  if (rgb) {
    const [r, g, b] = rgb[1].split(",").map((v) => parseFloat(v));
    return `rgba(${r}, ${g}, ${b}, ${alpha})`;
  }
  return c;
}
export function monoStack() {
  return fontToken("--mono", "monospace");
}

// The two stacks are fixed in app.css, so they are read once. Read per call,
// they cost a style lookup for every font a card sets, on every frame: in
// Gecko that was 12 to 16 % of a whole repaint. An empty read — the stylesheet
// not there yet — is not kept.
const fontTokens = new Map();
function fontToken(name, fallback) {
  let v = fontTokens.get(name);
  if (!v) {
    v = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
    if (v) fontTokens.set(name, v);
  }
  return v || fallback;
}

// kindIcon draws what kind of object a card is, in the tinted square before
// its name: a table, a folder, a model, an evaluation, a stream — and for a
// proxy, the arrow into a zone that says it comes from another. Strokes of one
// screen pixel and a bit, so the glyph keeps its weight at every zoom.
export function kindIcon(ctx, kind, cx, cy, colour, scale) {
  ctx.save();
  ctx.strokeStyle = colour;
  ctx.fillStyle = colour;
  // Never under a pixel on screen, and a pixel exactly once the card is small
  // enough for that to be the floor: a line a pixel wide is one Chrome draws
  // for almost nothing, where a hair more is turned into triangles on the
  // CPU — for every card on screen, every frame of a pan.
  ctx.lineWidth = Math.max(1.2, 1 / scale);
  ctx.lineJoin = "round";
  ctx.lineCap = "round";
  ctx.beginPath();
  switch (kind) {
    case "dataset":
      roundRectPath(ctx, cx - 6, cy - 5, 12, 10, 2);
      ctx.moveTo(cx - 6, cy - 1.5);
      ctx.lineTo(cx + 6, cy - 1.5);
      ctx.moveTo(cx - 2, cy - 1.5);
      ctx.lineTo(cx - 2, cy + 5);
      break;
    case "managed_folder":
      ctx.moveTo(cx - 6, cy + 5);
      ctx.lineTo(cx - 6, cy - 5);
      ctx.lineTo(cx - 1.5, cy - 5);
      ctx.lineTo(cx, cy - 3);
      ctx.lineTo(cx + 6, cy - 3);
      ctx.lineTo(cx + 6, cy + 5);
      ctx.closePath();
      break;
    case "saved_model":
      ctx.moveTo(cx, cy - 6);
      ctx.lineTo(cx + 6, cy);
      ctx.lineTo(cx, cy + 6);
      ctx.lineTo(cx - 6, cy);
      ctx.closePath();
      break;
    case "model_evaluation_store":
      ctx.moveTo(cx - 5, cy + 5);
      ctx.lineTo(cx - 5, cy + 1);
      ctx.moveTo(cx, cy + 5);
      ctx.lineTo(cx, cy - 5);
      ctx.moveTo(cx + 5, cy + 5);
      ctx.lineTo(cx + 5, cy - 2);
      break;
    case "streaming_endpoint":
      ctx.moveTo(cx - 6, cy);
      ctx.bezierCurveTo(cx - 3, cy - 6, cx, cy + 6, cx + 3, cy);
      ctx.lineTo(cx + 6, cy);
      break;
    case "proxy":
      ctx.moveTo(cx - 5, cy);
      ctx.lineTo(cx + 2, cy);
      ctx.moveTo(cx - 1, cy - 3);
      ctx.lineTo(cx + 2, cy);
      ctx.lineTo(cx - 1, cy + 3);
      ctx.moveTo(cx + 5, cy - 5);
      ctx.lineTo(cx + 5, cy + 5);
      break;
    default:
      ctx.arc(cx, cy, 5, 0, Math.PI * 2);
  }
  ctx.stroke();
  ctx.restore();
}

export function fontStack() {
  return fontToken("--font", "system-ui, sans-serif");
}

export function truncate(ctx, text, maxWidth) {
  if (!text) return "";
  if (ctx.measureText(text).width <= maxWidth) return text;
  // Binary search rather than trimming a character at a time: on a flow with
  // thousands of long names the difference is visible at load.
  let lo = 0, hi = text.length;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (ctx.measureText(text.slice(0, mid) + "…").width <= maxWidth) lo = mid;
    else hi = mid - 1;
  }
  return text.slice(0, lo) + "…";
}

// widest returns the first of several wordings that fits the room available,
// falling back to the last one truncated. Truncation cuts the end, and the end
// is where the interesting half of a sentence usually is: "23 min · 12 min
// d'attente" cut to fit becomes "23 min · 12 min…", which has spent the room it
// had on saying the number twice.
function widest(ctx, options, room) {
  for (const text of options) {
    if (ctx.measureText(text).width <= room) return text;
  }
  return truncate(ctx, options[options.length - 1], room);
}

// zoneTitleCeiling is the largest font size, in flow units, at which a zone's
// name still fits its box on one line.
//
// A zone card writes its title at a constant *screen* size, so its size in flow
// units grows as the view pulls back while the box does not move. Past some
// zoom the name cannot fit whatever is done — on a real instance that came
// at once, where a zone holds three objects and is called
// INT_OPERATIONS_ENREGISTREES.
function zoneTitleCeiling(ctx, z) {
  const name = zoneName(z);
  if (!name) return Infinity;
  ctx.save();
  ctx.font = `${ZONE_CARD.WEIGHT} 100px ${fontStack()}`;
  const em = ctx.measureText(name).width / 100;
  ctx.restore();
  if (!em) return Infinity;
  // What the title line leaves the name: the two margins and the dot, all in
  // proportion to the size, which is why one division solves it.
  return (z.w * 0.8) / em;
}

// Truncation that keeps both ends of a name.
//
// Cutting the tail is the right thing for a title and the wrong thing for the
// names a real project uses. Objects there are called things like
// int_r_core_spider_t_cartes_nationales_identite, and a column of them cut to
// the width of a card is a column of int_r_core… — every one identical, and the
// part that says which is which thrown away. Keeping a head and a tail keeps
// both the family and the member.
export function truncateMiddle(ctx, text, maxWidth) {
  if (!text) return "";
  if (ctx.measureText(text).width <= maxWidth) return text;
  // Grow the two ends together, tail first: the end of one of these names
  // carries more than the beginning, which is shared with everything around it.
  let head = 0;
  let tail = 0;
  for (;;) {
    const grow = tail <= head ? [head, tail + 1] : [head + 1, tail];
    if (grow[0] + grow[1] >= text.length) break;
    const candidate = text.slice(0, grow[0]) + "…" + text.slice(text.length - grow[1]);
    if (ctx.measureText(candidate).width > maxWidth) break;
    [head, tail] = grow;
  }
  if (head + tail === 0) return truncate(ctx, text, maxWidth);
  return text.slice(0, head) + "…" + text.slice(text.length - tail);
}

// stretch gives a path m points by repeating some of its own, so that two paths
// of different lengths can be walked point for point. Repeated rather than
// resampled: a repeated point is a curve of length zero, so the path draws
// exactly as before — resampling would redraw every link on the first frame
// with other bends than the ones it had.
function stretch(pts, m) {
  if (pts.length === m) return pts;
  const out = [];
  for (let i = 0; i < m; i++) out.push(pts[Math.round((i * (pts.length - 1)) / (m - 1))]);
  return out;
}

// Slow at both ends: a view that leaves at full speed looks thrown, and one
// that arrives at full speed looks as if it hit something.
// cubicBezier is CSS's cubic-bezier() as a function of time: the curve's x
// solved for t by Newton's method, falling back on bisection where its slope
// is too flat to follow.
function cubicBezier(x1, y1, x2, y2) {
  const at = (p1, p2, t) => ((1 - 3 * p2 + 3 * p1) * t + (3 * p2 - 6 * p1)) * t * t + 3 * p1 * t;
  const slope = (p1, p2, t) => 3 * (1 - 3 * p2 + 3 * p1) * t * t + 2 * (3 * p2 - 6 * p1) * t + 3 * p1;
  return (x) => {
    if (x <= 0) return 0;
    if (x >= 1) return 1;
    let t = x;
    for (let i = 0; i < 6; i++) {
      const d = slope(x1, x2, t);
      if (Math.abs(d) < 1e-6) break;
      const err = at(x1, x2, t) - x;
      if (Math.abs(err) < 1e-6) return at(y1, y2, t);
      t -= err / d;
    }
    let lo = 0, hi = 1;
    t = clamp(t, 0, 1);
    if (Math.abs(at(x1, x2, t) - x) > 1e-5) {
      for (let i = 0; i < 30; i++) {
        t = (lo + hi) / 2;
        if (at(x1, x2, t) < x) lo = t;
        else hi = t;
      }
    }
    return at(y1, y2, t);
  };
}

export function easeInOut(t) {
  return t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2;
}

export function clamp(v, lo, hi) {
  return v < lo ? lo : v > hi ? hi : v;
}

export function roundRect(ctx, x, y, w, h, r) {
  ctx.beginPath();
  roundRectPath(ctx, x, y, w, h, r);
}

// roundRectPath adds the shape to the current path, for a fill made of two.
// The canvas's own roundRect rather than four arcTo: the same outline, in one
// call where Gecko spent up to a fifth of a repaint on the four.
function roundRectPath(ctx, x, y, w, h, r) {
  ctx.roundRect(x, y, w, h, Math.min(r, w / 2, h / 2));
}

// alphaOf reads the opacity of a colour written rgba(…) or #rrggbbaa; any
// other form is opaque.
function alphaOf(colour) {
  const c = (colour || "").trim();
  const rgba = /^rgba\(([^)]+)\)$/i.exec(c);
  if (rgba) {
    const parts = rgba[1].split(",");
    return parts.length > 3 ? parseFloat(parts[3]) : 1;
  }
  const hex = /^#[0-9a-f]{6}([0-9a-f]{2})$/i.exec(c);
  return hex ? parseInt(hex[1], 16) / 255 : 1;
}

// normalCdf is the share of a unit Gaussian below x (Abramowitz and Stegun
// 7.1.26, good to a few parts in a hundred thousand).
function normalCdf(x) {
  const z = Math.abs(x) / Math.SQRT2;
  const t = 1 / (1 + 0.3275911 * z);
  const erf = 1 - ((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * Math.exp(-z * z);
  return x >= 0 ? (1 + erf) / 2 : (1 - erf) / 2;
}

// lipPath adds to p the line a lip of thickness d is stroked along: the top
// edge of a box with rounded corners, d/2 inside it, round the two corners.
// paintLaneHeader writes a lane's header, in screen pixels, at its baseline y:
// the colour's marker, the name in spaced capitals, the count a shade fainter.
// The context must carry LANE's font and tracking. `held` is how far the header
// is held under the top bar, where it stands on a pill over what passes under
// it. Returns where the name starts. The flow and the column lineage both
// write their lanes with it, so that a lane reads the same in the two.
export function paintLaneHeader(ctx, colors, { x, y, w, label, count, held = 0, editing = false, color }) {
  const px = LANE.FONT;
  const mid = y - px * 0.36;
  const dot = 6;
  const tx = x + dot + 8;
  const room = w - (tx - x);
  const upper = label.toLocaleUpperCase("fr");
  const counted0 = String(count);
  const countW = ctx.measureText(counted0).width;
  // The name is what the header is for, and the count gives way to it: when
  // both only fit by cutting the name, the count is dropped.
  let name = truncate(ctx, upper, room - countW - LANE.COUNT_GAP);
  let counted = true;
  if (name !== upper) {
    name = truncate(ctx, upper, room);
    counted = false;
  }
  const nameW = ctx.measureText(name).width;
  // Held under the top bar, the header floats over what is under it: it
  // stands on a pill, as the islands of the top bar do, which comes in over
  // the first pixels of the hold rather than all at once.
  if (held > 0 && !editing) {
    const end = tx + nameW + (counted ? LANE.COUNT_GAP + countW : 0) + 10;
    const h = px + 16;
    ctx.globalAlpha = held;
    roundRect(ctx, x - 10, mid - h / 2, end - x + 10, h, 7);
    ctx.fillStyle = colors["--bg-elevated"];
    ctx.fill();
    ctx.lineWidth = 1;
    ctx.strokeStyle = colors["--border"];
    ctx.stroke();
    ctx.globalAlpha = 1;
  }
  ctx.fillStyle = color || colors["--text-faint"];
  roundRect(ctx, x, mid - dot / 2, dot, dot, 1.5);
  ctx.fill();
  if (editing) return tx;
  ctx.fillStyle = colors["--text-dim"];
  ctx.fillText(name, tx, y);
  if (counted) {
    ctx.fillStyle = colors["--text-faint"];
    ctx.fillText(counted0, tx + nameW + LANE.COUNT_GAP, y);
  }
  return tx;
}

// laneHeaderFont sets the context up for paintLaneHeader: the mono, small and
// spaced. The caller puts letterSpacing back to "0px".
export function laneHeaderFont(ctx) {
  ctx.textBaseline = "alphabetic";
  ctx.font = `500 ${LANE.FONT}px ${monoStack()}`;
  ctx.letterSpacing = `${LANE.FONT * LANE.TRACK}px`;
}

export { LANE };

// castLift lays the zones' lift — the deeper shadow token, read into
// colors.lift — under boxes given in screen pixels, {x, y, w, h, r, alpha}, so
// that a box elsewhere stands off the ground exactly as a zone's does. Each
// shadow is nine slices of one small picture of it, cut once per corner and
// blur: blurring every box on the canvas costs Chrome a GPU pass per box on
// every frame, where the shadow of a rounded box depends on nothing but its
// corner and its blur. The middle is left out, the box being drawn over it.
// The context's transform is left alone; `dpr` maps the pixels.
export function castLift(ctx, colors, dpr, boxes) {
  const lift = colors.lift || [];
  if (!boxes.length) return;
  ctx.save();
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.imageSmoothingEnabled = true;
  const W = ctx.canvas.width, H = ctx.canvas.height;
  for (const l of lift) {
    if (l.inset) continue;
    const blur = l.blur * dpr;
    const pad = Math.ceil(blur * 1.5 + Math.max(Math.abs(l.x), Math.abs(l.y)) * dpr);
    for (const b of boxes) {
      if (!(b.alpha > 0)) continue;
      const rpx = Math.max(1, Math.round(b.r * dpr));
      const corner = pad + rpx + 1;
      const size = corner * 2 + 2;
      const X = Math.round(b.x * dpr) - pad, Y = Math.round(b.y * dpr) - pad;
      const w = Math.round(b.w * dpr) + pad * 2, h = Math.round(b.h * dpr) + pad * 2;
      if (X > W || Y > H || X + w < 0 || Y + h < 0) continue;
      // Shorter than its own two corners: left to the canvas, which at that
      // size blurs it for next to nothing.
      if (w < corner * 2 || h < corner * 2) {
        ctx.globalAlpha = b.alpha;
        ctx.save();
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        ctx.shadowColor = l.colour;
        ctx.shadowBlur = blur;
        ctx.shadowOffsetX = l.x * dpr;
        ctx.shadowOffsetY = l.y * dpr;
        ctx.fillStyle = "#000";
        roundRect(ctx, b.x, b.y, b.w, b.h, b.r);
        ctx.fill();
        ctx.restore();
        continue;
      }
      const sprite = liftSprite(l, dpr, rpx, pad, size);
      const mid = size - corner;
      ctx.globalAlpha = b.alpha;
      const piece = (sx, sy, sw, sh, dx, dy, dw, dh) => {
        if (dw > 0 && dh > 0) ctx.drawImage(sprite, sx, sy, sw, sh, dx, dy, dw, dh);
      };
      piece(0, 0, corner, corner, X, Y, corner, corner);
      piece(corner, 0, mid - corner, corner, X + corner, Y, w - corner * 2, corner);
      piece(mid, 0, corner, corner, X + w - corner, Y, corner, corner);
      piece(0, corner, corner, mid - corner, X, Y + corner, corner, h - corner * 2);
      piece(mid, corner, corner, mid - corner, X + w - corner, Y + corner, corner, h - corner * 2);
      piece(0, mid, corner, corner, X, Y + h - corner, corner, corner);
      piece(corner, mid, mid - corner, corner, X + corner, Y + h - corner, w - corner * 2, corner);
      piece(mid, mid, corner, corner, X + w - corner, Y + h - corner, corner, corner);
    }
  }
  ctx.restore();
}

// The pictures castLift cuts, by what shapes them: a few per theme and zoom.
const liftSprites = new Map();
function liftSprite(l, dpr, rpx, pad, size) {
  const key = `${l.colour}|${l.blur}|${l.x}|${l.y}|${dpr}|${rpx}`;
  let c = liftSprites.get(key);
  if (c) return c;
  if (liftSprites.size > 32) liftSprites.clear();
  c = document.createElement("canvas");
  c.width = c.height = size;
  const s = c.getContext("2d");
  // The box is drawn far enough to the left to be out of the picture and its
  // shadow cast back in: only the shadow lands, as in FlowView._castShadow.
  const away = size + Math.ceil(l.blur * dpr * 4) + 8;
  s.shadowColor = l.colour;
  s.shadowBlur = l.blur * dpr;
  s.shadowOffsetX = away + l.x * dpr;
  s.shadowOffsetY = l.y * dpr;
  s.fillStyle = "#000";
  roundRect(s, pad - away, pad, size - pad * 2, size - pad * 2, rpx);
  s.fill();
  liftSprites.set(key, c);
  return c;
}

// strokeLiftLip draws the lit lip the lift token has in the dark theme — an
// inset line along the top edge — on a box at the origin of the current
// transform. `unit` is a screen pixel in that transform's units.
export function strokeLiftLip(ctx, colors, w, h, r, unit) {
  for (const l of colors.lift || []) {
    if (!l.inset) continue;
    const p = new Path2D();
    lipPath(p, 0, 0, w, h, r, l.y * unit);
    ctx.strokeStyle = l.colour;
    ctx.lineWidth = l.y * unit;
    ctx.stroke(p);
  }
}

function lipPath(p, x, y, w, h, r, d) {
  r = Math.min(r, w / 2, h / 2);
  const inner = Math.max(0, r - d / 2);
  p.moveTo(x + d / 2, y + r);
  p.arc(x + r, y + r, inner, Math.PI, Math.PI * 1.5);
  p.lineTo(x + w - r, y + d / 2);
  p.arc(x + w - r, y + r, inner, Math.PI * 1.5, Math.PI * 2);
}

// Curves read better than polylines for dependencies, but only above a zoom
// where the curvature is perceptible; below it, straight segments cost less and
// look identical.
function tracePath(ctx, pts, scale) {
  ctx.moveTo(pts[0].x, pts[0].y);
  // Straight segments only where a curve could not be seen anyway: below the
  // simple threshold the cards are plain rectangles and the edges hairlines.
  // Above it the flow keeps the same drawing at every zoom.
  if (scale < LOD.SIMPLE) {
    for (let i = 1; i < pts.length; i++) ctx.lineTo(pts[i].x, pts[i].y);
    return;
  }
  for (let i = 1; i < pts.length; i++) {
    const a = pts[i - 1];
    const b = pts[i];
    const mx = (a.x + b.x) / 2;
    ctx.bezierCurveTo(mx, a.y, mx, b.y, b.x, b.y);
  }
}

// Cheap rejection on the polyline's bounding box.
function segmentVisible(pts, view) {
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  for (const p of pts) {
    if (p.x < x0) x0 = p.x;
    if (p.x > x1) x1 = p.x;
    if (p.y < y0) y0 = p.y;
    if (p.y > y1) y1 = p.y;
  }
  return !(x0 > view.x1 || x1 < view.x0 || y0 > view.y1 || y1 < view.y0);
}
